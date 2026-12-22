package com.limelight.ui;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.content.Intent;
import android.graphics.drawable.ColorDrawable;
import android.view.View;
import android.view.ViewGroup;

import com.limelight.pin.PinLockSettingsActivity;
import com.limelight.preferences.HostStreamSettings;
import com.limelight.preferences.StreamProfilesActivity;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;

/** Settings' sub-pages stand on the same flat neutral page as Settings; all of them in the new frame. */
@RunWith(RobolectricTestRunner.class)
@org.robolectric.annotation.Config(sdk = 34, application = android.app.Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class SubPageStageTest {
    private static void assertPlainBackground(Activity page) {
        ViewGroup content = page.findViewById(android.R.id.content);
        String name = page.getClass().getSimpleName();
        View frame = content.getChildAt(0);
        assertTrue(name + " stands in the frame, with no stage behind it", frame instanceof ShellFrame);
        assertTrue(name + " has a flat page", frame.getBackground() instanceof ColorDrawable);
        assertEquals(name + " is on the canvas, as Settings", com.google.android.material.color.MaterialColors.getColor(
                page, com.limelight.R.attr.glassCanvas, 0xFF000000), ((ColorDrawable) frame.getBackground()).getColor());
    }

    /** A page without the bar still stands in the frame, which keeps it clear of the window's edges. */
    private static void assertAlone(Activity page) {
        ViewGroup content = page.findViewById(android.R.id.content);
        String name = page.getClass().getSimpleName();
        assertTrue(name + " stands in the frame", content.getChildAt(0) instanceof GlassHost);
        assertFalse(name + " has no bar", content.getChildAt(0) instanceof ShellFrame);
    }

    @Test
    public void profiles() {
        assertPlainBackground(Robolectric.buildActivity(StreamProfilesActivity.class).setup().get());
    }

    @Test
    public void pinLock() {
        assertPlainBackground(Robolectric.buildActivity(PinLockSettingsActivity.class).setup().get());
    }

    @Test
    public void backup() {
        assertPlainBackground(Robolectric.buildActivity(com.limelight.backup.BackupSyncActivity.class).setup().get());
    }

    @Test
    public void remoteSetup() {
        assertPlainBackground(Robolectric.buildActivity(com.limelight.RemoteSetupActivity.class).setup().get());
    }

    @Test
    public void folders() {
        assertAlone(Robolectric.buildActivity(com.limelight.FolderBrowserActivity.class).setup().get());
    }

    @Test
    public void hostSettings() {
        Intent intent = new Intent(org.robolectric.RuntimeEnvironment.getApplication(), HostStreamSettings.class)
                .putExtra("host_uuid", "stage-pc").putExtra("host_name", "PC");
        assertPlainBackground(Robolectric.buildActivity(HostStreamSettings.class, intent).setup().get());
    }
}
