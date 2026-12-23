package com.limelight.binding.video;

import org.junit.Test;

import static org.junit.Assert.*;

/** The problem report says what the screen did with the pictures, not only what was planned (#291). */
public class ScreenTimesTest {
    private static final long INTERVAL_120 = 8_333_333L;
    /** Half a refresh from the planned time to the refresh, and two in the compositor. */
    private static final long USUAL = INTERVAL_120 / 2 + 2 * INTERVAL_120;
    private final ScreenTimes screen = new ScreenTimes();
    private long refresh = 1_000_000_000L;

    /** A picture planned `later` refreshes before the one it is shown at, `after` refreshes after the last one. */
    private void show(int after, int later) {
        refresh += after * INTERVAL_120;
        screen.record(refresh - USUAL - later * INTERVAL_120, refresh + 200_000L * (refresh / INTERVAL_120 % 3 - 1));
    }

    @Test public void saysHowLongPicturesStoodAndWhichCameAfterTheirPlan() {
        for (int i = 0; i < 101; i++) show(1, 0);
        show(2, 1);
        for (int i = 0; i < 20; i++) show(1, 0);
        show(4, 3);
        assertEquals("on the screen 123: stood 1 refresh 120, 2 1, 3 or more 1, a refresh or more after their plan 2",
                screen.describe(INTERVAL_120));
    }

    @Test public void aSlowerGameIsNoFaultAndAPauseIsNoPicture() {
        for (int i = 0; i < 31; i++) show(2, 0);
        // Two seconds without a picture, then the decoder starts again.
        show(240, 0);
        screen.pause();
        show(3, 0);
        assertEquals("on the screen 33: stood 1 refresh 0, 2 30, 3 or more 0, a refresh or more after their plan 0",
                screen.describe(INTERVAL_120));
    }

    @Test public void aNewRefreshRateLeavesTheCountsOfTheOldOne() {
        for (int i = 0; i < 31; i++) show(1, 0);
        show(2, 1);
        // The screen goes to 60 Hz: the same pictures a second would read as two refreshes each.
        screen.settle(INTERVAL_120);
        for (int i = 0; i < 21; i++) show(2, 0);
        show(4, 2);
        assertEquals("on the screen 54: stood 1 refresh 50, 2 2, 3 or more 0, a refresh or more after their plan 2",
                screen.describe(2 * INTERVAL_120));
    }

    @Test public void twoPicturesInOneRefreshAreNamed() {
        show(1, 0);
        show(1, 0);
        screen.record(0, refresh + 1_000_000L);
        assertEquals("on the screen 3: stood 1 refresh 1, 2 0, 3 or more 0, replaced within one 1, a refresh or more after their plan 0",
                screen.describe(INTERVAL_120));
    }

    @Test public void aDeviceThatRepeatsThePlanIsNoMeasurement() {
        assertNull("nothing known yet", screen.describe(INTERVAL_120));
        show(1, 0);
        assertNull("no refresh to count in", screen.describe(0));
        screen.repeatsThePlan();
        assertEquals("on the screen: not measured, this device only repeats the planned times", screen.describe(INTERVAL_120));
    }
}
