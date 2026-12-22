package com.limelight.binding.video;

import static org.junit.Assert.assertEquals;

import org.junit.Test;

/** What the stream tips measure of a picture's way through this device. */
public class TipMeasurementTest {
    private static double[][] timing(double queue, double decode, double handOff, double screen) {
        double[][] timing = new double[FrameLatencyStats.STAGES][4];
        double[] averages = {queue, decode, 0, handOff};
        for (int stage = 0; stage < averages.length; stage++) set(timing, stage, averages[stage]);
        set(timing, FrameLatencyStats.SCREEN_STAGE, screen);
        return timing;
    }

    private static void set(double[][] timing, int stage, double average) {
        if (average < 0) return;
        timing[stage][0] = 60;
        timing[stage][1] = average;
    }

    @Test
    public void theTimeRunsToTheScreenOrToTheHandOffAndNeverToAMixOfBoth() {
        assertEquals(17f, MediaCodecTelemetry.shownMs(timing(1, 4, 7, 12), true), 0.01f);
        assertEquals(7f, MediaCodecTelemetry.shownMs(timing(1, 4, 7, 12), false), 0.01f);
        assertEquals("a second without a report says nothing", -1f, MediaCodecTelemetry.shownMs(timing(1, 4, 7, -1), true), 0f);
    }
}
