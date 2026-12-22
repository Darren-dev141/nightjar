/** When Android's install confirmation opens after an update's download, and when it has to wait. */
package com.limelight.update;

import android.app.Application;
import android.content.Intent;
import android.content.pm.PackageInstaller;

import com.limelight.ui.NightjarActivity;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowApplication;
import org.robolectric.util.ReflectionHelpers;

import static org.junit.Assert.*;
import static org.robolectric.Shadows.shadowOf;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class)
public class UpdateInstallReceiverTest {
    private static final String CONFIRM = "test.CONFIRM_INSTALL";
    private final Application app = RuntimeEnvironment.getApplication();
    private final ShadowApplication started = shadowOf(app);

    public static final class Screen extends NightjarActivity {
    }

    @Before @After
    public void nothingInFront() {
        ReflectionHelpers.setStaticField(UpdateInstallReceiver.class, "inFront", 0);
        ReflectionHelpers.setStaticField(UpdateInstallReceiver.class, "waiting", null);
    }

    private void answer(int status) {
        Intent result = new Intent(UpdateInstaller.ACTION_STATUS).putExtra(PackageInstaller.EXTRA_STATUS, status);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            result.putExtra(Intent.EXTRA_INTENT, new Intent(CONFIRM));
        }
        new UpdateInstallReceiver().onReceive(app, result);
    }

    @Test
    public void theConfirmationOpensAtOnceOverTheApp() {
        try (var screen = Robolectric.buildActivity(Screen.class).setup()) {
            answer(PackageInstaller.STATUS_PENDING_USER_ACTION);
            assertEquals(CONFIRM, started.getNextStartedActivity().getAction());
            screen.pause().resume();
            assertNull("asked once", started.getNextStartedActivity());
        }
    }

    /** Android starts no screen for an app in the background, so the download ended with nothing to see. */
    @Test
    public void aDownloadThatEndsInTheBackgroundAsksOnceThePlayerIsBack() {
        try (var screen = Robolectric.buildActivity(Screen.class).setup()) {
            screen.pause().stop();
            answer(PackageInstaller.STATUS_PENDING_USER_ACTION);
            assertNull(started.getNextStartedActivity());
            screen.restart().start().resume();
            assertEquals(CONFIRM, started.getNextStartedActivity().getAction());
            screen.pause().resume();
            assertNull("asked once", started.getNextStartedActivity());
        }
    }

    @Test
    public void anInstallThatEndedAsksNothing() {
        try (var screen = Robolectric.buildActivity(Screen.class).setup()) {
            screen.pause();
            answer(PackageInstaller.STATUS_PENDING_USER_ACTION);
            answer(PackageInstaller.STATUS_FAILURE_ABORTED);
            screen.resume();
            assertNull(started.getNextStartedActivity());
        }
    }
}
