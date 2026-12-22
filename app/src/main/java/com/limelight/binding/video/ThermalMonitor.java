package com.limelight.binding.video;

import android.content.Context;
import android.os.Build;
import android.os.PowerManager;
import android.os.SystemClock;

/**
 * How close the phone is to thermal throttling, polled at most every two seconds because
 * Android rate-limits headroom queries. Throttled clocks show up as late frames, so the
 * stream backs off before that happens.
 */
public final class ThermalMonitor {
    public static final int NORMAL = 0;
    public static final int WARM = 1;
    public static final int HOT = 2;
    // Headroom 1.0 is where Android reports severe throttling; act a little before it.
    static final float WARM_HEADROOM = 0.75f;
    static final float HOT_HEADROOM = 0.9f;
    private static final long POLL_MS = 2000;
    private static final int FORECAST_SECONDS = 10;

    private final PowerManager powerManager;
    private long lastPollMs = -POLL_MS;
    private int level = NORMAL;
    private float headroom = Float.NaN;
    private boolean throttled;

    public ThermalMonitor(Context context) {
        powerManager = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q ?
                (PowerManager) context.getSystemService(Context.POWER_SERVICE) : null;
    }

    public synchronized int level() {
        long now = SystemClock.uptimeMillis();
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q || powerManager == null ||
                now - lastPollMs < POLL_MS) return level;
        lastPollMs = now;
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                float forecast = powerManager.getThermalHeadroom(FORECAST_SECONDS);
                // NaN means unsupported or polled too soon; keep the last reading.
                if (!Float.isNaN(forecast)) headroom = forecast;
            }
            int status = powerManager.getCurrentThermalStatus();
            level = levelFor(headroom, status);
            throttled = throttles(headroom, status);
        } catch (RuntimeException ignored) {
        }
        return level;
    }

    /** Whether heat slows the phone down now, as of the last {@link #level()}: later than HOT, which comes ahead of it. */
    public synchronized boolean throttled() {
        return throttled;
    }

    static boolean throttles(float headroom, int status) {
        return status >= PowerManager.THERMAL_STATUS_SEVERE || headroom >= 1f && believable(headroom, status);
    }

    /**
     * Whether the headroom and the status can both be true. 1.0 is where severe throttling begins, so a device that reports no
     * heat at all at that point has no limits behind its headroom: a TCL TV gives over 1.0 all day, at 67 °C and with no limit named.
     */
    private static boolean believable(float headroom, int status) {
        return headroom < 1f || status > PowerManager.THERMAL_STATUS_NONE;
    }

    /** Last forecast headroom, or NaN when the phone does not report one. */
    public synchronized float headroom() {
        return headroom;
    }

    /**
     * The level that may change the stream: the measured one with Thermal protection on, NORMAL
     * otherwise. The overlay and the stream doctor still show the measured level.
     */
    public static int forAdaptation(boolean thermalProtection, int level) {
        return thermalProtection ? level : NORMAL;
    }

    static int levelFor(float headroom, int status) {
        int fromStatus = status >= PowerManager.THERMAL_STATUS_SEVERE ? HOT :
                status >= PowerManager.THERMAL_STATUS_MODERATE ? WARM : NORMAL;
        int fromHeadroom = !(headroom >= 0) || !believable(headroom, status) ? NORMAL : headroom >= HOT_HEADROOM ? HOT :
                headroom >= WARM_HEADROOM ? WARM : NORMAL;
        return Math.max(fromStatus, fromHeadroom);
    }
}
