/**
 * Controller test's try-out of GameSir's rumble command on a controller Nightjar doesn't know yet (nightjar#320).
 */
package com.limelight.preferences;

import android.content.Context;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbManager;
import android.os.Handler;
import android.view.InputDevice;

import androidx.appcompat.app.AlertDialog;

import com.limelight.LimeLog;
import com.limelight.R;
import com.limelight.binding.input.haptics.GameSirHidRumbleSink;
import com.limelight.binding.input.haptics.GameSirRumbleChoice;
import com.limelight.binding.usb.UsbForwarding;
import com.limelight.ui.NavigationDialogBuilder;

import java.util.Map;
import java.util.concurrent.Executor;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicReference;

/**
 * One press runs both motors weakly for half a second, then asks whether the person felt it. Before the press nothing is
 * opened or sent. Only a yes is kept ({@link GameSirRumbleChoice}). However a trial ends, its sink sends the stop command
 * and gives the interface back; if Nightjar itself is gone, the controller stops 250 ms after the last command.
 * Main thread only.
 */
final class ControllerRumbleTrial {
    /** The page the trial runs on. */
    interface Page {
        /** Whether the page is in front and shows this controller. */
        boolean shows(UsbDevice device);
        /** Asks Android for access; {@link #permissionAnswered} follows. */
        void requestPermission(UsbDevice device);
        /** {@link #note} says something else now. */
        void noteChanged();
        /** The person felt it: the page keeps the open connection. */
        void felt(UsbDevice device, GameSirHidRumbleSink sink);
    }

    /** About 38 % of full strength, at which owners of a Legion G9 2026 felt it. */
    static final short STRENGTH = 0x6000;
    static final int RUMBLE_MS = 500;

    private final Context context;
    private final UsbManager usbManager;
    private final Handler handler;
    private final Executor io;
    private final Page page;
    private final AtomicLong generation = new AtomicLong();
    /** Opened on the io thread and not taken over by the main thread yet. */
    private final AtomicReference<GameSirHidRumbleSink> opened = new AtomicReference<>();
    private final Runnable stopAndAsk = this::stopAndAsk;

    /** Pressed, and Android's question about USB access is up. */
    private UsbDevice waiting;
    /** Pressed and allowed: from opening it to the answer. */
    private UsbDevice running;
    private GameSirHidRumbleSink sink;
    private AlertDialog question;
    /** How the last trial ended, and for which model. */
    private int note;
    private String noteFor;

    ControllerRumbleTrial(Context context, UsbManager usbManager, Handler handler, Executor io, Page page) {
        this.context = context;
        this.usbManager = usbManager;
        this.handler = handler;
        this.io = io;
        this.page = page;
    }

    /** The USB device to try for this controller, or null: Nightjar knows it already, or there is nothing to try. */
    UsbDevice candidate(InputDevice dev) {
        if (dev == null || usbManager == null || dev.getVendorId() != GameSirHidRumbleSink.VENDOR_ID
                || GameSirRumbleChoice.supports(context, dev.getVendorId(), dev.getProductId())) {
            return null;
        }
        Map<String, UsbDevice> devices;
        try {
            devices = usbManager.getDeviceList();
        } catch (RuntimeException e) {
            return null;
        }
        if (devices == null) return null;
        for (UsbDevice device : devices.values()) {
            if (device.getVendorId() == dev.getVendorId() && device.getProductId() == dev.getProductId()
                    && GameSirHidRumbleSink.mayTry(device) && !UsbForwarding.isForwardingDevice(device)) {
                return device;
            }
        }
        return null;
    }

    /** What to say under the button: how this model's last trial ended, or what the button does. */
    int note(UsbDevice device) {
        return note != 0 && key(device).equals(noteFor) ? note : R.string.controller_test_rumble_try_note;
    }

    /** The person pressed the button. */
    void start(UsbDevice device) {
        if (waiting != null || running != null) return;
        note = 0;
        if (usbManager.hasPermission(device)) {
            open(device);
        } else {
            waiting = device;
            page.requestPermission(device);
        }
        page.noteChanged();
    }

    void permissionAnswered() {
        if (waiting == null) return;
        if (!usbManager.hasPermission(waiting)) {
            UsbDevice device = waiting;
            waiting = null;
            ended(device, "no USB access", R.string.controller_test_rumble_try_refused);
        } else {
            resume();
        }
    }

    /** Android's question pauses the page: the trial goes on when the page is back in front. */
    void resume() {
        if (waiting == null || !page.shows(waiting) || !usbManager.hasPermission(waiting)) return;
        UsbDevice device = waiting;
        waiting = null;
        open(device);
    }

    private void open(UsbDevice device) {
        long mine = generation.incrementAndGet();
        running = device;
        try {
            io.execute(() -> {
                if (generation.get() != mine) return;
                GameSirHidRumbleSink result = GameSirHidRumbleSink.openTried(usbManager, device);
                opened.set(result);
                if (generation.get() != mine) {
                    stopOpened();
                    return;
                }
                handler.post(() -> rumble(mine));
            });
        } catch (RejectedExecutionException e) {
            running = null;
        }
    }

    private void rumble(long mine) {
        if (generation.get() != mine) return;
        GameSirHidRumbleSink result = opened.getAndSet(null);
        if (result == null) {
            UsbDevice device = running;
            running = null;
            ended(device, "no rumble interface", R.string.controller_test_rumble_try_failed);
            return;
        }
        sink = result;
        if (!page.shows(running)) {
            cancel();
            return;
        }
        result.setOnFailure(() -> handler.post(() -> lost(mine)));
        result.rumble(STRENGTH, STRENGTH);
        handler.postDelayed(stopAndAsk, RUMBLE_MS);
    }

    private void stopAndAsk() {
        if (sink == null) return;
        sink.rumble((short) 0, (short) 0);
        long mine = generation.get();
        // A pad's first press must not be the yes.
        question = new NavigationDialogBuilder(context).startOnCancel()
                .setTitle(R.string.controller_test_rumble_try_question)
                .setMessage(R.string.controller_test_rumble_try_message)
                .setPositiveButton(R.string.yes, (dialog, which) -> answered(mine, true))
                .setNegativeButton(R.string.controller_test_rumble_try_no, (dialog, which) -> answered(mine, false))
                .setOnCancelListener(dialog -> answered(mine, false))
                .show();
    }

    private void answered(long mine, boolean yes) {
        if (generation.get() != mine || running == null) return;
        question = null;
        UsbDevice device = running;
        if (!yes) {
            cancel();
            ended(device, "not felt", R.string.controller_test_rumble_try_not_felt);
            return;
        }
        log(device, "felt");
        GameSirRumbleChoice.setFelt(context, device.getVendorId(), device.getProductId(), true);
        GameSirHidRumbleSink keep = sink;
        generation.incrementAndGet();
        sink = null;
        running = null;
        keep.setOnFailure(null);
        page.felt(device, keep);
    }

    /** The controller took no command, or it is gone. */
    private void lost(long mine) {
        if (generation.get() != mine) return;
        UsbDevice device = running;
        cancel();
        ended(device, "write failed", R.string.controller_test_rumble_try_failed);
    }

    /** The page leaves, or the controller does: stops the motors and forgets the question. */
    void cancel() {
        generation.incrementAndGet();
        handler.removeCallbacks(stopAndAsk);
        stopOpened();
        if (sink != null) {
            sink.setOnFailure(null);
            sink.stopAsync();
            sink = null;
        }
        running = null;
        if (question != null) {
            question.setOnCancelListener(null);
            question.dismiss();
            question = null;
        }
    }

    /** Another controller, or none: a press Android is still asking about no longer counts either. */
    void reset() {
        cancel();
        waiting = null;
    }

    /** Resets the trial unless it is about this model. */
    void keepFor(InputDevice dev) {
        UsbDevice about = running != null ? running : waiting;
        if (about == null || dev == null || about.getVendorId() != dev.getVendorId()
                || about.getProductId() != dev.getProductId()) {
            reset();
        }
    }

    void detached(UsbDevice device) {
        UsbDevice about = running != null ? running : waiting;
        if (about != null && device.getDeviceName() != null
                && device.getDeviceName().equals(about.getDeviceName())) {
            reset();
        }
    }

    private void stopOpened() {
        GameSirHidRumbleSink late = opened.getAndSet(null);
        if (late != null) late.stopAsync();
    }

    private void ended(UsbDevice device, String how, int text) {
        log(device, how);
        note = text;
        noteFor = key(device);
        page.noteChanged();
    }

    private static void log(UsbDevice device, String how) {
        LimeLog.info("GameSir HID rumble trial " + key(device) + ": " + how);
    }

    private static String key(UsbDevice device) {
        return GameSirRumbleChoice.key(device.getVendorId(), device.getProductId());
    }
}
