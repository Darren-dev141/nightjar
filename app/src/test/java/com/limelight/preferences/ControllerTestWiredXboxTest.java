/** What Controller test says about a wired Xbox controller Android can't make vibrate, and where the answer changes. */
package com.limelight.preferences;

import android.app.Application;
import android.content.ComponentName;
import android.content.Context;
import android.hardware.input.InputManager;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbManager;
import android.os.Looper;
import android.preference.PreferenceManager;
import android.view.InputDevice;
import android.view.View;
import android.view.ViewGroup;
import android.widget.TextView;

import com.limelight.PcViewLifecycleTest;
import com.limelight.R;
import com.limelight.binding.input.ControllerButtonMap;
import com.limelight.binding.input.driver.UsbPads;
import com.limelight.binding.input.driver.WiredXboxRumble;
import com.limelight.binding.input.haptics.RumbleUsbPermissionTest;

import org.junit.After;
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

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.robolectric.Shadows.shadowOf;
import static org.robolectric.util.ReflectionHelpers.ClassParameter.from;

// Android 10: a controller there has one vibrator or none, and says so itself.
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class, shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class ControllerTestWiredXboxTest {
    private final Application app = RuntimeEnvironment.getApplication();
    private final UsbDevice pad = UsbPads.xboxOne("/dev/bus/usb/001/031");
    private ActivityController<ControllerTestActivity> screen;

    @After
    public void close() {
        if (screen != null) screen.destroy();
        PreferenceManager.getDefaultSharedPreferences(app).edit().clear().commit();
    }

    private void open(boolean alwaysUsb) {
        open(alwaysUsb, true);
    }

    private void open(boolean alwaysUsb, boolean allowed) {
        shadowOf(app).declareComponentUnbindable(
                new ComponentName("com.nvidia.blakepairing", "com.nvidia.blakepairing.AccessoryService"));
        PreferenceManager.getDefaultSharedPreferences(app).edit()
                .putBoolean("checkbox_usb_driver", true).putBoolean("checkbox_usb_bind_all", alwaysUsb).commit();
        shadowOf((UsbManager) app.getSystemService(Context.USB_SERVICE)).addOrUpdateUsbDevice(pad, allowed);
        InputDevice input = ShadowInputDevice.makeInputDeviceNamed("Microsoft X-Box One pad");
        ReflectionHelpers.setField(input, "mId", 7);
        ReflectionHelpers.setField(input, "mVendorId", pad.getVendorId());
        ReflectionHelpers.setField(input, "mProductId", pad.getProductId());
        ReflectionHelpers.setField(input, "mSources", InputDevice.SOURCE_GAMEPAD);
        ReflectionHelpers.setField(input, "mMotionRanges", new ArrayList<InputDevice.MotionRange>());
        shadowOf((InputManager) app.getSystemService(Context.INPUT_SERVICE)).addInputDevice(input);
        screen = Robolectric.buildActivity(ControllerTestActivity.class).create().start().resume();
        ReflectionHelpers.callInstanceMethod(screen.get(), "select", from(InputDevice.class, input));
        shadowOf(Looper.getMainLooper()).idle();
    }

    private View chip(int label) {
        ViewGroup actions = screen.get().findViewById(R.id.controller_test_rumble_actions);
        for (int i = 0; i < actions.getChildCount(); i++) {
            if (app.getString(label).contentEquals(((TextView) actions.getChildAt(i)).getText())) return actions.getChildAt(i);
        }
        return null;
    }

    private void assertNote(String text) {
        assertEquals(text, ((TextView) screen.get().findViewById(R.id.controller_test_rumble_note)).getText().toString());
    }

    @Test
    public void theAnswerCanBeGivenAndChangedHere() {
        open(false);
        assertNote(app.getString(R.string.wired_xbox_rumble_note_off));
        chip(R.string.wired_xbox_rumble_yes).performClick();
        assertEquals(WiredXboxRumble.Answer.YES, WiredXboxRumble.answer(app, pad));
        assertNote(app.getString(R.string.wired_xbox_rumble_note_on));
        assertNull(chip(R.string.wired_xbox_rumble_yes));
        chip(R.string.wired_xbox_rumble_no).performClick();
        assertEquals(WiredXboxRumble.Answer.NO, WiredXboxRumble.answer(app, pad));
        assertNote(app.getString(R.string.wired_xbox_rumble_note_off));
    }

    /** The way back after a refusal in a stream, whose text names this page. */
    @Test
    @Config(shadows = {PcViewLifecycleTest.NoNativeMoonBridge.class, RumbleUsbPermissionTest.AskedUsb.class})
    public void aYesWithoutUsbAccessAsksForItHere() {
        RumbleUsbPermissionTest.AskedUsb.asked.clear();
        WiredXboxRumble.remember(app, pad, false);
        open(false, false);
        assertEquals(0, RumbleUsbPermissionTest.AskedUsb.asked.size());
        chip(R.string.wired_xbox_rumble_yes).performClick();
        assertEquals(1, RumbleUsbPermissionTest.AskedUsb.asked.size());
        chip(R.string.wired_xbox_rumble_no).performClick();
        assertEquals("taking it back asks nothing", 1, RumbleUsbPermissionTest.AskedUsb.asked.size());
    }

    @Test
    public void aControllerThatWouldLoseSomethingIsPointedToTheUsbDriver() {
        ControllerButtonMap map = new ControllerButtonMap();
        map.put(android.view.KeyEvent.KEYCODE_BUTTON_C, android.view.KeyEvent.KEYCODE_BUTTON_X);
        map.save(app, ControllerButtonMap.deviceKey(pad.getVendorId(), pad.getProductId(), null));
        open(false);
        assertNull(chip(R.string.wired_xbox_rumble_yes));
        assertNote(app.getString(R.string.wired_xbox_rumble_note_always, app.getString(R.string.title_checkbox_usb_bind_all)));
    }

    @Test
    public void withTheUsbDriverAlwaysOnThereIsNothingToOffer() {
        open(true);
        assertNull(chip(R.string.wired_xbox_rumble_yes));
        assertNote(app.getString(R.string.controller_test_not_available));
        assertNotNull(screen.get());
    }
}
