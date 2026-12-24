package com.limelight;

import android.app.Application;
import android.content.ComponentName;
import android.content.Context;
import android.os.Looper;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowManager;
import android.view.inputmethod.InputMethodManager;
import android.widget.FrameLayout;

import androidx.core.graphics.Insets;
import androidx.core.view.WindowInsetsCompat;

import com.limelight.binding.input.KeyboardTranslator;
import com.limelight.binding.input.touch.TouchMode;
import com.limelight.nvstream.jni.MoonBridge;
import com.limelight.preferences.PreferenceConfiguration;
import com.limelight.ui.HostKeyboard;
import com.limelight.ui.HostTextField;
import com.limelight.ui.LegacyKeyboardInsets;
import com.limelight.ui.StreamView;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.shadows.ShadowInputDevice;
import org.robolectric.shadows.ShadowSystemClock;
import org.robolectric.util.ReflectionHelpers;
import org.robolectric.util.ReflectionHelpers.ClassParameter;

import java.time.Duration;
import java.util.ArrayList;
import java.util.List;
import java.util.logging.Handler;
import java.util.logging.LogRecord;
import java.util.logging.Logger;

import static org.junit.Assert.*;
import static org.robolectric.Shadows.shadowOf;

/** The soft keyboard that follows the host's text fields, as Game drives it. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class, shadows = GameHostKeyboardTest.Bridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class GameHostKeyboardTest {
    /** No native engine; the host takes no keyboard layout report. */
    @Implements(value = MoonBridge.class, isInAndroidSdk = false)
    public static class Bridge {
        @Implementation protected static void __staticInitializer__() { }
        @Implementation protected static boolean hostSupportsControlMessage(int messageType) { return false; }
    }

    @Test
    public void theKeyboardNeverResizesOrPansTheStreamWindow() throws Exception {
        Game game = Robolectric.buildActivity(Game.class).get();
        int softInputMode = game.getPackageManager().getActivityInfo(
                new ComponentName(game, Game.class), 0).softInputMode;
        // A resized window would resize the video surface; the stream moves up by itself instead.
        assertEquals(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING,
                softInputMode & WindowManager.LayoutParams.SOFT_INPUT_MASK_ADJUST);
        assertEquals(WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN,
                softInputMode & WindowManager.LayoutParams.SOFT_INPUT_MASK_STATE);
    }

    @Test
    public void aRaiseRightAfterATapOpensTheKeyboard() {
        Game game = game();
        StreamView stream = stream(game);
        tap(game, stream, 100);
        raise(game, HostTextField.KIND_RAISE);
        assertTrue(imeShown(game));
        assertNotNull(stream.getHostTextField());
    }

    @Test
    public void aRaiseWithoutInputOnTheStreamLeavesTheKeyboardClosedButTypesTheField() {
        Game game = game();
        StreamView stream = stream(game);
        raise(game, HostTextField.KIND_RAISE);
        assertFalse("a game field that takes the focus by itself", imeShown(game));
        // Opened by hand, the keyboard still types into the field.
        assertNotNull(stream.getHostTextField());
    }

    @Test
    public void aRaiseLongAfterTheTapLeavesTheKeyboardClosed() {
        Game game = game();
        StreamView stream = stream(game);
        tap(game, stream, 100);
        ShadowSystemClock.advanceBy(Duration.ofMillis(HostKeyboard.INPUT_WINDOW_MS + 1));
        raise(game, HostTextField.KIND_RAISE);
        assertFalse(imeShown(game));
    }

    // The Run window: its field has the focus long before the finger comes, so the host says nothing new.
    @Test
    public void aTapOnAFieldThatHasTheFocusAlreadyOpensTheKeyboard() {
        Game game = game();
        StreamView stream = stream(game);
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
        assertFalse(imeShown(game));

        tapAndLift(game, stream, 1000, 50);
        settle();
        assertFalse("beside the field", imeShown(game));
        tapAndLift(game, stream, 1900, 700);
        settle();
        assertFalse("held, not tapped", imeShown(game));

        tapAndLift(game, stream, 1900, 50);
        assertFalse("the PC may still move the focus away", imeShown(game));
        settle();
        assertTrue(imeShown(game));
    }

    @Test
    public void aTapThatMovesTheFocusAwayLeavesTheKeyboardClosed() {
        Game game = game();
        StreamView stream = stream(game);
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
        tapAndLift(game, stream, 1900, 50);
        raise(game, HostTextField.KIND_LOWER);
        settle();
        assertFalse(imeShown(game));
    }

    // The PC tells of the field again at each new place. The finger is on the title bar, also when
    // the field ends up where it went down.
    @Test
    public void aWindowThatIsDraggedLeavesTheKeyboardOfItsFieldClosed() {
        Game game = game();
        StreamView stream = stream(game);
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
        long down = SystemClock.uptimeMillis();
        tap(game, stream, 1000);
        raiseWithRect(game, HostTextField.KIND_UPDATE, 11, 0, 40000, 65535, 45705);
        assertFalse(imeShown(game));
        raiseWithRect(game, HostTextField.KIND_UPDATE, 11, 0, 25000, 65535, 30705);
        assertFalse("under the finger", imeShown(game));
        ShadowSystemClock.advanceBy(Duration.ofMillis(300));
        lift(game, stream, down, 500);
        raiseWithRect(game, HostTextField.KIND_UPDATE, 11, 0, 25100, 65535, 30805);
        settle();
        assertFalse("dragged, not tapped", imeShown(game));

        // A tap where the field is now, which Nightjar hears only after it.
        tapAndLift(game, stream, 1900, 50);
        assertFalse(imeShown(game));
        raiseWithRect(game, HostTextField.KIND_UPDATE, 11, 0, 50000, 65535, 55705);
        assertTrue(imeShown(game));
    }

    // A finger on the trackpad says nothing about where the PC's pointer is.
    @Test
    public void aTapOnTheTrackpadOpensTheKeyboardOfAFieldThatMovedAndADragDoesNot() {
        Game game = game();
        StreamView stream = stream(game);
        game.prefConfig.touchscreenTrackpad = true;
        game.prefConfig.touchMode = TouchMode.TRACKPAD;
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
        // A tap, then the finger comes down again and drags.
        tapAndLift(game, stream, 1000, 50);
        tap(game, stream, 1000);
        raiseWithRect(game, HostTextField.KIND_UPDATE, 11, 0, 40000, 65535, 45705);
        assertFalse(imeShown(game));
        tapAndLift(game, stream, 1000, 50);
        raiseWithRect(game, HostTextField.KIND_UPDATE, 11, 0, 30000, 65535, 35705);
        assertTrue(imeShown(game));
    }

    // A window behind another one, taken by its title bar and dragged at once: the app has heard of
    // no field there, so the host's first word about it comes in mid-drag. Upwards, the window
    // carries its field over the point the finger pressed.
    @Test
    public void aWindowBehindThatIsDraggedAtOnceOpensNoKeyboard() {
        for (float to : new float[] {1400, 600}) {
            Game game = game();
            StreamView stream = stream(game);
            List<String> log = new ArrayList<>();
            Handler handler = logTo(log);
            try {
                long down = SystemClock.uptimeMillis();
                tap(game, stream, 1000);
                move(game, stream, down, to);
                raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, to < 1000 ? 22000 : 43000, 65535, 60000);
                assertFalse("in mid-drag, to " + to, imeShown(game));
                assertTrue(log.toString(), log.contains("Keyboard stays closed: the field only moved"));
                lift(game, stream, down, to);
                settle();
                assertFalse(imeShown(game));
            } finally {
                Logger.getLogger(LimeLog.class.getName()).removeHandler(handler);
            }
        }
    }

    // The PC tells of the field about 200 ms after the press: a finger that starts slowly is still
    // where it pressed then.
    @Test
    public void aWindowBehindThatIsDraggedSlowlyOpensNoKeyboard() {
        for (float to : new float[] {1400, 600}) {
            Game game = game();
            StreamView stream = stream(game);
            List<String> log = new ArrayList<>();
            Handler handler = logTo(log);
            try {
                long down = SystemClock.uptimeMillis();
                tap(game, stream, 1000);
                move(game, stream, down, 1001);
                raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 43000, 65535, 60000);
                assertFalse("before the drag, to " + to, imeShown(game));
                assertFalse(log.toString(), log.contains("Keyboard stays closed: the field only moved"));
                move(game, stream, down, to);
                assertTrue(log.toString(), log.contains("Keyboard stays closed: the field only moved"));
                lift(game, stream, down, to);
                settle();
                assertFalse(imeShown(game));
            } finally {
                Logger.getLogger(LimeLog.class.getName()).removeHandler(handler);
            }
        }
    }

    @Test
    public void aTapBesideAFieldToldOfMeanwhileOpensTheKeyboardAsTheFingerLifts() {
        Game game = game();
        StreamView stream = stream(game);
        long down = SystemClock.uptimeMillis();
        tap(game, stream, 100);
        ShadowSystemClock.advanceBy(Duration.ofMillis(200));
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
        // The PC may name the same field twice, and once more at its place.
        raiseWithRect(game, HostTextField.KIND_UPDATE, 11, 0, 49000, 65535, 54705);
        assertFalse("it may still drag", imeShown(game));
        lift(game, stream, down, 101);
        assertTrue(imeShown(game));

        // On the field itself nothing is in doubt.
        game = game();
        stream = stream(game);
        tap(game, stream, 1900);
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
        assertTrue(imeShown(game));
    }

    @Test
    public void aLongPressOrTwoFingersBesideAFieldToldOfMeanwhileOpenNoKeyboardLater() {
        for (String gesture : new String[] {"long press", "two fingers", "two fingers first", "field gone", "stream over"}) {
            Game game = game();
            StreamView stream = stream(game);
            long down = SystemClock.uptimeMillis();
            tap(game, stream, 100);
            if (gesture.equals("two fingers first")) second(game, stream, down, MotionEvent.ACTION_POINTER_DOWN);
            raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
            assertFalse(gesture, imeShown(game));
            if (gesture.equals("long press")) ShadowSystemClock.advanceBy(Duration.ofMillis(HostKeyboard.TAP_MAX_MS + 1));
            if (gesture.equals("two fingers")) second(game, stream, down, MotionEvent.ACTION_POINTER_DOWN);
            if (gesture.startsWith("two fingers")) second(game, stream, down, MotionEvent.ACTION_POINTER_UP);
            if (gesture.equals("field gone")) raise(game, HostTextField.KIND_LOWER);
            if (gesture.equals("stream over")) ReflectionHelpers.callInstanceMethod(game.keyboardInput, "requestTextInput");
            lift(game, stream, down, 100);
            settle();
            assertFalse(gesture, imeShown(game));
        }
    }

    // So short a flick that the host's word comes after the finger left.
    @Test
    public void aWindowBehindThatIsFlickedOpensNoKeyboard() {
        Game game = game();
        StreamView stream = stream(game);
        long down = SystemClock.uptimeMillis();
        tap(game, stream, 1000);
        lift(game, stream, down, 1300);
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 43000, 65535, 60000);
        assertFalse(imeShown(game));
        // The next tap is a tap again.
        tapAndLift(game, stream, 100, 50);
        raiseWithRect(game, HostTextField.KIND_RAISE, 12, 0, 50000, 65535, 55705);
        assertTrue(imeShown(game));
    }

    @Test
    public void selectingTextInAFieldNotHeardOfOpensTheKeyboard() {
        Game game = game();
        StreamView stream = stream(game);
        long down = SystemClock.uptimeMillis();
        tap(game, stream, 1900);
        move(game, stream, down, 1980);
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 60000);
        assertTrue(imeShown(game));
    }

    // A finger that only trembles is a tap; one on a search icon moves the focus to a field elsewhere.
    @Test
    public void aTapThatPutsTheFocusIntoAFieldElsewhereOpensTheKeyboard() {
        Game game = game();
        StreamView stream = stream(game);
        long down = SystemClock.uptimeMillis();
        tap(game, stream, 100);
        move(game, stream, down, 101);
        lift(game, stream, down, 101);
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
        assertTrue(imeShown(game));
    }

    // A handheld's stick that moves or drifts under a tap on a search icon.
    @Test
    public void aStickThatMovesDuringATapIsNoDrag() {
        for (boolean toldBeforeTheLift : new boolean[] {false, true}) {
            Game game = game();
            StreamView stream = stream(game);
            long down = SystemClock.uptimeMillis();
            tap(game, stream, 100);
            if (toldBeforeTheLift) raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
            MotionEvent stick = MotionEvent.obtain(down, SystemClock.uptimeMillis(), MotionEvent.ACTION_MOVE, 0.3f, -0.2f, 0);
            stick.setSource(InputDevice.SOURCE_JOYSTICK);
            ReflectionHelpers.callInstanceMethod(game.keyboardInput, "noteStreamPress",
                    ClassParameter.from(View.class, stream), ClassParameter.from(MotionEvent.class, stick));
            stick.recycle();
            lift(game, stream, down, 100);
            if (!toldBeforeTheLift) raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
            assertTrue("told before the lift: " + toldBeforeTheLift, imeShown(game));
        }
    }

    // With the touchscreen as a trackpad the finger says nothing about where the PC's pointer is:
    // hold, then drag keeps a field heard of then closed, a tap opens one.
    @Test
    public void aWindowBehindDraggedOnTheTrackpadOpensNoKeyboard() {
        Game game = game();
        StreamView stream = stream(game);
        game.prefConfig.touchscreenTrackpad = true;
        game.prefConfig.touchMode = TouchMode.TRACKPAD;
        long down = SystemClock.uptimeMillis();
        tap(game, stream, 1900);
        ShadowSystemClock.advanceBy(Duration.ofMillis(700));
        move(game, stream, down, 1980);
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 60000);
        assertFalse(imeShown(game));
        lift(game, stream, down, 1980);
        tapAndLift(game, stream, 1000, 50);
        raiseWithRect(game, HostTextField.KIND_RAISE, 12, 0, 50000, 65535, 55705);
        assertTrue(imeShown(game));
    }

    // Every tap that moves the cursor in the field would bring back a keyboard the user put away to
    // see the picture. The keyboard button and any other field still open it. The window's insets
    // tell of the closing from Android 11 on only.
    @Test
    @Config(sdk = 36)
    public void aTapOnAFieldWhoseKeyboardTheUserClosedLeavesItClosed() {
        Game game = game();
        StreamView stream = stream(game);
        HostKeyboard keyboard = ReflectionHelpers.getField(game.keyboardInput, "hostKeyboard");
        tapAndLift(game, stream, 1900, 50);
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
        assertTrue(keyboard.hostOpened());
        insets(game, true, 1000);
        insets(game, false, 0);
        assertTrue(keyboard.dismissedHere());
        tapAndLift(game, stream, 1900, 50);
        settle();
        assertFalse(keyboard.hostOpened());

        ShadowSystemClock.advanceBy(Duration.ofMillis(HostKeyboard.INPUT_WINDOW_MS + 1));
        raiseWithRect(game, HostTextField.KIND_UPDATE, 12, 0, 50000, 65535, 55705);
        assertFalse("another field that takes the focus by itself", keyboard.hostOpened());
        tapAndLift(game, stream, 1900, 50);
        settle();
        assertTrue("and is tapped then", keyboard.hostOpened());
    }

    // A right click opens the PC's menu over the field, a middle click scrolls or pastes.
    @Test
    public void onlyTheLeftMouseButtonOpensTheKeyboard() {
        for (int button : new int[] {MotionEvent.BUTTON_SECONDARY, MotionEvent.BUTTON_TERTIARY, MotionEvent.BUTTON_PRIMARY}) {
            Game game = game();
            StreamView stream = stream(game);
            raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
            click(game, stream, 1900, button);
            settle();
            assertEquals("a field that has the focus, button " + button, button == MotionEvent.BUTTON_PRIMARY, imeShown(game));

            game = game();
            stream = stream(game);
            click(game, stream, 1900, button);
            raise(game, HostTextField.KIND_RAISE);
            assertEquals("a field that takes it, button " + button, button == MotionEvent.BUTTON_PRIMARY, imeShown(game));
        }
    }

    @Test
    public void aFieldThatTookTheFocusBehindTheStreamMenuOpensWithATapAfterwards() {
        Game game = game();
        StreamView stream = stream(game);
        ReflectionHelpers.setField(game, "streamMenu", new android.app.Dialog(game));
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 0, 50000, 65535, 55705);
        assertNull(stream.getHostTextField());
        ReflectionHelpers.setField(game, "streamMenu", null);
        tapAndLift(game, stream, 1900, 50);
        settle();
        assertTrue(imeShown(game));
        assertNotNull("typed as the field asks for", stream.getHostTextField());
    }

    @Test
    public void aKeyOnTheStreamCountsAsTheUsersInput() {
        Game game = game();
        stream(game);
        game.handleKeyDown(keyboardKey(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB));
        raise(game, HostTextField.KIND_UPDATE);
        assertTrue("the focus moved to another field after the key", imeShown(game));
    }

    @Test
    @Config(sdk = 36)
    public void theStreamMovesUpOverTheKeyboardWithoutResizingAndBackWhenItCloses() {
        Game game = game();
        StreamView stream = stream(game);
        tap(game, stream, 1800);
        raise(game, HostTextField.KIND_RAISE);
        HostKeyboard keyboard = ReflectionHelpers.getField(game.keyboardInput, "hostKeyboard");
        assertTrue(keyboard.hostOpened());

        insets(game, true, 1000);
        float margin = HostKeyboard.MARGIN_DP * game.getResources().getDisplayMetrics().density;
        assertEquals(1400 - margin - 1800, stream.getTranslationY(), 0.5f);
        assertEquals("the video surface keeps its size", 2400, stream.getHeight());
        assertEquals(1080, stream.getWidth());

        // The user closes it: the stream moves back, the keyboard is theirs now, and the field
        // does not reopen it after another tap.
        insets(game, false, 0);
        assertEquals(0, stream.getTranslationY(), 0);
        assertFalse(keyboard.hostOpened());
        tap(game, stream, 1800);
        assertTrue(keyboard.dismissedHere());
        assertFalse(keyboard.mayOpen(SystemClock.uptimeMillis()));
    }

    @Test
    @Config(sdk = 36)
    public void aNewConnectionMovesTheStreamBack() {
        Game game = game();
        StreamView stream = stream(game);
        tap(game, stream, 1800);
        raise(game, HostTextField.KIND_RAISE);
        insets(game, true, 1000);
        assertTrue(stream.getTranslationY() < 0);
        ReflectionHelpers.setField(game, "conn", null);
        ReflectionHelpers.callInstanceMethod(game.keyboardInput, "requestTextInput");
        assertEquals(0, stream.getTranslationY(), 0);
    }

    /**
     * Android 10 tells the adjustNothing window nothing of the keyboard; the legacy probe's
     * measurement moves the stream up and back, and closing it is the user's dismissal, which
     * the host's element id keeps for that field only.
     */
    @Test
    public void onAndroid10TheLegacyProbeMovesTheStreamAndAClosedFieldStaysClosedByItsId() {
        Game game = game();
        StreamView stream = stream(game);
        LegacyKeyboardInsets legacy = new LegacyKeyboardInsets(game, (View) stream.getParent(),
                (visible, bottom) -> ReflectionHelpers.callInstanceMethod(game.keyboardInput, "onKeyboardInsets",
                        ClassParameter.from(boolean.class, visible), ClassParameter.from(int.class, bottom)));
        ReflectionHelpers.setField(game, "legacyKeyboard", legacy);
        HostKeyboard keyboard = ReflectionHelpers.getField(game.keyboardInput, "hostKeyboard");
        tap(game, stream, 1800);
        raise(game, HostTextField.KIND_RAISE, 7);
        assertTrue(keyboard.hostOpened());

        // The window's own insets say nothing below Android 11.
        insets(game, true, 1000);
        assertEquals(0, stream.getTranslationY(), 0);
        probe(game, legacy, 1400);
        float margin = HostKeyboard.MARGIN_DP * game.getResources().getDisplayMetrics().density;
        assertEquals(1400 - margin - 1800, stream.getTranslationY(), 0.5f);
        assertEquals("the video surface keeps its size", 2400, stream.getHeight());

        // The user closes it on element 7: back down, and the host repeating 7 leaves it closed.
        probe(game, legacy, 2400);
        assertEquals(0, stream.getTranslationY(), 0);
        assertFalse(keyboard.hostOpened());
        tap(game, stream, 1800);
        raise(game, HostTextField.KIND_UPDATE, 7);
        assertTrue(keyboard.dismissedHere());
        assertFalse(keyboard.hostOpened());
        // Another element right after a tap opens it.
        tap(game, stream, 1800);
        raise(game, HostTextField.KIND_UPDATE, 9);
        assertTrue(keyboard.hostOpened());
    }

    /**
     * The user closed the keyboard on element 7: the host lowering and raising 7 again, even
     * right after a tap, leaves it closed and says why; element 9 after a tap opens it.
     */
    @Test
    @Config(sdk = 36)
    public void aKeyboardClosedOnAnElementStaysClosedWhenTheHostRaisesItAgain() {
        Game game = game();
        StreamView stream = stream(game);
        HostKeyboard keyboard = ReflectionHelpers.getField(game.keyboardInput, "hostKeyboard");
        List<String> log = new ArrayList<>();
        Handler handler = new Handler() {
            @Override public void publish(LogRecord record) { log.add(record.getMessage()); }
            @Override public void flush() { }
            @Override public void close() { }
        };
        Logger logger = Logger.getLogger(LimeLog.class.getName());
        logger.addHandler(handler);
        try {
            tap(game, stream, 1800);
            raise(game, HostTextField.KIND_RAISE, 7);
            insets(game, true, 1000);
            insets(game, false, 0);
            assertFalse(keyboard.hostOpened());

            raise(game, HostTextField.KIND_LOWER, 0);
            tap(game, stream, 1800);
            raise(game, HostTextField.KIND_RAISE, 7);
            assertTrue(keyboard.dismissedHere());
            assertFalse(keyboard.hostOpened());
            assertTrue(log.toString(), log.contains("Keyboard stays closed: closed for this field"));

            tap(game, stream, 1800);
            raise(game, HostTextField.KIND_UPDATE, 9);
            assertFalse(keyboard.dismissedHere());
            assertTrue(keyboard.hostOpened());
        } finally {
            logger.removeHandler(handler);
        }
    }

    @Test
    @Config(sdk = 36)
    public void hostFieldRectPansToFocusedFieldEvenWhenTapWasElsewhereAndRePansOnUpdate() {
        Game game = game();
        StreamView stream = stream(game);
        // Tap near the top (y = 200) to open a bottom text field (bottom ~ 0.85 * 65535 = 55705).
        tap(game, stream, 200);
        raiseWithRect(game, HostTextField.KIND_RAISE, 11, 5000, 50000, 40000, 55705);
        insets(game, true, 1000);
        float margin = HostKeyboard.MARGIN_DP * game.getResources().getDisplayMetrics().density;
        float expectedBottom = (55705 / 65535f) * 2400f;
        assertEquals(1400 - margin - expectedBottom, stream.getTranslationY(), 1.0f);

        // Moving to another field while IME stays open updates the pan immediately.
        raiseWithRect(game, HostTextField.KIND_UPDATE, 12, 5000, 38000, 40000, 45874);
        float nextBottom = (45874 / 65535f) * 2400f;
        assertEquals(1400 - margin - nextBottom, stream.getTranslationY(), 1.0f);
    }

    private static Handler logTo(List<String> log) {
        Handler handler = new Handler() {
            @Override public void publish(LogRecord record) { log.add(record.getMessage()); }
            @Override public void flush() { }
            @Override public void close() { }
        };
        Logger.getLogger(LimeLog.class.getName()).addHandler(handler);
        return handler;
    }

    private static Game game() {
        Game game = GameKeyboardOverlayTest.game(new GameKeyboardOverlayTest.RecordingConnection());
        ReflectionHelpers.setField(game, "prefConfig", new PreferenceConfiguration());
        ReflectionHelpers.setField(game, "keyboardTranslator", new KeyboardTranslator());
        game.setTheme(R.style.AppTheme);
        return game;
    }

    private static StreamView stream(Game game) {
        StreamView stream = new StreamView(game);
        stream.setFocusableInTouchMode(true);
        stream.setInputCallbacks(game);
        FrameLayout parent = new FrameLayout(game);
        parent.addView(stream, new FrameLayout.LayoutParams(1080, 2400));
        game.setContentView(parent);
        parent.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(2400, View.MeasureSpec.EXACTLY));
        parent.layout(0, 0, 1080, 2400);
        ReflectionHelpers.setField(game, "streamView", stream);
        return stream;
    }

    private static void tap(Game game, StreamView stream, float y) {
        long now = SystemClock.uptimeMillis();
        MotionEvent down = MotionEvent.obtain(now, now, MotionEvent.ACTION_DOWN, 500, y, 0);
        down.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        ReflectionHelpers.callInstanceMethod(game.keyboardInput, "noteStreamPress",
                ClassParameter.from(View.class, stream), ClassParameter.from(MotionEvent.class, down));
        down.recycle();
        shadowOf(Looper.getMainLooper()).idle();
    }

    private static void tapAndLift(Game game, StreamView stream, float y, long held) {
        long down = SystemClock.uptimeMillis();
        tap(game, stream, y);
        ShadowSystemClock.advanceBy(Duration.ofMillis(held));
        lift(game, stream, down, y);
    }

    private static void lift(Game game, StreamView stream, long down, float y) {
        motion(game, stream, down, MotionEvent.ACTION_UP, y);
    }

    private static void move(Game game, StreamView stream, long down, float y) {
        motion(game, stream, down, MotionEvent.ACTION_MOVE, y);
    }

    private static void motion(Game game, StreamView stream, long down, int action, float y) {
        MotionEvent event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, 500, y, 0);
        event.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        ReflectionHelpers.callInstanceMethod(game.keyboardInput, "noteStreamPress",
                ClassParameter.from(View.class, stream), ClassParameter.from(MotionEvent.class, event));
        event.recycle();
        shadowOf(Looper.getMainLooper()).idle();
    }

    // A second finger comes or goes beside the first.
    private static void second(Game game, StreamView stream, long down, int action) {
        MotionEvent.PointerProperties[] fingers = {new MotionEvent.PointerProperties(), new MotionEvent.PointerProperties()};
        MotionEvent.PointerCoords[] at = {new MotionEvent.PointerCoords(), new MotionEvent.PointerCoords()};
        for (int i = 0; i < 2; i++) {
            fingers[i].id = i;
            fingers[i].toolType = MotionEvent.TOOL_TYPE_FINGER;
            at[i].x = 500 + 200 * i;
            at[i].y = 100;
        }
        MotionEvent event = MotionEvent.obtain(down, SystemClock.uptimeMillis(),
                action | 1 << MotionEvent.ACTION_POINTER_INDEX_SHIFT, 2, fingers, at, 0, 0, 1, 1, 1, 0,
                InputDevice.SOURCE_TOUCHSCREEN, 0);
        ReflectionHelpers.callInstanceMethod(game.keyboardInput, "noteStreamPress",
                ClassParameter.from(View.class, stream), ClassParameter.from(MotionEvent.class, event));
        event.recycle();
        shadowOf(Looper.getMainLooper()).idle();
    }

    private static void click(Game game, StreamView stream, float y, int button) {
        MotionEvent.PointerProperties pointer = new MotionEvent.PointerProperties();
        pointer.toolType = MotionEvent.TOOL_TYPE_MOUSE;
        MotionEvent.PointerCoords at = new MotionEvent.PointerCoords();
        at.x = 500;
        at.y = y;
        long down = SystemClock.uptimeMillis();
        for (int action : new int[] {MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP}) {
            MotionEvent event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, 1,
                    new MotionEvent.PointerProperties[] {pointer}, new MotionEvent.PointerCoords[] {at}, 0,
                    action == MotionEvent.ACTION_DOWN ? button : 0, 1, 1, 1, 0, InputDevice.SOURCE_MOUSE, 0);
            ReflectionHelpers.callInstanceMethod(game.keyboardInput, "noteStreamPress",
                    ClassParameter.from(View.class, stream), ClassParameter.from(MotionEvent.class, event));
            event.recycle();
            ShadowSystemClock.advanceBy(Duration.ofMillis(50));
        }
        shadowOf(Looper.getMainLooper()).idle();
    }

    private static void settle() {
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(HostKeyboard.SETTLED_MS));
    }

    private static void raise(Game game, int kind) {
        raise(game, kind, 0);
    }

    private static void raise(Game game, int kind, int element) {
        ReflectionHelpers.callInstanceMethod(game.keyboardInput, "onHostTextField",
                ClassParameter.from(int.class, kind), ClassParameter.from(int.class, HostTextField.TYPE_TEXT),
                ClassParameter.from(int.class, 0), ClassParameter.from(int.class, element));
    }

    private static void raiseWithRect(Game game, int kind, int element,
                                      int left, int top, int right, int bottom) {
        ReflectionHelpers.callInstanceMethod(game.keyboardInput, "onHostTextField",
                ClassParameter.from(int.class, kind), ClassParameter.from(int.class, HostTextField.TYPE_TEXT),
                ClassParameter.from(int.class, 0), ClassParameter.from(int.class, element),
                ClassParameter.from(int.class, left), ClassParameter.from(int.class, top),
                ClassParameter.from(int.class, right), ClassParameter.from(int.class, bottom));
    }

    /** The legacy probe's window is visible down to {@code visibleBottom} of the 2400 px stream window. */
    private static void probe(Game game, LegacyKeyboardInsets legacy, int visibleBottom) {
        ReflectionHelpers.callInstanceMethod(legacy, "onFrame", ClassParameter.from(int.class, 2400),
                ClassParameter.from(int.class, visibleBottom), ClassParameter.from(int.class, 2400));
        shadowOf(Looper.getMainLooper()).idle();
    }

    private static void insets(Game game, boolean visible, int bottom) {
        WindowInsetsCompat insets = new WindowInsetsCompat.Builder()
                .setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, bottom))
                .setVisible(WindowInsetsCompat.Type.ime(), visible).build();
        ReflectionHelpers.callInstanceMethod(game.keyboardInput, "onWindowInsets",
                ClassParameter.from(WindowInsetsCompat.class, insets));
        shadowOf(Looper.getMainLooper()).idle();
    }

    private static boolean imeShown(Game game) {
        InputMethodManager input = (InputMethodManager) game.getSystemService(Context.INPUT_METHOD_SERVICE);
        return shadowOf(input).isSoftInputVisible();
    }

    private static KeyEvent keyboardKey(int action, int keyCode) {
        InputDevice device = ShadowInputDevice.makeInputDeviceNamed("Keyboard");
        ReflectionHelpers.setField(device, "mId", 31);
        ReflectionHelpers.setField(device, "mSources", InputDevice.SOURCE_KEYBOARD);
        ReflectionHelpers.setField(device, "mKeyboardType", InputDevice.KEYBOARD_TYPE_ALPHABETIC);
        ReflectionHelpers.setField(device, "mMotionRanges", new ArrayList<>());
        KeyEvent event = new KeyEvent(0, 0, action, keyCode, 0, 0, 31, 0, 0, InputDevice.SOURCE_KEYBOARD);
        shadowOf(event).setDevice(device);
        return event;
    }
}
