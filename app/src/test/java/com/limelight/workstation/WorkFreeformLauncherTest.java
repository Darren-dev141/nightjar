/** Offline tests for freeform application-window launching. */
package com.limelight.workstation;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Application;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.widget.FrameLayout;

import androidx.appcompat.app.AppCompatActivity;

import com.limelight.R;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;

/** Covers freeform capability detection and token-free intents. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class WorkFreeformLauncherTest {
    public static final class TestScreen extends AppCompatActivity {
        @Override
        protected void onCreate(Bundle savedInstanceState) {
            setTheme(R.style.AppTheme);
            super.onCreate(savedInstanceState);
            setContentView(new FrameLayout(this));
        }
    }

    @Test
    public void phonesAndHandheldsWithoutFreeformLaunchNoWindow() throws Exception {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            shadowOf(activity.getPackageManager()).setSystemFeature(
                    PackageManager.FEATURE_FREEFORM_WINDOW_MANAGEMENT, false);
            assertFalse(WorkFreeformLauncher.isSupported(activity));
            assertFalse(WorkFreeformLauncher.canLaunchApplicationWindow(activity));
            assertFalse(WorkFreeformLauncher.launch(activity, 303, null));
        }
    }

    @Test
    public void freeformIntentIsExplicitScopedAndNeverCarriesAttachmentTokens() throws Exception {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            Intent intent = WorkFreeformLauncher.freeformWindowIntent(activity, 8080);
            assertEquals(WorkWindowSwitcher.ACTION_WORK_APP_WINDOW, intent.getAction());
            assertEquals(activity.getPackageName(), intent.getPackage());
            assertEquals(8080L, intent.getLongExtra(WorkWindowSwitcher.EXTRA_APP_ID, 0L));
            String rendered = intent.toUri(Intent.URI_INTENT_SCHEME);
            assertFalse(rendered.contains("attachment"));
            assertTrue(intent.getExtras() == null || intent.getExtras().size() == 1);
        }
    }
}
