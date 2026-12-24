/** When a stream asks who runs a wired Xbox controller Android can't make vibrate, and what an answer does. */
package com.limelight;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Application;
import android.content.ComponentName;
import android.content.Context;
import android.content.DialogInterface;
import android.content.Intent;
import android.hardware.input.InputManager;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbManager;
import android.os.Looper;
import android.preference.PreferenceManager;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.widget.Button;
import android.widget.TextView;

import androidx.appcompat.app.AlertDialog;
import androidx.test.platform.app.InstrumentationRegistry;

import com.limelight.binding.input.driver.UsbDriverService;
import com.limelight.binding.input.driver.UsbPads;
import com.limelight.binding.input.driver.WiredXboxRumble;
import com.limelight.binding.input.driver.WiredXboxRumble.Answer;
import com.limelight.nvstream.NvConnection;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowInputDevice;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.concurrent.TimeUnit;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class, shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class GameXboxRumbleQuestionTest {
    private final Application app = RuntimeEnvironment.getApplication();
    private final UsbDevice pad = UsbPads.xboxOne("/dev/bus/usb/001/041");
    private int answers;
    private Boolean inPictureInPicture;
    private ActivityController<Game> screen;
    private Game game;
    private NvConnection real;

    @Before
    public void stream() {
        UsbDriverService service = Robolectric.buildService(UsbDriverService.class).create().get();
        UsbDriverService.UsbDriverBinder driver = service.new UsbDriverBinder() {
            @Override public void rumbleAnswered() { answers++; }
            @Override public void pauseRumble(boolean paused) { inPictureInPicture = paused; }
            @Override public void start() {}
        };
        shadowOf(app).setComponentNameAndServiceForBindService(new ComponentName(app, UsbDriverService.class), driver);
        shadowOf(app).declareComponentUnbindable(
                new ComponentName("com.nvidia.blakepairing", "com.nvidia.blakepairing.AccessoryService"));
        PreferenceManager.getDefaultSharedPreferences(app).edit().putBoolean("checkbox_usb_driver", true).commit();
        shadowOf((UsbManager) app.getSystemService(Context.USB_SERVICE)).addOrUpdateUsbDevice(pad, true);
        InputDevice input = ShadowInputDevice.makeInputDeviceNamed("Microsoft X-Box One pad");
        ReflectionHelpers.setField(input, "mId", 7);
        ReflectionHelpers.setField(input, "mVendorId", pad.getVendorId());
        ReflectionHelpers.setField(input, "mProductId", pad.getProductId());
        ReflectionHelpers.setField(input, "mSources", InputDevice.SOURCE_GAMEPAD);
        ReflectionHelpers.setField(input, "mMotionRanges", new ArrayList<InputDevice.MotionRange>());
        shadowOf((InputManager) app.getSystemService(Context.INPUT_SERVICE)).addInputDevice(input);

        screen = Robolectric.buildActivity(Game.class, new Intent(app, Game.class)
                .putExtra(Game.EXTRA_HOST, "192.0.2.1").putExtra(Game.EXTRA_UNIQUEID, "device")
                .putExtra(Game.EXTRA_PC_UUID, "pc").putExtra(Game.EXTRA_APP_ID, 7)).create();
        game = screen.get();
        // Without an H.264 decoder here the start ended in a dialog. A stream that shows its picture has none open.
        if (game.streamMenu != null) {
            game.streamMenu.dismiss();
            game.streamMenu = null;
        }
        idle(0);
        game.streamConnection.launchCurtain.end();
        real = game.conn;
        game.conn = new GameKeyboardOverlayTest.RecordingConnection() {
            @Override public boolean canSendControllerInput() { return true; }
        };
        game.connected = true;
        game.foreground = true;
        // The start that ended in a dialog may have let the driver go already.
        game.usbDriverBinder = driver;
        game.usbDriverReleased = false;
        game.connectionStopThread = null;
    }

    @After
    public void close() {
        game.usbDriverBinder = null;
        game.conn = real;
        game.connected = false;
        if (!game.isDestroyed()) screen.destroy();
        PreferenceManager.getDefaultSharedPreferences(app).edit().clear().commit();
    }

    private static void idle(long ms) {
        shadowOf(Looper.getMainLooper()).idleFor(ms, TimeUnit.MILLISECONDS);
    }

    /** What a pad's A becomes on a focused button. performClick() would press a disabled one as well. */
    private static void pressOn(Button button) {
        button.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_CENTER));
        button.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_DPAD_CENTER));
    }

    private Button choice(int which) {
        return ((AlertDialog) game.streamMenu).getButton(which);
    }

    @Test
    public void itComesOnceTheStreamPlaysAndAYesIsKeptAndActedOn() {
        game.xboxRumbleQuestion.ask(pad);
        game.xboxRumbleQuestion.ask(pad);
        idle(2900);
        assertNull(game.streamMenu);
        idle(200);
        assertNotNull(game.streamMenu);
        idle(1500);
        choice(DialogInterface.BUTTON_POSITIVE).performClick();
        idle(1000);
        assertEquals(Answer.YES, WiredXboxRumble.answer(app, pad));
        // The window is never on a screen here, so it doesn't run what waits for the stream to be in front again.
        game.runWindowFocusActions.run();
        assertEquals(1, answers);
        idle(10_000);
        assertNull("asked once", game.streamMenu);
    }

    @Test
    public void aButtonPressedForTheGameAnswersNothingAndATappedNoIsKept() {
        // What the first touch does on a device: no button keeps the focus.
        InstrumentationRegistry.getInstrumentation().setInTouchMode(true);
        game.xboxRumbleQuestion.ask(pad);
        idle(3100);
        pressOn(choice(DialogInterface.BUTTON_POSITIVE));
        pressOn(choice(DialogInterface.BUTTON_NEGATIVE));
        idle(0);
        assertEquals(Answer.UNASKED, WiredXboxRumble.answer(app, pad));
        assertNotNull("still open", game.streamMenu);
        assertFalse(choice(DialogInterface.BUTTON_POSITIVE).isEnabled());
        assertFalse(choice(DialogInterface.BUTTON_NEGATIVE).isEnabled());
        idle(1500);
        assertTrue(choice(DialogInterface.BUTTON_POSITIVE).isEnabled());
        assertFalse(choice(DialogInterface.BUTTON_NEGATIVE).isFocused());
        choice(DialogInterface.BUTTON_NEGATIVE).performClick();
        idle(1000);
        assertEquals(Answer.NO, WiredXboxRumble.answer(app, pad));
        assertEquals(0, answers);
    }

    private void key(int action, int key) {
        game.streamMenu.dispatchKeyEvent(new KeyEvent(action, key));
    }

    /** The question is on the screen; its buttons take the focus here as they do for a pad. */
    private void shown() {
        game.xboxRumbleQuestion.ask(pad);
        idle(3100);
        choice(DialogInterface.BUTTON_POSITIVE).setFocusableInTouchMode(true);
        choice(DialogInterface.BUTTON_NEGATIVE).setFocusableInTouchMode(true);
    }

    private void assertStillOpen() {
        idle(0);
        assertEquals(Answer.UNASKED, WiredXboxRumble.answer(app, pad));
        assertNotNull("still open", game.streamMenu);
        assertTrue(game.streamMenu.isShowing());
    }

    @Test
    public void bBackAndAPressedForTheGameNeitherAnswerNorCloseIt() {
        shown();
        for (int key : new int[] {KeyEvent.KEYCODE_BUTTON_B, KeyEvent.KEYCODE_BACK, KeyEvent.KEYCODE_ESCAPE,
                KeyEvent.KEYCODE_BUTTON_A, KeyEvent.KEYCODE_DPAD_CENTER}) {
            key(KeyEvent.ACTION_DOWN, key);
            key(KeyEvent.ACTION_UP, key);
        }
        // What a controller on our own USB driver sends.
        game.steerStreamMenu(KeyEvent.KEYCODE_BUTTON_B);
        game.steerStreamMenu(KeyEvent.KEYCODE_DPAD_CENTER);
        assertStillOpen();
    }

    @Test
    public void whatIsStillHeldForTheGameIsNoAnswerWhenItGoesUp() {
        shown();
        key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_B);
        idle(1500);
        assertTrue(choice(DialogInterface.BUTTON_NEGATIVE).isEnabled());
        key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_B);
        // Held since before the question came: only its end arrives here.
        key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_B);
        assertStillOpen();
    }

    /** Closed without an answer: this stream doesn't ask again, not after its connection stopped either. */
    private void assertClosedForThisStream() {
        idle(1000);
        assertNull("closed", game.streamMenu);
        assertEquals(Answer.UNASKED, WiredXboxRumble.answer(app, pad));
        assertEquals(0, answers);
        game.xboxRumbleQuestion.ask(pad);
        idle(10_000);
        assertNull(game.streamMenu);
        game.xboxRumbleQuestion.stop();
        game.xboxRumbleQuestion.ask(pad);
        idle(10_000);
        assertNull("after the connection stopped", game.streamMenu);
    }

    @Test
    public void aFirstPressMeantForTheGameIsNoAnswer() {
        shown();
        idle(1500);
        assertTrue(choice(DialogInterface.BUTTON_NEGATIVE).isFocused());
        key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_CENTER);
        key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_DPAD_CENTER);
        assertClosedForThisStream();
    }

    @Test
    public void norIsOneOfAControllerOnNightjarsUsbDriver() {
        shown();
        idle(1500);
        game.steerStreamMenu(KeyEvent.KEYCODE_DPAD_CENTER);
        assertClosedForThisStream();
    }

    @Test
    public void bOnlyClosesIt() {
        shown();
        idle(1500);
        key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_B);
        key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_B);
        assertClosedForThisStream();
    }

    @Test
    public void aNoThatWasMovedToIsKept() {
        shown();
        idle(1500);
        choice(DialogInterface.BUTTON_POSITIVE).requestFocus();
        choice(DialogInterface.BUTTON_NEGATIVE).requestFocus();
        key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_CENTER);
        key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_DPAD_CENTER);
        idle(1000);
        assertEquals(Answer.NO, WiredXboxRumble.answer(app, pad));
        new GameXboxRumbleQuestion(game).ask(pad);
        idle(10_000);
        assertNull(game.streamMenu);
    }

    @Test
    public void aTapBesideItNeitherAnswersNorClosesIt() {
        shown();
        idle(1500);
        for (int action : new int[] {MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP, MotionEvent.ACTION_OUTSIDE}) {
            MotionEvent beside = MotionEvent.obtain(1000, 1000, action, -500, -500, 0);
            game.streamMenu.onTouchEvent(beside);
            beside.recycle();
        }
        assertStillOpen();
    }

    @Test
    public void itNamesThePageThatChangesTheAnswerLater() {
        shown();
        TextView text = game.streamMenu.findViewById(android.R.id.message);
        assertTrue(text.getText().toString().endsWith("You can change this later in Controller test."));
    }

    @Test
    public void pictureInPictureGivesTheControllerBackAndTheWayOutTakesItAgain() {
        game.enterPictureInPictureMode(new android.app.PictureInPictureParams.Builder().build());
        game.lifecycle.onConfigurationChanged(game.getResources().getConfiguration());
        assertEquals(true, inPictureInPicture);
        ReflectionHelpers.setField(shadowOf(game), "isInPictureInPictureMode", false);
        game.lifecycle.onConfigurationChanged(game.getResources().getConfiguration());
        assertEquals(false, inPictureInPicture);
    }

    @Test
    public void aDriverThatStartsDuringPictureInPictureKnowsIt() {
        game.enterPictureInPictureMode(new android.app.PictureInPictureParams.Builder().build());
        game.usbDriverServiceConnection.onServiceConnected(null, game.usbDriverBinder);
        assertEquals(true, inPictureInPicture);
    }

    /** Else a game starts before the driver has reported the controller it just took. */
    @Test
    public void theLaunchWaitsForTheDriversControllersInAStreamThatHasTheDriver() {
        assertTrue(game.controllerHandler.usbDriverBound);
    }

    @Test
    public void takenOffTheScreenUnansweredItComesBackWithTheNextStreamOnly() {
        game.xboxRumbleQuestion.ask(pad);
        idle(3100);
        game.streamMenu.dismiss();
        assertClosedForThisStream();
        // The screen a reconnect makes goes on with this stream; the one the player starts is the next.
        anotherStreamScreen(new Intent(game.getIntent()).putExtra("Reconnect", true));
        game.xboxRumbleQuestion.ask(pad);
        idle(10_000);
        assertNull("after a reconnect", game.streamMenu);
        anotherStreamScreen(new Intent(game.getIntent()));
        game.xboxRumbleQuestion.ask(pad);
        idle(3100);
        assertNotNull("the next stream", game.streamMenu);
    }

    private static void anotherStreamScreen(Intent start) {
        Robolectric.buildActivity(Game.class, start).create().destroy();
        idle(0);
    }

    @Test
    public void itWaitsWhileSomethingElseIsOnTheScreen() {
        game.foreground = false;
        game.xboxRumbleQuestion.ask(pad);
        idle(10_000);
        assertNull(game.streamMenu);
        game.foreground = true;
        idle(2100);
        assertNotNull(game.streamMenu);
    }

    @Test
    public void unpluggedMeanwhileThereIsNothingToAsk() {
        game.xboxRumbleQuestion.ask(pad);
        shadowOf((UsbManager) app.getSystemService(Context.USB_SERVICE)).removeUsbDevice(pad);
        idle(10_000);
        assertNull(game.streamMenu);
    }

    @Test
    public void aStreamWithoutRumbleOrControllersDoesNotAsk() {
        game.prefConfig.disableRumble = false;
        game.prefConfig.sendControllers = true;
        assertTrue(game.xboxRumbleQuestion.allowed());
        game.prefConfig.disableRumble = true;
        assertFalse(game.xboxRumbleQuestion.allowed());
        game.prefConfig.disableRumble = false;
        game.prefConfig.sendControllers = false;
        assertFalse(game.xboxRumbleQuestion.allowed());
    }
}
