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
import android.widget.Button;

import androidx.appcompat.app.AlertDialog;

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
import java.util.List;
import java.util.concurrent.TimeUnit;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class, shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class GameXboxRumbleQuestionTest {
    private final Application app = RuntimeEnvironment.getApplication();
    private final UsbDevice pad = UsbPads.xboxOne("/dev/bus/usb/001/041");
    private final List<UsbDevice> answered = new ArrayList<>();
    private ActivityController<Game> screen;
    private Game game;
    private NvConnection real;

    @Before
    public void stream() {
        shadowOf(app).declareComponentUnbindable(new ComponentName(app, UsbDriverService.class));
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
        UsbDriverService service = Robolectric.buildService(UsbDriverService.class).create().get();
        game.usbDriverBinder = service.new UsbDriverBinder() {
            @Override public void rumbleAnswered(UsbDevice device) { answered.add(device); }
        };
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
        assertEquals(1, answered.size());
        idle(10_000);
        assertNull("asked once", game.streamMenu);
    }

    @Test
    public void aButtonPressedForTheGameAnswersNothing() {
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
        pressOn(choice(DialogInterface.BUTTON_NEGATIVE));
        idle(1000);
        assertEquals(Answer.NO, WiredXboxRumble.answer(app, pad));
        assertTrue(answered.isEmpty());
    }

    @Test
    public void closedWithoutAChoiceItComesBackWithTheNextStreamOnly() {
        game.xboxRumbleQuestion.ask(pad);
        idle(3100);
        game.streamMenu.cancel();
        idle(1000);
        assertEquals(Answer.UNASKED, WiredXboxRumble.answer(app, pad));
        game.xboxRumbleQuestion.ask(pad);
        idle(10_000);
        assertNull(game.streamMenu);
        game.xboxRumbleQuestion.stop();
        game.xboxRumbleQuestion.ask(pad);
        idle(3100);
        assertNotNull(game.streamMenu);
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
