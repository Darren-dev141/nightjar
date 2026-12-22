package com.limelight.update;

import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

/**
 * Unit tests for {@link UpdateFlow#streamUpdateMessage} verifying in-app update guidance when the
 * host supports {@code Feature.HOST_UPDATE} and the PC's web UI otherwise.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class UpdateFlowNoticeTest {
    @Test
    public void streamUpdateMessagePointsToControlCenterWhenInAppSupported() {
        Context ctx = RuntimeEnvironment.getApplication();
        String inApp = UpdateFlow.streamUpdateMessage(ctx, null, "7.0.1", true);
        assertTrue("expected Control Center / PC card guidance, got: " + inApp,
                inApp.contains("7.0.1") && inApp.contains("Control Center"));

        String fallback = UpdateFlow.streamUpdateMessage(ctx, null, "7.0.1", false);
        assertTrue("expected the PC's web UI as the fallback, got: " + fallback,
                fallback.contains("7.0.1") && fallback.contains("web UI") && fallback.contains("Settings"));
    }
}
