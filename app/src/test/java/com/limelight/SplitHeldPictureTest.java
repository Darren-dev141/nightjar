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
    private static final int OWN_PAD = 11, OTHER_PAD = 12;

    /** A player's pad as Android lists it. */
    private static InputDevice pad(int id) {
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

    /** The first side, with a pad on each side, just after its line dropped: its picture is held. */
    private static GameSplitFirst holdingSide() {
        GameSplitFirst side = establishedGame(GameSplitFirst.class);
        side.setIntent(new Intent().putExtra(Game.EXTRA_HOST, "pc.test").putExtra(SplitScreen.EXTRA_SIDE, 0)
                .putExtra(SplitScreen.EXTRA_PLACED, "[[\"pad:" + OWN_PAD + "\",0],[\"pad:" + OTHER_PAD + "\",1]]"));
        side.split = new SplitSide(side);
        side.splitStage = new SplitStage(side);
        side.splitSelector = new SplitSelector(side);
        Game.RouteProbe silent = (host, port) -> NightjarJni.ROUTE_SILENT;
        ReflectionHelpers.setField(side.streamRecovery, "routeProbe", silent);
        showPicture(side, PixelCopy.SUCCESS);
        assertTrue(side.streamRecovery.tryAutomaticRecovery());
        ShadowLooper.idleMainLooper();
        assertTrue(side.streamView.holdsPicture());
        return side;
    }

    private static void press(Game game, InputDevice pad, int key) {
        for (int action : new int[] {KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP}) {
            KeyEvent event = new KeyEvent(0, 0, action, key, 0, 0, pad.getId(), 0, 0, InputDevice.SOURCE_GAMEPAD);
            shadowOf(event).setDevice(pad);
            game.dispatchKeyEvent(event);
        }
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
