package com.limelight.binding.video;

/**
 * Whether Android's refresh rate setting really holds the video's screen. The setting alone doesn't say so: a vendor's
 * system can leave an old value in it, and newer Android lets external screens run faster. A screen that ran above the
 * value while it was set isn't held by it, also when it drops below it later, as many phones do when nobody touches them.
 */
public final class UserLimitProof {
    private int displayId = -1;
    private float limitHz;
    private long countsFromMs;
    private boolean ranAbove;
    private boolean external;

    /** Call with every look at the screen, from the stream's first vote on. {@code settingHz} is 0 without a limit. */
    public void note(long nowMs, int display, boolean externalDisplay, float settingHz, float activeHz) {
        if (display != displayId) {
            displayId = display;
            limitHz = settingHz;
            countsFromMs = nowMs;
            ranAbove = false;
        } else if (settingHz != limitHz) {
            // Changed while we watch: the screen needs a moment to follow.
            limitHz = settingHz;
            countsFromMs = nowMs + RefreshSwitchDiagnosis.Watcher.SETTLE_MS;
            ranAbove = false;
        }
        external = externalDisplay;
        if (nowMs >= countsFromMs && activeHz > limitHz + DisplayFrameRatePolicy.LIMIT_TOLERANCE_HZ) ranAbove = true;
    }

    /** The setting's value from the latest look, 0 on a screen it doesn't hold. */
    public float limitHz() {
        return external || ranAbove ? 0f : limitHz;
    }

    /** Whether {@code limit} may be what keeps the screen at {@code activeHz}. */
    public boolean holds(float limit, float activeHz) {
        return limit > 0f && limit == limitHz() && activeHz <= limit + DisplayFrameRatePolicy.LIMIT_TOLERANCE_HZ;
    }
}
