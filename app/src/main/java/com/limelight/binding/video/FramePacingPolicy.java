package com.limelight.binding.video;

import com.limelight.nvstream.jni.HandleReaper;
import com.limelight.nvstream.jni.NightjarPolicyJni;

/**
 * Frame-pacing, V-Sync hold-stamp, output-drain, and display refresh-limit rules delegating core
 * calculations to {@link NightjarPolicyJni}.
 */
public final class FramePacingPolicy {
    /** Native fractional V-Sync hold stamp holder with deterministic close() and GC reclamation. */
    static final class HoldStamp implements AutoCloseable {
        private final long handle;
        private final HandleReaper.Token reaper;
        final long[] out = new long[3];

        HoldStamp() {
            this.handle = NightjarPolicyJni.pacingSlabCreate(NightjarPolicyJni.PACING_SLAB_HOLD_STAMP);
            this.reaper = HandleReaper.register(
                    this,
                    handle,
                    h -> NightjarPolicyJni.pacingSlabDestroy(NightjarPolicyJni.PACING_SLAB_HOLD_STAMP, h));
        }

        boolean step(long releaseNs, long vsyncNs, long intervalNs, long deadlineNs,
                     int refreshes, boolean everyFrame, boolean outputVsyncAvailable) {
            return NightjarPolicyJni.holdStampStep(
                    handle, releaseNs, vsyncNs, intervalNs, deadlineNs, refreshes,
                    everyFrame, outputVsyncAvailable, out);
        }

        @Override
        public void close() {
            reaper.close();
        }
    }
    // Keep a renderer turn finite even if decoder output keeps arriving while we catch up.
    static final int MAX_OUTPUT_DRAIN = 64;

    /** Minimum smooth-mode catch-up age (20 ms, matching video_pacing.rs MIN_SMOOTH_DRAIN_AGE_NS). */
    static final long MIN_SMOOTH_DRAIN_AGE_NS = 20_000_000L;

    /** Max age cap for queued frames (250 ms, matching vsync.rs MAX_QUEUED_FRAME_NS). */
    static final long MAX_QUEUED_FRAME_NS = 250_000_000L;

    static final int MIN_FPS_MILLI_HZ = 1_000;
    static final int MAX_FPS_MILLI_HZ = 1_000_000;

    /** Minimum drain budget per catch-up turn (4 ms, matching video_pacing.rs MIN_OUTPUT_DRAIN_BUDGET_NS). */
    static final long MIN_OUTPUT_DRAIN_BUDGET_NS = 4_000_000L;

    /**
     * The PyroWave presenter's mode for Real VRR, beside the frame pacing values it takes as they
     * are: each frame at the time the shared present clock gives it (present_timing.h, HostTimes).
     */
    static final int PYROWAVE_HOST_TIMES = 4;

    static int pyroWaveMode(int requestedMode, boolean vrr, boolean hostFrameTimes, boolean adaptive) {
        return NightjarPolicyJni.framePacingIntOp(
                0, requestedMode, vrr ? 1 : 0, hostFrameTimes ? 1 : 0, adaptive ? 1 : 0, 0f);
    }

    /**
     * {@code unlockedAboveRefresh}: the player unlocked a frame rate above any the screen reports, as on a TV that
     * reports 60 Hz and shows 90 or 120. On the reported refreshes every other picture would be skipped there, so the
     * paced modes use the PC's frame times, as MediaCodec does (nightjar#231). Lowest latency shows frames as they come.
     */
    static int pyroWaveMode(int requestedMode, boolean vrr, boolean hostFrameTimes, boolean adaptive,
                            boolean unlockedAboveRefresh) {
        return pacesOffReportedRefresh(requestedMode, vrr, unlockedAboveRefresh) ? PYROWAVE_HOST_TIMES
                : pyroWaveMode(requestedMode, vrr, hostFrameTimes, adaptive);
    }

    /** Whether PyroWave leaves the reported refreshes alone for that reason; its display clock has no use then. */
    static boolean pacesOffReportedRefresh(int requestedMode, boolean vrr, boolean unlockedAboveRefresh) {
        return unlockedAboveRefresh && !vrr
                && requestedMode != com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_MIN_LATENCY;
    }

    /** The Vulkan renderer's mode: it paces on the reported refreshes only, so above them it shows frames as they come. */
    static int vulkanMode(int requestedMode, boolean unlockedAboveRefresh) {
        return unlockedAboveRefresh ? com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_MIN_LATENCY
                : requestedMode;
    }

    static boolean usesPyroWaveDisplayClock(int requestedMode, boolean vrr, boolean localDisplay) {
        return NightjarPolicyJni.framePacingBool(0, requestedMode, vrr, localDisplay, false, 0, 0, 0, 0);
    }

    static boolean dropQueuedFrames(int mode) {
        return mode != com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_MAX_SMOOTHNESS
                && mode != com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_CAP_FPS;
    }

    static boolean isFrameDue(long dueNs, long vsyncNs, long vsyncIntervalNs) {
        long half = Math.max(0L, vsyncIntervalNs) / 2L;
        long fromNs = dueNs >= Long.MIN_VALUE + half ? dueNs - half : Long.MIN_VALUE;
        return vsyncNs >= fromNs;
    }

    static boolean balancedPacesOnVsync(boolean hostPhaseLock, boolean dropLateFrames, int fpsMilliHz,
                                        long vsyncIntervalNs) {
        return NightjarPolicyJni.framePacingBool(
                6, 0, hostPhaseLock, dropLateFrames, false, 0, 0, vsyncIntervalNs, fpsMilliHz);
    }

    static long nextFrameTimeNs(long dueNs, long vsyncNs, int fps) {
        return nextFrameTimeNsMilliHz(dueNs, vsyncNs, fps * 1000);
    }

    static long nextFrameTimeNsMilliHz(long dueNs, long vsyncNs, int fpsMilliHz) {
        return nextFrameTimeNsMilliHz(dueNs, vsyncNs, 0, fpsMilliHz);
    }

    static long nextFrameTimeNsMilliHz(long dueNs, long vsyncNs, long vsyncIntervalNs, int fpsMilliHz) {
        return NightjarPolicyJni.framePacingTimeNs(true, dueNs, vsyncNs, vsyncIntervalNs, fpsMilliHz);
    }

    static long frameIntervalNs(int fpsMilliHz) {
        if (fpsMilliHz >= MIN_FPS_MILLI_HZ && fpsMilliHz <= MAX_FPS_MILLI_HZ) {
            return 1_000_000_000_000L / fpsMilliHz;
        }
        throw new IllegalArgumentException("Invalid stream frame rate");
    }

    public static float limitRefreshHz(float askedHz, float startHz, int fps,
                                       RefreshSwitchDiagnosis.Conditions conditions) {
        return NightjarPolicyJni.framePacingLimitRefreshHz(
                askedHz, startHz, fps, conditions.batterySaver, conditions.thermalCritical,
                conditions.peakSettingHz);
    }

    /** limitedFrameRate: the stream is over 3 fps faster than the screen, so Balanced drops the surplus. */
    public static final int LIMIT_ABOVE_SCREEN = -1;
    /** limitedFrameRate: a refresh of 49 Hz or less is taken as bogus, and Balanced shows the stream. */
    public static final int LIMIT_BOGUS_SCREEN = -2;

    public static int limitedFrameRate(int fps, float refreshHz) {
        return NightjarPolicyJni.framePacingIntOp(1, fps, 0, 0, 0, refreshHz);
    }

    static int negotiatedFrameRateMilliHz(int requestedMilliHz, int negotiatedFps) {
        return NightjarPolicyJni.framePacingIntOp(2, requestedMilliHz, negotiatedFps, 0, 0, 0f);
    }

    static boolean schedulesFrames(boolean hostFrameTimes, int framePacing) {
        return hostFrameTimes && (framePacing < 1 || framePacing > 3);
    }

    static boolean recoversDecoderDebt(boolean hostFrameTimes, int framePacing) {
        return !schedulesFrames(hostFrameTimes, framePacing) && !dropQueuedFrames(framePacing);
    }

    /** Whether 1:1 Balanced mode runs display-gated decoder debt recovery (nightjar#7). */
    static boolean recoversBalancedDisplayDebt(boolean scheduled, int framePacing, boolean watchesDisplay) {
        return !scheduled
                && framePacing == com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_BALANCED
                && watchesDisplay;
    }

    static boolean shouldDrainOutput(int mode, long enqueueNs, long nowNs, int fpsMilliHz, int drained) {
        if (drained >= MAX_OUTPUT_DRAIN) {
            return false;
        }
        if (dropQueuedFrames(mode)) {
            return true;
        }
        long maxAge = Math.min(Math.max(frameIntervalNs(fpsMilliHz), MIN_SMOOTH_DRAIN_AGE_NS), MAX_QUEUED_FRAME_NS);
        return enqueueNs > 0 && nowNs > enqueueNs && nowNs - enqueueNs > maxAge;
    }

    static boolean applyOutputPacingFallback(boolean isPyroWave, boolean forcePyroWave,
                                             boolean outputVsyncAvailable, int framePacing) {
        return !isPyroWave && !forcePyroWave && !outputVsyncAvailable
                && framePacing == com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_BALANCED;
    }

    public static int refreshesPerFrame(double refreshHz, double fps, boolean vrr, boolean fractional) {
        return NightjarPolicyJni.vsyncRefreshesPerFrame(refreshHz, fps, vrr, fractional);
    }

    /**
     * Whether Lowest latency can keep a slower game's rhythm on a screen with this refresh rate ({@link SourceBeat}): up to
     * about 60 Hz, and from Android 13 on, which names each refresh's last moment.
     */
    public static boolean latencyKeepsRhythm(double refreshHz) {
        return android.os.Build.VERSION.SDK_INT >= 33 && refreshHz > 0
                && 1e9 / refreshHz >= MediaCodecVsyncPacer.BEAT_MIN_REFRESH_NS;
    }

    /**
     * Whether Lowest latency asks the PC for this stream's pictures 2 ms earlier while Fractional V-Sync is on
     * ({@link MediaCodecVsyncPacer#TURN_ROOM_NS}): at the full rate of a screen at about 120 Hz, where each picture gets a
     * refresh of its own, and that takes Android 13 too.
     */
    public static boolean latencyAsksEarlier(double refreshHz, double fps) {
        long intervalNs = Math.round(1e9 / refreshHz);
        return android.os.Build.VERSION.SDK_INT >= 33 && VsyncTimeline.about120Hz(intervalNs)
                && VsyncTimeline.atPanelRate(Math.round(1e9 / fps), intervalNs);
    }

    static long heldTargetNs(long earliestNs, long lastTargetNs, long vsyncNs, long intervalNs, int refreshes) {
        return heldTargetNs(earliestNs, lastTargetNs, vsyncNs, intervalNs, refreshes, false);
    }

    static long heldTargetNs(long earliestNs, long lastTargetNs, long vsyncNs, long intervalNs, int refreshes,
                             boolean everyFrame) {
        return NightjarPolicyJni.vsyncTiming(
                4, earliestNs, lastTargetNs, vsyncNs, intervalNs, refreshes, everyFrame);
    }

    static final long EARLY_FOR_NS = 2_000_000_000L;
    static final long EARLY_SPARE_NS = 3_000_000L;

    static boolean earlyForTurn(long releaseNs, long turnNs, long intervalNs, long deadlineNs) {
        return NightjarPolicyJni.vsyncTiming(3, releaseNs, turnNs, intervalNs, deadlineNs, 0, false) != 0;
    }

    static long[] heldReportGrid(long vsyncNs, long intervalNs, long anchorNs, int refreshes) {
        long[] out = new long[2];
        heldReportGrid(vsyncNs, intervalNs, anchorNs, refreshes, out);
        return out;
    }

    static void heldReportGrid(long vsyncNs, long intervalNs, long anchorNs, int refreshes, long[] out) {
        NightjarPolicyJni.vsyncHeldReportGrid(vsyncNs, intervalNs, anchorNs, refreshes, out);
    }

    static boolean hasOutputDrainTimeRemaining(long elapsedNs, int fpsMilliHz) {
        if (elapsedNs < 0) {
            return false;
        }
        long intervalNs = frameIntervalNs(fpsMilliHz);
        return elapsedNs < Math.max(intervalNs, MIN_OUTPUT_DRAIN_BUDGET_NS);
    }

    /** Whether the stream frame rate exceeds the display's reported vsync refresh by >2% (nightjar#231). */
    static boolean streamExceedsDisplayRefresh(int fpsMilliHz, long vsyncIntervalNs) {
        if (vsyncIntervalNs <= 0 || vsyncIntervalNs > 1_000_000_000L
                || fpsMilliHz < MIN_FPS_MILLI_HZ || fpsMilliHz > MAX_FPS_MILLI_HZ) {
            return false;
        }
        long frameIv = 1_000_000_000_000L / fpsMilliHz;
        return frameIv * 100L < vsyncIntervalNs * 98L;
    }
}
