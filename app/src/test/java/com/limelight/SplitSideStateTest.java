package com.limelight;

import android.app.Application;
import android.content.Intent;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.Message;
import android.os.Messenger;

import com.limelight.binding.input.ControllerHandler;
import com.limelight.binding.input.capture.NullCaptureProvider;
import com.limelight.nvstream.http.NvApp;
import com.limelight.preferences.PreferenceConfiguration;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowLooper;
import org.robolectric.util.ReflectionHelpers;

import static org.junit.Assert.*;
import static org.robolectric.Shadows.shadowOf;

/**
 * Tests that the controllers of a split screen side ({@link SplitSide}) play whichever window has the focus, until something
 * asks for all of them.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class, shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class SplitSideStateTest {
    private static final String PLACED = "[[\"keyboard_mouse\",0],[\"pad:21\",0],[\"pad:22\",1]]";

    /** A side whose second start does nothing: Robolectric has no screen to make it again on. */
    public static class Side extends GameSplitSide {
        @Override public void recreate() {}
    }

    private Side side;
    private Messenger toSide;
    private final Bundle state = new Bundle();
    private final Messenger other = new Messenger(new Handler(Looper.getMainLooper(), message -> true));

    @Before public void start() throws Exception {
        shadowOf(RuntimeEnvironment.getApplication()).declareComponentUnbindable(new android.content.ComponentName(
                "com.nvidia.blakepairing", "com.nvidia.blakepairing.AccessoryService"));
        side = Robolectric.buildActivity(Side.class).get();
        side.setTheme(R.style.AppTheme);
        side.prefConfig = new PreferenceConfiguration();
        side.prefConfig.fps = 60;
        side.app = new NvApp("Game", 73, false);
        side.conn = new GameRecoveryTestSupport.MuteConnection();
        side.tombstonePrefs = side.getSharedPreferences("split-test", 0);
        side.inputCaptureProvider = new NullCaptureProvider();
        side.foreground = side.connected = side.grabbedInput = true;
        side.setIntent(new Intent().putExtra(SplitScreen.EXTRA_SIDE, 0).putExtra(SplitScreen.EXTRA_LAYOUT, "side_by_side")
                .putExtra(SplitScreen.EXTRA_SHARE, 40).putExtra(SplitScreen.EXTRA_BITRATE, 40_000)
                .putExtra(SplitScreen.EXTRA_FULL_SIZE, new int[] {1920, 1080})
                .putExtra(SplitScreen.EXTRA_PLACED, PLACED).putExtra(SplitScreen.EXTRA_SELECTOR, true));
        side.split = new SplitSide(side);
        side.splitStage = new SplitStage(side);
        side.splitSelector = new SplitSelector(side);
        toSide = hello().replyTo;
        state.putParcelable(SplitScreenService.KEY_PEER, other);
        state.putString(SplitScreenService.KEY_PLACED, PLACED);
        state.putInt(SplitScreenService.KEY_SHARE, 40);
        say();
    }

    @After public void stop() {
        if (side.controllerHandler != null) side.controllerHandler.destroy();
        side.splitStage.release();
        side.bitrateHandler.removeCallbacksAndMessages(null);
        ControllerHandler.setPadsOfThisProcess(id -> true);
    }

    /** What the side tells a coordinator it was just connected to. */
    private Message hello() {
        Message[] heard = new Message[1];
        side.split.onServiceConnected(null, new Messenger(new Handler(Looper.getMainLooper(), message -> {
            if (message.what == SplitScreenService.MSG_HELLO) heard[0] = Message.obtain(message);
            return true;
        })).getBinder());
        ShadowLooper.idleMainLooper();
        return heard[0];
    }

    private void tell(int what, Bundle data) throws Exception {
        Message message = Message.obtain(null, what);
        message.setData(data);
        toSide.send(message);
        ShadowLooper.idleMainLooper();
    }

    /** The coordinator says {@link #state}. */
    private void say() throws Exception {
        tell(SplitScreenService.MSG_STATE, new Bundle(state));
    }

    private boolean controllersOn() {
        return ReflectionHelpers.getField(side.controllerHandler, "inputEnabled");
    }

    private void withControllers() {
        side.controllerHandler = new ControllerHandler(side, side.conn, null, side.prefConfig);
    }

    @Test public void theControllersOfTheSideWithoutTheFocusRumbleAndAim() throws Exception {
        withControllers();
        side.lifecycle.onWindowFocusChanged(false);
        assertTrue(controllersOn());
        side.touchInput.setInputGrabState(false);
        assertFalse("under its own Control Center", controllersOn());
        side.grabbedInput = true;
        side.foreground = false;
        side.lifecycle.onWindowFocusChanged(false);
        assertFalse("off screen", controllersOn());
        side.foreground = true;
        tell(SplitScreenService.MSG_ALONE, new Bundle());
        side.grabbedInput = true;
        side.lifecycle.onWindowFocusChanged(false);
        assertFalse("alone it is a stream like any other", controllersOn());
    }

    @Test public void theSelectorAndAQuestionLetGoOfWhatIsHeld() throws Exception {
        withControllers();
        Object held = ReflectionHelpers.getField(side.controllerHandler, "defaultContext");
        for (String who : new String[] {SplitScreenService.KEY_SELECTOR, SplitScreenService.KEY_ASKS}) {
            ReflectionHelpers.setField(held, "inputMap", 1);
            if (who.equals(SplitScreenService.KEY_SELECTOR)) state.putBoolean(who, true);
            else state.putInt(who, 1);
            say();
            assertEquals(who, 0, (int) ReflectionHelpers.getField(held, "inputMap"));
            assertFalse(who, controllersOn());
            if (who.equals(SplitScreenService.KEY_SELECTOR)) state.putBoolean(who, false);
            else state.putInt(who, SplitScreenService.NO_SIDE);
            say();
            assertTrue(who, controllersOn());
        }
    }
}
