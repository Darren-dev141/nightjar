/** A camera for the tests of what is offered only where there is one. */
package com.limelight;

import android.content.Context;
import android.content.pm.PackageManager;
import android.hardware.camera2.CameraManager;

import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.shadows.ShadowCameraCharacteristics;

public final class TestCamera {
    private TestCamera() {
    }

    /** The device says it can have a camera, and has one. */
    public static void plugIn() {
        possible();
        CameraManager cameras = (CameraManager) RuntimeEnvironment.getApplication().getSystemService(Context.CAMERA_SERVICE);
        Shadows.shadowOf(cameras).addCamera("0", ShadowCameraCharacteristics.newCameraCharacteristics());
    }

    /** The device says it can have one, as a TV with a USB socket does. */
    public static void possible() {
        Shadows.shadowOf(RuntimeEnvironment.getApplication().getPackageManager()).setSystemFeature(PackageManager.FEATURE_CAMERA_ANY, true);
    }
}
