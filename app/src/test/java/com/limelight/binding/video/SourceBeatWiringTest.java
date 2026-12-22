package com.limelight.binding.video;

import android.app.Activity;
import android.app.Application;

import com.limelight.preferences.PreferenceConfiguration;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import static com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_BALANCED;
import static com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_MAX_SMOOTHNESS;
import static com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_MIN_LATENCY;
import static org.junit.Assert.*;

/**
 * A 30 fps game in a 60 fps stream whose pictures come out of the decoder just before and just after the last moment
 * for a refresh in turn: every pacing mode keeps each of them for the same time ({@link SourceBeat}).
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class SourceBeatWiringTest {
    private static final long START = 1_000_000_000L;
    private static final long LEAD = 10_000_000L;
    private static final int PICTURES = 240;
    /** When the rhythm is known for sure: the shared rule wants 96 steady pictures. */
    private static final int KNOWN = 110;

    @Before
    public void setUp() {
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
    }

    private static MediaCodecDecoderRenderer renderer(int pacing, long intervalNs) {
        Activity activity = Robolectric.buildActivity(Activity.class).create().get();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
        prefs.framePacing = pacing;
        MediaCodecDecoderRenderer renderer =
                new MediaCodecDecoderRenderer(activity, prefs, null, 0, false, false, "", null);
        renderer.setStreamFrameRateMilliHz(60_000);
        ReflectionHelpers.setField(renderer, "outputVsyncAvailable", true);
        renderer.vsyncIntervalNs = intervalNs;
        renderer.refreshSlotsEnabled = true;
        renderer.sourceBeatEnabled = true;
        return renderer;
    }

    /** Picture i of a game at the period, ready 1 ms before or after the last moment for a refresh in turn. */
    private static long readyNs(int i, long periodNs) {
        return START + i * periodNs + (i % 2 == 0 ? -1_000_000L : 1_000_000L);
    }

    /** The refresh of each picture, 0 where the mode's own rule applies. */
    private static long[] refreshes(MediaCodecDecoderRenderer renderer, long periodNs) {
        long intervalNs = renderer.vsyncIntervalNs;
        long[] out = new long[PICTURES];
        for (int i = 0; i < PICTURES; i++) {
            long readyNs = readyNs(i, periodNs);
            // The last refresh before the picture; START - LEAD + n refreshes are the last moments for one.
            long tick = START + Math.floorDiv(readyNs - START, intervalNs) * intervalNs;
            renderer.onFrameTimeline(tick, tick + 2 * intervalNs, tick + 2 * intervalNs - LEAD);
            renderer.vsyncTimeNs = tick + LEAD - intervalNs;
            renderer.hostFrameClock.onQueued(i, 5_000_000L + i * periodNs / 1000);
            long displayAtNs = renderer.vsyncPacer.beatDisplayNs(i, readyNs);
            out[i] = displayAtNs == 0 ? 0 : displayAtNs + intervalNs / 2;
            if (displayAtNs != 0) assertTrue("in time for its refresh", out[i] - LEAD > readyNs);
        }
        return out;
    }

    @Test public void everyModeKeepsASteadySlowerGamesRhythm() {
        for (int pacing : new int[] {FRAME_PACING_MIN_LATENCY, FRAME_PACING_BALANCED, FRAME_PACING_MAX_SMOOTHNESS}) {
            for (int hz : new int[] {60, 120}) {
                long intervalNs = 1_000_000_000L / hz, periodNs = intervalNs * hz / 30;
                long[] refreshes = refreshes(renderer(pacing, intervalNs), periodNs);
                for (int i = KNOWN; i < PICTURES; i++) {
                    assertNotEquals("mode " + pacing + " at " + hz + " Hz, picture " + i, 0, refreshes[i]);
                    if (i > KNOWN + 8) {
                        assertEquals("mode " + pacing + " at " + hz + " Hz, picture " + i,
                                periodNs, refreshes[i] - refreshes[i - 1], 2);
                    }
                }
            }
        }
    }

    @Test public void withoutItTheSamePicturesStayForOneAndThreeRefreshes() {
        long intervalNs = 1_000_000_000L / 60;
        RefreshSlots slots = new RefreshSlots();
        RefreshSlots.Slot slot = new RefreshSlots.Slot();
        long last = 0;
        for (int i = 0; i < PICTURES; i++) {
            long readyNs = readyNs(i, 2 * intervalNs);
            long tick = START + Math.floorDiv(readyNs - START, intervalNs) * intervalNs;
            slots.plan(readyNs, tick + LEAD - intervalNs, intervalNs, LEAD, slot);
            if (i > 0) assertEquals((i % 2 == 0 ? 1 : 3) * intervalNs, slot.vsyncNs - last, 2);
            last = slot.vsyncNs;
        }
        slots.close();
    }

    @Test public void aGameAtTheStreamsRateKeepsTheModesOwnRule() {
        for (int hz : new int[] {60, 120}) {
            long intervalNs = 1_000_000_000L / hz;
            for (long refresh : refreshes(renderer(FRAME_PACING_BALANCED, intervalNs), 1_000_000_000L / 60)) {
                assertEquals(0, refresh);
            }
        }
    }

    @Test public void otherClocksKeepTheirOwnRule() {
        long intervalNs = 1_000_000_000L / 60;
        MediaCodecDecoderRenderer vrr = renderer(FRAME_PACING_BALANCED, intervalNs);
        vrr.prefs.vrr = true;
        MediaCodecDecoderRenderer hostTimes = renderer(FRAME_PACING_BALANCED, intervalNs);
        hostTimes.hostFrameTimes = true;
        MediaCodecDecoderRenderer off = renderer(FRAME_PACING_BALANCED, intervalNs);
        off.sourceBeatEnabled = false;
        for (MediaCodecDecoderRenderer renderer : new MediaCodecDecoderRenderer[] {vrr, hostTimes, off}) {
            for (long refresh : refreshes(renderer, 2 * intervalNs)) assertEquals(0, refresh);
        }
    }
}
