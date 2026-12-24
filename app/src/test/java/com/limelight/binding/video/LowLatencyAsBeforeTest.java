package com.limelight.binding.video;

import android.app.Activity;
import android.app.Application;
import android.media.MediaCodec;
import android.media.MediaFormat;

import com.limelight.preferences.PreferenceConfiguration;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.shadows.ShadowMediaCodec;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Comparator;
import java.util.List;
import java.util.PriorityQueue;
import java.util.Random;

import static org.junit.Assert.*;

/**
 * Low latency decides as it did in 8.1.2, where it was called Lowest latency: the same pictures go to the codec with the
 * same times, the same ones are dropped, held and reported to the PC. The whole output path runs on given decoder and
 * screen times; the checksums are those of 8.1.2's code.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 28, application = Application.class,
        shadows = {MediaCodecPhaseReportTest.SlackBridge.class, LowLatencyAsBeforeTest.PlayedCodec.class},
        instrumentedPackages = "com.limelight.nvstream.jni")
public class LowLatencyAsBeforeTest {
    /** What the decoder gave out and when, and the screen's refreshes. Times in ns. */
    static final class Played {
        int rateMilliHz;
        long intervalNs, leadNs;
        boolean fractional;
        /** Per picture; releaseNs is when the app handed it over, 0 where nothing says so. */
        long[] ptsUs, inputNs, outputNs, releaseNs;
        long[] refreshNs;
    }

    /** Gives out the pictures whose time has come and writes down what the app does with each. */
    @Implements(MediaCodec.class)
    public static class PlayedCodec extends ShadowMediaCodec {
        static MediaCodecDecoderRenderer renderer;
        static Played played;
        static int next;
        static final int[] pictures = new int[32];
        static List<String> decisions;
        static PriorityQueue<long[]> shown;

        static int giveOut(MediaCodec.BufferInfo info) {
            info.set(0, 1, played.ptsUs[next], 0);
            long handedNs = played.releaseNs[next] != 0 ? played.releaseNs[next] : played.outputNs[next] + 100_000;
            renderer.testClockNs = Math.max(renderer.testClockNs, handedNs);
            pictures[next % pictures.length] = next;
            return next++ % pictures.length;
        }

        @Implementation public int dequeueOutputBuffer(MediaCodec.BufferInfo info, long timeoutUs) {
            return next < played.outputNs.length && played.outputNs[next] <= renderer.testClockNs ?
                    giveOut(info) : MediaCodec.INFO_TRY_AGAIN_LATER;
        }
        @Implementation public MediaFormat getOutputFormat() {
            return MediaFormat.createVideoFormat("video/avc", 1920, 1080);
        }
        @Implementation public void releaseOutputBuffer(int index, boolean render) {
            decisions.add(pictures[index] + (render ? " shown untimed" : " dropped"));
            if (render) reachesTheScreen(index, renderer.testClockNs);
        }
        @Implementation public void releaseOutputBuffer(int index, long timestampNs) {
            decisions.add(pictures[index] + " at " + timestampNs);
            reachesTheScreen(index, timestampNs);
        }

        /** The first refresh it can make, told 2 ms after it. */
        private static void reachesTheScreen(int index, long timestampNs) {
            long earliestNs = Math.max(timestampNs - played.intervalNs / 2, renderer.testClockNs + played.leadNs);
            int at = Arrays.binarySearch(played.refreshNs, earliestNs);
            long refreshNs = played.refreshNs[Math.min(at < 0 ? -at - 1 : at, played.refreshNs.length - 1)];
            shown.add(new long[] {refreshNs + 2_000_000, played.ptsUs[pictures[index]], refreshNs});
        }
    }

    /** Every decision, in order: pictures, times, drops, when each counts as handed over, and the PC's phase reports. */
    static List<String> play(Activity activity, Played played, boolean phaseLock, boolean ultra) {
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
        prefs.upscalingMode = UpscalingPolicy.Mode.OFF;
        prefs.framePacing = PreferenceConfiguration.FRAME_PACING_MIN_LATENCY;
        prefs.fractionalVsync = played.fractional;
        prefs.fps = played.rateMilliHz / 1000;
        prefs.ultraLowLatency = ultra;
        MediaCodecDecoderRenderer renderer = new MediaCodecDecoderRenderer(activity, prefs, null, 0, false, false, "",
                null, activity.getWindowManager().getDefaultDisplay());
        ReflectionHelpers.setField(renderer, "hostPhaseLock", phaseLock);
        renderer.setStreamFrameRateMilliHz(played.rateMilliHz);
        renderer.refreshSlotsEnabled = true;
        renderer.vsyncIntervalNs = played.intervalNs;
        renderer.session.frameRenderedListenerSet = true;
        List<String> decisions = new ArrayList<>();
        PlayedCodec.renderer = renderer;
        PlayedCodec.played = played;
        PlayedCodec.next = 0;
        PlayedCodec.decisions = decisions;
        PlayedCodec.shown = new PriorityQueue<>(Comparator.comparingLong((long[] picture) -> picture[0]));
        MediaCodecPhaseReportTest.SlackBridge.slacks.clear();
        MediaCodecPhaseReportTest.SlackBridge.intervals.clear();
        try {
            renderer.videoDecoder = MediaCodec.createDecoderByType("video/avc");
        } catch (java.io.IOException e) {
            throw new AssertionError(e);
        }
        MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
        int inputs = 0, refresh = 0;
        try {
            while (PlayedCodec.next < played.outputNs.length) {
                long outputNs = Math.max(played.outputNs[PlayedCodec.next], renderer.testClockNs);
                // What the screen tells before this output comes, in the order of time.
                while (true) {
                    long refreshNs = refresh < played.refreshNs.length ? played.refreshNs[refresh] + 300_000 : Long.MAX_VALUE;
                    long shownNs = PlayedCodec.shown.isEmpty() ? Long.MAX_VALUE : PlayedCodec.shown.peek()[0];
                    if (Math.min(refreshNs, shownNs) > outputNs) break;
                    renderer.testClockNs = Math.max(renderer.testClockNs, Math.min(refreshNs, shownNs));
                    if (refreshNs <= shownNs) {
                        long tickNs = played.refreshNs[refresh++], presentNs = tickNs + 2 * played.intervalNs;
                        renderer.onFrameTimeline(tickNs, presentNs, presentNs - played.leadNs);
                    } else {
                        long[] picture = PlayedCodec.shown.poll();
                        renderer.frameLatencyStats.onFrameRendered(picture[1], picture[2], picture[0]);
                        renderer.vsyncPacer.onFrameShown(picture[1], picture[2]);
                        renderer.framePresenter.cadenceGuard.onFrameRenderedCallback();
                    }
                }
                renderer.testClockNs = outputNs;
                while (inputs < played.inputNs.length &&
                        (inputs <= PlayedCodec.next || played.inputNs[inputs] <= outputNs)) {
                    long inputNs = played.inputNs[inputs];
                    renderer.frameLatencyStats.onDecoderInput(inputs + 1, played.ptsUs[inputs], inputNs, inputNs, inputNs, (char) 0);
                    renderer.numFramesIn = ++inputs;
                }
                int reports = MediaCodecPhaseReportTest.SlackBridge.slacks.size();
                int index = PlayedCodec.giveOut(info);
                renderer.framePresenter.handleDecodedOutput(index, outputNs, info, outputNs);
                decisions.add("handed over " + renderer.frameLatencyStats.lastCaptureSubmitNs);
                for (int i = reports; i < MediaCodecPhaseReportTest.SlackBridge.slacks.size(); i++) {
                    decisions.add("slack " + MediaCodecPhaseReportTest.SlackBridge.slacks.get(i) + " of " +
                            MediaCodecPhaseReportTest.SlackBridge.intervals.get(i));
                }
            }
        } finally {
            renderer.videoDecoder.release();
        }
        return decisions;
    }

    /**
     * Pictures of a stream whose clock runs 40 ppm fast, most of them within a millisecond of their time, one in 60
     * late by up to three refreshes, and what waited behind it at once.
     */
    private static Played stream(int rateMilliHz, int displayHz, boolean fractional) {
        Played played = new Played();
        played.rateMilliHz = rateMilliHz;
        played.intervalNs = 1_000_000_000L / displayHz;
        played.leadNs = displayHz > 100 ? 10_330_000 : 15_670_000;
        played.fractional = fractional;
        int pictures = 30 * rateMilliHz / 1000;
        played.ptsUs = new long[pictures];
        played.inputNs = new long[pictures];
        played.outputNs = new long[pictures];
        played.releaseNs = new long[pictures];
        long startNs = 1_000_000_000_000L, frameNs = 1_000_000_000_000L / rateMilliHz, lastNs = 0;
        Random random = new Random(813);
        for (int i = 0; i < pictures; i++) {
            long dueNs = startNs + i * frameNs - i * frameNs / 25_000;
            long lateNs = random.nextInt(60) == 0 ? random.nextInt((int) (3 * played.intervalNs)) : random.nextInt(1_000_000);
            played.ptsUs[i] = (dueNs - startNs) / 1000 + 1;
            played.outputNs[i] = lastNs = Math.max(dueNs + lateNs, lastNs + 200_000);
            played.inputNs[i] = lastNs - 3_000_000;
            played.releaseNs[i] = lastNs + 100_000 + random.nextInt(50_000);
        }
        played.refreshNs = new long[31 * displayHz];
        for (int i = 0; i < played.refreshNs.length; i++) played.refreshNs[i] = startNs + (i - 10) * played.intervalNs;
        return played;
    }

    private static long checksum(List<String> decisions) {
        long sum = 0;
        for (String decision : decisions) sum = sum * 1_000_003 + decision.hashCode();
        return sum;
    }

    @Test public void lowLatencyDecidesAsIn812() {
        Played[] streams = {stream(60_000, 60, false), stream(60_000, 120, false), stream(60_000, 120, true),
                stream(120_000, 120, false), stream(119_880, 120, true), stream(120_000, 144, true)};
        long[] in812 = {3759191353999438653L, 1187435271863152071L, 4915268332778221832L, -2491920989621280784L,
                -4864771319919753114L, -2491920989621280784L, 7031625991580737197L, 866699240841796365L,
                -360557066410119562L, -5330470074407326762L, 2691503707660308026L, 6731531821920837356L};
        long[] sums = new long[streams.length * 2];
        try (ActivityController<Activity> controller = Robolectric.buildActivity(Activity.class).create()) {
            for (int i = 0; i < sums.length; i++) {
                sums[i] = checksum(play(controller.get(), streams[i / 2], i % 2 == 0, false));
            }
            assertNotEquals("Ultra low latency decides differently, and the checksum shows it",
                    in812[6], checksum(play(controller.get(), streams[3], true, true)));
        }
        assertEquals(Arrays.toString(in812), Arrays.toString(sums));
    }
}
