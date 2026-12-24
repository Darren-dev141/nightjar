package com.limelight.binding.video;

import android.view.Display;

/**
 * A screen that doesn't stay at the rate the stream asks for, whatever the app tries, such as a tablet that moves
 * between 60 and 90 Hz by itself while 120 is asked for. After {@link #TRIES} tries in a stream that brought the rate
 * back for less than {@link #STAYED_MS}, the stream takes a lower rate that the screen does run at, and asks this
 * screen for nothing else until it ends. A screen that only dips now and then keeps its rate, and so does one with
 * no lower rate that is fast enough for the stream.
 */
public final class RefusedRefreshRate {
    static final int TRIES = 2;
    static final long STAYED_MS = 30_000;

    private float askedHz;
    private int failedTries;
    private boolean there;
    private long thereSinceMs;
    /** The fastest rate below the vote that the screen ran at instead. */
    private float ranAtHz;
    private float takenHz;
    private int displayId = Display.INVALID_DISPLAY;
    private int width;
    private int height;

    /**
     * Call with every look at the screen while the stream asks for {@code voteHz}. True when the stream has to ask
     * anew, because the rate it had taken belonged to another screen.
     */
    public boolean look(long nowMs, float voteHz, int streamFps, Display display) {
        Display.Mode mode = display.getMode();
        boolean askAnew = false;
        if (!isScreen(display)) {
            // Another screen, or the other side of a foldable, has shown nothing yet.
            displayId = display.getDisplayId();
            width = mode.getPhysicalWidth();
            height = mode.getPhysicalHeight();
            askAnew = takenHz > 0f;
            askedHz = takenHz = 0f;
        }
        if (takenHz(streamFps, display) > 0f) {
            // Should the stream become faster than this rate, the tries count from the first again.
            askedHz = 0f;
            return false;
        }
        if (Math.abs(voteHz - askedHz) > 0.01f) {
            askedHz = voteHz;
            failedTries = 0;
            there = false;
            ranAtHz = 0f;
        }
        if (!RefreshSwitchDiagnosis.holds(voteHz, mode.getRefreshRate())) {
            there = false;
            if (mode.getRefreshRate() < voteHz) ranAtHz = Math.max(ranAtHz, mode.getRefreshRate());
        } else if (!there) {
            there = true;
            thereSinceMs = nowMs;
        } else if (nowMs - thereSinceMs >= STAYED_MS) {
            failedTries = 0;
            ranAtHz = 0f;
        }
        return askAnew;
    }

    /**
     * A try to get {@code voteHz} back has failed. Returns the rate to take instead from now on: the fastest up to what
     * the screen ran at that shows the stream evenly, else the fastest. 0 to go on as before, because it was the first
     * try or every such rate is below the stream's.
     */
    public float tryFailed(float voteHz, int streamFps, Display display) {
        if (++failedTries < TRIES || !isScreen(display)) return 0f;
        float lower = DisplayFrameRatePolicy.withinUserLimit(voteHz, ranAtHz, streamFps, display);
        if (lower >= voteHz || !fitsStream(lower, streamFps)) return 0f;
        takenHz = lower;
        return lower;
    }

    /** The rate taken for this screen, 0 without one or when the stream has become faster than that. */
    public float takenHz(int streamFps, Display display) {
        return takenHz > 0f && fitsStream(takenHz, streamFps) && isScreen(display) ? takenHz : 0f;
    }

    private static boolean fitsStream(float hz, int streamFps) {
        return hz >= streamFps - DisplayFrameRatePolicy.LIMIT_TOLERANCE_HZ;
    }

    private boolean isScreen(Display display) {
        if (display == null || display.getDisplayId() != displayId) return false;
        Display.Mode mode = display.getMode();
        return mode.getPhysicalWidth() == width && mode.getPhysicalHeight() == height;
    }
}
