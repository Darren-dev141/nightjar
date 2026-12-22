/**
 * Output-only USB vendor HID rumble sink for the GameSir G8+ MFi controller in Android mode
 * (USB VID {@code 0x3537}, PID {@code 0x0112}, vendor HID usage page {@code 0xFF7A}), and for GameSir's other
 * controllers with that interface once their owner has tried it ({@link GameSirRumbleChoice}).
 */
package com.limelight.binding.input.haptics;

import android.hardware.usb.UsbConstants;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbDeviceConnection;
import android.hardware.usb.UsbEndpoint;
import android.hardware.usb.UsbInterface;
import android.hardware.usb.UsbManager;

import com.limelight.LimeLog;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/**
 * Output-only USB rumble sink for GameSir G8+ MFi in Android HID mode ({@code 3537:0112}).
 *
 * <p>Probes HID report descriptors via unclaimed {@code GET_DESCRIPTOR} first; when Linux/Android
 * usbfs returns {@code <= 0} (such as {@code EBUSY}) while {@code usbhid} owns an interface,
 * claims only HID interfaces carrying an Interrupt OUT endpoint (never an IN-only gamepad input
 * interface) to verify Usage Page {@code 0xFF7A} without Generic Desktop ({@code 0x01}), releasing
 * any non-matching interface. Drives 64-byte rumble output reports ({@code report[0] = 0x04}) on
 * a coalescing daemon thread with a 1000 ms keepalive while sustained rumble is active.
 *
 * <p>GameSir's other controllers ({@link #openTried}) take the command as {@code 04 <left> <time> <right> <time>}, times in
 * 250 ms steps. They get the shortest time, renewed every 100 ms while it rumbles, so the motors also stop when Nightjar is
 * gone. Two forms of its end were published by people who ran it (NOTICE names them), and nobody published one for the Legion
 * G9 Wuji {@code 3537:1161}:
 * <ul>
 * <li>Nine bytes, the last four for trigger motors: Legion G9 2025 {@code 3537:1134} as Lenovo's own app sends it, the G8+
 * MFi, and the Nova 2 Lite {@code 3537:100f}. Every model without a form of its own gets this one, the Wuji too.
 * <li>Six bytes, the last one the sum of the others: Legion G9 2026 {@code 3537:1136}. Only that model gets it.
 * </ul>
 * <p>Strengths run from 0 to 255 on the two Legion G9 with a published command. The Nova 2 Lite was only run with 0 to 100,
 * and for the other models nobody published a range: they get 0 to 100 ({@link #maxStrength}).
 */
public final class GameSirHidRumbleSink implements UsbRumbleSink {
    public static final int VENDOR_ID = 0x3537;
    public static final int PRODUCT_ID = 0x0112;
    public static final int VENDOR_USAGE_PAGE = 0xFF7A;
    static final int GENERIC_DESKTOP_USAGE_PAGE = 0x01;
    static final int REPORT_SIZE = 64;
    static final byte REPORT_ID_RUMBLE = 0x04;

    private static final int DESCRIPTOR_BUFFER_BYTES = 1024;
    private static final int DESCRIPTOR_TIMEOUT_MS = 500;
    private static final int TRANSFER_TIMEOUT_MS = 200;
    private static final long KEEPALIVE_INTERVAL_NS = TimeUnit.MILLISECONDS.toNanos(1000L);
    /** One time step of the command: the controller stops a motor 250 ms after the last one it got. */
    static final byte TIMED_STEPS = 1;
    static final int TIMED_REPORT_SIZE = 9;
    /** The Legion G9 2026, whose published command ends in a sum instead. */
    static final int SUMMED_PRODUCT_ID = 0x1136;
    static final int SUMMED_REPORT_SIZE = 6;
    private static final int LEGION_G9_2025_PRODUCT_ID = 0x1134;
    private static final int NOVA_2_LITE_PRODUCT_ID = 0x100F;
    static final int FULL_STRENGTH = 0xFF;
    /** The highest strength for a model whose range nobody published. */
    static final int SAFE_STRENGTH = 100;
    private static final long TIMED_KEEPALIVE_INTERVAL_NS = TimeUnit.MILLISECONDS.toNanos(100L);

    private final UsbDeviceConnection connection;
    private final UsbInterface vendorInterface;
    private final UsbEndpoint outEndpoint;
    /** A controller other than the G8+ MFi: commands that run out by themselves. */
    private final boolean timed;
    private final boolean summed;
    private final int maxStrength;
    private final long keepaliveNs;
    private final Object lock = new Object();
    private final CountDownLatch shutdownLatch = new CountDownLatch(1);
    private final Thread worker;

    private short pendingLow;
    private short pendingHigh;
    private boolean dirty;
    private boolean hasEverQueued;
    private boolean motorsActive;

    private volatile boolean operational = true;
    private volatile boolean stopped;
    private volatile Runnable failureListener;

    private GameSirHidRumbleSink(
            UsbDeviceConnection connection,
            UsbInterface vendorInterface,
            UsbEndpoint outEndpoint,
            boolean timed,
            int productId) {
        this.connection = connection;
        this.vendorInterface = vendorInterface;
        this.outEndpoint = outEndpoint;
        this.timed = timed;
        this.summed = timed && productId == SUMMED_PRODUCT_ID;
        this.maxStrength = maxStrength(productId);
        this.keepaliveNs = timed ? TIMED_KEEPALIVE_INTERVAL_NS : KEEPALIVE_INTERVAL_NS;
        this.worker = new Thread(this::runOutput, "GameSir HID rumble");
        this.worker.setDaemon(true);
        this.worker.start();
    }

    /** Returns true if {@code vendorId}:{@code productId} is a supported GameSir HID rumble controller. */
    public static boolean matchesIds(int vendorId, int productId) {
        return vendorId == VENDOR_ID && productId == PRODUCT_ID;
    }

    /** Returns true if {@code device} is a GameSir G8+ MFi in Android mode ({@code 3537:0112}). */
    public static boolean matches(UsbDevice device) {
        return device != null && matchesIds(device.getVendorId(), device.getProductId());
    }

    /**
     * Whether {@code device} is a GameSir controller Nightjar doesn't know, with an interface that could be the rumble
     * one: a second HID interface it can write to. Reads only what Android already knows, nothing from the controller.
     */
    public static boolean mayTry(UsbDevice device) {
        if (device == null || device.getVendorId() != VENDOR_ID || matches(device)) {
            return false;
        }
        for (int i = 0; i < device.getInterfaceCount(); i++) {
            if (isWritableSecondHid(device, device.getInterface(i))) {
                return true;
            }
        }
        return false;
    }

    /** The gamepad is the first HID interface, behind the audio ones when headphones are plugged in; it is never touched. */
    private static boolean isWritableSecondHid(UsbDevice device, UsbInterface iface) {
        if (!isHidAltZero(iface) || findInterruptOutEndpoint(iface) == null) {
            return false;
        }
        for (int i = 0; i < device.getInterfaceCount(); i++) {
            UsbInterface other = device.getInterface(i);
            if (isHidAltZero(other) && other.getId() < iface.getId()) {
                return true;
            }
        }
        return false;
    }

    /**
     * Parses a USB HID Report Descriptor and reports whether it declares a Global Usage Page
     * item equal to {@code targetUsagePage}. Properly walks short items (0/1/2/4-byte payloads)
     * and skips long items ({@code 0xFE}) so payload bytes cannot false-match.
     */
    public static boolean hasUsagePage(byte[] descriptor, int targetUsagePage) {
        return descriptor != null && hasUsagePage(descriptor, descriptor.length, targetUsagePage);
    }

    static boolean hasUsagePage(byte[] descriptor, int length, int targetUsagePage) {
        // Global (type == 1) Usage Page (tag == 0)
        return hasItem(descriptor, length, 1, 0, targetUsagePage);
    }

    /** Whether the descriptor has an item of this type and tag, with {@code wanted} as its value or, for -1, with any. */
    private static boolean hasItem(byte[] descriptor, int length, int type, int tag, int wanted) {
        if (descriptor == null || length <= 0) {
            return false;
        }
        int limit = Math.min(length, descriptor.length);
        int i = 0;
        while (i < limit) {
            int prefix = descriptor[i] & 0xFF;
            if (prefix == 0xFE) {
                // HID 1.11 Long Item: [0xFE, bDataSize, bLongItemTag, data...]
                if (i + 2 >= limit) {
                    break;
                }
                int dataSize = descriptor[i + 1] & 0xFF;
                int next = i + 3 + dataSize;
                if (next > limit) {
                    break;
                }
                i = next;
                continue;
            }
            int sizeCode = prefix & 0x03;
            int dataSize = (sizeCode == 3) ? 4 : sizeCode;
            int itemType = (prefix >>> 2) & 0x03;
            int itemTag = (prefix >>> 4) & 0x0F;
            if (i + 1 + dataSize > limit) {
                break;
            }
            if (itemType == type && itemTag == tag) {
                int value = 0;
                for (int b = 0; b < dataSize; b++) {
                    value |= (descriptor[i + 1 + b] & 0xFF) << (b * 8);
                }
                if (wanted == -1 || value == wanted) {
                    return true;
                }
            }
            i += 1 + dataSize;
        }
        return false;
    }

    /**
     * Returns true only for a pure vendor HID descriptor carrying {@link #VENDOR_USAGE_PAGE}
     * without Generic Desktop ({@code 0x01}), ensuring we never claim the gamepad input interface.
     */
    static boolean isVendorRumbleDescriptor(byte[] descriptor, int length) {
        return hasUsagePage(descriptor, length, VENDOR_USAGE_PAGE)
                && !hasUsagePage(descriptor, length, GENERIC_DESKTOP_USAGE_PAGE);
    }

    /**
     * What a controller Nightjar doesn't know must declare: the same vendor page, an output report (main item, tag 9), and
     * no report ID (global item, tag 8), which would turn the command's first byte into something else.
     */
    static boolean isTriedDescriptor(byte[] descriptor, int length) {
        return isVendorRumbleDescriptor(descriptor, length)
                && hasItem(descriptor, length, 0, 9, -1)
                && !hasItem(descriptor, length, 1, 8, -1);
    }

    /** The highest strength this model is sent: what somebody ran it with and published. */
    static int maxStrength(int productId) {
        return productId == PRODUCT_ID || productId == LEGION_G9_2025_PRODUCT_ID || productId == SUMMED_PRODUCT_ID
                ? FULL_STRENGTH : SAFE_STRENGTH;
    }

    /** A motor level in the model's own range. Scaled, not cut off, and rounded up: a light rumble stays one. */
    private static byte strength(short motor, int maxStrength) {
        int level = (motor >>> 8) & 0xFF;
        return (byte) ((level * maxStrength + 0xFE) / 0xFF);
    }

    /**
     * The motor level for the try-out in Controller test: strength 96 of 255, which the owner of a Legion G9 2026 felt. A
     * model with an unknown range gets the same 96, or its owner might feel nothing and say no; the Nova 2 Lite, which is
     * known to count to 100, gets 38.
     */
    public static short tryLevel(int productId) {
        boolean unknownRange = maxStrength(productId) == SAFE_STRENGTH && productId != NOVA_2_LITE_PRODUCT_ID;
        return (short) (unknownRange ? 0xF400 : 0x6000);
    }

    /** The command for GameSir's other controllers: both grip motors for one time step, the trigger motors off. */
    static byte[] buildTimedReport(short lowFreqMotor, short highFreqMotor, int maxStrength) {
        byte left = strength(lowFreqMotor, maxStrength);
        byte right = strength(highFreqMotor, maxStrength);
        byte[] report = new byte[TIMED_REPORT_SIZE];
        report[0] = REPORT_ID_RUMBLE;
        report[1] = left;
        report[2] = left == 0 ? 0 : TIMED_STEPS;
        report[3] = right;
        report[4] = right == 0 ? 0 : TIMED_STEPS;
        return report;
    }

    /** The same for the Legion G9 2026: no trigger motors, and the low byte of the sum of the other five at the end. */
    static byte[] buildSummedReport(short lowFreqMotor, short highFreqMotor) {
        byte[] report = Arrays.copyOf(buildTimedReport(lowFreqMotor, highFreqMotor, FULL_STRENGTH), SUMMED_REPORT_SIZE);
        report[5] = (byte) (report[0] + report[1] + report[2] + report[3] + report[4]);
        return report;
    }

    /**
     * Builds the 64-byte GameSir vendor HID rumble output report for unsigned 16-bit motor levels.
     */
    public static byte[] buildRumbleReport(short lowFreqMotor, short highFreqMotor) {
        int left = (lowFreqMotor >>> 8) & 0xFF;
        int right = (highFreqMotor >>> 8) & 0xFF;
        byte[] report = new byte[REPORT_SIZE];
        report[0] = REPORT_ID_RUMBLE;
        report[1] = (byte) left;
        report[2] = left == 0 ? 0 : (byte) 0xFF;
        report[3] = (byte) right;
        report[4] = right == 0 ? 0 : (byte) 0xFF;
        return report;
    }

    private static final class ProbedInterface {
        final UsbInterface iface;
        final boolean alreadyClaimed;

        ProbedInterface(UsbInterface iface, boolean alreadyClaimed) {
            this.iface = iface;
            this.alreadyClaimed = alreadyClaimed;
        }
    }

    /**
     * Opens an output-only GameSir vendor HID rumble sink without claiming the gamepad interface.
     * Returns {@code null} if permission is missing, the vendor {@code 0xFF7A} HID interface is
     * absent, or claiming the interface fails.
     */
    public static GameSirHidRumbleSink open(UsbManager usbManager, UsbDevice device) {
        return matches(device) ? open(usbManager, device, false) : null;
    }

    /**
     * The same for a controller Nightjar doesn't know ({@link #mayTry}). Only for a person who just asked for it in
     * Controller test, or who felt this model vibrate there before ({@link GameSirRumbleChoice}).
     */
    public static GameSirHidRumbleSink openTried(UsbManager usbManager, UsbDevice device) {
        return mayTry(device) ? open(usbManager, device, true) : null;
    }

    private static GameSirHidRumbleSink open(UsbManager usbManager, UsbDevice device, boolean tried) {
        if (usbManager == null) {
            return null;
        }
        if (!usbManager.hasPermission(device)) {
            return null;
        }
        UsbDeviceConnection conn = usbManager.openDevice(device);
        if (conn == null) {
            LimeLog.warning("GameSir HID rumble: openDevice returned null");
            return null;
        }
        ProbedInterface probed = findVendorInterface(device, conn, tried);
        if (probed == null) {
            conn.close();
            return null;
        }
        UsbInterface vendorIface = probed.iface;
        if (!probed.alreadyClaimed && !conn.claimInterface(vendorIface, true)) {
            LimeLog.warning("GameSir HID rumble: claimInterface(" + vendorIface.getId() + ") failed");
            conn.close();
            return null;
        }
        UsbEndpoint outEndpoint = findInterruptOutEndpoint(vendorIface);
        LimeLog.info("GameSir HID rumble companion ready for "
                + GameSirRumbleChoice.key(device.getVendorId(), device.getProductId())
                + " on interface " + vendorIface.getId()
                + (outEndpoint != null ? " (interrupt OUT)" : " (HID SET_REPORT fallback)"));
        return new GameSirHidRumbleSink(conn, vendorIface, outEndpoint, tried, device.getProductId());
    }

    private static ProbedInterface findVendorInterface(UsbDevice device, UsbDeviceConnection conn, boolean tried) {
        byte[] descBuf = new byte[DESCRIPTOR_BUFFER_BYTES];
        List<UsbInterface> pass2Candidates = null;
        StringBuilder probeDiagnostics = null;
        boolean multiInterface = device.getInterfaceCount() > 1;
        int minHidIfaceId = Integer.MAX_VALUE;

        // Pass 1: Non-destructive probe via unclaimed GET_DESCRIPTOR, preserving existing behavior
        // when the kernel allows unclaimed reads (including vendor interfaces without Interrupt OUT).
        for (int i = 0; i < device.getInterfaceCount(); i++) {
            UsbInterface iface = device.getInterface(i);
            if (!isHidAltZero(iface) || (tried && !isWritableSecondHid(device, iface))) {
                continue;
            }
            if (iface.getId() < minHidIfaceId) {
                minHidIfaceId = iface.getId();
            }
            int len;
            try {
                len = conn.controlTransfer(
                        0x81, 0x06, 0x2200, iface.getId(), descBuf, descBuf.length, DESCRIPTOR_TIMEOUT_MS);
            } catch (RuntimeException e) {
                probeDiagnostics = appendDiagnostic(probeDiagnostics,
                        "iface " + iface.getId() + " unclaimed GET_DESCRIPTOR threw: " + e.getMessage());
                continue;
            }
            if (len > 0) {
                if (tried ? isTriedDescriptor(descBuf, len) : isVendorRumbleDescriptor(descBuf, len)) {
                    return new ProbedInterface(iface, false);
                }
                continue;
            }
            probeDiagnostics = appendDiagnostic(probeDiagnostics,
                    "iface " + iface.getId() + " unclaimed GET_DESCRIPTOR=" + len);
            // Only secondary HID interfaces carrying an Interrupt OUT endpoint may be claimed in
            // Pass 2. Never claim interface 0 or the primary (lowest-ID) HID interface on
            // multi-interface devices (e.g. G8+ MFi with USB audio on interfaces 0-2 and gamepad
            // HID on interface 3) or any IN-only HID interface, because Android's
            // releaseInterface() does not reattach kernel usbhid to the gamepad input interface.
            if (findInterruptOutEndpoint(iface) != null
                    && (tried || !(multiInterface && (iface.getId() == 0 || iface.getId() == minHidIfaceId)))) {
                if (pass2Candidates == null) {
                    pass2Candidates = new ArrayList<>();
                }
                pass2Candidates.add(iface);
            }
        }

        // Pass 2: On Linux/Android usbfs kernels that return <= 0 (EBUSY) on unclaimed
        // GET_DESCRIPTOR while kernel usbhid owns the interface, claim only OUT-bearing candidates
        // whose Pass 1 read failed, verify the 0xFF7A descriptor, and release any non-match.
        if (pass2Candidates != null) {
            for (UsbInterface iface : pass2Candidates) {
                if (!tried && multiInterface && (iface.getId() == 0 || iface.getId() == minHidIfaceId)) {
                    continue;
                }
                boolean claimed;
                try {
                    claimed = conn.claimInterface(iface, true);
                } catch (RuntimeException e) {
                    probeDiagnostics = appendDiagnostic(probeDiagnostics,
                            "iface " + iface.getId() + " claimInterface threw: " + e.getMessage());
                    continue;
                }
                if (!claimed) {
                    probeDiagnostics = appendDiagnostic(probeDiagnostics,
                            "iface " + iface.getId() + " claimInterface=false");
                    continue;
                }
                int len;
                try {
                    len = conn.controlTransfer(
                            0x81, 0x06, 0x2200, iface.getId(), descBuf, descBuf.length, DESCRIPTOR_TIMEOUT_MS);
                } catch (RuntimeException e) {
                    probeDiagnostics = appendDiagnostic(probeDiagnostics,
                            "iface " + iface.getId() + " claimed GET_DESCRIPTOR threw: " + e.getMessage());
                    releaseInterfaceQuietly(conn, iface);
                    continue;
                }
                if (len > 0 && (tried ? isTriedDescriptor(descBuf, len) : isVendorRumbleDescriptor(descBuf, len))) {
                    return new ProbedInterface(iface, true);
                }
                if (len <= 0) {
                    probeDiagnostics = appendDiagnostic(probeDiagnostics,
                            "iface " + iface.getId() + " claimed GET_DESCRIPTOR=" + len);
                }
                releaseInterfaceQuietly(conn, iface);
            }
        }

        if (probeDiagnostics != null) {
            LimeLog.warning("GameSir HID rumble: vendor HID interface (0xFF7A) not found ("
                    + probeDiagnostics + ")");
        } else {
            LimeLog.warning("GameSir HID rumble: vendor HID interface (0xFF7A) not found");
        }
        return null;
    }

    private static boolean isHidAltZero(UsbInterface iface) {
        return iface != null
                && iface.getInterfaceClass() == UsbConstants.USB_CLASS_HID
                && iface.getAlternateSetting() == 0;
    }

    private static StringBuilder appendDiagnostic(StringBuilder sb, String entry) {
        if (sb == null) {
            sb = new StringBuilder();
        } else {
            sb.append("; ");
        }
        sb.append(entry);
        return sb;
    }

    private static UsbEndpoint findInterruptOutEndpoint(UsbInterface iface) {
        for (int i = 0; i < iface.getEndpointCount(); i++) {
            UsbEndpoint ep = iface.getEndpoint(i);
            if (ep != null
                    && ep.getType() == UsbConstants.USB_ENDPOINT_XFER_INT
                    && ep.getDirection() == UsbConstants.USB_DIR_OUT) {
                return ep;
            }
        }
        return null;
    }

    private static boolean hasNonZeroOutput(short lowFreqMotor, short highFreqMotor) {
        return ((lowFreqMotor >>> 8) & 0xFF) != 0 || ((highFreqMotor >>> 8) & 0xFF) != 0;
    }

    /** Returns true while the companion sink is open and its USB transport has not failed. */
    public boolean isOperational() {
        return operational && !stopped;
    }

    /** Registers a callback invoked if USB output fails unexpectedly while running. */
    public void setOnFailure(Runnable listener) {
        this.failureListener = listener;
        if (!operational && !stopped && listener != null) {
            listener.run();
        }
    }

    @Override
    public void rumble(short lowFreqMotor, short highFreqMotor) {
        if (!operational || stopped) {
            return;
        }
        synchronized (lock) {
            if (!operational || stopped) {
                return;
            }
            boolean changed = !hasEverQueued
                    || pendingLow != lowFreqMotor
                    || pendingHigh != highFreqMotor;
            pendingLow = lowFreqMotor;
            pendingHigh = highFreqMotor;
            hasEverQueued = true;
            if (changed || (lowFreqMotor == 0 && highFreqMotor == 0 && motorsActive)) {
                dirty = true;
                lock.notifyAll();
            }
        }
    }

    private void runOutput() {
        boolean failed = false;
        boolean activeNonZero = false;
        short activeLow = 0;
        short activeHigh = 0;
        long lastSendNs = 0L;
        try {
            while (!stopped) {
                short sendLow;
                short sendHigh;
                synchronized (lock) {
                    while (!stopped && !dirty) {
                        if (activeNonZero) {
                            long elapsedNs = System.nanoTime() - lastSendNs;
                            long remainingNs = keepaliveNs - elapsedNs;
                            if (remainingNs <= 0L) {
                                break;
                            }
                            long waitMs = (remainingNs + 999_999L) / 1_000_000L;
                            try {
                                lock.wait(waitMs);
                            } catch (InterruptedException e) {
                                break;
                            }
                        } else {
                            try {
                                lock.wait();
                            } catch (InterruptedException e) {
                                break;
                            }
                        }
                    }
                    if (stopped) {
                        break;
                    }
                    if (dirty) {
                        sendLow = pendingLow;
                        sendHigh = pendingHigh;
                        dirty = false;
                    } else if (activeNonZero && (System.nanoTime() - lastSendNs) >= keepaliveNs) {
                        sendLow = activeLow;
                        sendHigh = activeHigh;
                    } else {
                        continue;
                    }
                }

                if (!sendReport(buildReport(sendLow, sendHigh))) {
                    operational = false;
                    failed = true;
                    break;
                }
                lastSendNs = System.nanoTime();
                boolean nowNonZero = hasNonZeroOutput(sendLow, sendHigh);
                synchronized (lock) {
                    activeLow = sendLow;
                    activeHigh = sendHigh;
                    activeNonZero = nowNonZero;
                    motorsActive = nowNonZero;
                }
            }
        } finally {
            // Clear interrupt status from stop()/stopAsync() so the clean motor-off report sends.
            Thread.interrupted();
            // After a failed write too: the controller may still be there, with its motors running.
            sendReport(buildReport((short) 0, (short) 0));
            operational = false;
            releaseQuietly(connection, vendorInterface);
            shutdownLatch.countDown();
            if (failed && !stopped) {
                Runnable onFail = failureListener;
                if (onFail != null) {
                    onFail.run();
                }
            }
        }
    }

    private byte[] buildReport(short lowFreqMotor, short highFreqMotor) {
        if (summed) return buildSummedReport(lowFreqMotor, highFreqMotor);
        return timed ? buildTimedReport(lowFreqMotor, highFreqMotor, maxStrength)
                : buildRumbleReport(lowFreqMotor, highFreqMotor);
    }

    private boolean sendReport(byte[] report) {
        int sent;
        try {
            if (outEndpoint != null) {
                sent = connection.bulkTransfer(outEndpoint, report, report.length, TRANSFER_TIMEOUT_MS);
            } else {
                sent = connection.controlTransfer(
                        0x21, 0x09, 0x0204, vendorInterface.getId(), report, report.length, TRANSFER_TIMEOUT_MS);
            }
        } catch (RuntimeException e) {
            LimeLog.warning("GameSir HID rumble transfer threw: " + e.getMessage());
            return false;
        }
        if (sent != report.length) {
            LimeLog.warning("GameSir HID rumble transfer failed (sent=" + sent + ")");
            return false;
        }
        return true;
    }

    private static void releaseInterfaceQuietly(UsbDeviceConnection conn, UsbInterface iface) {
        try {
            conn.releaseInterface(iface);
        } catch (RuntimeException ignored) {
        }
    }

    private static void releaseQuietly(UsbDeviceConnection conn, UsbInterface iface) {
        releaseInterfaceQuietly(conn, iface);
        try {
            conn.close();
        } catch (RuntimeException ignored) {
        }
    }

    /** Signals the output worker to stop and release the vendor interface without blocking. */
    public void stopAsync() {
        synchronized (lock) {
            if (stopped) {
                return;
            }
            stopped = true;
            operational = false;
            dirty = false;
            lock.notifyAll();
        }
        worker.interrupt();
    }

    /** Waits boundedly off the worker thread for vendor interface release and connection close. */
    public boolean awaitShutdown(long timeoutMs) {
        if (Thread.currentThread() == worker) {
            return shutdownLatch.getCount() == 0;
        }
        try {
            return shutdownLatch.await(Math.max(0L, timeoutMs), TimeUnit.MILLISECONDS);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return shutdownLatch.getCount() == 0;
        }
    }

    @Override
    public void stop() {
        stopAsync();
        awaitShutdown(300L);
    }
}
