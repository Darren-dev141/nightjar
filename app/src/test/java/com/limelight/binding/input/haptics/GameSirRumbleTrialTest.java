/**
 * nightjar#320: a GameSir controller Nightjar doesn't know gets no command until its owner presses the button in Controller
 * test, rumbles in streams only after a yes, and always ends with a stop. The fake is the Legion G9 Wuji its owner described.
 */
package com.limelight.binding.input.haptics;

import static com.limelight.binding.input.haptics.GameSirHidRumbleSinkTest.endpoint;
import static com.limelight.binding.input.haptics.GameSirHidRumbleSinkTest.usbDevice;
import static com.limelight.binding.input.haptics.GameSirHidRumbleSinkTest.usbInterface;
import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;
import static org.robolectric.util.ReflectionHelpers.ClassParameter.from;

import android.app.Application;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.DialogInterface;
import android.content.Intent;
import android.hardware.input.InputManager;
import android.hardware.usb.UsbConstants;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbManager;
import android.os.Looper;
import android.util.SparseArray;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.TextView;

import androidx.appcompat.app.AlertDialog;
import androidx.test.platform.app.InstrumentationRegistry;

import com.limelight.LimeLog;
import com.limelight.PcViewLifecycleTest;
import com.limelight.R;
import com.limelight.binding.input.ControllerHandler;
import com.limelight.binding.input.driver.AbstractController;
import com.limelight.binding.input.haptics.GameSirHidRumbleSinkTest.FakeUsbConnectionShadow;
import com.limelight.nvstream.NvConnection;
import com.limelight.nvstream.StreamConfiguration;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.input.ControllerPacket;
import com.limelight.preferences.ControllerTestActivity;
import com.limelight.preferences.PreferenceConfiguration;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowDialog;
import org.robolectric.shadows.ShadowInputDevice;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.TimeUnit;
import java.util.function.BooleanSupplier;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class, instrumentedPackages = "com.limelight.nvstream.jni",
        shadows = {FakeUsbConnectionShadow.class, RumbleUsbPermissionTest.AskedUsb.class,
                PcViewLifecycleTest.NoNativeMoonBridge.class})
public class GameSirRumbleTrialTest {
    private static final int WUJI = 0x1161;
    /** The try-out's half second. */
    private static final byte[] WEAK = {4, 0x60, 1, 0x60, 1, 0, 0, 0, 0};
    /** A game's rumble at 38 %, on a model that is sent 100 at most. */
    private static final byte[] GAME = {4, 38, 1, 38, 1, 0, 0, 0, 0};
    private static final byte[] STOP = {4, 0, 0, 0, 0, 0, 0, 0, 0};

    // Interface 1 as the owner read it: vendor page 0xFF7A, 64 bytes in and out, no report ID.
    private static final byte[] VENDOR = bytes(
            0x06, 0x7A, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x09, 0x02, 0xA1, 0x00, 0x09, 0x03, 0x15, 0x00, 0x25, 0xFF, 0x75, 0x08,
            0x95, 0x40, 0x81, 0x02, 0x09, 0x05, 0x15, 0x00, 0x25, 0xFF, 0x75, 0x08, 0x95, 0x40, 0x91, 0x02, 0xC0, 0xC0);
    // The start of interface 0: a gamepad with report ID 1.
    private static final byte[] GAMEPAD = bytes(
            0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x01, 0x75, 0x08, 0x95, 0x04, 0x81, 0x02, 0xC0);

    /** The report's log goes on through every test in this process. */
    private String logStart;
    private Application app;
    private UsbManager usb;
    private ActivityController<ControllerTestActivity> screen;

    @Before
    public void setUp() {
        FakeUsbConnectionShadow.reset();
        logStart = "Controller rumble: test " + System.nanoTime();
        LimeLog.info(logStart);
        // As Android does while its own HID driver holds the interface.
        FakeUsbConnectionShadow.requireClaimForDescriptor.set(true);
        FakeUsbConnectionShadow.descriptorsByInterface.put(0, GAMEPAD);
        FakeUsbConnectionShadow.descriptorsByInterface.put(1, VENDOR);
        RumbleUsbPermissionTest.AskedUsb.asked.clear();
        RumbleUsbPermission.resetForTests();
        app = RuntimeEnvironment.getApplication();
        // No Shield accessory service here, as on every other device. Undeclared, the fake would connect it with no binder.
        shadowOf(app).declareComponentUnbindable(new ComponentName("com.nvidia.blakepairing", "com.nvidia.blakepairing.AccessoryService"));
        usb = (UsbManager) app.getSystemService(Context.USB_SERVICE);
    }

    @After
    public void tearDown() {
        if (screen != null) screen.destroy();
        InstrumentationRegistry.getInstrumentation().setInTouchMode(true);
        RumbleUsbPermission.resetForTests();
        FakeUsbConnectionShadow.reset();
    }

    @Test
    public void aModelWithoutAPublishedCommandGetsTheNineByteForm() {
        assertArrayEquals(bytes(4, 0x60, 1, 0x60, 1, 0, 0, 0, 0),
                GameSirHidRumbleSink.buildTimedReport((short) 0x6000, (short) 0x6000, 0xFF));
        assertArrayEquals(bytes(4, 0xFF, 1, 0, 0, 0, 0, 0, 0),
                GameSirHidRumbleSink.buildTimedReport((short) 0xFFFF, (short) 0, 0xFF));
        assertArrayEquals(bytes(4, 0, 0, 0x80, 1, 0, 0, 0, 0),
                GameSirHidRumbleSink.buildTimedReport((short) 0, (short) 0x8000, 0xFF));
        assertArrayEquals(STOP, GameSirHidRumbleSink.buildTimedReport((short) 0, (short) 0, 0xFF));
    }

    // Nobody published what a strength above 100 does on these: scaled into 0 to 100, so light and strong stay different.
    @Test
    public void onlyModelsWithAPublishedRangeAreSentMoreThan100() throws Exception {
        assertEquals(255, GameSirHidRumbleSink.maxStrength(0x1134));
        assertEquals(255, GameSirHidRumbleSink.maxStrength(0x1136));
        for (int model : new int[] {0x100F, WUJI, 0x1234}) assertEquals(100, GameSirHidRumbleSink.maxStrength(model));
        int before = 0;
        for (int level = 0; level <= 0xFF; level++) {
            byte[] sent = GameSirHidRumbleSink.buildTimedReport((short) (level << 8), (short) (level << 8), 100);
            assertTrue("never weaker for more", sent[1] >= before && sent[1] <= 100 && sent[3] == sent[1]);
            assertEquals("a light rumble is not lost", level != 0, sent[1] != 0);
            before = sent[1];
        }
        assertEquals(100, before);

        GameSirHidRumbleSink sink = GameSirHidRumbleSink.openTried(usb, plugIn(pad(0x3537, 0x100F), true));
        assertNotNull(sink);
        sink.rumble((short) 0xFFFF, (short) 0x4000);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        assertArrayEquals(bytes(4, 100, 1, 26, 1, 0, 0, 0, 0), FakeUsbConnectionShadow.bulkOutputs.get(0));
        sink.stop();
        assertEndedWithStop();

        // The try-out itself: 96 where the range is 255 or unknown, 38 where it is known to end at 100.
        for (int model : new int[] {0x1134, 0x1136, WUJI, 0x100F}) {
            short level = GameSirHidRumbleSink.tryLevel(model);
            assertEquals(model == 0x100F ? 38 : 96,
                    GameSirHidRumbleSink.buildTimedReport(level, level, GameSirHidRumbleSink.maxStrength(model))[1]);
        }
    }

    // The bytes its owner recorded and felt (NOTICE: tb322fc-linux), without hidraw's leading report number 0.
    @Test
    public void theLegionG92026GetsItsPublishedSixBytes() throws Exception {
        assertArrayEquals(bytes(4, 0x60, 1, 0, 0, 0x65), GameSirHidRumbleSink.buildSummedReport((short) 0x6000, (short) 0));
        assertArrayEquals(bytes(4, 0, 0, 0x60, 1, 0x65), GameSirHidRumbleSink.buildSummedReport((short) 0, (short) 0x6000));
        assertArrayEquals(bytes(4, 0xFF, 1, 0xFF, 1, 4), GameSirHidRumbleSink.buildSummedReport((short) 0xFFFF, (short) 0xFFFF));

        GameSirHidRumbleSink sink = GameSirHidRumbleSink.openTried(usb, plugIn(pad(0x3537, 0x1136), true));
        assertNotNull(sink);
        sink.rumble((short) 0x6000, (short) 0x6000);
        await(() -> FakeUsbConnectionShadow.bulkOutputs.size() >= 2);
        for (byte[] sent : FakeUsbConnectionShadow.bulkOutputs) assertArrayEquals(bytes(4, 0x60, 1, 0x60, 1, 0xC6), sent);
        sink.stop();
        assertArrayEquals(bytes(4, 0, 0, 0, 0, 4), last());
        assertFalse("not without the button either", GameSirRumbleChoice.supports(app, 0x3537, 0x1136));
    }

    @Test
    public void onlyAnUnknownGameSirControllerWithASecondWritableInterfaceCanBeTried() {
        assertTrue(GameSirHidRumbleSink.mayTry(pad(0x3537, WUJI)));
        assertFalse("another vendor", GameSirHidRumbleSink.mayTry(pad(0x2F24, WUJI)));
        assertFalse("known already", GameSirHidRumbleSink.mayTry(pad(0x3537, 0x0112)));
        assertFalse("only the gamepad", GameSirHidRumbleSink.mayTry(usbDevice("/dev/bus/usb/001/003", 0x3537, WUJI,
                usbInterface(0, UsbConstants.USB_CLASS_HID, endpoint(0x81, 64), endpoint(0x01, 64)))));
        assertFalse("nothing to write to", GameSirHidRumbleSink.mayTry(usbDevice("/dev/bus/usb/001/004", 0x3537, WUJI,
                usbInterface(0, UsbConstants.USB_CLASS_HID, endpoint(0x81, 64), endpoint(0x01, 64)),
                usbInterface(1, UsbConstants.USB_CLASS_HID, endpoint(0x82, 64)))));
        assertFalse(GameSirHidRumbleSink.mayTry(null));
    }

    @Test
    public void otherVendorsOtherPagesAndRefusedAccessGetNothing() {
        assertNull(GameSirHidRumbleSink.openTried(usb, plugIn(pad(0x2F24, WUJI), true)));
        assertNull(GameSirHidRumbleSink.openTried(usb, plugIn(pad(0x3537, WUJI), false)));
        assertTrue(FakeUsbConnectionShadow.claimedInterfaces.isEmpty());
        assertEquals("not even opened", 0, FakeUsbConnectionShadow.closes.get());

        byte[] otherPage = VENDOR.clone();
        otherPage[1] = (byte) 0xF0;
        byte[] numbered = bytes(0x06, 0x7A, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x04, 0x09, 0x02, 0x75, 0x08, 0x95, 0x3F,
                0x91, 0x02, 0xC0);
        byte[] inputOnly = bytes(0x06, 0x7A, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x09, 0x02, 0x75, 0x08, 0x95, 0x40, 0x81, 0x02, 0xC0);
        UsbDevice wuji = plugIn(pad(0x3537, WUJI), true);
        int closed = 0;
        for (byte[] descriptor : Arrays.asList(otherPage, numbered, inputOnly, GAMEPAD)) {
            FakeUsbConnectionShadow.descriptorsByInterface.put(1, descriptor);
            assertNull(GameSirHidRumbleSink.openTried(usb, wuji));
            assertEquals(++closed, FakeUsbConnectionShadow.closes.get());
        }
        assertFalse("never the gamepad's interface", FakeUsbConnectionShadow.claimedInterfaces.contains(0));
        assertTrue(FakeUsbConnectionShadow.currentlyClaimed.isEmpty());
        assertTrue(FakeUsbConnectionShadow.attempts.isEmpty());
        assertTrue(FakeUsbConnectionShadow.setReports.isEmpty());
    }

    // A command lasts 250 ms: what a crash leaves behind ends by itself, and a game's long rumble needs it again and again.
    @Test
    public void longRumbleIsRenewedAndEndsWithAStop() throws Exception {
        GameSirHidRumbleSink sink = GameSirHidRumbleSink.openTried(usb, plugIn(pad(0x3537, WUJI), true));
        assertNotNull(sink);
        assertEquals(Collections.singletonList(1), FakeUsbConnectionShadow.claimedInterfaces);
        assertTrue("opening it sends nothing", FakeUsbConnectionShadow.attempts.isEmpty());
        sink.rumble((short) 0x6000, (short) 0x6000);
        await(() -> FakeUsbConnectionShadow.bulkOutputs.size() >= 4);
        for (byte[] sent : FakeUsbConnectionShadow.bulkOutputs) assertArrayEquals(GAME, sent);
        sink.stop();
        assertEndedWithStop();
    }

    @Test
    public void aStreamLeavesAnUntriedControllerAloneAndRumblesAFeltOne() throws Exception {
        plugIn(pad(0x3537, WUJI), true);
        List<UsbRumbleSink> registered = new CopyOnWriteArrayList<>();
        NvConnection conn = new NvConnection(null, new ComputerDetails.AddressTuple("127.0.0.1", 47989), 47984,
                "test", new StreamConfiguration.Builder().build(), null, null);
        ControllerHandler handler = new ControllerHandler(
                Robolectric.buildActivity(android.app.Activity.class).create().get(), conn, null, new PreferenceConfiguration()) {
            @Override public short findUniqueInputSlotForUsb(int vendorId, int productId) {
                return 0;
            }
            @Override public void registerCompanionRumbleSink(short controllerNumber, UsbRumbleSink sink) {
                registered.add(sink);
            }
        };
        UsbRumbleCompanion companion = new UsbRumbleCompanion(app, handler, d -> false);
        try {
            companion.start();
            companion.askForAccess();
            ReflectionHelpers.<ExecutorService>getField(companion, "ioExecutor").submit(() -> { }).get(5, TimeUnit.SECONDS);
            assertTrue(registered.isEmpty());
            assertTrue(FakeUsbConnectionShadow.claimedInterfaces.isEmpty());

            GameSirRumbleChoice.setFelt(app, 0x3537, WUJI, true);
            companion.refresh();
            await(() -> !registered.isEmpty());
            registered.get(0).rumble((short) 0x6000, (short) 0x6000);
            await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
            assertArrayEquals(GAME, FakeUsbConnectionShadow.bulkOutputs.get(0));
        } finally {
            companion.stop();
            handler.destroy();
        }
        await(() -> FakeUsbConnectionShadow.closes.get() == 1);
        assertEndedWithStop();
    }

    @Test
    public void nightjarsPagesAskForAccessOnlyAfterAYes() {
        plugIn(pad(0x3537, WUJI), false);
        new RumbleUsbPermission(app).resume();
        assertEquals(Collections.emptyList(), RumbleUsbPermissionTest.AskedUsb.asked);
        GameSirRumbleChoice.setFelt(app, 0x3537, WUJI, true);
        new RumbleUsbPermission(app).resume();
        assertEquals(1, RumbleUsbPermissionTest.AskedUsb.asked.size());
    }

    @Test
    public void aYesTurnsRumbleOnUntilItIsTakenBack() throws Exception {
        plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        idleFor(2000);
        assertTrue("nothing before the press", FakeUsbConnectionShadow.claimedInterfaces.isEmpty());
        assertNote(R.string.controller_test_rumble_try_note);

        press(R.string.controller_test_rumble_try);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        assertArrayEquals(WEAK, FakeUsbConnectionShadow.bulkOutputs.get(0));
        assertNull("it asks after the vibration, not during it", ShadowDialog.getLatestDialog());
        press(R.string.controller_test_rumble_try);
        idleFor(500);
        await(() -> Arrays.equals(STOP, last()));
        assertFalse("not before the answer", GameSirRumbleChoice.supports(app, 0x3537, WUJI));
        answer(DialogInterface.BUTTON_POSITIVE);

        assertTrue(GameSirRumbleChoice.supports(app, 0x3537, WUJI));
        assertFalse("this model only", GameSirRumbleChoice.supports(app, 0x3537, 0x1136));
        assertNotNull(chip(R.string.controller_test_rumble_strong));
        assertNull(chip(R.string.controller_test_rumble_try));
        assertEquals("one connection for the trial and after it", Collections.singletonList(1),
                FakeUsbConnectionShadow.claimedInterfaces);
        assertEquals(0, FakeUsbConnectionShadow.closes.get());

        press(R.string.controller_test_rumble_forget);
        await(() -> FakeUsbConnectionShadow.closes.get() == 1);
        assertEndedWithStop();
        assertFalse(GameSirRumbleChoice.supports(app, 0x3537, WUJI));
        assertNotNull(chip(R.string.controller_test_rumble_try));
        assertNull(chip(R.string.controller_test_rumble_strong));
    }

    @Test
    public void aNoAndNoAnswerKeepNothing() throws Exception {
        plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        for (int round = 1; round <= 2; round++) {
            int closed = round;
            press(R.string.controller_test_rumble_try);
            await(() -> FakeUsbConnectionShadow.claimedInterfaces.size() == closed && Arrays.equals(WEAK, last()));
            idleFor(500);
            if (round == 1) {
                answer(DialogInterface.BUTTON_NEGATIVE);
            } else {
                ShadowDialog.getLatestDialog().cancel();
                idleFor(0);
            }
            await(() -> FakeUsbConnectionShadow.closes.get() == closed);
            assertEndedWithStop();
            assertFalse(GameSirRumbleChoice.supports(app, 0x3537, WUJI));
            assertNote(R.string.controller_test_rumble_try_not_felt);
        }
    }

    @Test
    public void refusedAccessSendsNothingAndGivenAccessGoesOnWhenThePageIsBack() throws Exception {
        UsbDevice wuji = plugIn(pad(0x3537, WUJI), false);
        open(0x3537, WUJI);
        assertEquals("the page itself asks nothing", Collections.emptyList(), RumbleUsbPermissionTest.AskedUsb.asked);
        press(R.string.controller_test_rumble_try);
        assertEquals(1, RumbleUsbPermissionTest.AskedUsb.asked.size());
        screen.pause();
        usbEvent("com.limelight.CONTROLLER_TEST_RUMBLE_USB_PERMISSION", wuji);
        screen.resume();
        idleFor(1000);
        assertTrue(FakeUsbConnectionShadow.claimedInterfaces.isEmpty());
        assertTrue(FakeUsbConnectionShadow.attempts.isEmpty());
        assertNote(R.string.controller_test_rumble_try_refused);

        press(R.string.controller_test_rumble_try);
        screen.pause();
        plugIn(wuji, true);
        usbEvent("com.limelight.CONTROLLER_TEST_RUMBLE_USB_PERMISSION", wuji);
        idleFor(1000);
        assertTrue("not while Android's question covers the page", FakeUsbConnectionShadow.attempts.isEmpty());
        screen.resume();
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        assertArrayEquals(WEAK, FakeUsbConnectionShadow.bulkOutputs.get(0));
    }

    @Test
    public void leavingThePageInTheMiddleStopsTheMotorsAndAsksNothing() throws Exception {
        plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        press(R.string.controller_test_rumble_try);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        screen.pause();
        await(() -> FakeUsbConnectionShadow.closes.get() == 1);
        assertEndedWithStop();
        idleFor(1000);
        assertNull(ShadowDialog.getLatestDialog());
        assertFalse(GameSirRumbleChoice.supports(app, 0x3537, WUJI));
    }

    @Test
    public void pullingThePlugInTheMiddleSaysSo() throws Exception {
        UsbDevice wuji = plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        press(R.string.controller_test_rumble_try);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        pull(wuji);
        assertNote(R.string.controller_test_rumble_try_left);
        await(() -> FakeUsbConnectionShadow.closes.get() == 1);
        assertEndedWithStop();
        idleFor(4000);
        assertNull(ShadowDialog.getLatestDialog());

        // Back after the time to return: it waits for the button.
        plugIn(wuji, true);
        FakeUsbConnectionShadow.bulkOutputs.clear();
        usbEvent(UsbManager.ACTION_USB_DEVICE_ATTACHED, wuji);
        idleFor(4000);
        assertTrue(FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        assertNote(R.string.controller_test_rumble_try_left);

        // The writes can fail while the controller stays.
        press(R.string.controller_test_rumble_try);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        FakeUsbConnectionShadow.failWrites.set(true);
        // The next write comes in real time, so the page's own time waits for it.
        await(() -> FakeUsbConnectionShadow.closes.get() == 2);
        awaitNote(R.string.controller_test_rumble_try_failed);
        assertArrayEquals("the last thing tried is a stop", STOP,
                FakeUsbConnectionShadow.attempts.get(FakeUsbConnectionShadow.attempts.size() - 1));
        assertNull(ShadowDialog.getLatestDialog());
        assertFalse(GameSirRumbleChoice.supports(app, 0x3537, WUJI));
        assertLogged("motors on for 500 ms", "left USB, waiting for it", "did not come back", "USB access is there",
                "motors on for 500 ms", "write failed");
    }

    // Taking the second interface can make a controller drop off USB and come back as a new device (nightjar#326).
    @Test
    public void aControllerThatComesBackByItselfIsTriedOnOnce() throws Exception {
        UsbDevice first = plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        press(R.string.controller_test_rumble_try);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        pull(first);
        await(() -> FakeUsbConnectionShadow.closes.get() == 1);
        // Android's list of controllers follows USB: for a moment the page has none at all.
        ReflectionHelpers.callInstanceMethod(screen.get(), "onInputDeviceRemoved", from(int.class, 7));
        idleFor(700);
        assertNote(R.string.controller_test_rumble_try_left);

        FakeUsbConnectionShadow.bulkOutputs.clear();
        UsbDevice second = plugIn(pad("/dev/bus/usb/001/009", 0x3537, WUJI), true);
        usbEvent(UsbManager.ACTION_USB_DEVICE_ATTACHED, second);
        show(0x3537, WUJI);
        idleFor(700);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        assertArrayEquals(WEAK, FakeUsbConnectionShadow.bulkOutputs.get(0));

        // It leaves every time: the second time is the end.
        pull(second);
        await(() -> FakeUsbConnectionShadow.closes.get() == 2);
        FakeUsbConnectionShadow.bulkOutputs.clear();
        plugIn(pad("/dev/bus/usb/001/010", 0x3537, WUJI), true);
        idleFor(5000);
        assertTrue(FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        assertNote(R.string.controller_test_rumble_try_failed);
        assertNull(ShadowDialog.getLatestDialog());
        assertLogged("left USB, waiting for it", "back on USB", "motors on for 500 ms", "left USB again");
    }

    // A handheld's own pad is always there, and first in Android's list.
    @Test
    public void aSecondControllerDoesNotTakeThePageFromATry() throws Exception {
        InputDevice own = list(3, 0x2020, 0x0111);
        UsbDevice first = plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        press(R.string.controller_test_rumble_try);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        pull(first);
        listed("onInputDeviceRemoved", 7);
        assertNote(R.string.controller_test_rumble_try_left);
        pressOn(own);
        assertNote(R.string.controller_test_rumble_try_left);
        await(() -> FakeUsbConnectionShadow.closes.get() == 1);

        FakeUsbConnectionShadow.bulkOutputs.clear();
        UsbDevice second = plugIn(pad("/dev/bus/usb/001/009", 0x3537, WUJI), true);
        usbEvent(UsbManager.ACTION_USB_DEVICE_ATTACHED, second);
        list(8, 0x3537, WUJI);
        listed("onInputDeviceAdded", 8);
        idleFor(700);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        assertArrayEquals(WEAK, FakeUsbConnectionShadow.bulkOutputs.get(0));

        pull(second);
        ReflectionHelpers.<SparseArray<InputDevice>>getField(app.getSystemService(Context.INPUT_SERVICE), "mInputDevices").remove(8);
        listed("onInputDeviceRemoved", 8);
        assertNote(R.string.controller_test_rumble_try_failed);
        // The try is over: the other controller is a button press away.
        pressOn(own);
        assertNote(R.string.controller_test_not_available);
    }

    /** The page after a try whose controller left and didn't come back. */
    private void openAfterATryThatLost(UsbDevice tried) throws Exception {
        open(0x3537, WUJI);
        press(R.string.controller_test_rumble_try);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        pull(tried);
        unlist(7);
        idleFor(5000);
        assertNote(R.string.controller_test_rumble_try_left);
    }

    @Test
    public void howATryEndedIsSaidOfItsOwnControllerAlone() throws Exception {
        InputDevice own = list(3, 0x2020, 0x0111);
        openAfterATryThatLost(plugIn(pad(0x3537, WUJI), true));
        pressOn(own);
        assertNote(R.string.controller_test_not_available);
        unlist(3);
        assertNote(R.string.controller_test_waiting_short);
    }

    @Test
    public void norIsItSaidOfAControllerOfNightjarsUsbDriver() throws Exception {
        openAfterATryThatLost(plugIn(pad(0x3537, WUJI), true));
        AbstractController pad = xbox();
        screen.get().deviceAdded(pad);
        idleFor(0);
        assertNote(R.string.controller_test_not_available);
        screen.get().deviceRemoved(pad);
        idleFor(0);
        assertNote(R.string.controller_test_waiting_short);
    }

    @Test
    public void whatAnotherControllerSendsDuringATryIsNotTakenForItsOwn() {
        InstrumentationRegistry.getInstrumentation().setInTouchMode(false);
        InputDevice own = list(3, 0x2020, 0x0111);
        UsbDevice wuji = plugIn(pad(0x3537, WUJI), false);
        open(0x3537, WUJI);
        screen.visible().windowFocusChanged(true);
        idleFor(0);
        assertTrue(chip(R.string.controller_test_rumble_try).requestFocus());
        press(R.string.controller_test_rumble_try);
        assertEquals(1, RumbleUsbPermissionTest.AskedUsb.asked.size());

        key(own, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_A);
        key(own, KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_A);
        assertEquals("its A presses nothing", 1, RumbleUsbPermissionTest.AskedUsb.asked.size());
        pushStick(own);
        assertEquals("its stick isn't the other one's", 0f, ReflectionHelpers.<Float>getField(screen.get(), "leftX"), 0f);

        plugIn(wuji, false);
        usbEvent("com.limelight.CONTROLLER_TEST_RUMBLE_USB_PERMISSION", wuji);
        assertNote(R.string.controller_test_rumble_try_refused);
        pushStick(own);
        assertEquals("the try is over", 0.5f, ReflectionHelpers.<Float>getField(screen.get(), "leftX"), 0f);
        assertNote(R.string.controller_test_not_available);
    }

    @Test
    public void aControllerOfNightjarsUsbDriverWaitsForTheEndOfATryToo() throws Exception {
        plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        press(R.string.controller_test_rumble_try);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        AbstractController pad = xbox();
        screen.get().deviceAdded(pad);
        screen.get().reportControllerState(pad.getControllerId(), ControllerPacket.X_FLAG, 0, 0, 0, 0, 0, 0);
        idleFor(500);
        answer(DialogInterface.BUTTON_NEGATIVE);
        assertNote(R.string.controller_test_rumble_try_not_felt);
        assertNull(ReflectionHelpers.getField(screen.get(), "usbController"));

        screen.get().reportControllerState(pad.getControllerId(), ControllerPacket.X_FLAG, 0, 0, 0, 0, 0, 0);
        idleFor(0);
        assertSame(pad, ReflectionHelpers.getField(screen.get(), "usbController"));
    }

    @Test
    public void aScreenReaderHearsTheTryAndNotEveryChangeOfTheController() throws Exception {
        InputDevice own = list(3, 0x2020, 0x0111);
        plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        assertNote(R.string.controller_test_rumble_try_note);
        assertReadAloud(false);
        press(R.string.controller_test_rumble_try);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        assertReadAloud(true);
        idleFor(500);
        answer(DialogInterface.BUTTON_NEGATIVE);
        assertNote(R.string.controller_test_rumble_try_not_felt);
        assertReadAloud(true);
        pressOn(own);
        assertNote(R.string.controller_test_not_available);
        assertReadAloud(false);
        unlist(3);
        assertReadAloud(false);
    }

    @Test
    public void aControllerThatComesBackWithoutAccessIsAskedAboutAgain() throws Exception {
        UsbDevice first = plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        press(R.string.controller_test_rumble_try);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        pull(first);
        await(() -> FakeUsbConnectionShadow.closes.get() == 1);
        FakeUsbConnectionShadow.bulkOutputs.clear();
        UsbDevice second = plugIn(pad("/dev/bus/usb/001/009", 0x3537, WUJI), false);
        usbEvent(UsbManager.ACTION_USB_DEVICE_ATTACHED, second);
        show(0x3537, WUJI);
        idleFor(700);
        assertEquals(Collections.singletonList("/dev/bus/usb/001/009"), RumbleUsbPermissionTest.AskedUsb.asked);
        assertNote(R.string.controller_test_rumble_try_note);
        assertTrue(FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        plugIn(second, true);
        usbEvent("com.limelight.CONTROLLER_TEST_RUMBLE_USB_PERMISSION", second);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        assertArrayEquals(WEAK, FakeUsbConnectionShadow.bulkOutputs.get(0));
        assertLogged("left USB, waiting for it", "back on USB", "asking Android for USB access", "USB access given",
                "motors on for 500 ms");
    }

    @Test
    public void aCoveredPageWaitsNoLongerAndTheLogSaysThat() throws Exception {
        UsbDevice wuji = plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        press(R.string.controller_test_rumble_try);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        pull(wuji);
        screen.pause();
        plugIn(wuji, true);
        idleFor(4000);
        assertLogged("left USB, waiting for it", "the page was covered, waiting no longer");
    }

    // Left to itself the focus lands on the Back arrow, where a pad's A leaves the page.
    @Test
    public void theFocusWaitsBesideTheButtonAndGoesBackToIt() throws Exception {
        InstrumentationRegistry.getInstrumentation().setInTouchMode(false);
        UsbDevice first = plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        screen.visible().windowFocusChanged(true);
        idleFor(0);
        assertTrue(chip(R.string.controller_test_rumble_try).requestFocus());
        press(R.string.controller_test_rumble_try);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        pull(first);
        listed("onInputDeviceRemoved", 7);
        assertNull(chip(R.string.controller_test_rumble_try));
        assertEquals(R.id.controller_test_rumble_note, focused().getId());

        plugIn(pad("/dev/bus/usb/001/009", 0x3537, WUJI), true);
        show(0x3537, WUJI);
        assertSame(chip(R.string.controller_test_rumble_try), focused());
        assertFalse(screen.get().findViewById(R.id.controller_test_rumble_note).isFocusable());
    }

    @Test
    public void aControllerThatLeavesWhileItIsOpenedSaysSo() throws Exception {
        UsbDevice wuji = plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        FakeUsbConnectionShadow.claimSucceeds.set(false);
        press(R.string.controller_test_rumble_try);
        await(() -> FakeUsbConnectionShadow.closes.get() == 1);
        // Gone from USB, and Android has not said so yet.
        shadowOf(usb).removeUsbDevice(wuji);
        awaitNote(R.string.controller_test_rumble_try_left);
    }

    @Test
    public void aQuestionAndroidNeverShowsIsNamedAndASecondPressAsksAgain() throws Exception {
        UsbDevice wuji = plugIn(pad(0x3537, WUJI), false);
        open(0x3537, WUJI);
        screen.visible().windowFocusChanged(true);
        press(R.string.controller_test_rumble_try);
        idleFor(1900);
        assertNote(R.string.controller_test_rumble_try_note);
        idleFor(200);
        assertNote(R.string.controller_test_rumble_try_not_asked);

        press(R.string.controller_test_rumble_try);
        assertEquals(2, RumbleUsbPermissionTest.AskedUsb.asked.size());
        // This time the question lies over the page: however long it takes, nothing is wrong.
        screen.windowFocusChanged(false);
        idleFor(9000);
        assertNote(R.string.controller_test_rumble_try_note);
        screen.windowFocusChanged(true);
        plugIn(wuji, true);
        usbEvent("com.limelight.CONTROLLER_TEST_RUMBLE_USB_PERMISSION", wuji);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        assertArrayEquals(WEAK, FakeUsbConnectionShadow.bulkOutputs.get(0));
        assertLogged("asking Android for USB access", "Android showed no question", "asking Android for USB access",
                "USB access given", "motors on for 500 ms");
    }

    // The text asks for exactly this, so nothing says the controller "disconnected", and nothing starts by itself.
    @Test
    public void connectingItAgainAfterAQuestionThatNeverCameWaitsForThePress() throws Exception {
        UsbDevice first = plugIn(pad(0x3537, WUJI), false);
        open(0x3537, WUJI);
        screen.visible().windowFocusChanged(true);
        press(R.string.controller_test_rumble_try);
        idleFor(2100);
        assertNote(R.string.controller_test_rumble_try_not_asked);
        pull(first);
        assertNote(R.string.controller_test_rumble_try_not_asked);
        listed("onInputDeviceRemoved", 7);
        assertNote(R.string.controller_test_rumble_try_not_asked);

        UsbDevice second = plugIn(pad("/dev/bus/usb/001/009", 0x3537, WUJI), false);
        usbEvent(UsbManager.ACTION_USB_DEVICE_ATTACHED, second);
        show(0x3537, WUJI);
        idleFor(4000);
        assertEquals("only the press asks", 1, RumbleUsbPermissionTest.AskedUsb.asked.size());
        assertNote(R.string.controller_test_rumble_try_not_asked);
        press(R.string.controller_test_rumble_try);
        assertEquals("/dev/bus/usb/001/009", RumbleUsbPermissionTest.AskedUsb.asked.get(1));
    }

    @Test
    public void aLateYesStillCountsAndTakesTheTextAway() throws Exception {
        UsbDevice wuji = plugIn(pad(0x3537, WUJI), false);
        open(0x3537, WUJI);
        screen.visible().windowFocusChanged(true);
        press(R.string.controller_test_rumble_try);
        idleFor(2100);
        assertNote(R.string.controller_test_rumble_try_not_asked);
        plugIn(wuji, true);
        usbEvent("com.limelight.CONTROLLER_TEST_RUMBLE_USB_PERMISSION", wuji);
        await(() -> !FakeUsbConnectionShadow.bulkOutputs.isEmpty());
        assertNote(R.string.controller_test_rumble_try_note);
    }

    @Test
    public void aControllerOfNightjarsUsbDriverEndsAPressAndroidIsStillAskingAbout() throws Exception {
        UsbDevice wuji = plugIn(pad(0x3537, WUJI), false);
        open(0x3537, WUJI);
        press(R.string.controller_test_rumble_try);
        screen.pause();
        ReflectionHelpers.callInstanceMethod(screen.get(), "activateUsbController", from(AbstractController.class, xbox()));
        plugIn(wuji, true);
        usbEvent("com.limelight.CONTROLLER_TEST_RUMBLE_USB_PERMISSION", wuji);
        screen.resume();
        idleFor(1000);
        String report = LimeLog.getRedactedLog();
        assertFalse(report.substring(report.indexOf(logStart)).contains("USB access given"));
    }

    // The question can go away without an answer reaching the page.
    @Test
    public void aQuestionThatGoesAwayWithoutAnAnswerIsNamedToo() throws Exception {
        plugIn(pad(0x3537, WUJI), false);
        open(0x3537, WUJI);
        screen.visible().windowFocusChanged(true);
        press(R.string.controller_test_rumble_try);
        screen.pause();
        idleFor(9000);
        assertNote(R.string.controller_test_rumble_try_note);
        screen.resume();
        idleFor(2100);
        assertNote(R.string.controller_test_rumble_try_not_asked);
    }

    @Test
    public void aControllerWithoutTheInterfaceSaysSoAndAnotherVendorHasNoButton() throws Exception {
        plugIn(pad(0x2F24, WUJI), true);
        open(0x2F24, WUJI);
        assertNull(chip(R.string.controller_test_rumble_try));
        assertNote(R.string.controller_test_not_available);
        screen.destroy();

        FakeUsbConnectionShadow.descriptorsByInterface.put(1, GAMEPAD);
        plugIn(pad(0x3537, WUJI), true);
        open(0x3537, WUJI);
        press(R.string.controller_test_rumble_try);
        awaitNote(R.string.controller_test_rumble_try_failed);
        assertTrue(FakeUsbConnectionShadow.attempts.isEmpty());
        assertEquals(1, FakeUsbConnectionShadow.closes.get());
    }

    private static UsbDevice pad(int vendorId, int productId) {
        return pad("/dev/bus/usb/001/" + vendorId, vendorId, productId);
    }

    private static UsbDevice pad(String name, int vendorId, int productId) {
        return usbDevice(name, vendorId, productId,
                usbInterface(0, UsbConstants.USB_CLASS_HID, endpoint(0x81, 64), endpoint(0x01, 64)),
                usbInterface(1, UsbConstants.USB_CLASS_HID, endpoint(0x82, 64), endpoint(0x03, 64)));
    }

    private UsbDevice plugIn(UsbDevice device, boolean allowed) {
        shadowOf(usb).addOrUpdateUsbDevice(device, allowed);
        return device;
    }

    private void pull(UsbDevice device) {
        shadowOf(usb).removeUsbDevice(device);
        usbEvent(UsbManager.ACTION_USB_DEVICE_DETACHED, device);
    }

    /** Controller test with the controller in use. */
    private void open(int vendorId, int productId) {
        screen = Robolectric.buildActivity(ControllerTestActivity.class).create().start().resume();
        show(vendorId, productId);
    }

    /** The controller as Android's own input device without a vibrator. */
    private void show(int vendorId, int productId) {
        ReflectionHelpers.callInstanceMethod(screen.get(), "select", from(InputDevice.class, input(7, vendorId, productId)));
        idleFor(0);
    }

    private static InputDevice input(int id, int vendorId, int productId) {
        InputDevice input = ShadowInputDevice.makeInputDeviceNamed("Legion Gaming Controller G9Wuji");
        ReflectionHelpers.setField(input, "mId", id);
        ReflectionHelpers.setField(input, "mVendorId", vendorId);
        ReflectionHelpers.setField(input, "mProductId", productId);
        ReflectionHelpers.setField(input, "mSources", InputDevice.SOURCE_GAMEPAD);
        ReflectionHelpers.setField(input, "mMotionRanges", new ArrayList<InputDevice.MotionRange>());
        return input;
    }

    /** Puts a controller on Android's own list, where the page looks for one to show. */
    private InputDevice list(int id, int vendorId, int productId) {
        InputDevice input = input(id, vendorId, productId);
        shadowOf((InputManager) app.getSystemService(Context.INPUT_SERVICE)).addInputDevice(input);
        return input;
    }

    /** Android tells the page about a change of that list. */
    private void listed(String event, int id) {
        ReflectionHelpers.callInstanceMethod(screen.get(), event, from(int.class, id));
        idleFor(0);
    }

    private void unlist(int id) {
        ReflectionHelpers.<SparseArray<InputDevice>>getField(app.getSystemService(Context.INPUT_SERVICE), "mInputDevices").remove(id);
        listed("onInputDeviceRemoved", id);
    }

    /** A controller Nightjar's own USB driver runs. */
    private static AbstractController xbox() {
        return new AbstractController(1, null, 0x045e, 0x02ea) {
            @Override public boolean start() { return true; }
            @Override public void stop() {}
            @Override public void rumble(short low, short high) {}
            @Override public void rumbleTriggers(short left, short right) {}
        };
    }

    private void assertReadAloud(boolean expected) {
        assertEquals(expected ? View.ACCESSIBILITY_LIVE_REGION_POLITE : View.ACCESSIBILITY_LIVE_REGION_NONE,
                screen.get().findViewById(R.id.controller_test_rumble_note).getAccessibilityLiveRegion());
    }

    /** The left stick, half to the right. */
    private void pushStick(InputDevice pad) {
        MotionEvent.PointerProperties pointer = new MotionEvent.PointerProperties();
        pointer.id = 0;
        MotionEvent.PointerCoords stick = new MotionEvent.PointerCoords();
        stick.setAxisValue(MotionEvent.AXIS_X, 0.5f);
        MotionEvent event = MotionEvent.obtain(1000, 1000, MotionEvent.ACTION_MOVE, 1,
                new MotionEvent.PointerProperties[] {pointer}, new MotionEvent.PointerCoords[] {stick}, 0, 0, 1, 1, pad.getId(), 0,
                InputDevice.SOURCE_JOYSTICK, 0);
        shadowOf((InputEvent) event).setDevice(pad);
        screen.get().dispatchGenericMotionEvent(event);
        idleFor(0);
    }

    private void pressOn(InputDevice pad) {
        key(pad, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_X);
    }

    private void key(InputDevice pad, int action, int key) {
        KeyEvent event = new KeyEvent(1000, 1000, action, key, 0, 0, pad.getId(), 0, 0, InputDevice.SOURCE_GAMEPAD);
        shadowOf(event).setDevice(pad);
        screen.get().dispatchKeyEvent(event);
        idleFor(0);
    }

    private View focused() {
        return screen.get().getWindow().getDecorView().findFocus();
    }

    private void usbEvent(String action, UsbDevice device) {
        Object outputs = ReflectionHelpers.getField(screen.get(), "outputs");
        ReflectionHelpers.<BroadcastReceiver>getField(outputs, "companionUsbReceiver").onReceive(screen.get(),
                new Intent(action).putExtra(UsbManager.EXTRA_DEVICE, device));
        idleFor(0);
    }

    private View chip(int label) {
        ViewGroup actions = screen.get().findViewById(R.id.controller_test_rumble_actions);
        for (int i = 0; i < actions.getChildCount(); i++) {
            TextView chip = (TextView) actions.getChildAt(i);
            if (screen.get().getString(label).contentEquals(chip.getText())) return chip;
        }
        return null;
    }

    private void press(int label) {
        View chip = chip(label);
        assertNotNull(screen.get().getString(label), chip);
        chip.performClick();
        idleFor(0);
    }

    private void answer(int button) {
        AlertDialog question = (AlertDialog) ShadowDialog.getLatestDialog();
        assertNotNull(question);
        assertTrue(question.isShowing());
        question.getButton(button).performClick();
        idleFor(0);
    }

    private String note() {
        return ((TextView) screen.get().findViewById(R.id.controller_test_rumble_note)).getText().toString();
    }

    private void assertNote(int text) {
        assertEquals(screen.get().getString(text), note());
    }

    /** These steps, in this order, in what a problem report shows. */
    private void assertLogged(String... steps) {
        String report = LimeLog.getRedactedLog();
        int at = report.indexOf(logStart);
        assertTrue(at >= 0);
        for (String step : steps) {
            int next = report.indexOf("Controller rumble: trying 3537:1161: " + step, at);
            assertTrue(step + " after " + at + " in\n" + report, next >= at);
            at = next + 1;
        }
    }

    /** For an end that takes the page's own time, and another thread's. */
    private void awaitNote(int text) throws InterruptedException {
        await(() -> {
            idleFor(100);
            return screen.get().getString(text).equals(note());
        });
    }

    private static byte[] last() {
        List<byte[]> sent = FakeUsbConnectionShadow.bulkOutputs;
        return sent.isEmpty() ? null : sent.get(sent.size() - 1);
    }

    private static void assertEndedWithStop() {
        assertArrayEquals(STOP, last());
        assertTrue(FakeUsbConnectionShadow.currentlyClaimed.isEmpty());
    }

    private static void idleFor(long ms) {
        shadowOf(Looper.getMainLooper()).idleFor(ms, TimeUnit.MILLISECONDS);
    }

    private static void await(BooleanSupplier condition) throws InterruptedException {
        long deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5);
        while (!condition.getAsBoolean()) {
            if (System.nanoTime() > deadline) throw new AssertionError("Timed out");
            shadowOf(Looper.getMainLooper()).idle();
            Thread.sleep(5);
        }
    }

    private static byte[] bytes(int... values) {
        byte[] result = new byte[values.length];
        for (int i = 0; i < values.length; i++) result[i] = (byte) values[i];
        return result;
    }
}
