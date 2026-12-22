package com.limelight;

import android.app.Application;
import android.os.Looper;
import android.preference.PreferenceManager;
import android.view.KeyEvent;

import com.limelight.binding.input.StartRadialWheelState;
import com.limelight.binding.input.WheelSlots;
import com.limelight.ui.RadialQuickWheelView;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import java.time.Duration;

import static org.junit.Assert.*;
import static org.robolectric.Shadows.shadowOf;

/** The Hold Start wheel over a stream: each place runs what the player put there. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class GameRadialWheelTest {
    private final Object pad = new Object();
    private final GameKeyboardOverlayTest.RecordingConnection connection = new GameKeyboardOverlayTest.RecordingConnection();
    private final Game game = GameKeyboardOverlayTest.game(connection);

    private void put(int place, String text) {
        for (WheelSlots.Choice choice : WheelSlots.choices(game)) {
            if (choice.seat.text.equals(text)) {
                assertTrue(WheelSlots.set(game, place, choice));
                return;
            }
        }
        throw new AssertionError("no choice " + text);
    }

    private void open() {
        game.prefConfig.gamepadRadialWheel = true;
        game.radialWheel.bindView(new RadialQuickWheelView(game));
        assertEquals(StartRadialWheelState.StartDownAction.HOLD_START, game.radialWheel.onStartDown(pad, false));
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(StartRadialWheelState.HOLD_DELAY_MS));
        assertTrue(game.radialWheel.isWheelOpen());
    }

    private void pushUpAndLetGo() {
        game.radialWheel.onStickInput(0f, -0.9f);
        game.radialWheel.onStartUp(pad);
        shadowOf(Looper.getMainLooper()).idle();
    }

    /** From the game to Alt+Tab: hold Start, push once, let go. */
    @Test public void oneHoldAndOnePushSendAltTab() {
        put(0, "keys:switch_window");
        open();
        pushUpAndLetGo();
        assertEquals(2, connection.keys.size());
        assertEquals(0x09, connection.keys.get(1)[0] & 0xff);
        assertFalse(game.radialWheel.isOverlayVisible());
    }

    @Test public void theUsualWheelNeverReadsPlaces() {
        PreferenceManager.getDefaultSharedPreferences(game).edit().remove(WheelSlots.PREF).commit();
        open();
        assertNull(ReflectionHelpers.getField(game.radialWheel, "places"));
        game.radialWheel.dismiss(false);
    }

    @Test public void disconnectCountsDownWhereItWasMoved() {
        put(0, "action:disconnect");
        open();
        pushUpAndLetGo();
        assertTrue(game.radialWheel.isDisconnectCountdownActive());
        assertTrue(game.radialWheel.onButtonWhileOverlayVisible(KeyEvent.KEYCODE_BUTTON_B, true));
        assertFalse(game.radialWheel.isDisconnectCountdownActive());
    }

    @Test public void itsUsualPlaceNoLongerCountsDown() {
        put(0, "action:disconnect");
        put(StartRadialWheelState.Sector.DISCONNECT.index, "none");
        open();
        game.radialWheel.onStickInput(-0.7f, -0.7f);
        game.radialWheel.onStartUp(pad);
        assertFalse(game.radialWheel.isOverlayVisible());
    }

    @Test public void anEmptyPlaceAndOneTheStreamLacksDoNothing() {
        put(0, "none");
        open();
        pushUpAndLetGo();
        assertFalse(game.radialWheel.isOverlayVisible());
        // Watching only: no keys may be sent.
        put(0, "keys:switch_window");
        connection.inputAllowed = false;
        open();
        pushUpAndLetGo();
        assertTrue(connection.keys.isEmpty());
        assertFalse(game.radialWheel.isOverlayVisible());
    }
}
