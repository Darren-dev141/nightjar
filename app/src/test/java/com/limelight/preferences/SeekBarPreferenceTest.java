package com.limelight.preferences;

import com.limelight.ui.BitrateSlider;

import org.junit.Test;

import static org.junit.Assert.*;

public class SeekBarPreferenceTest {
    private static final int MIN = 500, MAX = 500000;

    @Test
    public void logScaleGivesTheCommonLanRangeAUsableShareOfTheSlider() {
        int from = SeekBarPreference.logValueToPosition(10000, MIN, MAX);
        int to = SeekBarPreference.logValueToPosition(80000, MIN, MAX);
        // A linear 0.5-500 Mbps slider gives 10-80 Mbps 14% of its travel
        assertTrue(to - from > SeekBarPreference.LOG_POSITIONS * 28 / 100);
        assertEquals(MIN, SeekBarPreference.positionToLogValue(0, MIN, MAX));
        assertEquals(MAX, SeekBarPreference.positionToLogValue(SeekBarPreference.LOG_POSITIONS, MIN, MAX));
    }

    @Test
    public void storedKbpsValuesRoundTripThroughTheSlider() {
        for (int kbps : new int[] {10000, 20000, 40000, 80000, 150000, 280000}) {
            int position = SeekBarPreference.logValueToPosition(kbps, MIN, MAX);
            assertEquals(kbps, SeekBarPreference.positionToLogValue(position, MIN, MAX));
        }
    }

    @Test
    public void logValuesSnapToReadableSteps() {
        for (int position = 0; position <= SeekBarPreference.LOG_POSITIONS; position++) {
            int value = SeekBarPreference.positionToLogValue(position, MIN, MAX);
            assertEquals(0, value % 500);
            if (value >= 10000 && value < 100000) {
                assertEquals("1 Mbps steps in the LAN range", 0, value % 1000);
            }
        }
    }

    @Test
    public void nudgeStepsToTheNextWholeStepAndStaysInRange() {
        assertEquals(21000, SeekBarPreference.nudge(20000, true, true, 500, MIN, MAX));
        assertEquals(19000, SeekBarPreference.nudge(20000, false, true, 500, MIN, MAX));
        assertEquals(20000, SeekBarPreference.nudge(19400, true, true, 500, MIN, MAX));
        assertEquals(9500, SeekBarPreference.nudge(10000, false, true, 500, MIN, MAX));
        assertEquals(105000, SeekBarPreference.nudge(100000, true, true, 500, MIN, MAX));
        assertEquals(MAX, SeekBarPreference.nudge(MAX, true, true, 500, MIN, MAX));
        assertEquals(MIN, SeekBarPreference.nudge(MIN, false, true, 500, MIN, MAX));
        assertEquals(55, SeekBarPreference.nudge(50, true, false, 5, 50, 200));
    }

    @Test
    public void linearRangesBelowZeroShiftThroughTheSlider() {
        assertEquals(0, SeekBarPreference.linearValueToPosition(-20, -20, 20));
        assertEquals(20, SeekBarPreference.linearValueToPosition(0, -20, 20));
        assertEquals(40, SeekBarPreference.linearValueToPosition(20, -20, 20));
        assertEquals(-20, SeekBarPreference.linearPositionToValue(0, -20, 20, 1));
        assertEquals(-7, SeekBarPreference.linearPositionToValue(13, -20, 20, 1));
        assertEquals(20, SeekBarPreference.linearPositionToValue(40, -20, 20, 1));
        for (int value = -20; value <= 20; value++) {
            int position = SeekBarPreference.linearValueToPosition(value, -20, 20);
            assertEquals(value, SeekBarPreference.linearPositionToValue(position, -20, 20, 1));
        }
    }

    @Test
    public void nudgeCrossesZeroOneStepAtATime() {
        assertEquals(0, SeekBarPreference.nudge(-1, true, false, 1, -20, 20));
        assertEquals(-1, SeekBarPreference.nudge(0, false, false, 1, -20, 20));
        assertEquals(-20, SeekBarPreference.nudge(-20, false, false, 1, -20, 20));
        assertEquals(-5, SeekBarPreference.nudge(-7, true, false, 5, -20, 20));
        assertEquals(-10, SeekBarPreference.nudge(-7, false, false, 5, -20, 20));
    }

    @Test
    public void pyroWaveExtendedLogRangeRoundTripsUpTo8GbpsWhileKeepingLanPrecision() {
        int pyroMax = com.limelight.nvstream.StreamConfiguration.PYROWAVE_MAX_BITRATE_KBPS;
        assertEquals(8_000_000, pyroMax);
        int from = SeekBarPreference.logValueToPosition(10_000, MIN, pyroMax);
        int to = SeekBarPreference.logValueToPosition(80_000, MIN, pyroMax);
        assertTrue("10–80 Mbps keeps >20% of the log slider even at 8 Gbps max",
                to - from > SeekBarPreference.LOG_POSITIONS * 20 / 100);
        for (int kbps : new int[] {20_000, 100_000, 1_500_000, 2_750_000, 5_000_000, 8_000_000}) {
            int pos = SeekBarPreference.logValueToPosition(kbps, MIN, pyroMax);
            assertEquals(kbps, SeekBarPreference.positionToLogValue(pos, MIN, pyroMax));
        }
        assertEquals(pyroMax, SeekBarPreference.nudge(pyroMax, true, true, 500, MIN, pyroMax));
    }

    /** Above 2 Gbps the row steps like the slider in the stream menu, whose steps are the desktop's. */
    @Test
    public void above2GbpsTheStepsAreTheStreamMenus() {
        int pyroMax = com.limelight.nvstream.StreamConfiguration.PYROWAVE_MAX_BITRATE_KBPS;
        int from = 2_000_000, steps = 0;
        while (from < pyroMax) {
            int next = BitrateSlider.kbps(BitrateSlider.progress(from, true) + 1, true);
            assertEquals(next, SeekBarPreference.nudge(from, true, true, 500, MIN, pyroMax));
            assertEquals(from, SeekBarPreference.nudge(next, false, true, 500, MIN, pyroMax));
            from = next;
            steps++;
        }
        assertEquals("250 Mbps up to 4 Gbps, 500 Mbps from there", 16, steps);
    }
}
