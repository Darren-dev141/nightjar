package com.limelight.binding.input;

import android.os.SystemClock;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;

import com.limelight.nvstream.NvConnection;

/**
 * Tells the stream which input Android handed over late, for the log a problem report carries: its
 * kind and its age, never which key it was or where. The stream counts and spaces the lines, and
 * adds input that left late or never reached the PC (nightjar-core's {@code InputWatch}).
 */
public final class InputArrival {
    /** As {@code LATE_INPUT} in nightjar-core: younger input never crosses into the core. */
    static final long LATE_MS = 50;
    /** Older than this the time is not one of a real press: some senders leave it empty. */
    static final long NOT_A_PRESS_MS = 10_000;

    // As input_kind in protocol/android/src/jni_input.rs.
    static final byte KEY = 0;
    static final byte MOUSE_MOVE = 1;
    static final byte MOUSE_BUTTON = 2;
    static final byte WHEEL = 3;
    static final byte CONTROLLER = 4;
    static final byte TOUCH = 5;
    static final byte PEN = 6;
    static final byte TOUCHPAD = 7;

    private InputArrival() {}

    public static void note(NvConnection conn, KeyEvent event) {
        // On-screen keyboards and apps make their own events, at times with an old time.
        if (conn == null || (event.getFlags() & (KeyEvent.FLAG_SOFT_KEYBOARD | KeyEvent.FLAG_FALLBACK)) != 0) return;
        long age = SystemClock.uptimeMillis() - event.getEventTime();
        if (late(age)) conn.noteInputArrival(kind(event), (int) age);
    }

    public static void note(NvConnection conn, MotionEvent event) {
        if (conn == null) return;
        long age = SystemClock.uptimeMillis() - event.getEventTime();
        if (late(age)) conn.noteInputArrival(kind(event), (int) age);
    }

    static boolean late(long ageMs) {
        return ageMs >= LATE_MS && ageMs < NOT_A_PRESS_MS;
    }

    static byte kind(KeyEvent event) {
        return event.isFromSource(InputDevice.SOURCE_GAMEPAD) || event.isFromSource(InputDevice.SOURCE_JOYSTICK)
                ? CONTROLLER : KEY;
    }

    static byte kind(MotionEvent event) {
        if (event.isFromSource(InputDevice.SOURCE_JOYSTICK) || event.isFromSource(InputDevice.SOURCE_GAMEPAD)) {
            return CONTROLLER;
        }
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_SCROLL) return WHEEL;
        if (event.isFromSource(InputDevice.SOURCE_TOUCHPAD)) return TOUCHPAD;
        int tool = event.getPointerCount() > 0 ? event.getToolType(0) : MotionEvent.TOOL_TYPE_UNKNOWN;
        if (tool == MotionEvent.TOOL_TYPE_STYLUS || tool == MotionEvent.TOOL_TYPE_ERASER) return PEN;
        if (tool == MotionEvent.TOOL_TYPE_FINGER && event.isFromSource(InputDevice.SOURCE_TOUCHSCREEN)) return TOUCH;
        boolean button = action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_UP
                || action == MotionEvent.ACTION_BUTTON_PRESS || action == MotionEvent.ACTION_BUTTON_RELEASE;
        return button ? MOUSE_BUTTON : MOUSE_MOVE;
    }
}
