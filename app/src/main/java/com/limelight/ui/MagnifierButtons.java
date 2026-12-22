package com.limelight.ui;

import android.util.SparseBooleanArray;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;

import com.limelight.binding.input.StylusButtonMapper;

/**
 * Which buttons of a mouse, touchpad or pen are the magnifier's: those pressed on it, each until it is let go,
 * wherever the pointer is by then. Android sends a button to the view under the pointer and not to the one the
 * gesture began on, and the stream reads the held buttons from every event, so both ask here. The device that
 * pressed decides, not its tool type: Android 14 reports a touchpad's click as a finger.
 */
final class MagnifierButtons {
    private static final int NONE = Integer.MIN_VALUE;

    // The device whose gesture the lens has, the one hovering over it, and the one whose buttons are the lens's.
    private int held = NONE, hovering = NONE, owner = NONE;
    private boolean heldByPointer;
    private int buttons;
    private final SparseBooleanArray keys = new SparseBooleanArray();

    /** A gesture began on the lens. */
    void down(MotionEvent event) {
        held = event.getDeviceId();
        heldByPointer = event.getToolType(0) != MotionEvent.TOOL_TYPE_FINGER || event.isFromSource(InputDevice.SOURCE_MOUSE);
    }

    /** Its last pointer lifted, or was taken away. A button still down stays the lens's. */
    void up() {
        held = NONE;
    }

    void hover(MotionEvent event) {
        hovering = event.getActionMasked() == MotionEvent.ACTION_HOVER_EXIT ? NONE : event.getDeviceId();
    }

    /** The lens is not on the screen any more, so nothing hovers over it. */
    void hidden() {
        hovering = NONE;
    }

    /** A button event over the lens: true when it is the lens's, false when a button held in the game crosses it. */
    boolean overLens(MotionEvent event) {
        if (event.getActionMasked() == MotionEvent.ACTION_BUTTON_RELEASE) return release(event);
        int device = event.getDeviceId(), button = event.getActionButton();
        int others = event.getButtonState() & ~button & ~(device == owner ? buttons : 0);
        return (device == held || device == hovering && others == 0) && press(device, button);
    }

    /** An event on its way to the stream: true when it is the lens's and must not get there. */
    boolean overStream(MotionEvent event) {
        int device = event.getDeviceId();
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                // Pressing down in the game takes a button still held along into it.
                if (device == owner) buttons = 0;
                return false;
            case MotionEvent.ACTION_BUTTON_PRESS:
                return device == held && press(device, event.getActionButton());
            case MotionEvent.ACTION_BUTTON_RELEASE:
                return release(event);
            case MotionEvent.ACTION_SCROLL:
                return device == held && heldByPointer;
            case MotionEvent.ACTION_HOVER_ENTER:
            case MotionEvent.ACTION_HOVER_MOVE:
            case MotionEvent.ACTION_HOVER_EXIT:
                if (device != owner) return false;
                // A release that never came would keep the pointer from the game for good.
                buttons &= event.getButtonState();
                return buttons != 0;
            default:
                return false;
        }
    }

    /** Android also sends a pen's buttons, and a mouse's Back and Forward, as keys, which have no position. */
    boolean takesKey(KeyEvent event) {
        int code = event.getKeyCode();
        boolean mouse = (code == KeyEvent.KEYCODE_BACK || code == KeyEvent.KEYCODE_FORWARD) &&
                event.isFromSource(InputDevice.SOURCE_MOUSE);
        if (!mouse && StylusButtonMapper.Button.fromKeyCode(code) == null) return false;
        if (event.getAction() == KeyEvent.ACTION_DOWN && event.getRepeatCount() == 0) {
            keys.put(code, hovering != NONE || held != NONE && heldByPointer);
        }
        boolean taken = keys.get(code);
        if (event.getAction() == KeyEvent.ACTION_UP) keys.delete(code);
        return taken;
    }

    private boolean press(int device, int button) {
        buttons = (device == owner ? buttons : 0) | button;
        owner = device;
        return true;
    }

    private boolean release(MotionEvent event) {
        int button = event.getActionButton();
        if (event.getDeviceId() != owner || (buttons & button) == 0) return false;
        buttons &= ~button;
        return true;
    }
}
