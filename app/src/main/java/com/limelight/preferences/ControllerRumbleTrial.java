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
 * One press runs both motors for half a second, then asks whether the person felt it. Before the press nothing is
 * opened or sent. Only a yes is kept ({@link GameSirRumbleChoice}). However a trial ends, its sink sends the stop command
 * and gives the interface back; if Nightjar itself is gone, the controller stops 250 ms after the last command.
 *
 * <p>Every end but leaving the page says something beside the button, and every step writes a line a problem report
 * keeps. A controller that drops off USB in the middle, as some do when their second interface is taken, gets
 * {@link #RETURN_MS} to come back. Main thread only.
 */
final class ControllerRumbleTrial {
    /** The page the trial runs on. */
    interface Page {
        /** Whether nothing else has taken the page's place: another page, or Android's question. */
        boolean inFront();
        /** Whether something lies over the page, even while it runs on beside it. */
        boolean covered();
        /** Asks Android for access; {@link #permissionAnswered} follows. False if Android took no question. */
        boolean requestPermission(UsbDevice device);
        /** {@link #note} or {@link #goneNote} says something else now. */
        void noteChanged();
        /** The person felt it: the page keeps the open connection. */
        void felt(UsbDevice device, GameSirHidRumbleSink sink);
    }

    static final int RUMBLE_MS = 500;
    /** How long Android has to show its question. */
    static final int QUESTION_MS = 2000;
    /** How long a controller that left has to come back, looked for every {@link #LOOK_MS}. */
    static final int RETURN_MS = 3000;
    static final int LOOK_MS = 500;
    /** Opening reads from the controller, with time limits far below this one. */
    static final int OPEN_MS = 5000;

    private final Context context;
    private final UsbManager usbManager;
    private final Handler handler;
    private final Executor io;
    private final Page page;
    private final AtomicLong generation = new AtomicLong();
    /** Opened on the io thread and not taken over by the main thread yet. */
    private final AtomicReference<GameSirHidRumbleSink> opened = new AtomicReference<>();
    private final Runnable stopAndAsk = this::stopAndAsk;
    private final Runnable questionOverdue = this::questionOverdue;
    private final Runnable look = this::look;

    /** Pressed, and Android was asked for USB access. A late answer still counts. */
    private UsbDevice waiting;
    /** The page has said already that Android's question didn't come. */
    private boolean unanswered;
    /** Pressed and allowed: from opening it to the answer. */
    private UsbDevice running;
    /** It left USB in the middle, and may come back. */
    private UsbDevice gone;
    private int looksLeft;
    /** This press has already been picked up again once. */
    private boolean returned;
    private GameSirHidRumbleSink sink;
    private AlertDialog question;
    /** How the last trial ended, and for which model. */
    private int note;
    private String noteFor;
    /** It still holds while the controller is away: that it left, or that it has to be connected again. */
    private boolean noteOutlastsIt;

    ControllerRumbleTrial(Context context, UsbManager usbManager, Handler handler, Executor io, Page page) {
        this.context = context;
        this.usbManager = usbManager;
        this.handler = handler;
        this.io = io;
        this.page = page;
    }

    /** The USB device to try for this controller, or null: Nightjar knows it already, or there is nothing to try. */
    UsbDevice candidate(InputDevice dev) {
        if (dev == null || dev.getVendorId() != GameSirHidRumbleSink.VENDOR_ID
                || GameSirRumbleChoice.supports(context, dev.getVendorId(), dev.getProductId())) {
            return null;
        }
        return connected(dev.getVendorId(), dev.getProductId());
    }

    /** The controller of this model that is on USB now. A controller that comes back is a new USB device. */
    private UsbDevice connected(int vendorId, int productId) {
        if (usbManager == null) return null;
        Map<String, UsbDevice> devices;
        try {
            devices = usbManager.getDeviceList();
        } catch (RuntimeException e) {
            return null;
        }
        if (devices == null) return null;
        for (UsbDevice device : devices.values()) {
            if (device.getVendorId() == vendorId && device.getProductId() == productId
                    && GameSirHidRumbleSink.mayTry(device) && !UsbForwarding.isForwardingDevice(device)) {
                return device;
            }
        }
        return null;
    }

    /** What to say beside the button: how this model's last trial ended, or what the button does. */
    int note(UsbDevice device) {
        return note != 0 && key(device).equals(noteFor) ? note : R.string.controller_test_rumble_try_note;
    }

    /** What to say while the controller isn't there to try, because it left or was unplugged as told, or 0. */
    int goneNote(InputDevice shown) {
        return noteOutlastsIt && (shown == null || key(shown).equals(noteFor)) ? note : 0;
    }

    /** A try runs, or its controller has a moment to come back: no other controller takes the page meanwhile. */
    boolean holdsPage(int vendorId, int productId) {
        UsbDevice about = unanswered ? null : about();
        return about != null && !GameSirRumbleChoice.key(vendorId, productId).equals(key(about));
    }

    private boolean holdsPage(InputDevice other) {
        return holdsPage(other.getVendorId(), other.getProductId());
    }

    /** Whether the text beside the button is news: a try goes on, or this is how the last one ended. */
    boolean isNews(int text) {
        return text != 0 && (about() != null || text != R.string.controller_test_rumble_try_note);
    }

    /** Whether the page may turn to {@code other} by itself while it shows no controller. */
    boolean mayTurnTo(InputDevice other) {
        return !holdsPage(other) && (goneNote(null) == 0 || key(other).equals(noteFor));
    }

    /** The person pressed the button. While Android's question is out, a second press asks again. */
    void start(UsbDevice device) {
        if (running != null) return;
        forgetWaiting();
        returned = false;
        begin(device);
    }

    private void begin(UsbDevice device) {
        UsbDevice now = connected(device.getVendorId(), device.getProductId());
        if (now == null) {
            ended(device, "not on USB any more", R.string.controller_test_rumble_try_left, true);
            return;
        }
        clearNote();
        if (usbManager.hasPermission(now)) {
            log(now, "USB access is there");
            open(now);
        } else {
            log(now, "asking Android for USB access");
            waiting = now;
            if (!page.requestPermission(now)) {
                waiting = null;
                ended(now, "Android took no question", R.string.controller_test_rumble_try_not_asked, true);
                return;
            }
            handler.postDelayed(questionOverdue, QUESTION_MS);
        }
        page.noteChanged();
    }

    void permissionAnswered() {
        if (waiting == null) return;
        if (!usbManager.hasPermission(waiting)) {
            UsbDevice device = waiting;
            forgetWaiting();
            ended(device, "no USB access", R.string.controller_test_rumble_try_refused);
        } else {
            resume();
        }
    }

    /** Android's question pauses the page: the trial goes on when the page is back in front. */
    void resume() {
        if (waiting == null || !page.inFront()) return;
        handler.removeCallbacks(questionOverdue);
        if (!usbManager.hasPermission(waiting)) {
            // Its answer may still be on the way.
            handler.postDelayed(questionOverdue, QUESTION_MS);
            return;
        }
        UsbDevice device = waiting;
        forgetWaiting();
        log(device, "USB access given");
        clearNote();
        open(device);
        page.noteChanged();
    }

    /** No answer, and nothing covers the page: Android never showed its question. */
    private void questionOverdue() {
        if (waiting == null || !page.inFront()) return;
        if (page.covered()) {
            handler.postDelayed(questionOverdue, QUESTION_MS);
        } else if (usbManager.hasPermission(waiting)) {
            resume();
        } else {
            unanswered = true;
            ended(waiting, "Android showed no question", R.string.controller_test_rumble_try_not_asked, true);
        }
    }

    private void forgetWaiting() {
        waiting = gone = null;
        unanswered = false;
        handler.removeCallbacks(questionOverdue);
        handler.removeCallbacks(look);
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
            handler.postDelayed(() -> {
                if (generation.get() == mine && sink == null) failed(mine, "opening took too long");
            }, OPEN_MS);
        } catch (RejectedExecutionException e) {
            running = null;
            log(device, "the page is closing");
        }
    }

    private void rumble(long mine) {
        if (generation.get() != mine) return;
        GameSirHidRumbleSink result = opened.getAndSet(null);
        if (result == null) {
            afterUsbSettled(mine, "no rumble interface");
            return;
        }
        // Its own input device may be missing for a moment. The motors are on USB, so that doesn't matter here.
        sink = result;
        if (!page.inFront()) {
            cancel();
            return;
        }
        result.setOnFailure(() -> handler.post(() -> afterUsbSettled(mine, "write failed")));
        short level = GameSirHidRumbleSink.tryLevel(running.getProductId());
        log(running, "motors on for " + RUMBLE_MS + " ms");
        result.rumble(level, level);
        handler.postDelayed(stopAndAsk, RUMBLE_MS);
    }

    private void stopAndAsk() {
        if (sink == null) return;
        sink.rumble((short) 0, (short) 0);
        long mine = generation.get();
        log(running, "asking whether it was felt");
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
            stop();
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

    /** The controller took no command. A moment later Android knows whether that is because it left. */
    private void afterUsbSettled(long mine, String how) {
        if (generation.get() != mine) return;
        handler.removeCallbacks(stopAndAsk);
        handler.postDelayed(() -> failed(mine, how), LOOK_MS);
    }

    private void failed(long mine, String how) {
        if (generation.get() != mine) return;
        UsbDevice device = running;
        if (!onUsb(device)) {
            left(device);
            return;
        }
        stop();
        ended(device, how, R.string.controller_test_rumble_try_failed);
    }

    private boolean onUsb(UsbDevice device) {
        UsbDevice now = connected(device.getVendorId(), device.getProductId());
        return now != null && now.getDeviceName().equals(device.getDeviceName());
    }

    /** The controller left USB in the middle of the trial. */
    private void left(UsbDevice device) {
        stop();
        forgetWaiting();
        if (returned) {
            // Pressing once more would only end the same way.
            ended(device, "left USB again", R.string.controller_test_rumble_try_failed, true);
            return;
        }
        gone = device;
        looksLeft = RETURN_MS / LOOK_MS;
        handler.postDelayed(look, LOOK_MS);
        ended(device, "left USB, waiting for it", R.string.controller_test_rumble_try_left, true);
    }

    /** Goes on by itself once a press: a controller that leaves every time would never let the trial end. */
    private void look() {
        if (gone == null) return;
        UsbDevice device = gone;
        if (page.inFront() && connected(device.getVendorId(), device.getProductId()) != null) {
            gone = null;
            returned = true;
            log(device, "back on USB");
            begin(device);
        } else if (--looksLeft > 0) {
            handler.postDelayed(look, LOOK_MS);
        } else {
            gone = null;
            log(device, page.inFront() ? "did not come back" : "the page was covered, waiting no longer");
        }
    }

    /** The page leaves in the middle: stops the motors and takes the question away. */
    void cancel() {
        if (running != null) log(running, "the page was left");
        stop();
        // Android's own question covers the page, too: resume() goes on from there.
        handler.removeCallbacks(questionOverdue);
    }

    private void stop() {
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

    /** Another controller, or the page is closed: a press Android is still asking about no longer counts either. */
    void reset() {
        UsbDevice about = about();
        if (about != null) log(about, "the page moved on");
        stop();
        forgetWaiting();
    }

    /** {@link #reset}, and the text about the last try goes too: the page shows another controller now. */
    void forget() {
        reset();
        clearNote();
    }

    private UsbDevice about() {
        return running != null ? running : waiting != null ? waiting : gone;
    }

    /** Resets the trial unless it is about this model. */
    void keepFor(InputDevice dev) {
        UsbDevice about = about();
        if (about == null || dev == null || about.getVendorId() != dev.getVendorId()
                || about.getProductId() != dev.getProductId()) {
            reset();
        }
        if (dev != null && !key(dev).equals(noteFor)) clearNote();
    }

    void detached(UsbDevice device) {
        UsbDevice about = running != null ? running : waiting;
        if (about == null || device.getDeviceName() == null
                || !device.getDeviceName().equals(about.getDeviceName())) {
            return;
        }
        if (unanswered) {
            // Unplugged as the text asks: it stays, and the next press starts again.
            forgetWaiting();
        } else {
            left(about);
        }
    }

    private void stopOpened() {
        GameSirHidRumbleSink late = opened.getAndSet(null);
        if (late != null) late.stopAsync();
    }

    private void ended(UsbDevice device, String how, int text) {
        ended(device, how, text, false);
    }

    private void ended(UsbDevice device, String how, int text, boolean outlastsIt) {
        log(device, how);
        note = text;
        noteFor = key(device);
        noteOutlastsIt = outlastsIt;
        page.noteChanged();
    }

    private void clearNote() {
        note = 0;
        noteOutlastsIt = false;
    }

    /** A problem report keeps lines that start like this ({@link com.limelight.utils.RedactedLog}). */
    private static void log(UsbDevice device, String step) {
        LimeLog.info("Controller rumble: trying " + key(device) + ": " + step);
    }

    private static String key(InputDevice device) {
        return GameSirRumbleChoice.key(device.getVendorId(), device.getProductId());
    }

    private static String key(UsbDevice device) {
        return GameSirRumbleChoice.key(device.getVendorId(), device.getProductId());
    }
}
