package com.limelight.binding.input.driver;

import android.app.Application;
import android.hardware.usb.UsbDeviceConnection;
import android.os.Process;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.shadow.api.Shadow;

import java.util.concurrent.atomic.AtomicInteger;

import static org.junit.Assert.*;

/** A wired controller's reports are read ahead of the app's other work, as the motion sensors' are. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class, shadows = {UsbPads.Connection.class,
        com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class},
        instrumentedPackages = "com.limelight.nvstream.jni")
public class UsbReportThreadPriorityTest {
    private static final int NOT_SEEN = 100;

    @Before
    public void resetPads() {
        UsbPads.Connection.reset();
    }

    @Test
    public void anXboxPadIsReadAheadOfOtherWork() throws Exception {
        AtomicInteger priority = new AtomicInteger(NOT_SEEN);
        UsbDriverListener listener = new PriorityListener(priority);
        UsbPads.Connection.inputReport = new byte[64];
        XboxOneController pad = new XboxOneController(UsbPads.xboxOne("/dev/bus/usb/001/021"),
                Shadow.newInstanceOf(UsbDeviceConnection.class), 21, listener);
        assertTrue(pad.start());
        try {
            UsbPads.await(() -> priority.get() != NOT_SEEN);
            assertEquals(Process.THREAD_PRIORITY_DISPLAY, priority.get());
        } finally {
            pad.stop();
        }
    }

    @Test
    public void theOtherPadsThreadsRunAheadOfOtherWorkToo() throws Exception {
        AtomicInteger priority = new AtomicInteger(NOT_SEEN);
        Thread thread = AbstractController.reportThread(
                () -> priority.set(Process.getThreadPriority(Process.myTid())), "Pad under test");
        assertEquals("Pad under test", thread.getName());
        thread.start();
        thread.join(5000);
        assertEquals(Process.THREAD_PRIORITY_DISPLAY, priority.get());
    }

    /** Notes the priority of the thread the pad announces itself on, which is the one that reads it. */
    private static final class PriorityListener implements UsbDriverListener {
        private final AtomicInteger priority;

        PriorityListener(AtomicInteger priority) {
            this.priority = priority;
        }

        @Override public void deviceAdded(AbstractController controller) {
            priority.set(Process.getThreadPriority(Process.myTid()));
        }

        @Override public void deviceRemoved(AbstractController controller) {}
        @Override public void reportControllerState(int id, int buttons, float lx, float ly, float rx, float ry,
                                                    float lt, float rt) {}
        @Override public void reportControllerTouch(int id, byte event, int pointer, float x, float y, float p) {}
        @Override public void reportControllerMotion(int id, byte type, float x, float y, float z) {}
        @Override public void reportControllerBattery(int id, byte state, byte percentage) {}
    }
}
