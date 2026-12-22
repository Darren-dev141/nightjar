package com.limelight.nvstream;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Application;

import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.NvApp;
import com.limelight.nvstream.jni.MoonBridge;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;

import java.util.concurrent.CountDownLatch;

/** A stream whose stop never ends, as with a decoder that does not return, and the start after it. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class, shadows = NvConnectionUnfinishedStopTest.StuckBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class NvConnectionUnfinishedStopTest {
    @Test
    public void theNextStartGivesUpUntilTheStopHasEnded() throws Exception {
        long stopWait = NvConnection.nativeStopWaitMs, connectionWait = NvConnection.connectionWaitMs;
        NvConnection.nativeStopWaitMs = NvConnection.connectionWaitMs = 100;
        try {
            assertTrue(NvConnection.acquireConnection());
            NvConnection stream = new NvConnection(null, new ComputerDetails.AddressTuple("127.0.0.1", 47989),
                    47984, "1234567890abcdef", new StreamConfiguration.Builder()
                    .setApp(new NvApp("Desktop", 1, false)).build(), null, null);
            stream.nativeStarted = true;
            stream.nativeConnected = true;
            stream.stop();

            // Going on would launch on the PC and then wait for the bridge's lock without an end.
            assertFalse(NvConnection.acquireConnection());

            StuckBridge.end.countDown();
            NvConnection.connectionWaitMs = 5_000;
            assertTrue("the refused start kept the permit", NvConnection.acquireConnection());
            NvConnection.releaseConnection();
        } finally {
            StuckBridge.end.countDown();
            NvConnection.nativeStopWaitMs = stopWait;
            NvConnection.connectionWaitMs = connectionWait;
        }
    }

    @Implements(value = MoonBridge.class, isInAndroidSdk = false)
    public static class StuckBridge {
        static final CountDownLatch end = new CountDownLatch(1);

        @Implementation protected static void __staticInitializer__() { }

        @Implementation public static void stopConnection() {
            try {
                end.await();
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
        }
    }
}
