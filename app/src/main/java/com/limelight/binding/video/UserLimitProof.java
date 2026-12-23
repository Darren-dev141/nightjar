package com.limelight.binding.video;

/**
 * Whether Android's refresh rate setting really holds the device's screen. The setting alone doesn't say so: a vendor's
 * system can leave an old value in it. A screen that ran above the value while it was set isn't held by it, also when it
 * drops below it later, as many phones do when nobody touches them. Newer Android lets external screens run faster, so
 * the setting never counts for them, and they say nothing about the device's own.
 */
public final class UserLimitProof {
    /** Android itself runs some phones above the limit for a moment, such as on the lock screen: one look isn't enough. */
    private static final long ABOVE_MS = 500;
    /** Looks further apart than this belong to two streams. */
    private static final long SAME_STREAM_MS = 3_000;
    private boolean known;
    private float settingHz;
    private long countsFromMs;
    private long lookedAtMs;
    private long aboveSinceMs;
    private boolean above;
    private boolean ranAbove;
    private boolean external;

    /** Call with every look at the screen, from the stream's first vote on. {@code hz} is the setting, 0 without a limit. */
    public void note(long nowMs, boolean externalDisplay, float hz, float activeHz) {
        external = externalDisplay;
        if (external) return;
        if (!known || hz != settingHz) {
            // Changed while we watch: the screen needs a moment to follow.
            countsFromMs = known ? nowMs + RefreshSwitchDiagnosis.Watcher.SETTLE_MS : nowMs;
            known = true;
            settingHz = hz;
            above = ranAbove = false;
        }
        if (nowMs - lookedAtMs > SAME_STREAM_MS) above = false;
        lookedAtMs = nowMs;
        if (nowMs < countsFromMs || activeHz <= hz + DisplayFrameRatePolicy.LIMIT_TOLERANCE_HZ) {
            above = false;
        } else if (!above) {
            above = true;
            aboveSinceMs = nowMs;
        } else if (nowMs - aboveSinceMs >= ABOVE_MS) {
            ranAbove = true;
        }
    }

    /** The setting's value from the latest look, 0 on a screen it doesn't hold. */
    public float limitHz() {
        return external || ranAbove ? 0f : settingHz;
    }

    /** Whether {@code limit} may be what keeps the screen at {@code activeHz}. */
    public boolean holds(float limit, float activeHz) {
        return limit > 0f && limit == limitHz() && activeHz <= limit + DisplayFrameRatePolicy.LIMIT_TOLERANCE_HZ;
    }
}
