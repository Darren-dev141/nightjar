/** Offline tests for surface-scoped stylus, pointer, touch and hardware keyboard routing. */
package com.limelight.workstation;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.graphics.Rect;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.util.concurrent.atomic.AtomicInteger;

/** Verifies coordinate mapping, letterbox rejection, HID encoding and input release. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class WorkInputRouterTest {
    private final WorkTestBridge bridge = new WorkTestBridge();

    private static MotionEvent event(int action, int toolType, int source, float x, float y,
                                     float pressure, float tilt, float orientation,
                                     int buttonState) {
        MotionEvent.PointerProperties[] properties = new MotionEvent.PointerProperties[1];
        properties[0] = new MotionEvent.PointerProperties();
        properties[0].id = 0;
        properties[0].toolType = toolType;
        MotionEvent.PointerCoords[] coords = new MotionEvent.PointerCoords[1];
        coords[0] = new MotionEvent.PointerCoords();
        coords[0].x = x;
        coords[0].y = y;
        coords[0].pressure = pressure;
        coords[0].size = 1f;
        coords[0].setAxisValue(MotionEvent.AXIS_TILT, tilt);
        coords[0].setAxisValue(MotionEvent.AXIS_ORIENTATION, orientation);
        return MotionEvent.obtain(100, 200, action, 1, properties, coords, 0, buttonState,
                1f, 1f, 0, 0, source, 0);
    }

    private static KeyEvent key(int action, int keyCode, int metaState) {
        return new KeyEvent(100, 200, action, keyCode, 0, metaState);
    }

    private static MotionEvent scrollEvent(int action, float x, float y, float vscroll) {
        MotionEvent.PointerProperties[] properties = new MotionEvent.PointerProperties[1];
        properties[0] = new MotionEvent.PointerProperties();
        properties[0].id = 0;
        properties[0].toolType = MotionEvent.TOOL_TYPE_MOUSE;
        MotionEvent.PointerCoords[] coords = new MotionEvent.PointerCoords[1];
        coords[0] = new MotionEvent.PointerCoords();
        coords[0].x = x;
        coords[0].y = y;
        coords[0].size = 1f;
        coords[0].setAxisValue(MotionEvent.AXIS_VSCROLL, vscroll);
        return MotionEvent.obtain(100, 200, action, 1, properties, coords, 0, 0,
                1f, 1f, 0, 0, InputDevice.SOURCE_MOUSE, 0);
    }

    @Test
    public void letterboxMappingRejectsMarginsAndScalesIntoSurfaceCoordinates() {
        WorkInputRouter router = new WorkInputRouter(bridge, null);
        router.setSurface(7, 1600, 800);
        router.setLetterbox(1000, 500, 800, 400);
        assertTrue(router.hasViewport());

        float[] point = new float[2];
        assertTrue(router.mapPoint(100f, 50f, point));
        assertEquals(0f, point[0], 0.01f);
        assertEquals(0f, point[1], 0.01f);

        assertTrue(router.mapPoint(500f, 250f, point));
        assertEquals(800f, point[0], 0.01f);
        assertEquals(400f, point[1], 0.01f);

        assertTrue(router.mapPoint(899f, 449f, point));
        assertEquals(1598f, point[0], 0.01f);
        assertEquals(798f, point[1], 0.01f);

        assertFalse("Left pillarbox bar", router.mapPoint(99f, 100f, point));
        assertFalse("Right pillarbox bar", router.mapPoint(900f, 100f, point));
        assertFalse("Top letterbox bar", router.mapPoint(500f, 49f, point));
        assertFalse("Bottom letterbox bar", router.mapPoint(500f, 450f, point));
    }

    @Test
    public void contentRectCanBeSetDirectlyAndCleared() {
        WorkInputRouter router = new WorkInputRouter(bridge, null);
        router.setSurface(3, 100, 100);
        router.setContentRect(new Rect(10, 20, 110, 120));
        float[] point = new float[2];
        assertTrue(router.mapPoint(10f, 20f, point));
        assertEquals(0f, point[0], 0.01f);
        assertEquals(0f, point[1], 0.01f);
        router.clearViewport();
        assertFalse(router.hasViewport());
        assertFalse(router.mapPoint(50f, 50f, point));
    }

    @Test
    public void stylusCarriesPressureTiltOrientationBarrelEraserAndRejectsMargins() {
        WorkInputRouter router = new WorkInputRouter(bridge, null);
        router.setSurface(11, 1000, 1000);
        router.setLetterbox(1000, 500, 1000, 400);

        // Down in the top letterbox is rejected and leaves no active stroke.
        MotionEvent marginDown = event(MotionEvent.ACTION_DOWN, MotionEvent.TOOL_TYPE_STYLUS,
                InputDevice.SOURCE_STYLUS, 500f, 10f, 0.5f, 0.1f, 0.2f,
                MotionEvent.BUTTON_STYLUS_PRIMARY);
        assertTrue(router.handleStylus(marginDown));
        marginDown.recycle();
        assertTrue(bridge.styluses.isEmpty());

        MotionEvent down = event(MotionEvent.ACTION_DOWN, MotionEvent.TOOL_TYPE_STYLUS,
                InputDevice.SOURCE_STYLUS, 250f, 150f, 0.8f, 0.35f, 1.2f,
                MotionEvent.BUTTON_STYLUS_PRIMARY);
        assertTrue(router.handleStylus(down));
        down.recycle();
        assertEquals(1, bridge.styluses.size());
        float[] sent = bridge.styluses.get(0);
        assertEquals(WorkSessionBridge.INPUT_DOWN, (int) sent[0]);
        assertEquals(11, (int) sent[1]);
        assertEquals(250f, sent[2], 0.01f);
        assertEquals(250f, sent[3], 0.01f);
        assertEquals(0.8f, sent[4], 0.01f);
        assertEquals(0.35f, sent[5], 0.01f);
        assertEquals(1.2f, sent[6], 0.01f);
        assertEquals(MotionEvent.BUTTON_STYLUS_PRIMARY, (int) sent[7]);
        assertEquals(0f, sent[8], 0.01f);
        assertFalse(bridge.lastStylusEraser);

        // Lift in the bottom letterbox still closes the active stroke at the last surface point.
        MotionEvent upInMargin = event(MotionEvent.ACTION_UP, MotionEvent.TOOL_TYPE_STYLUS,
                InputDevice.SOURCE_STYLUS, 250f, 480f, 0f, 0f, 0f, 0);
        assertTrue(router.handleStylus(upInMargin));
        upInMargin.recycle();
        assertEquals(2, bridge.styluses.size());
        float[] lift = bridge.styluses.get(1);
        assertEquals(WorkSessionBridge.INPUT_UP, (int) lift[0]);
        assertEquals(250f, lift[2], 0.01f);
        assertEquals(250f, lift[3], 0.01f);

        MotionEvent eraser = event(MotionEvent.ACTION_DOWN, MotionEvent.TOOL_TYPE_ERASER,
                InputDevice.SOURCE_STYLUS, 500f, 250f, 0.5f, 0f, 0f,
                MotionEvent.BUTTON_STYLUS_SECONDARY);
        assertTrue(router.handleStylus(eraser));
        eraser.recycle();
        assertTrue(bridge.lastStylusEraser);
        assertEquals(MotionEvent.BUTTON_STYLUS_SECONDARY, bridge.lastStylusButtons);
    }

    @Test
    public void pointerMouseTrackpadAndTouchMapToSurfacePointerEvents() {
        WorkInputRouter router = new WorkInputRouter(bridge, null);
        router.setSurface(9, 200, 200);
        router.setLetterbox(1000, 500, 500, 500);

        MotionEvent hover = event(MotionEvent.ACTION_HOVER_MOVE, MotionEvent.TOOL_TYPE_MOUSE,
                InputDevice.SOURCE_MOUSE, 500f, 250f, 0f, 0f, 0f, MotionEvent.BUTTON_PRIMARY);
        assertTrue(router.handlePointerMotion(hover));
        hover.recycle();
        assertEquals(1, bridge.pointers.size());
        assertEquals(WorkSessionBridge.INPUT_HOVER_MOVE, bridge.lastPointerAction);
        assertEquals(9, bridge.lastPointerSurface);
        float[] pointer = bridge.pointers.get(0);
        assertEquals(100f, pointer[2], 0.01f);
        assertEquals(100f, pointer[3], 0.01f);
        assertEquals(MotionEvent.BUTTON_PRIMARY, (int) pointer[4]);

        // Touch outside the mapped content is rejected.
        MotionEvent marginTouch = event(MotionEvent.ACTION_DOWN, MotionEvent.TOOL_TYPE_FINGER,
                InputDevice.SOURCE_TOUCHSCREEN, 100f, 250f, 1f, 0f, 0f, 0);
        assertTrue(router.handleTouch(marginTouch));
        marginTouch.recycle();
        assertEquals(1, bridge.pointers.size());

        MotionEvent touch = event(MotionEvent.ACTION_DOWN, MotionEvent.TOOL_TYPE_FINGER,
                InputDevice.SOURCE_TOUCHSCREEN, 700f, 250f, 0.6f, 0f, 0f, 0);
        assertTrue(router.handleTouch(touch));
        touch.recycle();
        assertEquals(2, bridge.pointers.size());
        assertEquals(WorkSessionBridge.INPUT_DOWN, bridge.lastPointerAction);
        float[] mapped = bridge.pointers.get(1);
        assertEquals(180f, mapped[2], 0.01f);
        assertEquals(100f, mapped[3], 0.01f);
        assertEquals(0.6f, mapped[5], 0.01f);
    }

    @Test
    public void scrollWheelMapsToWheelButtonPressReleasePairsWithAccumulation() {
        WorkInputRouter router = new WorkInputRouter(bridge, null);
        router.setSurface(9, 200, 200);
        router.setContentRect(new Rect(0, 0, 1000, 500));

        MotionEvent down = scrollEvent(MotionEvent.ACTION_SCROLL, 500f, 250f, 1f);
        assertTrue(router.handleScroll(down));
        down.recycle();
        assertEquals(2, bridge.pointers.size());
        assertEquals(WorkSessionBridge.INPUT_BUTTON_PRESS, (int) bridge.pointers.get(0)[0]);
        assertEquals(WorkSessionBridge.INPUT_BUTTON_RELEASE, bridge.lastPointerAction);
        assertEquals(16f, bridge.pointers.get(0)[4], 0.01f);
        assertEquals(WorkSessionBridge.INPUT_BUTTON_RELEASE,
                (int) bridge.pointers.get(1)[0]);
        assertEquals(9, (int) bridge.pointers.get(0)[1]);

        // Negative wheel is button 4 (bit 3).
        int before = bridge.pointers.size();
        MotionEvent up = scrollEvent(MotionEvent.ACTION_SCROLL, 500f, 250f, -1f);
        assertTrue(router.handleScroll(up));
        up.recycle();
        assertEquals(before + 2, bridge.pointers.size());
        assertEquals(8f, bridge.pointers.get(before)[4], 0.01f);

        // Fractional trackpad deltas accumulate until a full notch.
        int beforeFraction = bridge.pointers.size();
        MotionEvent half = scrollEvent(MotionEvent.ACTION_SCROLL, 500f, 250f, 0.5f);
        assertTrue(router.handleScroll(half));
        half.recycle();
        assertEquals(beforeFraction, bridge.pointers.size());
        MotionEvent halfAgain = scrollEvent(MotionEvent.ACTION_SCROLL, 500f, 250f, 0.5f);
        assertTrue(router.handleScroll(halfAgain));
        halfAgain.recycle();
        assertEquals(beforeFraction + 2, bridge.pointers.size());
        assertEquals(16f, bridge.pointers.get(beforeFraction)[4], 0.01f);

        // Margin scroll is swallowed without sending.
        int beforeMargin = bridge.pointers.size();
        MotionEvent margin = scrollEvent(MotionEvent.ACTION_SCROLL, -20f, 250f, 1f);
        assertTrue(router.handleScroll(margin));
        margin.recycle();
        assertEquals(beforeMargin, bridge.pointers.size());
    }

    @Test
    public void hardwareKeyboardEncodesUsbHidPageSevenAndTracksModifiers() {
        WorkInputRouter router = new WorkInputRouter(bridge, null);
        assertEquals(0x04, WorkInputRouter.hidUsageFor(KeyEvent.KEYCODE_A));
        assertEquals(0x1D, WorkInputRouter.hidUsageFor(KeyEvent.KEYCODE_Z));
        assertEquals(0x1E, WorkInputRouter.hidUsageFor(KeyEvent.KEYCODE_1));
        assertEquals(0x27, WorkInputRouter.hidUsageFor(KeyEvent.KEYCODE_0));
        assertEquals(0x3A, WorkInputRouter.hidUsageFor(KeyEvent.KEYCODE_F1));
        assertEquals(0x45, WorkInputRouter.hidUsageFor(KeyEvent.KEYCODE_F12));
        assertEquals(0x28, WorkInputRouter.hidUsageFor(KeyEvent.KEYCODE_ENTER));
        assertEquals(0xE1, WorkInputRouter.hidUsageFor(KeyEvent.KEYCODE_SHIFT_LEFT));

        assertTrue(router.handleKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A, 0), true));
        int[] sent = bridge.keys.get(0);
        assertEquals(WorkSessionBridge.INPUT_DOWN, sent[0]);
        assertEquals(KeyEvent.KEYCODE_A, sent[1]);
        assertEquals((0x07 << 16) | 0x04, sent[2]);
        assertEquals(0x07, WorkInputRouter.hidPageOf(sent[2]));
        assertEquals(0x04, WorkInputRouter.hidUsageOf(sent[2]));

        assertTrue(router.handleKeyEvent(key(KeyEvent.ACTION_DOWN,
                KeyEvent.KEYCODE_SHIFT_LEFT, 0), true));
        assertEquals(KeyEvent.META_SHIFT_ON, router.modifiers());
        assertTrue(router.handleKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_B, 0), true));
        int[] shifted = bridge.keys.get(bridge.keys.size() - 1);
        assertEquals((0x07 << 16) | 0x05, shifted[2]);
        assertTrue((shifted[3] & KeyEvent.META_SHIFT_ON) != 0);

        assertTrue(router.handleKeyEvent(key(KeyEvent.ACTION_UP,
                KeyEvent.KEYCODE_SHIFT_LEFT, 0), true));
        assertTrue(router.handleKeyEvent(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_B, 0), true));
        assertTrue(router.handleKeyEvent(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_A, 0), true));
        assertEquals(0, router.modifiers());
        assertEquals(0, router.heldKeyCount());
        assertEquals(WorkSessionBridge.INPUT_UP,
                bridge.keys.get(bridge.keys.size() - 1)[0]);
    }

    @Test
    public void ctrlAltShiftRReleasesAllHeldInputWithoutForwardingR() {
        WorkInputRouter router = new WorkInputRouter(bridge, null);
        AtomicInteger released = new AtomicInteger();
        WorkTestBridge localBridge = new WorkTestBridge();
        WorkInputRouter hotkeyRouter = new WorkInputRouter(localBridge, released::incrementAndGet);

        assertTrue(router.handleKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_SHIFT_LEFT, 0), true));
        assertTrue(router.handleKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A, 0), true));
        assertEquals(2, router.heldKeyCount());

        int chordMeta = KeyEvent.META_CTRL_ON | KeyEvent.META_ALT_ON | KeyEvent.META_SHIFT_ON;
        KeyEvent chordDown = key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_R, chordMeta);
        KeyEvent chordUp = key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_R, chordMeta);
        assertTrue(WorkInputRouter.isLocalReleaseHotkey(chordDown));
        assertFalse(WorkInputRouter.isLocalReleaseHotkey(
                key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_R, KeyEvent.META_CTRL_ON)));

        assertTrue(hotkeyRouter.handleKeyEvent(chordDown, true));
        assertEquals(1, localBridge.releaseInputCount);
        assertEquals(1, released.get());
        assertEquals(0, hotkeyRouter.heldKeyCount());
        assertEquals(0, hotkeyRouter.modifiers());
        assertTrue(hotkeyRouter.isInputReleased());
        assertFalse("Chord itself is never sent to the host",
                localBridge.keys.stream().anyMatch(k -> k[1] == KeyEvent.KEYCODE_R));
        assertTrue(hotkeyRouter.handleKeyEvent(chordUp, true));

        // While local input is released, ordinary keys are swallowed until takeInput.
        assertTrue(hotkeyRouter.handleKeyEvent(
                key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_C, 0), true));
        assertTrue(localBridge.keys.isEmpty());
        hotkeyRouter.takeInput();
        assertFalse(hotkeyRouter.isInputReleased());
        assertTrue(hotkeyRouter.handleKeyEvent(
                key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_C, 0), true));
        assertEquals(1, localBridge.keys.size());
    }

    @Test
    public void focusLossClearsHeldModifiersAndKeysAndReleasesRemoteInput() {
        WorkInputRouter router = new WorkInputRouter(bridge, null);
        assertTrue(router.handleKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_CTRL_LEFT, 0), true));
        assertTrue(router.handleKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A, 0), true));
        assertTrue(router.modifiers() != 0);
        assertEquals(2, router.heldKeyCount());

        router.onFocusLost();
        assertEquals(0, router.modifiers());
        assertEquals(0, router.heldKeyCount());
        assertEquals(1, bridge.releaseInputCount);
        assertTrue(router.isInputReleased());

        // Unfocused events release held input and are not sent to the host.
        router.takeInput();
        assertTrue(router.handleKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_B, 0), true));
        int sentBefore = bridge.keys.size();
        assertFalse(router.handleKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_C, 0), false));
        assertEquals(sentBefore, bridge.keys.size());
        assertEquals(2, bridge.releaseInputCount);
    }
}
