package com.limelight.preferences;

import android.app.Activity;
import android.app.Application;
import android.app.Dialog;
import android.content.Context;
import android.content.pm.PackageManager;
import android.preference.PreferenceManager;
import android.util.DisplayMetrics;

import com.limelight.PcViewLifecycleTest;
import com.limelight.R;
import com.limelight.RemoteSetupActivity;
import com.limelight.pin.PinLockActivity;
import com.limelight.ui.AppTheme;
import com.limelight.ui.PairingCinemaSheet;
import com.limelight.ui.ScreenShots;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

import java.io.File;

/** Optional pictures of adding and pairing a PC: the address, the camera, the PIN and why it failed, the way over a VPN, the lock. */
@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, application = Application.class, shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class PairScreensPreviewTest {
    private static final String PHONE = "w393dp-h852dp-port";
    private static final String HANDHELD = "w853dp-h480dp-land";
    private static final String TV = "w960dp-h540dp-land-television";
    private File directory;

    @Before public void captures() {
        directory = ScreenShots.directory("pair");
        Shadows.shadowOf(RuntimeEnvironment.getApplication().getPackageManager())
                .setSystemFeature(PackageManager.FEATURE_CAMERA_ANY, true);
    }

    @After public void restore() {
        RuntimeEnvironment.setFontScale(1f);
    }

    private void capture(Activity screen, Dialog over, String name) throws Exception {
        DisplayMetrics size = screen.getResources().getDisplayMetrics();
        ScreenShots.capture(screen, over, size.widthPixels, size.heightPixels, new File(directory, name + ".png"));
        if (over != null) over.dismiss();
    }

    private void all(String form) throws Exception {
        try (var controller = Robolectric.buildActivity(AddComputerManually.class).setup().visible()) {
            AddComputerManually screen = controller.get();
            capture(screen, null, form + "-add");
            screen.findViewById(R.id.addPcButton).performClick();
            capture(screen, null, form + "-add-error");
            capture(screen, PairingCinemaSheet.show(screen, "Game Room PC", "8427", R.string.pair_guide_devices, "Phone", () -> { }),
                    form + "-pin");
            capture(screen, PairingCinemaSheet.show(screen, "Game Room PC", null, 0, "Phone", () -> { }), form + "-wait");
            capture(screen, PairingCinemaSheet.showFailure(screen, screen.getString(R.string.pair_pairing_title),
                    screen.getString(R.string.pair_incorrect_pin), () -> { }), form + "-failed");
        }
        try (var controller = Robolectric.buildActivity(QrScanActivity.class).setup().visible()) {
            capture(controller.get(), null, form + "-scan");
        }
        try (var controller = Robolectric.buildActivity(RemoteSetupActivity.class).setup().visible()) {
            capture(controller.get(), null, form + "-remote-1");
            controller.get().findViewById(R.id.remote_next).performClick();
            capture(controller.get(), null, form + "-remote-2");
            controller.get().findViewById(R.id.remote_next).performClick();
            capture(controller.get(), null, form + "-remote-3");
        }
        Context context = RuntimeEnvironment.getApplication();
        try (var controller = Robolectric.buildActivity(PinLockActivity.class, PinLockActivity.forSet(context)).setup().visible()) {
            controller.get().findViewById(R.id.pin_key_4).performClick();
            controller.get().findViewById(R.id.pin_key_2).performClick();
            capture(controller.get(), null, form + "-lock");
        }
    }

    @Test @Config(qualifiers = PHONE + "-night-xhdpi")
    public void phone() throws Exception {
        all("phone");
    }

    @Test @Config(qualifiers = PHONE + "-notnight-xhdpi")
    public void phoneDay() throws Exception {
        all("phone-day");
    }

    @Test @Config(qualifiers = "de-" + PHONE + "-night-xhdpi")
    public void phoneGermanLarge() throws Exception {
        RuntimeEnvironment.setFontScale(2f);
        all("phone-de-2x");
    }

    @Test @Config(qualifiers = "ja-" + PHONE + "-night-xhdpi")
    public void phoneJapaneseHighContrast() throws Exception {
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication())
                .edit().putBoolean(AppTheme.HIGH_CONTRAST, true).commit();
        all("phone-ja-hc");
    }

    @Test @Config(qualifiers = "w852dp-h393dp-land-night-xhdpi")
    public void phoneSideways() throws Exception {
        all("phoneland");
    }

    @Test @Config(qualifiers = HANDHELD + "-night-xhdpi")
    public void handheld() throws Exception {
        all("handheld");
    }

    @Test @Config(qualifiers = TV + "-night-xhdpi")
    public void television() throws Exception {
        all("tv");
    }
}
