/** Which wired Xbox controllers Nightjar runs during a stream so that they vibrate, and how Android gets them back. */
package com.limelight.binding.input.driver;

import android.app.Application;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.hardware.input.InputManager;
import android.hardware.usb.UsbConstants;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbDeviceConnection;
import android.hardware.usb.UsbManager;
import android.os.VibratorManager;
import android.util.SparseArray;
import android.view.InputDevice;

import com.limelight.LimeLog;
import com.limelight.PcViewLifecycleTest;
import com.limelight.R;
import com.limelight.binding.input.ControllerButtonMap;
import com.limelight.nvstream.input.ControllerPacket;
import com.limelight.preferences.PreferenceConfiguration;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ServiceController;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.shadow.api.Shadow;
import org.robolectric.shadows.ShadowInputDevice;
import org.robolectric.shadows.ShadowToast;
import org.robolectric.shadows.ShadowUsbManager;
import org.robolectric.util.ReflectionHelpers;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.TimeUnit;

import static com.limelight.binding.input.driver.UsbPads.endpoint;
import static com.limelight.binding.input.driver.UsbPads.usbInterface;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class,
        shadows = {UsbPads.Connection.class, WiredXboxRumbleTest.Motors.class, WiredXboxRumbleTest.AskedUsb.class,
                WiredXboxRumbleTest.Paddles.class},
        instrumentedPackages = "com.limelight.nvstream.jni")
public class WiredXboxRumbleTest {
    private static final int VENDOR = 0x045e, PRODUCT = 0x02ea, ELITE = 0x0b00;
    private static final String NAME = "/dev/bus/usb/001/021";

    private final Application app = RuntimeEnvironment.getApplication();
    private final UsbPads.Recorder listener = new UsbPads.Recorder();
    private final List<UsbDevice> questions = new ArrayList<>();
    private final PreferenceConfiguration config = new PreferenceConfiguration();
    private ServiceController<UsbDriverService> service;

    /** What Android says about a controller's motors from Android 12 on. */
    @Implements(className = "android.hardware.input.InputDeviceVibratorManager")
    public static class Motors {
        static final Map<Object, int[]> ids = new ConcurrentHashMap<>();
        @org.robolectric.annotation.RealObject private Object real;

        @Implementation protected int[] getVibratorIds() { return ids.get(real); }
    }

    @Implements(UsbManager.class)
    public static class AskedUsb extends ShadowUsbManager {
        static final List<String> asked = new CopyOnWriteArrayList<>();

        @Implementation protected void requestPermission(UsbDevice device, PendingIntent answer) {
            asked.add(device.getDeviceName());
        }
    }

    @Implements(value = com.limelight.nvstream.jni.MoonBridge.class, isInAndroidSdk = false)
    public static class Paddles extends PcViewLifecycleTest.NoNativeMoonBridge {
        @Implementation protected static boolean guessControllerHasPaddles(int vendorId, int productId) {
            return productId == ELITE;
        }
    }

    @Before
    public void setUp() {
        UsbPads.Connection.reset();
        // A controller at rest: its reads end with a packet that says nothing.
        UsbPads.Connection.inputReport = new byte[64];
        Motors.ids.clear();
        AskedUsb.asked.clear();
        config.usbDriver = true;
        android.preference.PreferenceManager.getDefaultSharedPreferences(app).edit()
                .putBoolean("checkbox_usb_driver", true).commit();
    }

    @After
    public void tearDown() throws Exception {
        if (service != null) service.destroy();
        // Unplugged, nobody waits for it any more.
        for (UsbDevice pad : new ArrayList<>(usb().getDeviceList().values())) shadowOf(usb()).removeUsbDevice(pad);
        UsbDriverService.awaitDeviceRelease(xbox(NAME, PRODUCT), 3000);
        UsbPads.await(() -> watched().isEmpty());
    }

    // Which controllers it is about.

    @Test
    public void onlyAControllerAndroidRunsWithoutVibrationIsMeant() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), true);
        assertFalse("Android doesn't list it: the USB driver has it anyway", applies(pad));
        list(5, PRODUCT);
        assertTrue(applies(pad));
        list(6, PRODUCT, 0, 1);
        assertFalse("another entry of it vibrates", applies(pad));
    }

    @Test
    public void theUsbDriversOwnSwitchesDecideFirst() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), true);
        list(5, PRODUCT);
        config.usbDriver = false;
        assertFalse(applies(pad));
        config.usbDriver = true;
        config.bindAllUsb = true;
        assertFalse(applies(pad));
    }

    @Test
    public void aControllerForwardedToThePcByItselfIsNotMeant() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), true);
        list(5, PRODUCT);
        app.getSharedPreferences("usb_forwarding", Context.MODE_PRIVATE).edit()
                .putStringSet("auto", Collections.singleton("045e:02ea")).commit();
        config.usbForwarding = true;
        assertFalse(applies(pad));
        config.usbForwarding = false;
        assertTrue(applies(pad));
    }

    @Test
    public void nothingAControllerCanDoGetsLostWithoutAsking() throws Exception {
        UsbDevice elite = plugIn(xbox(NAME, ELITE), true);
        list(5, ELITE);
        assertFalse("paddles", applies(elite));
        UsbDevice sounds = plugIn(UsbPads.device("/dev/bus/usb/001/022", VENDOR, PRODUCT,
                usbInterface(0, UsbConstants.USB_CLASS_VENDOR_SPEC, 71, 208, endpoint(0x81, 64), endpoint(0x01, 64)),
                usbInterface(1, UsbConstants.USB_CLASS_AUDIO, 1, 0)), true);
        InputDevice shown = list(6, PRODUCT);
        assertFalse("sound", applies(sounds));
        assertTrue("Controller test says how it vibrates all the same", WiredXboxRumble.needsAlwaysUsb(app, usb(), shown, config));
        assertNull(WiredXboxRumble.find(app, usb(), shown, config));
    }

    @Test
    public void aMappedButtonOnlyAndroidReportsKeepsTheControllerWithAndroid() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), true);
        list(5, PRODUCT);
        String key = ControllerButtonMap.deviceKey(VENDOR, PRODUCT, null);
        ControllerButtonMap map = new ControllerButtonMap();
        map.put(android.view.KeyEvent.KEYCODE_BUTTON_A, android.view.KeyEvent.KEYCODE_BUTTON_B);
        map.save(app, key);
        assertTrue("both ways play it alike", applies(pad));
        map.put(android.view.KeyEvent.KEYCODE_BUTTON_C, android.view.KeyEvent.KEYCODE_BUTTON_X);
        map.save(app, key);
        assertFalse(applies(pad));
    }

    // The stream asks once, and takes the controller only after a yes.

    @Test
    public void theStreamAsksAndTakesNothingBeforeTheAnswer() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), true);
        list(5, PRODUCT);
        UsbDriverService.UsbDriverBinder binder = stream();
        assertEquals(Collections.singletonList(pad), questions);
        settle();
        assertEquals(0, UsbPads.Connection.claims.get());

        WiredXboxRumble.remember(app, pad, true);
        binder.rumbleAnswered(pad);
        UsbPads.await(() -> listener.has("added"));
        assertEquals(1, UsbPads.Connection.claims.get());
        assertEquals("asked once", 1, questions.size());
    }

    @Test
    public void aNoIsKept() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), true);
        list(5, PRODUCT);
        WiredXboxRumble.remember(app, pad, false);
        stream();
        settle();
        assertTrue(questions.isEmpty());
        assertEquals(0, UsbPads.Connection.claims.get());
    }

    @Test
    public void outsideAStreamAYesTakesNothing() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), true);
        list(5, PRODUCT);
        WiredXboxRumble.remember(app, pad, true);
        bind().start();
        settle();
        assertEquals("Controller test shows it as Android has it", 0, UsbPads.Connection.claims.get());
    }

    @Test
    public void aRefusedAccessLeavesItWithAndroidAndSaysSoOnce() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), false);
        list(5, PRODUCT);
        WiredXboxRumble.remember(app, pad, true);
        UsbDriverService.UsbDriverBinder binder = stream();
        assertEquals(Collections.singletonList(NAME), AskedUsb.asked);
        app.sendBroadcast(new Intent("com.limelight.USB_PERMISSION").putExtra(UsbManager.EXTRA_DEVICE, pad)
                .putExtra(UsbManager.EXTRA_PERMISSION_GRANTED, false));
        settle();
        assertEquals(app.getString(R.string.wired_xbox_rumble_denied), ShadowToast.getTextOfLatestToast());
        binder.rumbleAnswered(pad);
        settle();
        assertEquals("not asked again in this stream", 1, AskedUsb.asked.size());
        assertEquals(0, UsbPads.Connection.claims.get());
    }

    // Android gets it back.

    @Test
    public void theEndOfTheStreamGivesItBackAndWaitsUntilAndroidHasIt() throws Exception {
        UsbDevice pad = taken();
        assertTrue(WiredXboxReturn.isHeld(app, pad));
        endStream();
        UsbPads.await(() -> UsbPads.Connection.closes.get() == 1);
        assertEquals(1, UsbPads.Connection.releases.get());
        assertFalse(UsbPads.Connection.closedDuringRead);
        settle();
        assertTrue("not seen back yet", WiredXboxReturn.isHeld(app, pad));
        list(9, PRODUCT);
        UsbPads.await(() -> !WiredXboxReturn.isHeld(app, pad));
        assertEquals("nothing done by hand", 1, UsbPads.Connection.claims.get());
        assertEquals(WiredXboxRumble.Answer.YES, WiredXboxRumble.answer(app, pad));
        assertTrue(LimeLog.getRedactedLog().contains("Android runs wired Xbox controller 045e:02ea again"));
    }

    @Test
    public void theNextStreamTakesItEvenBeforeAndroidListsItAndGivesItBackToo() throws Exception {
        UsbDevice pad = taken();
        endStream();
        UsbPads.await(() -> UsbPads.Connection.closes.get() == 1);
        stream();
        UsbPads.await(() -> listener.count("added") == 2);
        assertTrue(questions.isEmpty());
        // Longer than the first stream's look takes to notice that the controller is in use again.
        Thread.sleep(500);
        assertTrue(WiredXboxReturn.isHeld(app, pad));
        endStream();
        UsbPads.await(() -> UsbPads.Connection.closes.get() == 2);
        list(9, PRODUCT);
        UsbPads.await(() -> !WiredXboxReturn.isHeld(app, pad));
    }

    @Test
    public void aControllerThatCannotStartGoesBackAsWell() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), true);
        list(5, PRODUCT);
        WiredXboxRumble.remember(app, pad, true);
        UsbPads.Connection.failClaims();
        stream();
        UsbPads.await(() -> listener.has("start failed") && !WiredXboxReturn.isHeld(app, pad));
        assertFalse(UsbDriverService.isRunning(pad));
    }

    @Test
    public void aControllerAndroidDoesNotTakeBackIsLetGoOfOnceMore() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), true);
        WiredXboxRumble.remember(app, pad, true);
        WiredXboxReturn.taken(app, pad);
        WiredXboxReturn.watch(app, pad, 200);
        UsbPads.await(() -> UsbPads.Connection.releases.get() == 1);
        list(9, PRODUCT);
        UsbPads.await(() -> !WiredXboxReturn.isHeld(app, pad));
        settle();
        assertEquals(1, UsbPads.Connection.claims.get());
        assertEquals(1, UsbPads.Connection.closes.get());
        assertEquals(WiredXboxRumble.Answer.YES, WiredXboxRumble.answer(app, pad));
        assertNull(ShadowToast.getLatestToast());
    }

    @Test
    public void aControllerThatNeverComesBackIsSaidSoAndLeftToAndroid() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), true);
        WiredXboxRumble.remember(app, pad, true);
        WiredXboxReturn.taken(app, pad);
        WiredXboxReturn.watch(app, pad, 200);
        UsbPads.await(() -> WiredXboxRumble.answer(app, pad) == WiredXboxRumble.Answer.NO);
        assertEquals(app.getString(R.string.wired_xbox_rumble_not_returned), ShadowToast.getTextOfLatestToast());
    }

    @Test
    public void unpluggedThereIsNothingToWaitForOrToSay() throws Exception {
        UsbDevice pad = taken();
        shadowOf(usb()).removeUsbDevice(pad);
        app.sendBroadcast(new Intent(UsbManager.ACTION_USB_DEVICE_DETACHED).putExtra(UsbManager.EXTRA_DEVICE, pad));
        UsbPads.await(() -> !WiredXboxReturn.isHeld(app, pad));
        assertEquals(WiredXboxRumble.Answer.YES, WiredXboxRumble.answer(app, pad));
        assertNull(ShadowToast.getLatestToast());
    }

    /** The kernel frees a killed app's controller without giving it to Android's driver. */
    @Test
    public void aNightjarThatWasKilledGivesItBackWhenItOpens() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), true);
        UsbDevice other = plugIn(xbox("/dev/bus/usb/001/023", PRODUCT), true);
        WiredXboxReturn.taken(app, pad);
        WiredXboxReturn.lookAfter(app, other);
        assertFalse("not a controller Nightjar ran", watched().contains(other.getDeviceName()));
        WiredXboxReturn.lookAfter(app, pad);
        assertTrue(watched().contains(NAME));
        list(9, PRODUCT);
        UsbPads.await(() -> !WiredXboxReturn.isHeld(app, pad));
    }

    // Share, which Android's own driver reports for these models.

    @Test
    public void shareIsReadWhereTheModelHasIt() {
        assertEquals(ControllerPacket.MISC_FLAG, share(0x0b12, 48, 26));
        assertEquals("a model without Share", 0, share(PRODUCT, 48, 26));
        assertEquals("too short to hold it", 0, share(0x0b12, 20, 20));
    }

    private int share(int product, int length, int fromEnd) {
        XboxOneController pad = new XboxOneController(xbox("/dev/bus/usb/001/030", product),
                Shadow.newInstanceOf(UsbDeviceConnection.class), 3, listener);
        byte[] report = new byte[length];
        report[0] = 0x20;
        assertTrue(pad.handleRead(ByteBuffer.wrap(report).order(ByteOrder.LITTLE_ENDIAN)));
        assertEquals(0, pad.buttonFlags & ControllerPacket.MISC_FLAG);
        report[0] = 0x20;
        // Only its own bit, and not where the report's first bytes are.
        if (length - fromEnd > 0) report[length - fromEnd] = 0x01;
        pad.handleRead(ByteBuffer.wrap(report).order(ByteOrder.LITTLE_ENDIAN));
        return pad.buttonFlags & ControllerPacket.MISC_FLAG;
    }

    private boolean applies(UsbDevice pad) {
        return WiredXboxRumble.applies(app, pad, config);
    }

    private UsbManager usb() {
        return (UsbManager) app.getSystemService(Context.USB_SERVICE);
    }

    private static UsbDevice xbox(String name, int product) {
        return UsbPads.device(name, VENDOR, product, usbInterface(0, UsbConstants.USB_CLASS_VENDOR_SPEC, 71, 208,
                endpoint(0x81, 64), endpoint(0x01, 64)));
    }

    private UsbDevice plugIn(UsbDevice pad, boolean allowed) {
        shadowOf(usb()).addOrUpdateUsbDevice(pad, allowed);
        return pad;
    }

    /** Android's own entry for the controller, with these motors. */
    private InputDevice list(int id, int product, int... motors) throws Exception {
        InputDevice input = ShadowInputDevice.makeInputDeviceNamed("Microsoft X-Box One pad");
        ReflectionHelpers.setField(input, "mId", id);
        ReflectionHelpers.setField(input, "mVendorId", VENDOR);
        ReflectionHelpers.setField(input, "mProductId", product);
        ReflectionHelpers.setField(input, "mSources", InputDevice.SOURCE_GAMEPAD);
        ReflectionHelpers.setField(input, "mMotionRanges", new ArrayList<InputDevice.MotionRange>());
        VibratorManager manager = (VibratorManager) Shadow.newInstanceOf(
                Class.forName("android.hardware.input.InputDeviceVibratorManager"));
        Motors.ids.put(manager, motors);
        ReflectionHelpers.setField(input, "mVibratorManager", manager);
        shadowOf((InputManager) app.getSystemService(Context.INPUT_SERVICE)).addInputDevice(input);
        return input;
    }

    private void unlist(int id) {
        ReflectionHelpers.<SparseArray<InputDevice>>getField(app.getSystemService(Context.INPUT_SERVICE), "mInputDevices").remove(id);
    }

    private UsbDriverService.UsbDriverBinder bind() {
        service = Robolectric.buildService(UsbDriverService.class).create();
        UsbDriverService.UsbDriverBinder binder = (UsbDriverService.UsbDriverBinder) service.get().onBind(new Intent());
        binder.setListener(listener);
        return binder;
    }

    private UsbDriverService.UsbDriverBinder stream() {
        UsbDriverService.UsbDriverBinder binder = bind();
        binder.takeForRumble(questions::add);
        binder.start();
        return binder;
    }

    private void endStream() {
        service.destroy();
        service = null;
    }

    /** A stream that runs the controller; Android no longer lists it. */
    private UsbDevice taken() throws Exception {
        UsbDevice pad = plugIn(xbox(NAME, PRODUCT), true);
        list(5, PRODUCT);
        WiredXboxRumble.remember(app, pad, true);
        stream();
        unlist(5);
        UsbPads.await(() -> listener.has("added"));
        assertTrue(UsbDriverService.isRunning(pad));
        return pad;
    }

    private static Set<String> watched() {
        return ReflectionHelpers.getStaticField(WiredXboxReturn.class, "watched");
    }

    private static void settle() throws Exception {
        org.robolectric.shadows.ShadowLooper.idleMainLooper(1500, TimeUnit.MILLISECONDS);
        Thread.sleep(100);
        org.robolectric.shadows.ShadowLooper.idleMainLooper();
    }
}
