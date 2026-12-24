package com.limelight.binding.video;

import android.app.Activity;
import android.app.Application;
import android.media.MediaCodec;
import android.media.MediaFormat;

import com.limelight.binding.audio.AvSyncOffset;
import com.limelight.preferences.PreferenceConfiguration;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.shadows.ShadowMediaCodec;
import org.robolectric.util.ReflectionHelpers;

import static com.limelight.binding.video.MediaCodecPhaseReportTest.unconstructed;
import static com.limelight.binding.video.MediaCodecVsyncPacer.BEAT_HANDOFF_NS;
import static com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_BALANCED;
import static com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_CAP_FPS;
import static com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_MAX_SMOOTHNESS;
import static com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_MIN_LATENCY;
import static org.junit.Assert.*;

/**
 * A 30 fps game in a 60 fps stream whose pictures come out of the decoder just before and just after the last moment
 * for a refresh in turn: every pacing mode but Lowest latency keeps each of them for the same time ({@link SourceBeat}).
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class, shadows = SourceBeatWiringTest.StampCodec.class)
public class SourceBeatWiringTest {
    private static final long START = 1_000_000_000L;
    private static final long REFRESH = 1_000_000_000L / 60;
    private static final long LEAD = 10_000_000L;
    private static final int PICTURES = 240;
    /** When the rhythm is known for sure: the shared rule wants 96 steady pictures. */
    private static final int KNOWN = 110;

    @Before
    public void setUp() {
        AvSyncOffset.clearAvOffset(); // a picture shown by an earlier test holds its delay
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

    /** Picture i of a game at the period, ready 1 ms before or after the last moment to be shown at a refresh in turn. */
    private static long readyNs(int i, long periodNs) {
        return START - BEAT_HANDOFF_NS + i * periodNs + (i % 2 == 0 ? -1_000_000L : 1_000_000L);
    }

    /** The screen's times as the app knows them at readyNs: START + n refreshes are the last moments for one. */
    private static void showTimeline(MediaCodecDecoderRenderer renderer, long readyNs) {
        long intervalNs = renderer.vsyncIntervalNs;
        long tick = START + Math.floorDiv(readyNs - START, intervalNs) * intervalNs;
        renderer.onFrameTimeline(tick, tick + 2 * intervalNs, tick + 2 * intervalNs - LEAD);
        renderer.vsyncTimeNs = tick + LEAD - intervalNs;
    }

    /** The whole way of decoded pictures through the presenter: the time stamp the codec got with each, 0 without. */
    private static long[] stamps(MediaCodecDecoderRenderer renderer, long[] readyNs, long[] hostNs) throws Exception {
        long[] stamps = StampCodec.stamps = new long[readyNs.length];
        MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
        renderer.videoDecoder = MediaCodec.createDecoderByType("video/avc");
        try {
            for (int i = 0; i < readyNs.length; i++) {
                showTimeline(renderer, readyNs[i]);
                renderer.testClockNs = readyNs[i];
                info.presentationTimeUs = i + 1;
                renderer.hostFrameClock.onQueued(info.presentationTimeUs, 5_000_000L + hostNs[i] / 1000);
                long inputNs = readyNs[i] - 2_000_000L;
                renderer.frameLatencyStats.onDecoderInput(i + 1, info.presentationTimeUs, inputNs, inputNs, inputNs, (char) 0);
                renderer.numFramesIn = i + 1;
                renderer.framePresenter.handleDecodedOutput(i, readyNs[i], info, readyNs[i]);
            }
        } finally {
            renderer.videoDecoder.release();
        }
        return stamps;
    }

    /** The refresh a picture handed over at readyNs with this time stamp is shown at. */
    private static long shownAt(long stampNs, long readyNs, long intervalNs) {
        long dueNs = Math.max(stampNs, readyNs + LEAD) - START - LEAD;
        return START + LEAD - Math.floorDiv(-dueNs, intervalNs) * intervalNs;
    }

    /** The refresh of each picture, 0 where the mode's own rule applies. */
    private static long[] refreshes(MediaCodecDecoderRenderer renderer, long periodNs) {
        long intervalNs = renderer.vsyncIntervalNs;
        long[] out = new long[PICTURES];
        for (int i = 0; i < PICTURES; i++) {
            long readyNs = readyNs(i, periodNs);
            showTimeline(renderer, readyNs);
            renderer.hostFrameClock.onQueued(i, 5_000_000L + i * periodNs / 1000);
            long displayAtNs = renderer.vsyncPacer.beatDisplayNs(i, readyNs);
            out[i] = displayAtNs == 0 ? 0 : displayAtNs + intervalNs / 2;
            if (displayAtNs != 0) {
                assertTrue("in time for its refresh, with the hand-over", out[i] - LEAD - BEAT_HANDOFF_NS >= readyNs);
            }
        }
        return out;
    }

    @Test public void everyModeKeepsASteadySlowerGamesRhythm() {
        for (int pacing : new int[] {FRAME_PACING_BALANCED, FRAME_PACING_CAP_FPS, FRAME_PACING_MAX_SMOOTHNESS}) {
            MediaCodecDecoderRenderer renderer = renderer(pacing, REFRESH);
            long[] refreshes = refreshes(renderer, 2 * REFRESH);
            for (int i = KNOWN; i < PICTURES; i++) {
                assertNotEquals("mode " + pacing + ", picture " + i, 0, refreshes[i]);
                if (i > KNOWN + 8) {
                    assertEquals("mode " + pacing + ", picture " + i, 2 * REFRESH, refreshes[i] - refreshes[i - 1], 2);
                }
            }
            assertFalse("mode " + pacing + ": the PC hears so", renderer.leavesSlowerGamesToPc());
        }
    }

    /** From the decoder to the codec's release, on both of the presenter's ways: at once, and Balanced's vsync queue. */
    @Test public void thePresenterReleasesEveryModesPicturesInTheRhythm() throws Exception {
        for (int pacing : new int[] {FRAME_PACING_BALANCED, FRAME_PACING_CAP_FPS, FRAME_PACING_MAX_SMOOTHNESS}) {
            long[] readyNs = new long[PICTURES], hostNs = new long[PICTURES];
            for (int i = 0; i < PICTURES; i++) {
                readyNs[i] = readyNs(i, 2 * REFRESH);
                hostNs[i] = i * 2 * REFRESH;
            }
            MediaCodecDecoderRenderer renderer = renderer(pacing, REFRESH);
            long[] stamps = stamps(renderer, readyNs, hostNs);
            String mode = "mode " + pacing + ", picture ";
            // Without a PC that takes phase reports Balanced releases on the vsync callback.
            assertEquals(mode, pacing == FRAME_PACING_BALANCED ? PICTURES : 0, renderer.balancedOnVsync);
            for (int i = KNOWN + 9; i < PICTURES; i++) {
                assertNotEquals(mode + i, 0, stamps[i]);
                assertEquals(mode + i, 2 * REFRESH, stamps[i] - stamps[i - 1], 2);
            }
        }
    }

    /**
     * A 30 fps menu goes over to a game at the screen's full rate while its last picture waits for the rhythm: at most
     * one picture is not seen, none is stamped before the one that still waits, and none waits longer than a refresh.
     */
    @Test public void aGameThatSpeedsUpLosesOnePictureAtMostAndNoTimeStampGoesBack() throws Exception {
        for (int pacing : new int[] {FRAME_PACING_BALANCED, FRAME_PACING_MAX_SMOOTHNESS}) {
            int last = 120, all = last + 60;
            long[] readyNs = new long[all], hostNs = new long[all];
            for (int i = 0; i < all; i++) {
                boolean slow = i <= last;
                readyNs[i] = slow ? readyNs(i, 2 * REFRESH) : readyNs[i - 1] + REFRESH;
                hostNs[i] = slow ? i * 2 * REFRESH : hostNs[i - 1] + REFRESH;
            }
            MediaCodecDecoderRenderer renderer = renderer(pacing, REFRESH);
            // As with an 8.1 PC: Balanced then releases a full rate game's pictures as they come out as well.
            renderer.hostPhaseLock = true;
            long[] stamps = stamps(renderer, readyNs, hostNs);
            assertEquals("mode " + pacing, 0, renderer.balancedOnVsync);
            assertEquals("mode " + pacing + ": the last slow picture waits", REFRESH,
                    shownAt(stamps[last], readyNs[last], REFRESH) - shownAt(0, readyNs[last], REFRESH));
            int lost = 0;
            for (int i = last + 1; i < all; i++) {
                // Equal: a surplus picture may share the refresh of the one before, which counts as lost.
                assertTrue("mode " + pacing + ", picture " + i + " goes back by " + (stamps[i - 1] - stamps[i]),
                        stamps[i] >= stamps[i - 1]);
                long shown = shownAt(stamps[i], readyNs[i], REFRESH);
                if (shown == shownAt(stamps[i - 1], readyNs[i - 1], REFRESH)) lost++;
                assertTrue("mode " + pacing + ", picture " + i, shown - shownAt(0, readyNs[i], REFRESH) <= REFRESH);
            }
            assertTrue("mode " + pacing + ": " + lost + " not seen", lost <= 1);
        }
    }

    /** Pictures out of the decoder 3 ms before the last moment for a refresh, one of them written only 4 ms later. */
    @Test public void aPictureStillBeingWrittenWaitsForTheRefreshItReaches() {
        long[] refresh = new long[2];
        for (int written = 0; written < 2; written++) {
            MediaCodecDecoderRenderer renderer = renderer(FRAME_PACING_BALANCED, REFRESH);
            renderer.writtenTimes.start(written * 4_000_000L, null, renderer.vsyncPacer);
            for (int i = 0; i < PICTURES; i++) {
                long readyNs = START - 3_000_000L + i * 2 * REFRESH;
                showTimeline(renderer, readyNs);
                renderer.hostFrameClock.onQueued(i, 5_000_000L + i * 2 * REFRESH / 1000);
                refresh[written] = renderer.vsyncPacer.beatDisplayNs(i, readyNs);
            }
            assertNotEquals(0, refresh[written]);
        }
        assertEquals(REFRESH, refresh[1] - refresh[0], 2);
    }

    @Test public void withoutItTheSamePicturesStayForOneAndThreeRefreshes() {
        long intervalNs = 1_000_000_000L / 60;
        RefreshSlots slots = new RefreshSlots();
        RefreshSlots.Slot slot = new RefreshSlots.Slot();
        long last = 0;
        for (int i = 0; i < PICTURES; i++) {
            long readyNs = readyNs(i, 2 * intervalNs) + BEAT_HANDOFF_NS;
            long tick = START + Math.floorDiv(readyNs - START, intervalNs) * intervalNs;
            slots.plan(readyNs, tick + LEAD - intervalNs, intervalNs, LEAD, RefreshSlots.WHILE_NEEDED, slot);
            if (i > 0) assertEquals((i % 2 == 0 ? 1 : 3) * intervalNs, slot.vsyncNs - last, 2);
            last = slot.vsyncNs;
        }
        slots.close();
    }

    @Test public void aGameAtTheStreamsRateKeepsTheModesOwnRule() {
        MediaCodecDecoderRenderer renderer = renderer(FRAME_PACING_BALANCED, REFRESH);
        for (long refresh : refreshes(renderer, REFRESH)) assertEquals(0, refresh);
        assertFalse("no reason to leave slower games to the PC", renderer.leavesSlowerGamesToPc());
    }

    /**
     * Where the rule can't be used the pictures keep the mode's own rule. The PC has slower games from the start then, but
     * only on the device's own screen at a fixed refresh rate up to about 60 Hz that the stream doesn't exceed, and not
     * with Lowest latency.
     */
    @Test public void onlyOnItsOwnSlowScreenAreSlowerGamesLeftToThePc() {
        MediaCodecDecoderRenderer vrr = renderer(FRAME_PACING_BALANCED, REFRESH);
        vrr.prefs.vrr = true;
        MediaCodecDecoderRenderer hostTimes = renderer(FRAME_PACING_BALANCED, REFRESH);
        hostTimes.hostFrameTimes = true;
        MediaCodecDecoderRenderer off = renderer(FRAME_PACING_BALANCED, REFRESH);
        off.sourceBeatEnabled = false;
        MediaCodecDecoderRenderer lowestLatency = renderer(FRAME_PACING_MIN_LATENCY, REFRESH);
        MediaCodecDecoderRenderer externalScreen = renderer(FRAME_PACING_MAX_SMOOTHNESS, REFRESH);
        ReflectionHelpers.setField(externalScreen, "outputVsyncAvailable", false);
        MediaCodecDecoderRenderer aboveTheScreen = renderer(FRAME_PACING_BALANCED, REFRESH);
        aboveTheScreen.setStreamFrameRateMilliHz(120_000);
        MediaCodecDecoderRenderer offOnAFastScreen = renderer(FRAME_PACING_BALANCED, 1_000_000_000L / 120);
        offOnAFastScreen.sourceBeatEnabled = false;
        MediaCodecDecoderRenderer[] renderers = {off, hostTimes, aboveTheScreen, vrr, lowestLatency, externalScreen,
                offOnAFastScreen, renderer(FRAME_PACING_BALANCED, 1_000_000_000L / 90),
                renderer(FRAME_PACING_BALANCED, 1_000_000_000L / 120),
                renderer(FRAME_PACING_BALANCED, 0)};
        for (int i = 0; i < renderers.length; i++) {
            assertEquals("renderer " + i, i == 0, renderers[i].leavesSlowerGamesToPc());
            long periodNs = renderers[i].vsyncIntervalNs == 1_000_000_000L / 90 ? 3_000_000_000L / 90 : 2 * REFRESH;
            if (renderers[i].vsyncIntervalNs == 0) continue;
            for (long refresh : refreshes(renderers[i], periodNs)) assertEquals("renderer " + i, 0, refresh);
        }
    }

    /** These can also begin in the middle of a stream. */
    @Test public void anUpscalerOrABluetoothDelayLeavesSlowerGamesToThePcAtOnceButNotVulkan() throws Exception {
        MediaCodecDecoderRenderer renderer = renderer(FRAME_PACING_BALANCED, REFRESH);
        assertFalse(renderer.leavesSlowerGamesToPc());
        renderer.upscaler = unconstructed(GlesUpscaler.class);
        assertTrue("upscaler", renderer.leavesSlowerGamesToPc());
        renderer.vsyncIntervalNs = 1_000_000_000L / 120;
        assertFalse("upscaler on a faster screen", renderer.leavesSlowerGamesToPc());
        renderer.vsyncIntervalNs = REFRESH;
        renderer.upscaler = null;
        renderer.vulkanRenderer = new VulkanRendererBridge(0);
        assertFalse("Vulkan", renderer.leavesSlowerGamesToPc());
        renderer.vulkanRenderer = null;
        assertFalse(renderer.leavesSlowerGamesToPc());
        try {
            AvSyncOffset.updateAvOffset(true, 150);
            assertTrue("Bluetooth delay", renderer.leavesSlowerGamesToPc());
            for (long refresh : refreshes(renderer, 2 * REFRESH)) assertEquals(0, refresh);
        } finally {
            AvSyncOffset.clearAvOffset();
        }
        assertFalse(renderer.leavesSlowerGamesToPc());
    }

    /** An uneven emulator: 25, 42 and 33 ms in turn, no rhythm to keep. */
    @Test public void aGameTheRuleDoesNotFollowGoesToThePcAndIsTriedAgain() {
        MediaCodecDecoderRenderer renderer = renderer(FRAME_PACING_BALANCED, REFRESH);
        long[] stepsMs = {25, 42, 33};
        long hostNs = 0;
        long leftNs = 0, againNs = 0;
        for (int i = 0; againNs == 0 && hostNs < 60_000_000_000L; i++) {
            hostNs += stepsMs[i % 3] * 1_000_000L;
            long readyNs = START + hostNs;
            showTimeline(renderer, readyNs);
            renderer.hostFrameClock.onQueued(i, 5_000_000L + hostNs / 1000);
            assertEquals(0, renderer.vsyncPacer.beatDisplayNs(i, readyNs));
            if (leftNs == 0 && renderer.leavesSlowerGamesToPc()) leftNs = hostNs;
            else if (leftNs != 0 && !renderer.leavesSlowerGamesToPc()) againNs = hostNs;
        }
        assertEquals("left to the PC after 10 s", 10.5e9, leftNs, 0.5e9);
        assertEquals("tried again 30 s later", 30.1e9, againNs - leftNs, 0.1e9);
        renderer.vsyncPacer.resetPacingOnRecovery();
        assertFalse("a new decoder", renderer.leavesSlowerGamesToPc());
    }

    /** Keeps the time stamp each picture is released with; there is never a newer output to take. */
    @Implements(MediaCodec.class)
    public static class StampCodec extends ShadowMediaCodec {
        static long[] stamps;

        @Implementation public int dequeueOutputBuffer(MediaCodec.BufferInfo info, long timeoutUs) {
            return MediaCodec.INFO_TRY_AGAIN_LATER;
        }

        @Implementation public MediaFormat getOutputFormat() {
            return MediaFormat.createVideoFormat("video/avc", 1920, 1080);
        }

        @Implementation public void releaseOutputBuffer(int index, boolean render) {}

        @Implementation public void releaseOutputBuffer(int index, long timestampNs) {
            stamps[index] = timestampNs;
        }
    }
}
