package com.limelight.binding.video;

import android.app.Activity;
import android.app.Application;
import android.media.MediaFormat;

import com.limelight.preferences.PreferenceConfiguration;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.List;

import static org.junit.Assert.*;

/** A new video size counts as shown only once a picture of that size was drawn on the screen. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class MediaCodecShownFrameTest {
    private final List<String> shown = new ArrayList<>();
    private MediaCodecDecoderRenderer renderer;

    @Before public void decoderOnTheFirstSize() {
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
        renderer = new MediaCodecDecoderRenderer(Robolectric.buildActivity(Activity.class).get(), prefs, null, 0,
                false, false, "", null);
        outputFormat(1972, 1248, 1972, 1248);
        renderer.reconfigure.noteOutput(1_000);
    }

    @Test
    public void aLateReportOfTheSizeBeforeDoesNotCount() {
        watch();
        renderer.reconfigure.noteShown(1_000);
        renderer.reconfigure.noteShown(2_000);
        assertEquals("told once", List.of("1972x1248"), shown);

        // The encoder pads the new size to whole blocks.
        outputFormat(2448, 1856, 2448, 1848);
        renderer.reconfigure.noteShown(3_000);
        renderer.reconfigure.noteOutput(5_000);
        renderer.reconfigure.noteOutput(6_000);
        renderer.reconfigure.noteShown(4_000);
        assertEquals("no picture of the new size was drawn", 1, shown.size());
        // The first one was dropped; a later one counts as well.
        renderer.reconfigure.noteShown(6_000);
        renderer.reconfigure.noteShown(7_000);
        assertEquals(List.of("1972x1248", "2448x1848"), shown);
    }

    @Test
    public void aNewWatchIsToldTheSizeOnTheScreenNow() {
        renderer.reconfigure.noteShown(1_000);
        assertTrue("nobody asked", shown.isEmpty());
        watch();
        renderer.reconfigure.noteShown(2_000);
        watch();
        renderer.reconfigure.noteShown(3_000);
        assertEquals(List.of("1972x1248", "1972x1248"), shown);
        renderer.watchShownFrames(null);
        outputFormat(2448, 1848, 2448, 1848);
        renderer.reconfigure.noteOutput(4_000);
        renderer.reconfigure.noteShown(4_000);
        assertEquals(2, shown.size());
    }

    private void watch() {
        renderer.watchShownFrames((width, height) -> shown.add(width + "x" + height));
    }

    private void outputFormat(int width, int height, int askedWidth, int askedHeight) {
        renderer.expectedWidth = askedWidth;
        renderer.expectedHeight = askedHeight;
        renderer.outputFormat = MediaFormat.createVideoFormat("video/hevc", width, height);
        renderer.reconfigure.updateShownSize();
    }
}
