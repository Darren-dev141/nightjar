package com.limelight.binding.input;

import android.app.Application;
import android.os.Looper;
import android.view.KeyEvent;

import com.limelight.binding.input.driver.AbstractController;
import com.limelight.nvstream.NvConnection;
import com.limelight.nvstream.StreamConfiguration;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.input.ControllerPacket;
import com.limelight.preferences.PreferenceConfiguration;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import java.time.Duration;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

import static org.junit.Assert.*;
import static org.robolectric.Shadows.shadowOf;

/**
 * Hold Guide to open the stream menu (nightjar #61, #63): held past the hold time the stream menu
 * opens and Guide never reaches the host; let go before it, Guide goes out as a short tap; other
 * buttons are never held back; Off sends Guide at once as before.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class GuideHoldTest {
    private static final int GUIDE = ControllerPacket.SPECIAL_BUTTON_FLAG;

    @org.junit.Before
    public void noShieldService() {
        // The tests run the main looper; the SHIELD accessory service is not on this device.
        shadowOf(org.robolectric.RuntimeEnvironment.getApplication()).declareComponentUnbindable(
                new android.content.ComponentName("com.nvidia.blakepairing", "com.nvidia.blakepairing.AccessoryService"));
    }

    @Test
    public void theGestureHoldsGuideBackUntilItsReleaseOrTheHoldTime() {
        GuideHold hold = new GuideHold();
        assertFalse("Off: Guide goes out at once", hold.down(0, false));
        assertEquals(GuideHold.Release.PASS, hold.up());

        assertTrue(hold.down(1000, false));
        assertTrue(hold.active());
        assertTrue("a key repeat keeps the same hold", hold.down(1000, true));
        assertEquals(GuideHold.Release.TAP, hold.up());
        assertFalse(hold.expire());

        assertTrue(hold.down(1000, false));
        assertTrue(hold.expire());
        assertTrue("held on past the menu", hold.active());
        assertEquals(GuideHold.Release.SWALLOW, hold.up());
        assertFalse(hold.active());

        // The menu took the release: the next press starts over instead of being swallowed.
        assertTrue(hold.down(1000, false));
        assertTrue(hold.expire());
        assertTrue(hold.down(1000, false));
        assertEquals(GuideHold.Release.TAP, hold.up());

        // The input let go (the menu opened another way, focus lost): neither menu nor tap follows,
        // and the still held Guide stays off the host until let go.
        assertTrue(hold.down(1000, false));
        assertTrue(hold.cancelPending());
        assertFalse(hold.expire());
        assertTrue(hold.active());
        assertEquals(GuideHold.Release.SWALLOW, hold.up());

        // A chord: Guide goes out now and its release is an ordinary one.
        assertTrue(hold.down(1000, false));
        assertTrue(hold.chord());
        assertFalse("only once", hold.chord());
        assertFalse(hold.active());
        assertFalse(hold.expire());
        assertEquals(GuideHold.Release.PASS, hold.up());
    }

    // Steam's Guide+RB and Guide+D-pad: Guide goes out before the button, no menu, no stray tap.
    @Test
    public void aButtonJoiningAWaitingGuideSendsGuideFirst() {
        for (int button : new int[] {KeyEvent.KEYCODE_BUTTON_R1, KeyEvent.KEYCODE_DPAD_UP}) {
            ControllerInputReleaseTest.MenuGame activity = Robolectric.buildActivity(ControllerInputReleaseTest.MenuGame.class).get();
            RecordingConnection connection = new RecordingConnection();
            ControllerHandler handler = handler(activity, connection, new PreferenceConfiguration());
            try {
                assertTrue(handler.handleButtonDown(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_MODE, 1000, 1000)));
                assertFalse(connection.sent(GUIDE));
                int before = connection.buttons.size();
                assertTrue(handler.handleButtonDown(key(KeyEvent.ACTION_DOWN, button, 1100, 1100)));
                List<Integer> chord = connection.buttons.subList(before, connection.buttons.size());
                assertEquals("Guide first", GUIDE, (int) chord.get(0));
                int other = chord.get(chord.size() - 1) & ~GUIDE;
                assertTrue("then the button with Guide held", other != 0 && (chord.get(chord.size() - 1) & GUIDE) != 0);
                idle(2000);
                assertEquals("a chord opens no menu", 0, activity.menuCount);
                assertTrue(handler.handleButtonUp(key(KeyEvent.ACTION_UP, button, 1100, 3200)));
                assertEquals(GUIDE, connection.last());
                int sent = connection.buttons.size();
                assertTrue(handler.handleButtonUp(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_MODE, 1000, 3300)));
                idle(100);
                assertEquals(0, connection.last());
                for (int b : connection.buttons.subList(sent, connection.buttons.size())) {
                    assertEquals("no Guide tap on release", 0, b & GUIDE);
                }
            } finally {
                handler.destroy();
            }
        }
    }

    // A handheld's system Back as Guide has no key event to replay: the chord sends the flag itself.
    @Test
    public void aButtonJoiningAWaitingHandheldBackSendsGuideFirst() {
        ControllerInputReleaseTest.MenuGame activity = Robolectric.buildActivity(ControllerInputReleaseTest.MenuGame.class).get();
        RecordingConnection connection = new RecordingConnection();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.backAsGuide = true;
        ControllerHandler handler = new ControllerHandler(activity, connection, null, prefs) {
            @Override protected boolean[] findInternalGamepadAndSelect() { return new boolean[] {true, true, true}; }
        };
        ControllerHandler.InputDeviceContext context = ReflectionHelpers.getField(handler, "defaultContext");
        context.assignedControllerNumber = true;
        int keyboard = android.view.InputDevice.SOURCE_KEYBOARD;
        try {
            assertTrue(handler.handleHandheldBackAsGuide(new KeyEvent(1000, 1000, KeyEvent.ACTION_DOWN,
                    KeyEvent.KEYCODE_BACK, 0, 0, -1, 0, 0, keyboard)));
            assertFalse(connection.sent(GUIDE));
            assertTrue(handler.handleButtonDown(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_A, 1100, 1100)));
            assertEquals("Guide first", GUIDE, (int) connection.buttons.get(connection.buttons.size() - 2));
            assertEquals(GUIDE | ControllerPacket.A_FLAG, connection.last());
            idle(2000);
            assertEquals(0, activity.menuCount);
            assertTrue(handler.handleButtonUp(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_A, 1100, 3200)));
            assertTrue(handler.handleHandheldBackAsGuide(new KeyEvent(1000, 3300, KeyEvent.ACTION_UP,
                    KeyEvent.KEYCODE_BACK, 0, 0, -1, 0, 0, keyboard)));
            idle(100);
            assertEquals(0, connection.last());
        } finally {
            handler.destroy();
        }
    }

    // A new Guide press while the last short tap is still going out: that tap ends now, and its
    // delayed release cannot cut the new press short.
    @Test
    public void aGuidePressDuringATapIsHeldOnItsOwn() {
        ControllerInputReleaseTest.MenuGame activity = Robolectric.buildActivity(ControllerInputReleaseTest.MenuGame.class).get();
        RecordingConnection connection = new RecordingConnection();
        ControllerHandler handler = handler(activity, connection, new PreferenceConfiguration());
        try {
            assertTrue(handler.handleButtonDown(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_MODE, 1000, 1000)));
            assertTrue(handler.handleButtonUp(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_MODE, 1000, 1100)));
            assertEquals(GUIDE, connection.last());
            idle(10);
            assertTrue(handler.handleButtonDown(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_MODE, 1110, 1110)));
            assertEquals("the tap ends before the new press", 0, connection.last());
            int sent = connection.buttons.size();
            idle(1000);
            assertEquals("the new press opens the menu", 1, activity.menuCount);
            assertTrue(handler.handleButtonUp(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_MODE, 1110, 2500)));
            idle(100);
            for (int b : connection.buttons.subList(sent, connection.buttons.size())) {
                assertEquals(0, b & GUIDE);
            }
        } finally {
            handler.destroy();
        }
    }

    @Test
    public void aGuideWaitingWhenTheInputIsLetGoOpensNoMenu() {
        ControllerInputReleaseTest.MenuGame activity = Robolectric.buildActivity(ControllerInputReleaseTest.MenuGame.class).get();
        RecordingConnection connection = new RecordingConnection();
        ControllerHandler handler = handler(activity, connection, new PreferenceConfiguration());
        try {
            assertTrue(handler.handleButtonDown(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_MODE, 1000, 1000)));
            idle(500);
            handler.releaseInput();
            idle(2000);
            assertEquals(0, activity.menuCount);
            assertTrue(handler.handleButtonUp(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_MODE, 1000, 3500)));
            idle(100);
            assertFalse(connection.sent(GUIDE));
        } finally {
            handler.destroy();
        }
    }

    @Test
    public void holdingGuideOpensTheStreamMenuWithoutSendingGuide() {
        ControllerInputReleaseTest.MenuGame activity = Robolectric.buildActivity(ControllerInputReleaseTest.MenuGame.class).get();
        RecordingConnection connection = new RecordingConnection();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        assertEquals("on by default", 1000, prefs.guideMenuHoldMs);
        ControllerHandler handler = handler(activity, connection, prefs);
        try {
            assertTrue(handler.handleButtonDown(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_MODE, 1000, 1000)));
            idle(999);
            assertEquals(0, activity.menuCount);
            idle(1);
            assertEquals(1, activity.menuCount);
            assertTrue(handler.handleButtonUp(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_MODE, 1000, 2500)));
            idle(100);
            assertEquals(1, activity.menuCount);
            assertFalse("Guide never reached the host", connection.sent(GUIDE));
        } finally {
            handler.destroy();
        }
    }

    @Test
    public void aShortGuidePressReachesTheHostOnRelease() {
        ControllerInputReleaseTest.MenuGame activity = Robolectric.buildActivity(ControllerInputReleaseTest.MenuGame.class).get();
        RecordingConnection connection = new RecordingConnection();
        ControllerHandler handler = handler(activity, connection, new PreferenceConfiguration());
        try {
            assertTrue(handler.handleButtonDown(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_MODE, 1000, 1000)));
            assertFalse(connection.sent(GUIDE));

            idle(300);
            assertTrue(handler.handleButtonUp(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_MODE, 1000, 1300)));
            assertEquals("the tap goes out on release", GUIDE, connection.last());
            idle(25);
            assertEquals(0, connection.last());
            idle(2000);
            assertEquals(0, activity.menuCount);
        } finally {
            handler.destroy();
        }
    }

    @Test
    public void offSendsGuideAtOnceAsBefore() {
        ControllerInputReleaseTest.MenuGame activity = Robolectric.buildActivity(ControllerInputReleaseTest.MenuGame.class).get();
        RecordingConnection connection = new RecordingConnection();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.guideMenuHoldMs = 0;
        ControllerHandler handler = handler(activity, connection, prefs);
        try {
            assertTrue(handler.handleButtonDown(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_MODE, 1000, 1000)));
            assertEquals(GUIDE, connection.last());
            idle(3000);
            assertEquals(0, activity.menuCount);
            assertTrue(handler.handleButtonUp(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_MODE, 1000, 4000)));
            assertEquals(0, connection.last());
        } finally {
            handler.destroy();
        }
    }

    // Android TV boxes and handhelds whose pad has no Guide use Back as Guide: holding that Back works too.
    @Test
    public void holdingBackAsGuideOpensTheStreamMenu() {
        ControllerInputReleaseTest.MenuGame activity = Robolectric.buildActivity(ControllerInputReleaseTest.MenuGame.class).get();
        RecordingConnection connection = new RecordingConnection();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.backAsGuide = true;
        ControllerHandler handler = handler(activity, connection, prefs);
        try {
            assertTrue(handler.handleButtonDown(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK, 1000, 1000)));
            idle(1000);
            assertEquals(1, activity.menuCount);
            assertTrue(handler.handleButtonUp(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK, 1000, 2200)));
            assertFalse(connection.sent(GUIDE));

            assertTrue(handler.handleButtonDown(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK, 3000, 3000)));
            assertTrue(handler.handleButtonUp(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK, 3000, 3100)));
            assertEquals("a short Back is still Guide", GUIDE, connection.last());
            idle(25);
            assertEquals(0, connection.last());
            assertEquals(1, activity.menuCount);
        } finally {
            handler.destroy();
        }
    }

    @Test
    public void aUsbDriverPadHoldsGuideTheSameWay() {
        ControllerInputReleaseTest.MenuGame activity = Robolectric.buildActivity(ControllerInputReleaseTest.MenuGame.class).get();
        RecordingConnection connection = new RecordingConnection();
        ControllerHandler handler = usbHandler(activity, connection);
        try {
            usb(handler, GUIDE);
            assertFalse(connection.sent(GUIDE));
            idle(1000);
            assertEquals(1, activity.menuCount);
            usb(handler, 0);
            assertFalse(connection.sent(GUIDE));

            ControllerUsbRouter router = handler.usb;
            router.reportControllerState(3, GUIDE, 0, 0, 0, 0, 0, 0);
            // Buttonless reports must release the physical press, then keep the tap
            // alive until its original deadline even while the stick moves.
            router.reportControllerState(3, 0, 0, 0, 0, 0, 0, 0);
            assertEquals("a short press is a Guide tap", GUIDE, connection.last());
            idle(24);
            router.reportControllerState(3, 0, 0.75f, 0, 0, 0, 0, 0);
            assertEquals(GUIDE, connection.last());
            short stick = connection.lastLeftX;
            assertNotEquals(0, stick);
            int sent = connection.buttons.size();
            idle(1);
            assertEquals(sent + 1, connection.buttons.size());
            assertEquals(0, connection.last());
            assertEquals(stick, connection.lastLeftX);
            idle(2000);
            assertEquals(1, activity.menuCount);

            // Pressing Guide again while a USB Guide tap is still held ends the tap first and holds the new press.
            usb(handler, GUIDE);
            usb(handler, 0);
            assertEquals(GUIDE, connection.last());
            idle(10);
            int repressStart = connection.buttons.size();
            usb(handler, GUIDE);
            assertEquals("tap ended before new press", List.of(0, 0),
                    connection.buttons.subList(repressStart, connection.buttons.size()));
            idle(1000);
            assertEquals("new press opens the menu", 2, activity.menuCount);
            usb(handler, 0);
        } finally {
            handler.destroy();
        }
    }

    @Test
    public void aUsbDriverPadChordSendsGuideFirst() {
        ControllerInputReleaseTest.MenuGame activity = Robolectric.buildActivity(ControllerInputReleaseTest.MenuGame.class).get();
        RecordingConnection connection = new RecordingConnection();
        ControllerHandler handler = usbHandler(activity, connection);
        try {
            // A button joining a waiting Guide
            usb(handler, GUIDE);
            assertFalse(connection.sent(GUIDE));
            int before = connection.buttons.size();
            usb(handler, GUIDE | ControllerPacket.RB_FLAG);
            assertEquals(List.of(GUIDE, GUIDE | ControllerPacket.RB_FLAG),
                    connection.buttons.subList(before, connection.buttons.size()));
            idle(2000);
            usb(handler, GUIDE);
            int sent = connection.buttons.size();
            usb(handler, 0);
            assertEquals("no Guide tap on release", List.of(0), connection.buttons.subList(sent, connection.buttons.size()));
            assertEquals(0, activity.menuCount);

            // Pressed together in one report
            before = connection.buttons.size();
            usb(handler, GUIDE | ControllerPacket.UP_FLAG);
            assertEquals(List.of(GUIDE | ControllerPacket.UP_FLAG), connection.buttons.subList(before, connection.buttons.size()));
            idle(2000);
            usb(handler, 0);
            assertEquals(0, connection.last());
            assertEquals(0, activity.menuCount);
        } finally {
            handler.destroy();
        }
    }

    // The input let go (focus lost) while Guide waits: Guide, still held, stays off the host until let go.
    @Test
    public void aUsbGuideWaitingWhenTheInputIsLetGoStaysOffTheHost() {
        ControllerInputReleaseTest.MenuGame activity = Robolectric.buildActivity(ControllerInputReleaseTest.MenuGame.class).get();
        RecordingConnection connection = new RecordingConnection();
        ControllerHandler handler = usbHandler(activity, connection);
        try {
            usb(handler, GUIDE);
            idle(500);
            handler.releaseInput();
            idle(2000);
            assertEquals(0, activity.menuCount);
            usb(handler, GUIDE);
            usb(handler, GUIDE | ControllerPacket.A_FLAG);
            assertEquals(ControllerPacket.A_FLAG, connection.last());
            usb(handler, GUIDE);
            usb(handler, 0);
            assertFalse(connection.sent(GUIDE));

            // The next press is held again
            usb(handler, GUIDE);
            usb(handler, 0);
            assertTrue("a short press is a Guide tap", connection.sent(GUIDE));
        } finally {
            handler.destroy();
        }
    }

    private static ControllerHandler usbHandler(ControllerInputReleaseTest.MenuGame activity, RecordingConnection connection) {
        ControllerHandler handler = new ControllerHandler(activity, connection, null, new PreferenceConfiguration());
        Map<Integer, ControllerHandler.UsbDeviceContext> usb = ReflectionHelpers.getField(handler, "usbDeviceContexts");
        ControllerHandler.UsbDeviceContext pad = handler.new UsbDeviceContext();
        pad.assignedControllerNumber = true;
        pad.buttonMap = new ControllerButtonMap();
        pad.device = new UsbController();
        usb.put(3, pad);
        return handler;
    }

    private static ControllerHandler handler(ControllerInputReleaseTest.MenuGame activity, RecordingConnection connection,
                                             PreferenceConfiguration prefs) {
        ControllerHandler handler = new ControllerHandler(activity, connection, null, prefs);
        ControllerHandler.InputDeviceContext context = ReflectionHelpers.getField(handler, "defaultContext");
        context.assignedControllerNumber = true;
        return handler;
    }

    private static KeyEvent key(int action, int keyCode, long downTime, long eventTime) {
        return new KeyEvent(downTime, eventTime, action, keyCode, 0, 0, 0, 0);
    }

    private static void usb(ControllerHandler handler, int buttons) {
        handler.reportControllerState(3, buttons, 0, 0, 0, 0, 0, 0);
    }

    private static void idle(long ms) {
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ms));
    }

    /** Host-visible buttons and the latest horizontal stick position. */
    private static class RecordingConnection extends NvConnection {
        final List<Integer> buttons = new ArrayList<>();
        short lastLeftX;

        RecordingConnection() {
            super(null, new ComputerDetails.AddressTuple("127.0.0.1", 47989), 47984, "test",
                    new StreamConfiguration.Builder().build(), null, null);
        }

        @Override public void sendControllerInput(short number, short mask, int buttons, byte leftTrigger,
                                                   byte rightTrigger, short leftX, short leftY, short rightX, short rightY) {
            this.buttons.add(buttons);
            lastLeftX = leftX;
        }

        int last() {
            return buttons.get(buttons.size() - 1);
        }

        boolean sent(int flag) {
            for (int b : buttons) if ((b & flag) != 0) return true;
            return false;
        }
    }

    private static class UsbController extends AbstractController {
        UsbController() {
            super(3, null, 0x045e, 0x02ea);
        }

        @Override public boolean start() { return true; }
        @Override public void stop() { }
        @Override public void rumble(short low, short high) { }
        @Override public void rumbleTriggers(short left, short right) { }
    }
}
