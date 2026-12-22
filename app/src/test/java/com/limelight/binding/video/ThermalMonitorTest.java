package com.limelight.binding.video;

import android.os.PowerManager;

import org.junit.Test;

import static org.junit.Assert.assertEquals;

public class ThermalMonitorTest {
    @Test
    public void heatChangesTheStreamOnlyWithThermalProtection() {
        // Issue 56: a hot TV stick halved its bitrate every stream with no setting to stop it.
        for (int level : new int[] {ThermalMonitor.NORMAL, ThermalMonitor.WARM, ThermalMonitor.HOT}) {
            assertEquals(ThermalMonitor.NORMAL, ThermalMonitor.forAdaptation(false, level));
            assertEquals(level, ThermalMonitor.forAdaptation(true, level));
        }
    }

    @Test
    public void headroomForecastLeadsThermalStatus() {
        assertEquals(ThermalMonitor.NORMAL, ThermalMonitor.levelFor(0.5f, PowerManager.THERMAL_STATUS_NONE));
        assertEquals(ThermalMonitor.WARM, ThermalMonitor.levelFor(0.8f, PowerManager.THERMAL_STATUS_LIGHT));
        assertEquals(ThermalMonitor.HOT, ThermalMonitor.levelFor(0.95f, PowerManager.THERMAL_STATUS_NONE));
    }

    @Test
    public void thePhoneCountsAsSlowedDownOnlyOnceItIs() {
        assertEquals(false, ThermalMonitor.throttles(0.95f, PowerManager.THERMAL_STATUS_MODERATE));
        assertEquals(false, ThermalMonitor.throttles(Float.NaN, PowerManager.THERMAL_STATUS_MODERATE));
        assertEquals(true, ThermalMonitor.throttles(1f, PowerManager.THERMAL_STATUS_MODERATE));
        assertEquals(true, ThermalMonitor.throttles(Float.NaN, PowerManager.THERMAL_STATUS_SEVERE));
    }

    @Test
    public void aHeadroomBeyondItsLimitCountsOnlyWithAStatusToMatch() {
        // A TCL TV reports no heat and a headroom over 1.0 at once: every stream on it warned of heat.
        assertEquals(false, ThermalMonitor.throttles(1.4f, PowerManager.THERMAL_STATUS_NONE));
        assertEquals(ThermalMonitor.NORMAL, ThermalMonitor.levelFor(1.4f, PowerManager.THERMAL_STATUS_NONE));
        assertEquals(true, ThermalMonitor.throttles(1.4f, PowerManager.THERMAL_STATUS_LIGHT));
        assertEquals(ThermalMonitor.HOT, ThermalMonitor.levelFor(1.4f, PowerManager.THERMAL_STATUS_LIGHT));
    }

    @Test
    public void statusAloneWorksWithoutHeadroom() {
        assertEquals(ThermalMonitor.NORMAL, ThermalMonitor.levelFor(Float.NaN, PowerManager.THERMAL_STATUS_LIGHT));
        assertEquals(ThermalMonitor.WARM, ThermalMonitor.levelFor(Float.NaN, PowerManager.THERMAL_STATUS_MODERATE));
        assertEquals(ThermalMonitor.HOT, ThermalMonitor.levelFor(-1, PowerManager.THERMAL_STATUS_CRITICAL));
    }
}
