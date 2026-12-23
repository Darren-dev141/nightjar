package com.limelight;

import android.app.Application;
import android.content.Intent;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.PixelCopy;

import com.limelight.nvstream.jni.NightjarJni;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowInputDevice;
import org.robolectric.shadows.ShadowLooper;
import org.robolectric.util.ReflectionHelpers;
import org.robolectric.util.ReflectionHelpers.ClassParameter;

import static com.limelight.GameRecoveryTestSupport.*;
import static org.junit.Assert.*;
import static org.robolectric.Shadows.shadowOf;

/**
 * Tests a split screen side ({@link GameSplitSide}) that holds its last picture while it reconnects ({@link RecoveryHold}):
 * the player of the other side neither loses a press to that picture nor takes it away.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class)
public class SplitHeldPictureTest {
    static final int OWN_PAD = 11, OTHER_PAD = 12;

    /** A player's pad as Android lists it. */
    static InputDevice pad(int id) {
        InputDevice pad = ShadowInputDevice.makeInputDeviceNamed("Pad " + id);
        ReflectionHelpers.setField(pad, "mId", id);
        ReflectionHelpers.setField(pad, "mSources", InputDevice.SOURCE_GAMEPAD | InputDevice.SOURCE_JOYSTICK);
        ReflectionHelpers.setField(pad, "mKeyboardType", InputDevice.KEYBOARD_TYPE_NONE);
        ReflectionHelpers.setField(pad, "mIsExternal", true);
        ReflectionHelpers.setField(pad, "mMotionRanges", new java.util.ArrayList<InputDevice.MotionRange>());
        for (int axis : new int[] {MotionEvent.AXIS_X, MotionEvent.AXIS_Y}) {
            ReflectionHelpers.callInstanceMethod(pad, "addMotionRange", ClassParameter.from(int.class, axis),
                    ClassParameter.from(int.class, InputDevice.SOURCE_JOYSTICK), ClassParameter.from(float.class, -1f),
                    ClassParameter.from(float.class, 1f), ClassParameter.from(float.class, 0f),
                    ClassParameter.from(float.class, 0f), ClassParameter.from(float.class, 0f));
        }
        return pad;
    }

    /** The first side of a split screen, streaming, with a pad on each side. */
    static GameSplitFirst streamingSide() {
        return streamingSide(GameSplitFirst.class);
    }

    private static <T extends GameSplitFirst> T streamingSide(Class<T> screen) {
        T side = establishedGame(screen);
        side.setIntent(new Intent().putExtra(Game.EXTRA_HOST, "pc.test").putExtra(SplitScreen.EXTRA_SIDE, 0)
                .putExtra(SplitScreen.EXTRA_PLACED, "[[\"pad:" + OWN_PAD + "\",0],[\"pad:" + OTHER_PAD + "\",1]]"));
        side.split = new SplitSide(side);
        side.splitStage = new SplitStage(side);
        side.splitSelector = new SplitSelector(side);
        return side;
    }

    /** {@link #streamingSide} just after its line dropped: its picture is held. */
    private static GameSplitFirst holdingSide() {
        GameSplitFirst side = streamingSide();
        Game.RouteProbe silent = (host, port) -> NightjarJni.ROUTE_SILENT;
        ReflectionHelpers.setField(side.streamRecovery, "routeProbe", silent);
        showPicture(side, PixelCopy.SUCCESS);
        assertTrue(side.streamRecovery.tryAutomaticRecovery());
        ShadowLooper.idleMainLooper();
        assertTrue(side.streamView.holdsPicture());
        return side;
    }

    /** The two events of a press on {@code pad}. */
    static KeyEvent[] press(InputDevice pad, int key) {
        KeyEvent[] press = new KeyEvent[2];
        for (int action : new int[] {KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP}) {
            press[action] = new KeyEvent(0, 0, action, key, 0, 0, pad.getId(), 0, 0, InputDevice.SOURCE_GAMEPAD);
            shadowOf(press[action]).setDevice(pad);
        }
        return press;
    }

    private static void press(Game game, InputDevice pad, int key) {
        for (KeyEvent event : press(pad, key)) game.dispatchKeyEvent(event);
    }

    /** "Show the other side" in the other side's Control Center: a no, so that panel stays open. */
    @Test public void theOtherSidesControlCenterIsToldNo() {
        GameSplitFirst side = holdingSide();
        try {
            assertFalse(side.menuActions.showStreamMenuOn(null));
            assertTrue(side.streamView.holdsPicture());
            assertNull(side.spinner);
        } finally {
            cleanupRecovery(side);
        }
    }

    /** The first side, which counts how often it is made again. */
    public static class CountingSide extends GameSplitFirst {
        int remade;
        @Override public void recreate() { remade++; }
    }

    /** A new screen would leave the half, and the other side would take the whole display. */
    @Test public void aSideWithAHeldPictureStartsOverInItsHalf() throws Exception {
        CountingSide side = streamingSide(CountingSide.class);
        Game.RouteProbe answers = (host, port) -> null;
        ReflectionHelpers.setField(side.streamRecovery, "routeProbe", answers);
        showPicture(side, PixelCopy.SUCCESS);
        placeWindow(side, true, true, false);
        StartOrder order = new StartOrder(side);
        try {
            assertTrue(side.streamRecovery.tryAutomaticRecovery());
            ShadowLooper.idleMainLooper(1, java.util.concurrent.TimeUnit.SECONDS);
            awaitOnUi(() -> side.remade > 0);
            assertEquals(1, side.remade);
            assertTrue("its next start gets the picture", RecoveryHold.goesWith(side.getIntent()));
            assertEquals("no new screen", java.util.Collections.emptyList(), order.finishingAtStart);
            assertFalse(side.isFinishing());
        } finally {
            order.close();
            cleanupRecovery(side);
        }
    }

    /** Android gives every pad's buttons to the side that has the focus. */
    @Test public void onlyTheSidesOwnPadEndsItsPicture() {
        InputDevice own = pad(OWN_PAD), other = pad(OTHER_PAD);
        GameSplitFirst side = holdingSide();
        assertEquals(0, side.split.sideOf("pad:" + OWN_PAD));
        assertEquals(1, side.split.sideOf("pad:" + OTHER_PAD));
        try {
            for (int key : new int[] {KeyEvent.KEYCODE_BACK, KeyEvent.KEYCODE_BUTTON_MODE, KeyEvent.KEYCODE_BUTTON_SELECT,
                    KeyEvent.KEYCODE_BUTTON_START}) {
                press(side, other, key);
                assertTrue("the other side's " + KeyEvent.keyCodeToString(key), side.streamView.holdsPicture());
                assertNull(side.spinner);
            }
            press(side, own, KeyEvent.KEYCODE_BUTTON_START);
            assertFalse("its own", side.streamView.holdsPicture());
            assertNotNull(side.spinner);
            assertFalse(side.isFinishing());
        } finally {
            cleanupRecovery(side);
        }
    }
}
