/** Surface-scoped input routing for stylus, mouse, touch-to-pointer and hardware keyboards. */
package com.limelight.workstation;

import android.graphics.Rect;
import android.view.KeyEvent;
import android.view.MotionEvent;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import java.util.LinkedHashSet;
import java.util.Set;

/**
 * Translates Android input events into the native Work session's surface-scoped events. Letterbox
 * margins are rejected instead of clamped so a touch or stylus resting on the bars never clicks or
 * draws at the workstation edge. Keyboard events carry USB HID page 0x07 usages and keep modifier
 * state across focus changes. The local release chord ({@code Ctrl+Alt+Shift+R}) and focus loss
 * always clear every held modifier/key and call {@link WorkSessionBridge#releaseInput()}.
 */
public final class WorkInputRouter {
    /** USB HID keyboard usage page. */
    public static final int HID_PAGE_KEYBOARD = 0x07;
    /** Standard Windows wheel notch unit (`WHEEL_DELTA` = 120). */
    public static final int WHEEL_DELTA = 120;
    private static final int HID_PAGE_SHIFT = 16;
    private static final int HID_USAGE_MASK = 0xFF;

    /** Notified when the local release chord or focus loss releases input. */
    public interface Listener {
        void onLocalInputReleased();
    }

    private final WorkSessionBridge bridge;
    @Nullable private final Listener listener;
    private final Rect content = new Rect();
    private final Set<Integer> heldKeys = new LinkedHashSet<>();
    private long surfaceId;
    private long surfaceIncarnation;
    private int surfaceWidth;
    private int surfaceHeight;
    private int trackedMeta;
    private boolean inputReleased;
    private boolean releaseChordLatched;

    public WorkInputRouter(@NonNull WorkSessionBridge bridge, @Nullable Listener listener) {
        if (bridge == null) throw new IllegalArgumentException("bridge");
        this.bridge = bridge;
        this.listener = listener;
    }

    // ------------------------------------------------------------------
    // Viewport and coordinate mapping
    // ------------------------------------------------------------------

    /** Sets the target surface and its client coordinate space. */
    public void setSurface(int surfaceId, int surfaceWidth, int surfaceHeight) {
        setSurface(Integer.toUnsignedLong(surfaceId), 0L, surfaceWidth, surfaceHeight);
    }

    /** Sets the target 64-bit surface id, incarnation, and client coordinate space. */
    public void setSurface(long surfaceId, long incarnation, int surfaceWidth, int surfaceHeight) {
        this.surfaceId = surfaceId;
        this.surfaceIncarnation = incarnation;
        this.surfaceWidth = Math.max(0, surfaceWidth);
        this.surfaceHeight = Math.max(0, surfaceHeight);
    }

    public long surfaceId() {
        return surfaceId;
    }

    public long surfaceIncarnation() {
        return surfaceIncarnation;
    }

    /** Sets the content rectangle in the receiving view's coordinate space. */
    public void setContentRect(@Nullable Rect rect) {
        if (rect == null || rect.isEmpty()) {
            content.setEmpty();
        } else {
            content.set(rect);
        }
    }

    /**
     * Centers a content rectangle of {@code contentWidth x contentHeight} inside a view of
     * {@code viewWidth x viewHeight}, mirroring letterbox/pillarbox margins.
     */
    public void setLetterbox(int viewWidth, int viewHeight, int contentWidth, int contentHeight) {
        int cw = Math.min(Math.max(0, contentWidth), Math.max(0, viewWidth));
        int ch = Math.min(Math.max(0, contentHeight), Math.max(0, viewHeight));
        if (cw <= 0 || ch <= 0) {
            content.setEmpty();
            return;
        }
        int left = (Math.max(0, viewWidth) - cw) / 2;
        int top = (Math.max(0, viewHeight) - ch) / 2;
        content.set(left, top, left + cw, top + ch);
    }

    /** Clears the viewport, rejecting all subsequent pointer events until a surface is set. */
    public void clearViewport() {
        content.setEmpty();
    }

    public boolean hasViewport() {
        return !content.isEmpty() && surfaceWidth > 0 && surfaceHeight > 0;
    }

    /**
     * Maps view coordinates into surface-scoped client coordinates. Returns false when the point
     * lies in a letterbox margin or outside the mapped content rectangle.
     */
    public boolean mapPoint(float viewX, float viewY, @NonNull float[] out) {
        if (out == null || out.length < 2) throw new IllegalArgumentException("out");
        if (content.isEmpty() || surfaceWidth <= 0 || surfaceHeight <= 0) return false;
        if (viewX < content.left || viewX >= content.right
                || viewY < content.top || viewY >= content.bottom) {
            return false;
        }
        float scaleX = (float) surfaceWidth / (float) content.width();
        float scaleY = (float) surfaceHeight / (float) content.height();
        out[0] = (viewX - content.left) * scaleX;
        out[1] = (viewY - content.top) * scaleY;
        return true;
    }

    // ------------------------------------------------------------------
    // Stylus, pointer and touch
    // ------------------------------------------------------------------

    /** Native pen button/flag masks mirrored from the wire contract. */
    public static final int PEN_BUTTON_BARREL = 0x01;
    public static final int PEN_BUTTON_ERASER = 0x02;
    public static final int PEN_BUTTON_TIP = 0x04;
    public static final int PEN_FLAG_IN_RANGE = 0x01;
    public static final int PEN_FLAG_INVERTED = 0x02;

    /** Handles a stylus event with pressure, tilt, orientation, barrel and eraser state. */
    public boolean handleStylus(@NonNull MotionEvent event) {
        if (event.getPointerCount() < 1) return false;
        int index = pointerIndex(event);
        int toolType = event.getToolType(index);
        if (toolType != MotionEvent.TOOL_TYPE_STYLUS && toolType != MotionEvent.TOOL_TYPE_ERASER) {
            return false;
        }
        int masked = event.getActionMasked();
        if (masked == MotionEvent.ACTION_HOVER_EXIT) {
            if (penInRange && !penHeld && hasViewport()) {
                bridge.sendPen(WorkSessionBridge.INPUT_UP, surfaceId, surfaceIncarnation,
                        lastStylusX, lastStylusY, 0f, 0, 0, 0, 0);
            }
            bridge.releasePen();
            penHeld = false;
            penInRange = false;
            stylusActive = false;
            return true;
        }
        if (masked == MotionEvent.ACTION_CANCEL) {
            bridge.releasePen();
            penHeld = false;
            penInRange = false;
            stylusActive = false;
            return true;
        }
        if (inputReleased) return true;
        int action = mapPointerAction(masked);
        if (action < 0) return true;
        float[] point = new float[2];
        if (!mapPoint(event.getX(index), event.getY(index), point)) {
            if (stylusActive && (action == WorkSessionBridge.INPUT_UP
                    || action == WorkSessionBridge.INPUT_CANCEL)) {
                // Always end a stroke that began on the surface, even if the lift lands in a bar.
                bridge.sendPen(action, surfaceId, surfaceIncarnation, lastStylusX, lastStylusY,
                        0f, 0, 0, 0, PEN_FLAG_IN_RANGE);
                bridge.releasePen();
                stylusActive = false;
                penHeld = false;
                penInRange = false;
            }
            return true;
        }
        lastStylusX = point[0];
        lastStylusY = point[1];
        boolean contact = masked == MotionEvent.ACTION_DOWN
                || masked == MotionEvent.ACTION_MOVE
                || masked == MotionEvent.ACTION_POINTER_DOWN;
        boolean lifting = masked == MotionEvent.ACTION_UP
                || masked == MotionEvent.ACTION_POINTER_UP;
        boolean hover = masked == MotionEvent.ACTION_HOVER_MOVE
                || masked == MotionEvent.ACTION_HOVER_ENTER;
        boolean eraser = toolType == MotionEvent.TOOL_TYPE_ERASER;
        int buttonState = event.getButtonState();
        int buttons = 0;
        if (contact) buttons |= PEN_BUTTON_TIP;
        if ((buttonState & MotionEvent.BUTTON_STYLUS_PRIMARY) != 0) {
            buttons |= PEN_BUTTON_BARREL;
        }
        if (eraser) buttons |= PEN_BUTTON_ERASER;
        int flags = PEN_FLAG_IN_RANGE;
        if (eraser) flags |= PEN_FLAG_INVERTED;
        float pressure = contact ? clamp(event.getPressure(index), 0f, 1f) : 0f;
        if (lifting) {
            pressure = 0f;
            buttons = 0;
        }
        double tilt = Math.max(0.0, Math.min(Math.PI / 2.0,
                Math.abs((double) event.getAxisValue(MotionEvent.AXIS_TILT, index))));
        double orientation = event.getAxisValue(MotionEvent.AXIS_ORIENTATION, index);
        double sinTilt = Math.sin(tilt);
        double cosTilt = Math.cos(tilt);
        int tiltX = clampInt((int) Math.round(Math.toDegrees(
                Math.atan2(sinTilt * Math.sin(orientation), cosTilt))), -90, 90);
        int tiltY = clampInt((int) Math.round(Math.toDegrees(
                Math.atan2(sinTilt * Math.cos(orientation), cosTilt))), -90, 90);
        bridge.sendPen(action, surfaceId, surfaceIncarnation, point[0], point[1], pressure,
                tiltX, tiltY, buttons, flags);
        if (contact) {
            stylusActive = true;
            penHeld = true;
            penInRange = true;
        } else if (lifting) {
            stylusActive = false;
            penHeld = false;
            penInRange = true;
        } else if (hover) {
            penInRange = true;
        }
        return true;
    }

    /** Handles external mouse and trackpad events (hover moves, button presses and releases). */
    public boolean handlePointerMotion(@NonNull MotionEvent event) {
        if (event.getPointerCount() < 1) return false;
        int index = pointerIndex(event);
        int toolType = event.getToolType(index);
        if (toolType == MotionEvent.TOOL_TYPE_STYLUS || toolType == MotionEvent.TOOL_TYPE_ERASER) {
            return false;
        }
        if (inputReleased) return true;
        int action = mapPointerAction(event.getActionMasked());
        if (action < 0) return true;
        float[] point = new float[2];
        if (!mapPoint(event.getX(index), event.getY(index), point)) return true;
        float pressure = clamp(event.getPressure(index), 0f, 1f);
        bridge.sendPointer(action, surfaceId, surfaceIncarnation, point[0], point[1],
                event.getButtonState(), pressure);
        return true;
    }

    /** Maps a finger touch on the mapped surface to a pointer event. */
    public boolean handleTouch(@NonNull MotionEvent event) {
        if (event.getPointerCount() < 1) return false;
        int index = pointerIndex(event);
        int toolType = event.getToolType(index);
        if (toolType == MotionEvent.TOOL_TYPE_STYLUS || toolType == MotionEvent.TOOL_TYPE_ERASER) {
            return handleStylus(event);
        }
        if (inputReleased) return true;
        int action = mapPointerAction(event.getActionMasked());
        if (action < 0) return true;
        float[] point = new float[2];
        if (!mapPoint(event.getX(index), event.getY(index), point)) return true;
        float pressure = clamp(event.getPressure(index), 0f, 1f);
        bridge.sendPointer(action, surfaceId, surfaceIncarnation, point[0], point[1], 0, pressure);
        return true;
    }

    private static int pointerIndex(MotionEvent event) {
        int index = event.getActionIndex();
        int count = event.getPointerCount();
        return Math.max(0, Math.min(index, count - 1));
    }

    private static int mapPointerAction(int maskedAction) {
        switch (maskedAction) {
            case MotionEvent.ACTION_DOWN:
            case MotionEvent.ACTION_POINTER_DOWN:
            case MotionEvent.ACTION_BUTTON_PRESS:
                return WorkSessionBridge.INPUT_DOWN;
            case MotionEvent.ACTION_MOVE:
                return WorkSessionBridge.INPUT_MOVE;
            case MotionEvent.ACTION_HOVER_ENTER:
            case MotionEvent.ACTION_HOVER_MOVE:
                return WorkSessionBridge.INPUT_HOVER_MOVE;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_POINTER_UP:
                return WorkSessionBridge.INPUT_UP;
            case MotionEvent.ACTION_BUTTON_RELEASE:
                return WorkSessionBridge.INPUT_BUTTON_RELEASE;
            case MotionEvent.ACTION_CANCEL:
                return WorkSessionBridge.INPUT_CANCEL;
            default:
                return -1;
        }
    }

    /**
     * Maps mouse/trackpad wheel motion to native {@code RWIP} kind 7 wheel records at the mapped
     * surface point, scaling Android notch units by Windows {@link #WHEEL_DELTA} (120) before
     * rounding and clamping to signed 16-bit wire bounds.
     */
    public boolean handleScroll(@NonNull MotionEvent event) {
        if (event == null) return false;
        float vDelta = event.getAxisValue(MotionEvent.AXIS_VSCROLL);
        if (vDelta == 0f) vDelta = event.getAxisValue(MotionEvent.AXIS_WHEEL);
        float hDelta = event.getAxisValue(MotionEvent.AXIS_HSCROLL);
        if (event.getActionMasked() != MotionEvent.ACTION_SCROLL
                && vDelta == 0f && hDelta == 0f) return false;
        if (inputReleased) return true;
        int index = pointerIndex(event);
        float[] point = new float[2];
        if (!mapPoint(event.getX(index), event.getY(index), point)) return true;
        scrollRemainderY += vDelta * WHEEL_DELTA;
        scrollRemainderX += hDelta * WHEEL_DELTA;
        int dyTicks = (int) scrollRemainderY;
        int dxTicks = (int) scrollRemainderX;
        scrollRemainderY -= dyTicks;
        scrollRemainderX -= dxTicks;
        if (dyTicks == 0 && dxTicks == 0) return true;
        dyTicks = clampInt(dyTicks, Short.MIN_VALUE, Short.MAX_VALUE);
        dxTicks = clampInt(dxTicks, Short.MIN_VALUE, Short.MAX_VALUE);
        int px = clampInt(Math.round(point[0]), 0, Math.max(0, surfaceWidth - 1));
        int py = clampInt(Math.round(point[1]), 0, Math.max(0, surfaceHeight - 1));
        bridge.sendWheel(surfaceId, surfaceIncarnation, px, py, dxTicks, dyTicks);
        return true;
    }

    private float lastStylusX;
    private float lastStylusY;
    private boolean stylusActive;
    private boolean penHeld;
    private boolean penInRange;
    private float scrollRemainderX;
    private float scrollRemainderY;

    // ------------------------------------------------------------------
    // Keyboard, modifiers and local release
    // ------------------------------------------------------------------

    /** True when the event is the always-usable local release chord {@code Ctrl+Alt+Shift+R}. */
    public static boolean isLocalReleaseHotkey(@NonNull KeyEvent event) {
        return isReleaseChord(event.getKeyCode(), event.getMetaState());
    }

    private static boolean isReleaseChord(int keyCode, int meta) {
        if (keyCode != KeyEvent.KEYCODE_R) return false;
        boolean ctrl = (meta & (KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON
                | KeyEvent.META_CTRL_RIGHT_ON)) != 0;
        boolean alt = (meta & (KeyEvent.META_ALT_ON | KeyEvent.META_ALT_LEFT_ON
                | KeyEvent.META_ALT_RIGHT_ON)) != 0;
        boolean shift = (meta & (KeyEvent.META_SHIFT_ON | KeyEvent.META_SHIFT_LEFT_ON
                | KeyEvent.META_SHIFT_RIGHT_ON)) != 0;
        return ctrl && alt && shift;
    }

    /**
     * Handles one hardware keyboard event. The local release chord is intercepted even when the
     * window is not focused; otherwise an unfocused window releases held input and forwards
     * nothing.
     */
    public boolean handleKeyEvent(@NonNull KeyEvent event, boolean focused) {
        if (isLocalReleaseHotkey(event)
                || isReleaseChord(event.getKeyCode(), event.getMetaState() | trackedMeta)) {
            if (event.getAction() == KeyEvent.ACTION_DOWN) {
                releaseChordLatched = true;
                releaseAll();
            } else if (event.getAction() == KeyEvent.ACTION_UP) {
                releaseChordLatched = false;
            }
            return true;
        }
        if (releaseChordLatched && event.getKeyCode() == KeyEvent.KEYCODE_R) return true;
        if (!focused) {
            if (!heldKeys.isEmpty() || trackedMeta != 0) releaseHeldInput();
            return false;
        }
        if (inputReleased) {
            // Swallow keys while local input is released until the user explicitly takes control.
            return true;
        }
        int keyCode = event.getKeyCode();
        int action = event.getAction();
        updateModifiers(keyCode, action);
        if (action == KeyEvent.ACTION_DOWN) {
            heldKeys.add(keyCode);
        } else if (action == KeyEvent.ACTION_UP) {
            heldKeys.remove(keyCode);
        }
        int hidCode = hidCodeFor(event);
        int bridgeAction = action == KeyEvent.ACTION_DOWN ? WorkSessionBridge.INPUT_DOWN
                : action == KeyEvent.ACTION_UP ? WorkSessionBridge.INPUT_UP : -1;
        if (bridgeAction < 0) return true;
        bridge.sendKey(bridgeAction, keyCode, hidCode, event.getMetaState() | trackedMeta,
                event.getEventTime());
        return true;
    }

    /** Clears held keys and modifiers and releases remote input when focus leaves the window. */
    public void onFocusLost() {
        releaseAll();
    }

    /** Releases every held key/button immediately without marking local input released. */
    public void releaseHeldInput() {
        heldKeys.clear();
        trackedMeta = 0;
        stylusActive = false;
        penHeld = false;
        penInRange = false;
        scrollRemainderX = 0f;
        scrollRemainderY = 0f;
        releaseChordLatched = false;
        bridge.releasePen();
        bridge.releaseInput();
    }

    /** Releases every held key/button, marks local input released and notifies the listener. */
    public void releaseAll() {
        heldKeys.clear();
        trackedMeta = 0;
        stylusActive = false;
        penHeld = false;
        penInRange = false;
        scrollRemainderX = 0f;
        scrollRemainderY = 0f;
        inputReleased = true;
        bridge.releasePen();
        bridge.releaseInput();
        if (listener != null) listener.onLocalInputReleased();
    }

    /** Re-enables local input after an explicit take-control action. */
    public void takeInput() {
        inputReleased = false;
    }

    /** Clears local tracking without contacting the bridge (used when the session detaches). */
    public void clearHeldInput() {
        heldKeys.clear();
        trackedMeta = 0;
        stylusActive = false;
        penHeld = false;
        penInRange = false;
        scrollRemainderX = 0f;
        scrollRemainderY = 0f;
        releaseChordLatched = false;
    }

    public boolean isInputReleased() {
        return inputReleased;
    }

    public int modifiers() {
        return trackedMeta;
    }

    public int heldKeyCount() {
        return heldKeys.size();
    }

    private void updateModifiers(int keyCode, int action) {
        int bit = modifierBit(keyCode);
        if (bit == 0) return;
        if (action == KeyEvent.ACTION_DOWN) trackedMeta |= bit;
        else if (action == KeyEvent.ACTION_UP) trackedMeta &= ~bit;
    }

    private static int modifierBit(int keyCode) {
        switch (keyCode) {
            case KeyEvent.KEYCODE_SHIFT_LEFT:
            case KeyEvent.KEYCODE_SHIFT_RIGHT:
                return KeyEvent.META_SHIFT_ON;
            case KeyEvent.KEYCODE_CTRL_LEFT:
            case KeyEvent.KEYCODE_CTRL_RIGHT:
                return KeyEvent.META_CTRL_ON;
            case KeyEvent.KEYCODE_ALT_LEFT:
            case KeyEvent.KEYCODE_ALT_RIGHT:
                return KeyEvent.META_ALT_ON;
            case KeyEvent.KEYCODE_META_LEFT:
            case KeyEvent.KEYCODE_META_RIGHT:
                return KeyEvent.META_META_ON;
            default:
                return 0;
        }
    }

    /**
     * The USB HID keyboard usage page 0x07 usage id for an Android key code, or 0 when there is
     * no direct keyboard usage.
     */
    public static int hidUsageFor(int keyCode) {
        if (keyCode >= KeyEvent.KEYCODE_A && keyCode <= KeyEvent.KEYCODE_Z) {
            return 0x04 + (keyCode - KeyEvent.KEYCODE_A);
        }
        if (keyCode >= KeyEvent.KEYCODE_1 && keyCode <= KeyEvent.KEYCODE_9) {
            return 0x1E + (keyCode - KeyEvent.KEYCODE_1);
        }
        if (keyCode >= KeyEvent.KEYCODE_F1 && keyCode <= KeyEvent.KEYCODE_F12) {
            return 0x3A + (keyCode - KeyEvent.KEYCODE_F1);
        }
        switch (keyCode) {
            case KeyEvent.KEYCODE_0: return 0x27;
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER: return 0x28;
            case KeyEvent.KEYCODE_ESCAPE: return 0x29;
            case KeyEvent.KEYCODE_DEL: return 0x2A;
            case KeyEvent.KEYCODE_TAB: return 0x2B;
            case KeyEvent.KEYCODE_SPACE: return 0x2C;
            case KeyEvent.KEYCODE_MINUS: return 0x2D;
            case KeyEvent.KEYCODE_EQUALS: return 0x2E;
            case KeyEvent.KEYCODE_LEFT_BRACKET: return 0x2F;
            case KeyEvent.KEYCODE_RIGHT_BRACKET: return 0x30;
            case KeyEvent.KEYCODE_BACKSLASH: return 0x31;
            case KeyEvent.KEYCODE_SEMICOLON: return 0x33;
            case KeyEvent.KEYCODE_APOSTROPHE: return 0x34;
            case KeyEvent.KEYCODE_GRAVE: return 0x35;
            case KeyEvent.KEYCODE_COMMA: return 0x36;
            case KeyEvent.KEYCODE_PERIOD: return 0x37;
            case KeyEvent.KEYCODE_SLASH: return 0x38;
            case KeyEvent.KEYCODE_CAPS_LOCK: return 0x39;
            case KeyEvent.KEYCODE_INSERT: return 0x49;
            case KeyEvent.KEYCODE_MOVE_HOME: return 0x4A;
            case KeyEvent.KEYCODE_PAGE_UP: return 0x4B;
            case KeyEvent.KEYCODE_FORWARD_DEL: return 0x4C;
            case KeyEvent.KEYCODE_MOVE_END: return 0x4D;
            case KeyEvent.KEYCODE_PAGE_DOWN: return 0x4E;
            case KeyEvent.KEYCODE_DPAD_RIGHT: return 0x4F;
            case KeyEvent.KEYCODE_DPAD_LEFT: return 0x50;
            case KeyEvent.KEYCODE_DPAD_DOWN: return 0x51;
            case KeyEvent.KEYCODE_DPAD_UP: return 0x52;
            case KeyEvent.KEYCODE_CTRL_LEFT: return 0xE0;
            case KeyEvent.KEYCODE_SHIFT_LEFT: return 0xE1;
            case KeyEvent.KEYCODE_ALT_LEFT: return 0xE2;
            case KeyEvent.KEYCODE_META_LEFT: return 0xE3;
            case KeyEvent.KEYCODE_CTRL_RIGHT: return 0xE4;
            case KeyEvent.KEYCODE_SHIFT_RIGHT: return 0xE5;
            case KeyEvent.KEYCODE_ALT_RIGHT: return 0xE6;
            case KeyEvent.KEYCODE_META_RIGHT: return 0xE7;
            default: return 0;
        }
    }

    /**
     * Encodes the HID usage page and usage id for a key event, preferring the Android key code
     * map and falling back to the hardware scan code when it is a valid usage id.
     */
    public static int hidCodeFor(@NonNull KeyEvent event) {
        int usage = hidUsageFor(event.getKeyCode());
        if (usage == 0) {
            int scan = event.getScanCode();
            if (scan > 0 && scan <= HID_USAGE_MASK) usage = scan;
        }
        if (usage == 0) return 0;
        return ((HID_PAGE_KEYBOARD & 0xFF) << HID_PAGE_SHIFT) | (usage & HID_USAGE_MASK);
    }

    /** Returns the usage page encoded in a {@link #hidCodeFor(KeyEvent)} result. */
    public static int hidPageOf(int hidCode) {
        return (hidCode >>> HID_PAGE_SHIFT) & 0xFF;
    }

    /** Returns the usage id encoded in a {@link #hidCodeFor(KeyEvent)} result. */
    public static int hidUsageOf(int hidCode) {
        return hidCode & HID_USAGE_MASK;
    }

    private static float clamp(float value, float min, float max) {
        return Math.max(min, Math.min(max, value));
    }

    private static int clampInt(int value, int min, int max) {
        return Math.max(min, Math.min(max, value));
    }
}
