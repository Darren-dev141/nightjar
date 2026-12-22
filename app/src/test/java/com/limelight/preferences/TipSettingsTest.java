package com.limelight.preferences;

import static org.junit.Assert.assertEquals;

import com.limelight.binding.video.DisplayModeChoice.Mode;

import org.junit.Test;

import java.util.Arrays;
import java.util.Collections;

/** What a stream tip knows about the screen: a frame rate no mode shows evenly must not be suggested. */
public class TipSettingsTest {
    @Test
    public void onlyModesOfTheSameSizeCount() {
        Mode now = new Mode(2560, 1440, 119.88f);
        assertEquals(Arrays.asList(120, 60), TipSettings.screenHz(now, Arrays.asList(
                new Mode(2560, 1440, 59.94f), now, new Mode(1920, 1080, 90f), new Mode(2560, 1440, 60f))));
        assertEquals(Collections.singletonList(120), TipSettings.screenHz(now, Collections.emptyList()));
    }
}
