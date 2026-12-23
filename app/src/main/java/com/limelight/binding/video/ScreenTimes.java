package com.limelight.binding.video;

import java.util.Arrays;

/**
 * What the screen did with the pictures, for the stream's row in the problem report: how many
 * refreshes each one stood, and how many came a refresh or more after the one they were released
 * for. The plan alone can't tell (#291). Both times are only counted in steps of half a
 * millisecond, so a picture costs two additions, and the refresh is not needed before the row is
 * written or the screen takes another one. Not thread-safe: {@link FrameLatencyStats} calls it under its own lock.
 */
final class ScreenTimes {
    private static final long STEP_NS = 500_000L;
    // Against the planned time from 50 ms before to 150 ms after it. From one picture to the next up to
    // 100 ms: longer ones are pauses.
    private static final int EARLY_STEPS = 100;
    private final int[] offsets = new int[400];
    private final int[] gaps = new int[200];
    /** From refreshes the screen no longer has: stood for none, 1, 2, 3 or more; had a plan; came after it. */
    private final int[] settled = new int[6];
    private long lastNs;
    private int pictures;
    private boolean unmeasured;

    /** One picture the screen showed; plannedNs is the time it was released for, 0 without one. */
    void record(long plannedNs, long presentedNs) {
        if (lastNs != 0 && presentedNs > lastNs) count(gaps, (presentedNs - lastNs) / STEP_NS);
        lastNs = Math.max(lastNs, presentedNs);
        if (plannedNs > 0) count(offsets, Math.floorDiv(presentedNs - plannedNs, STEP_NS) + EARLY_STEPS);
        pictures++;
    }

    /** This device answers with the time it was asked for, so what it said is no measurement. */
    void repeatsThePlan() {
        unmeasured = true;
    }

    /** The decoder starts again: the time in between is no picture's. */
    void pause() {
        lastNs = 0;
    }

    /** The screen had this refresh until now: what was counted so far is counted in it. */
    void settle(long vsyncNs) {
        if (vsyncNs > 0) addTo(settled, vsyncNs);
        Arrays.fill(offsets, 0);
        Arrays.fill(gaps, 0);
        lastNs = 0;
    }

    /** The row's part for a screen with this refresh, or null when nothing is known. */
    String describe(long vsyncNs) {
        if (unmeasured) return "on the screen: not measured, this device only repeats the planned times";
        if (pictures == 0 || vsyncNs <= 0) return null;
        int[] sums = settled.clone();
        addTo(sums, vsyncNs);
        return "on the screen " + pictures + ": stood 1 refresh " + sums[1] + ", 2 " + sums[2] + ", 3 or more " + sums[3] +
                (sums[0] > 0 ? ", replaced within one " + sums[0] : "") +
                (sums[4] > 0 ? ", a refresh or more after their plan " + sums[5] : "");
    }

    private void addTo(int[] sums, long vsyncNs) {
        for (int i = 0; i < gaps.length; i++) {
            sums[(int) Math.min(3, Math.round((i + 0.5) * STEP_NS / vsyncNs))] += gaps[i];
        }
        int planned = 0, usual = 0;
        for (int offset : offsets) planned += offset;
        for (int below = offsets[0]; below * 2 < planned; below += offsets[usual]) usual++;
        sums[4] += planned;
        for (int i = usual + Math.round(vsyncNs / 2f / STEP_NS); i < offsets.length; i++) sums[5] += offsets[i];
    }

    private static void count(int[] steps, long step) {
        if (step >= 0 && step < steps.length) steps[(int) step]++;
    }
}
