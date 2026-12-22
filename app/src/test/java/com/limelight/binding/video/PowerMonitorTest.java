package com.limelight.binding.video;

import org.junit.Test;

import static org.junit.Assert.assertEquals;

public class PowerMonitorTest {
    @Test
    public void theDrawIsTheSameInEveryVendorsUnits() {
        // 1.3 A at 3.9 V, in microamperes with either sign, and in milliamperes.
        for (int current : new int[] {-1_300_000, 1_300_000, -1300, 1300}) {
            assertEquals(5070, PowerMonitor.drawMw(current, 3900));
        }
    }

    @Test
    public void whatAndroidDoesNotTellStaysUnknown() {
        assertEquals(-1, PowerMonitor.drawMw(Integer.MIN_VALUE, 3900));
        assertEquals(-1, PowerMonitor.drawMw(0, 3900));
        assertEquals(-1, PowerMonitor.drawMw(1_300_000, 0));
        assertEquals(-1, PowerMonitor.leftMwh(Integer.MIN_VALUE, 3900));
        assertEquals(-1, PowerMonitor.leftMwh(0, 3900));
        assertEquals(15_600, PowerMonitor.leftMwh(4_000_000, 3900));
        assertEquals(Integer.MAX_VALUE, PowerMonitor.leftMwh(Integer.MAX_VALUE, Integer.MAX_VALUE));
    }
}
