/** Freeform-window launcher for individual workstation application surfaces. */
package com.limelight.workstation;

import android.content.Context;
import android.content.Intent;
import android.graphics.Rect;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

/**
 * Launches individual {@link WorkSessionBridge.SurfaceKind#APPLICATION} windows in Android
 * freeform bounds where the device supports freeform/desktop windowing
 * ({@code PackageManager.FEATURE_FREEFORM_WINDOW_MANAGEMENT}). On phones, handhelds and TVs
 * without freeform support it fails cleanly and the caller falls back to the in-app
 * {@link WorkWindowSwitcher}. The launch intent never carries an attachment token.
 */
public final class WorkFreeformLauncher {
    private WorkFreeformLauncher() {
    }

    /** True when the device advertises Android freeform window management. */
    public static boolean isSupported(@NonNull Context context) {
        return WorkWindowSwitcher.supportsFreeformWindows(context);
    }

    /** Alias kept explicit for callers asking whether an application surface can open freeform. */
    public static boolean canLaunchApplicationWindow(@NonNull Context context) {
        return isSupported(context);
    }

    /** Builds the explicit freeform-window intent for one Work application; token-free. */
    @NonNull
    public static Intent freeformWindowIntent(@NonNull Context context, long appId) {
        return WorkWindowSwitcher.freeformWindowIntent(context, appId);
    }

    /**
     * Launches one application surface in freeform bounds when supported. Returns false without
     * throwing when freeform is unavailable or no activity handles the launch hook.
     */
    public static boolean launch(@NonNull Context context, long appId, @Nullable Rect bounds) {
        return WorkWindowSwitcher.launchInFreeformWindow(context, appId, bounds);
    }

    /**
     * Creates a live surface host for an application window in freeform/desktop mode. The host
     * carries the decoder surface, opaque blanking cover and the shared {@link WorkInputRouter};
     * it never holds an attachment token.
     */
    @NonNull
    public static WorkSurfaceHost createSurfaceHost(@NonNull Context context,
                                                    @NonNull WorkInputRouter inputRouter) {
        WorkSurfaceHost host = new WorkSurfaceHost(context);
        host.setInputRouter(inputRouter);
        return host;
    }

    /**
     * Launches one published surface in freeform when it is an application and freeform is
     * supported; otherwise runs {@code fallback} (for example showing the in-app switcher).
     */
    public static boolean launchSurface(@NonNull Context context,
                                        @Nullable WorkSessionBridge.Surface surface,
                                        @Nullable Rect bounds,
                                        @Nullable Runnable fallback) {
        if (surface == null || !surface.isApplication()) {
            if (fallback != null) fallback.run();
            return false;
        }
        boolean launched = launch(context, surface.appId, bounds);
        if (!launched && fallback != null) fallback.run();
        return launched;
    }

    /**
     * Launches one application in freeform if possible, otherwise opens the in-app
     * {@link WorkWindowSwitcher} so phones, handhelds and TVs keep an explicit app switcher.
     */
    public static boolean launchOrSwitch(@NonNull Context context, long appId,
                                         @Nullable Rect bounds,
                                         @Nullable WorkWindowSwitcher switcher) {
        boolean launched = launch(context, appId, bounds);
        if (!launched && switcher != null) {
            switcher.show();
        }
        return launched;
    }
}
