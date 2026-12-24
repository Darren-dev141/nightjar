package com.limelight.binding.input.haptics;

import android.hardware.usb.UsbConstants;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbDeviceConnection;
import android.hardware.usb.UsbEndpoint;
import android.hardware.usb.UsbInterface;
import android.hardware.usb.UsbManager;

import com.limelight.LimeLog;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.locks.LockSupport;
import java.util.function.Consumer;

/**
 * Vibration for Razer controllers that take vibration frames ({@link KishiFrames}) on USB interface 4: a game's ordinary
 * vibration and the stream's DualSense haptics, made into frames. In HID mode Android gives them no motor to run.
 *
 * <p>What people who ran such a controller found out, and what this keeps to:
 * <ul>
 * <li>Nothing but frames goes to the interface. A setting or a question silences it until the controller is plugged in again.
 * <li>Nothing goes there while nothing plays. Silent frames keep the controller awake past its sleep, and then it stops
 * vibrating. One silent frame ends what was playing.
 * <li>Android's own driver holds the interface, so it is taken by force when it has to be. The gamepad is on others, which
 * stay as they are.
 * </ul>
 * NOTICE names who found it out.
 */
final class KishiFrameHapticsSink implements UsbWaveformSink, UsbRumbleSink {
    /** The longer of the two frame times both seen to work: half the work of 10 ms. */
    static final int FRAME_MS = 30;
    private static final int SAMPLE_RATE_HZ = 48_000;
    /** Stereo samples in one frame. */
    static final int FRAME_SAMPLES = SAMPLE_RATE_HZ / 1000 * FRAME_MS;
    private static final int MAX_PCM_BYTES = 960;
    /** More waiting than this is old: the oldest goes. */
    private static final int MAX_BUFFERED = FRAME_SAMPLES * 3;
    /** A frame that never fills is played with silence after this long. */
    private static final long PARTIAL_AFTER_NS = TimeUnit.MILLISECONDS.toNanos(40);
    /** How long after its last sound the stream's haptics count as playing. */
    private static final long PLAYING_FOR_NS = TimeUnit.MILLISECONDS.toNanos(200);
    /** Of 63. More than 40 adds little (measured on a Kishi V3 Pro XL). */
    static final int FULL_STRENGTH = 48;
    /** A game's heavy motor goes to the left grip at about 59 Hz, its light one to the right at about 117 Hz. */
    static final int HEAVY_FREQUENCY = 10;
    static final int LIGHT_FREQUENCY = 30;
    /** Below this level, of full scale, haptics are silence. */
    private static final double NOISE_FLOOR = 0.015;
    private static final double GAIN = 2.2;

    private static final int TEST_STRENGTH = 40;
    private static final int PULSE_MS = 360;
    private static final int GAP_MS = 300;
    private static final int WRITE_TIMEOUT_MS = 100;
    private static final int FAILURES_TO_STOP = 3;
    /** How often a wait looks whether it should end. */
    private static final long WAIT_STEP_NS = TimeUnit.MILLISECONDS.toNanos(20);

    private final UsbDeviceConnection connection;
    private final UsbInterface iface;
    private final UsbEndpoint out;
    private final UsbEndpoint in;
    private final Thread worker;
    private final CountDownLatch gone = new CountDownLatch(1);
    private final byte[] input = new byte[64];

    private final Object lock = new Object();
    /** Left and right of the haptics not yet sent, under {@link #lock}. */
    private final short[] buffered = new short[MAX_BUFFERED * 2];
    private int count;
    private long bufferedSinceNs;
    private boolean haveSequence;
    private int lastSequence;
    private int leftMotor;
    private int rightMotor;
    private boolean testRequested;

    private volatile boolean testing;
    private volatile boolean testCancelled;
    private volatile boolean stopped;
    private volatile boolean operational = true;
    private volatile boolean playing;
    private volatile Consumer<Boolean> testStateListener;
    private volatile Consumer<Boolean> playbackListener;
    private volatile Runnable failureListener;

    // Only on the worker.
    private long playingUntilNs;
    private boolean vibrating;
    private int sent;
    private int answered;
    private int failures;

    private KishiFrameHapticsSink(UsbDeviceConnection connection, UsbInterface iface, UsbEndpoint out, UsbEndpoint in) {
        this.connection = connection;
        this.iface = iface;
        this.out = out;
        this.in = in;
        worker = new Thread(this::run, "Kishi vibration frames");
        worker.setDaemon(true);
    }

    /** Takes the interface and sends nothing. Null when there is no permission or another app holds it. */
    static KishiFrameHapticsSink open(UsbManager usbManager, UsbDevice device, int interfaceId) {
        if (usbManager == null || device == null || !usbManager.hasPermission(device)) {
            return null;
        }
        UsbInterface iface = null;
        for (int i = 0; i < device.getInterfaceCount(); i++) {
            UsbInterface candidate = device.getInterface(i);
            if (candidate.getId() == interfaceId && candidate.getAlternateSetting() == 0) {
                iface = candidate;
            }
        }
        UsbEndpoint out = iface == null ? null : interruptEndpoint(iface, UsbConstants.USB_DIR_OUT);
        UsbEndpoint in = iface == null ? null : interruptEndpoint(iface, UsbConstants.USB_DIR_IN);
        if (out == null || in == null) {
            return null;
        }
        UsbDeviceConnection connection = usbManager.openDevice(device);
        if (connection == null) {
            log("Android didn't open the controller");
            return null;
        }
        boolean free = connection.claimInterface(iface, false);
        if (!free && !connection.claimInterface(iface, true)) {
            log("interface " + interfaceId + " is held by something else");
            connection.close();
            return null;
        }
        log("interface " + interfaceId + (free ? " was free" : " taken from Android's driver"));
        KishiFrameHapticsSink sink = new KishiFrameHapticsSink(connection, iface, out, in);
        sink.worker.start();
        return sink;
    }

    private static UsbEndpoint interruptEndpoint(UsbInterface iface, int direction) {
        for (int i = 0; i < iface.getEndpointCount(); i++) {
            UsbEndpoint endpoint = iface.getEndpoint(i);
            if (endpoint.getType() == UsbConstants.USB_ENDPOINT_XFER_INT && endpoint.getDirection() == direction) {
                return endpoint;
            }
        }
        return null;
    }

    @Override
    public void rumble(short lowFreqMotor, short highFreqMotor) {
        synchronized (lock) {
            leftMotor = strength(lowFreqMotor & 0xFFFF);
            rightMotor = strength(highFreqMotor & 0xFFFF);
            lock.notifyAll();
        }
    }

    /** A motor's 0 to 65535 as a frame's strength. The least a game asks for is still felt. */
    private static int strength(int motor) {
        return motor == 0 ? 0 : Math.max(1, (motor * FULL_STRENGTH + 0x7FFF) / 0xFFFF);
    }

    @Override
    public void offer(int sequence, byte[] pcm) {
        if (!isOperational() || pcm == null || pcm.length == 0 || pcm.length > MAX_PCM_BYTES || (pcm.length & 3) != 0) {
            return;
        }
        synchronized (lock) {
            if (haveSequence && sequence - lastSequence <= 0) {
                return;
            }
            if (haveSequence && sequence != lastSequence + 1) {
                count = 0;
            }
            haveSequence = true;
            lastSequence = sequence;
            int samples = pcm.length / 4;
            if (count + samples > MAX_BUFFERED) {
                int drop = count + samples - MAX_BUFFERED;
                System.arraycopy(buffered, drop * 2, buffered, 0, (count - drop) * 2);
                count -= drop;
            }
            if (count == 0) {
                bufferedSinceNs = System.nanoTime();
            }
            for (int i = 0; i < samples * 2; i++) {
                buffered[count * 2 + i] = (short) ((pcm[i * 2] & 0xFF) | (pcm[i * 2 + 1] << 8));
            }
            count += samples;
            lock.notifyAll();
        }
    }

    /** The oldest frame of the buffered haptics, silence where it isn't full, or null if it is all silence. */
    private byte[] soundFrameLocked() {
        int[][] strength = new int[2][KishiFrames.PAIRS];
        int[] frequency = new int[2];
        boolean sound = false;
        int quarter = FRAME_SAMPLES / KishiFrames.PAIRS;
        int used = Math.min(count, FRAME_SAMPLES);
        for (int side = 0; side < 2; side++) {
            int sign = 0;
            int crossings = 0;
            for (int part = 0; part < KishiFrames.PAIRS; part++) {
                double energy = 0;
                for (int i = part * quarter; i < (part + 1) * quarter && i < used; i++) {
                    double value = buffered[i * 2 + side] / 32768.0;
                    energy += value * value;
                    // A crossing counts only from beyond the floor to beyond it on the other side.
                    int now = value > NOISE_FLOOR ? 1 : value < -NOISE_FLOOR ? -1 : sign;
                    if (sign != 0 && now != sign) {
                        crossings++;
                    }
                    sign = now;
                }
                double level = Math.sqrt(energy / quarter);
                strength[side][part] = level < NOISE_FLOOR ? 0
                        : (int) Math.max(1, Math.min(FULL_STRENGTH, Math.round(level * GAIN * FULL_STRENGTH)));
                sound |= strength[side][part] > 0;
            }
            frequency[side] = crossings == 0 ? HEAVY_FREQUENCY : frequencyIndex(crossings * 1000.0 / (2 * FRAME_MS));
        }
        count -= used;
        System.arraycopy(buffered, used * 2, buffered, 0, count * 2);
        bufferedSinceNs = System.nanoTime();
        return sound ? KishiFrames.report(FRAME_MS, strength[0], frequency[0], strength[1], frequency[1]) : null;
    }

    /**
     * The frame's frequency number for {@code hz}, by the curve measured on a Kishi V3 Pro XL: 29.49 Hz + 2.912 Hz each.
     * Adapted from DELOS, {@code RazerHaptics.java} (GPL-3.0, commit 7f6028b).
     */
    static int frequencyIndex(double hz) {
        return (int) Math.max(0, Math.min(127, Math.round((hz - 29.49) / 2.912)));
    }

    /** The frame to send now, or null to send nothing. The stream's haptics go before a game's motors. */
    private byte[] nextFrameLocked() {
        long now = System.nanoTime();
        if (count >= FRAME_SAMPLES || (count > 0 && now - bufferedSinceNs >= PARTIAL_AFTER_NS)) {
            byte[] frame = soundFrameLocked();
            if (frame != null) {
                playingUntilNs = now + PLAYING_FOR_NS;
                vibrating = true;
                return frame;
            }
        } else if (count > 0 && now < playingUntilNs) {
            return null;
        }
        if (leftMotor != 0 || rightMotor != 0) {
            vibrating = true;
            return KishiFrames.report(FRAME_MS, every(leftMotor), HEAVY_FREQUENCY, every(rightMotor), LIGHT_FREQUENCY);
        }
        if (vibrating) {
            vibrating = false;
            return KishiFrames.report(FRAME_MS, 0, 0, HEAVY_FREQUENCY);
        }
        return null;
    }

    private static int[] every(int strength) {
        return new int[]{strength, strength, strength, strength};
    }

    private void run() {
        long nextNs = 0;
        try {
            while (!stopped && failures < FAILURES_TO_STOP) {
                byte[] frame = null;
                boolean test;
                synchronized (lock) {
                    test = testRequested;
                    testRequested = false;
                    if (!test) {
                        frame = nextFrameLocked();
                        if (frame == null && !stopped && !(playing && System.nanoTime() >= playingUntilNs)) {
                            // Until more arrives, a part of a frame is due, or the haptics stop counting as playing.
                            long waitMs = count > 0 ? 5 : playing
                                    ? Math.max(1, TimeUnit.NANOSECONDS.toMillis(playingUntilNs - System.nanoTime())) : 0;
                            lock.wait(waitMs);
                        }
                    }
                }
                tellPlaying(System.nanoTime() < playingUntilNs);
                if (test) {
                    runTest();
                } else if (frame != null) {
                    nextNs = Math.max(System.nanoTime(), nextNs) + TimeUnit.MILLISECONDS.toNanos(FRAME_MS);
                    send(frame);
                    readAnswersUntil(nextNs);
                }
            }
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        } finally {
            if (vibrating && failures < FAILURES_TO_STOP) {
                send(KishiFrames.report(FRAME_MS, 0, 0, HEAVY_FREQUENCY));
            }
            boolean failed = !stopped;
            operational = false;
            testing = false;
            tellPlaying(false);
            connection.releaseInterface(iface);
            connection.close();
            gone.countDown();
            Runnable listener = failureListener;
            if (failed && listener != null) {
                log("the controller takes no more frames");
                listener.run();
            }
        }
    }

    private void runTest() {
        sent = answered = 0;
        testing = true;
        tellTesting(true);
        try {
            pulse(TEST_STRENGTH, 0);
            pulse(0, TEST_STRENGTH);
        } finally {
            log("test sent " + sent + ", answered " + answered);
            testing = false;
            tellTesting(false);
        }
    }

    /** One grip, then one silent frame to end it, then a pause in which nothing is sent. */
    private void pulse(int left, int right) {
        if (!testOn()) {
            return;
        }
        byte[] frame = KishiFrames.report(FRAME_MS, left, right, HEAVY_FREQUENCY);
        long next = System.nanoTime();
        for (int i = 0; i < PULSE_MS / FRAME_MS && testOn(); i++) {
            send(frame);
            next += TimeUnit.MILLISECONDS.toNanos(FRAME_MS);
            readAnswersUntil(next);
        }
        if (failures < FAILURES_TO_STOP) {
            send(KishiFrames.report(FRAME_MS, 0, 0, HEAVY_FREQUENCY));
        }
        if (testOn()) {
            readAnswersUntil(System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(GAP_MS));
        }
    }

    private boolean testOn() {
        return !testCancelled && !stopped && failures < FAILURES_TO_STOP;
    }

    private void send(byte[] frame) {
        if (connection.bulkTransfer(out, frame, frame.length, WRITE_TIMEOUT_MS) == frame.length) {
            sent++;
            failures = 0;
        } else {
            failures++;
        }
    }

    /** Lets the time until {@code deadlineNs} pass and takes the answers that are due. One that is late is no fault. */
    private void readAnswersUntil(long deadlineNs) {
        while (!stopped) {
            long leftNs = deadlineNs - System.nanoTime();
            if (leftNs <= 0) {
                return;
            }
            int length = -1;
            if (answered < sent) {
                // 0 would wait for ever.
                int timeoutMs = (int) Math.max(1, TimeUnit.NANOSECONDS.toMillis(Math.min(leftNs, WAIT_STEP_NS)));
                length = connection.bulkTransfer(in, input, input.length, timeoutMs);
            }
            if (length > 0) {
                if (KishiFrames.isAnswer(input, length)) {
                    answered++;
                }
            } else {
                // A read that fails at once must not spin.
                LockSupport.parkNanos(Math.min(TimeUnit.MILLISECONDS.toNanos(1), deadlineNs - System.nanoTime()));
            }
        }
    }

    private void tellPlaying(boolean active) {
        if (active != playing) {
            playing = active;
            Consumer<Boolean> listener = playbackListener;
            if (listener != null) {
                listener.accept(active);
            }
        }
    }

    private void tellTesting(boolean active) {
        Consumer<Boolean> listener = testStateListener;
        if (listener != null) {
            listener.accept(active);
        }
    }

    @Override
    public boolean isOperational() {
        return operational && !stopped;
    }

    @Override
    public boolean isPlaybackActive() {
        return playing;
    }

    @Override
    public void setOnPlaybackChanged(Consumer<Boolean> listener) {
        playbackListener = listener;
    }

    @Override
    public boolean canTest() {
        return isOperational();
    }

    @Override
    public boolean isTesting() {
        return testing;
    }

    @Override
    public void setOnTestStateChanged(Consumer<Boolean> listener) {
        testStateListener = listener;
    }

    @Override
    public void setOnFailure(Runnable listener) {
        failureListener = listener;
        if (!operational && !stopped && listener != null) {
            listener.run();
        }
    }

    @Override
    public void testChannels() {
        synchronized (lock) {
            if (!isOperational() || testing || testRequested) {
                return;
            }
            testCancelled = false;
            testRequested = true;
            lock.notifyAll();
        }
    }

    @Override
    public void cancelTest() {
        synchronized (lock) {
            testRequested = false;
            testCancelled = true;
        }
    }

    @Override
    public void stopAsync() {
        synchronized (lock) {
            stopped = true;
            lock.notifyAll();
        }
    }

    @Override
    public boolean awaitShutdown(long timeoutMs) {
        if (Thread.currentThread() == worker) {
            return gone.getCount() == 0;
        }
        try {
            return gone.await(Math.max(0, timeoutMs), TimeUnit.MILLISECONDS);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return gone.getCount() == 0;
        }
    }

    @Override
    public void stop() {
        stopAsync();
        awaitShutdown(300);
    }

    /** A problem report keeps lines that start like this ({@link com.limelight.utils.RedactedLog}). */
    private static void log(String step) {
        LimeLog.info("Controller rumble: Kishi frames: " + step);
    }
}
