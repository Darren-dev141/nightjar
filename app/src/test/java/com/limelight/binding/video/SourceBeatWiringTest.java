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

import java.util.Arrays;

import static com.limelight.binding.video.MediaCodecPhaseReportTest.unconstructed;
import static com.limelight.binding.video.MediaCodecVsyncPacer.BEAT_HANDOFF_NS;
import static com.limelight.binding.video.MediaCodecVsyncPacer.TIMELINE_STANDS;
import static com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_BALANCED;
import static com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_CAP_FPS;
import static com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_MAX_SMOOTHNESS;
import static com.limelight.preferences.PreferenceConfiguration.FRAME_PACING_MIN_LATENCY;
import static com.limelight.preferences.PreferenceConfiguration.LOW_LATENCY_RELEASE_FAST_VSYNC;
import static com.limelight.preferences.PreferenceConfiguration.LOW_LATENCY_RELEASE_IMMEDIATE;
import static org.junit.Assert.*;

/**
 * A 30 fps game in a 60 fps stream whose pictures come out of the decoder just before and just after the last moment
 * for a refresh in turn: every pacing mode keeps each of them for the same time ({@link SourceBeat}).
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
    /** So many pictures it only looks at. */
    private static final int LEARNING = 95;
    private static final int[] MODES =
            {FRAME_PACING_MIN_LATENCY, FRAME_PACING_BALANCED, FRAME_PACING_CAP_FPS, FRAME_PACING_MAX_SMOOTHNESS};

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
        prefs.fractionalVsync = true; // as it is by default
        MediaCodecDecoderRenderer renderer =
                new MediaCodecDecoderRenderer(activity, prefs, null, 0, false, false, "", null);
        renderer.setStreamFrameRateMilliHz(60_000);
        ReflectionHelpers.setField(renderer, "outputVsyncAvailable", true);
        renderer.vsyncIntervalNs = intervalNs;
        renderer.refreshSlotsEnabled = true;
        renderer.sourceBeatEnabled = true;
        return renderer;
    }

    /** Picture i of a game at the period: in turn well before the last moment to be shown at a refresh, and just after it. */
    private static long readyNs(int i, long periodNs) {
        return START + i * periodNs + (i % 2 == 0 ? -BEAT_HANDOFF_NS - 1_000_000L : 1_000_000L);
    }

    /** The screen's times as the app knows them at readyNs: START + n refreshes are the last moments for one. */
    private static void showTimeline(MediaCodecDecoderRenderer renderer, long readyNs) {
        long intervalNs = renderer.vsyncIntervalNs;
        long tick = START + Math.floorDiv(readyNs - START, intervalNs) * intervalNs;
        renderer.onFrameTimeline(tick, tick + 2 * intervalNs, tick + 2 * intervalNs - LEAD);
        renderer.vsyncTimeNs = tick - Math.floorMod(-LEAD, intervalNs); // the last one before it
    }

    /** A timeline that can't be right: it has no deadline. */
    private static void showOddTimeline(MediaCodecDecoderRenderer renderer, long readyNs) {
        long vsyncNs = renderer.vsyncTimeNs;
        renderer.onFrameTimeline(readyNs, readyNs + renderer.vsyncIntervalNs, 0);
        renderer.vsyncTimeNs = vsyncNs;
    }

    /** The same before Android 13, which tells no timeline: the deadline is the one from the display's configuration. */
    private static void showVsync(MediaCodecDecoderRenderer renderer, long readyNs) {
        long intervalNs = renderer.vsyncIntervalNs;
        long tick = START + Math.floorDiv(readyNs - START, intervalNs) * intervalNs;
        renderer.doFrame(tick);
        renderer.vsyncPresentationDeadlineNs = LEAD;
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
        return refreshes(renderer, periodNs, (i, readyNs) -> showTimeline(renderer, readyNs));
    }

    /** What tells the app the screen's times before a picture. */
    private interface ScreenTimes {
        void show(int picture, long readyNs);
    }

    private static long[] refreshes(MediaCodecDecoderRenderer renderer, long periodNs, ScreenTimes screen) {
        long intervalNs = renderer.vsyncIntervalNs;
        long[] out = new long[PICTURES];
        for (int i = 0; i < PICTURES; i++) {
            long readyNs = readyNs(i, periodNs);
            screen.show(i, readyNs);
            renderer.hostFrameClock.onQueued(i, 5_000_000L + i * periodNs / 1000);
            long displayAtNs = renderer.vsyncPacer.beatDisplayNs(i, readyNs);
            out[i] = displayAtNs == 0 ? 0 : displayAtNs + intervalNs / 2;
            if (displayAtNs != 0) {
                assertTrue("in time for its refresh, with the hand-over",
                        out[i] - LEAD - BEAT_HANDOFF_NS >= readyNs);
            }
        }
        return out;
    }

    @Test public void everyModeKeepsASteadySlowerGamesRhythm() {
        for (int pacing : MODES) {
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

    /**
     * A picture that is ready before the last moment, but not by the time the hand-over takes, goes to the next refresh.
     * With Lowest latency it still goes to the one it may reach.
     */
    @Test public void onlyLowestLatencySendsAPictureToARefreshItMayJustReach() {
        for (int pacing : MODES) {
            MediaCodecDecoderRenderer renderer = renderer(pacing, REFRESH);
            long displayAtNs = 0, readyNs = 0;
            for (int i = 0; i <= LEARNING; i++) {
                assertEquals("only looked at", 0, displayAtNs);
                readyNs = START + i * 4 * REFRESH - BEAT_HANDOFF_NS + 300_000L;
                showTimeline(renderer, readyNs);
                renderer.hostFrameClock.onQueued(i, 5_000_000L + i * 4 * REFRESH / 1000);
                displayAtNs = renderer.vsyncPacer.beatDisplayNs(i, readyNs);
            }
            assertNotEquals("mode " + pacing + ", in the rhythm", 0, displayAtNs);
            assertEquals("mode " + pacing, pacing == FRAME_PACING_MIN_LATENCY ? 0 : REFRESH,
                    shownAt(displayAtNs, readyNs, REFRESH) - shownAt(0, readyNs, REFRESH));
        }
    }

    /**
     * With Lowest latency Fractional V-Sync is the switch for every wait, and "Lowest delay" turns it off: without it, or
     * without the phase lock it needs, no picture waits. The other modes keep the rhythm without either.
     */
    @Test public void lowestLatencyWaitsForNoRhythmWithoutFractionalVsync() throws Exception {
        for (int pacing : MODES) {
            for (boolean fractional : new boolean[] {false, true}) {
                MediaCodecDecoderRenderer renderer = renderer(pacing, REFRESH);
                renderer.prefs.fractionalVsync = fractional;
                renderer.prefs.phaseLock = !fractional;
                long[] refreshes = refreshes(renderer, 2 * REFRESH);
                for (int i = pacing == FRAME_PACING_MIN_LATENCY ? 0 : KNOWN; i < PICTURES; i++) {
                    assertEquals("mode " + pacing + ", switch " + fractional + ", picture " + i,
                            pacing != FRAME_PACING_MIN_LATENCY, refreshes[i] != 0);
                }
                assertFalse("the PC is asked for nothing", renderer.leavesSlowerGamesToPc());
            }
        }
    }

    /**
     * With a game at half, a third or a quarter of the screen's rate, up to about 60 Hz. On a faster screen Android evens
     * such a game out itself for the most part: no picture is placed there.
     */
    @Test public void lowestLatencyKeepsTheRhythmOnlyUpTo60Hz() {
        for (int hz : new int[] {60, 90, 120}) {
            for (int streamFps : new int[] {hz, 60}) {
                for (int each = 2; each <= 4; each++) {
                    boolean kept = hz == 60;
                    MediaCodecDecoderRenderer renderer = renderer(FRAME_PACING_MIN_LATENCY, 1_000_000_000L / hz);
                    renderer.setStreamFrameRateMilliHz(streamFps * 1000);
                    long periodNs = each * renderer.vsyncIntervalNs;
                    long[] refreshes = refreshes(renderer, periodNs);
                    String game = hz + " Hz, " + streamFps + " fps, " + each + " refreshes each, picture ";
                    for (int i = KNOWN; i < PICTURES; i++) {
                        assertEquals(game + i, kept, refreshes[i] != 0);
                        if (i > KNOWN + 8) assertEquals(game + i, kept ? periodNs : 0, refreshes[i] - refreshes[i - 1], 2);
                    }
                    assertFalse(game + ": the PC is asked for nothing", renderer.leavesSlowerGamesToPc());
                }
            }
        }
    }

    /** How much earlier than its last moment the PC is told to have a picture ready while the game's rhythm is kept. */
    @Test public void thePcIsAskedForTheRhythmsPicturesAsForTheModesOwn() throws Exception {
        long[] roomNs = {1_000_000L, 2_000_000L, 0, 2_500_000L};
        for (int mode = 0; mode < MODES.length; mode++) {
            MediaCodecDecoderRenderer renderer = renderer(MODES[mode], REFRESH);
            renderer.hostPhaseLock = true;
            long[] readyNs = new long[KNOWN], hostNs = new long[KNOWN];
            for (int i = 0; i < KNOWN; i++) {
                hostNs[i] = i * 2 * REFRESH;
                readyNs[i] = readyNs(i, 2 * REFRESH);
            }
            stamps(renderer, readyNs, hostNs);
            assertTrue("mode " + MODES[mode] + ", in the rhythm", renderer.sourceBeat.planned() > 0);
            assertEquals("mode " + MODES[mode], roomNs[mode], renderer.vsyncPacer.reportedRoomNs());
        }
    }

    /** From the decoder to the codec's release, on both of the presenter's ways: at once, and Balanced's vsync queue. */
    @Test public void thePresenterReleasesEveryModesPicturesInTheRhythm() throws Exception {
        for (int pacing : MODES) {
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
        for (int pacing : new int[] {FRAME_PACING_MIN_LATENCY, FRAME_PACING_BALANCED, FRAME_PACING_MAX_SMOOTHNESS}) {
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

    /**
     * A stall holds up three pictures, which then come out together. Lowest latency shows the newest at the first refresh
     * there is, as without the rule. The other modes show them one after the other, as far as one refresh of waiting goes.
     * Then all goes on as if nothing had been.
     */
    @Test public void afterAStallLowestLatencyGoesOnWithTheNewestPicture() throws Exception {
        for (int pacing : new int[] {FRAME_PACING_MIN_LATENCY, FRAME_PACING_BALANCED, FRAME_PACING_MAX_SMOOTHNESS}) {
            int first = KNOWN + 20, newest = first + 2, all = first + 12;
            long[] readyNs = new long[all], hostNs = new long[all];
            for (int i = 0; i < all; i++) {
                hostNs[i] = i * 2 * REFRESH;
                readyNs[i] = readyNs(i, 2 * REFRESH);
            }
            long overNs = START + newest * 2 * REFRESH + REFRESH / 2;
            for (int i = first; i <= newest; i++) readyNs[i] = overNs + (i - first) * 500_000L;
            MediaCodecDecoderRenderer renderer = renderer(pacing, REFRESH);
            renderer.hostPhaseLock = true;
            long[] stamps = stamps(renderer, readyNs, hostNs);
            String mode = "mode " + pacing + ", picture ";
            long there = shownAt(0, readyNs[first], REFRESH);
            for (int i = first; i <= newest; i++) {
                assertEquals(mode + i, there, shownAt(0, readyNs[i], REFRESH));
                assertEquals(mode + i, there + (pacing == FRAME_PACING_MIN_LATENCY || i == first ? 0 : REFRESH),
                        shownAt(stamps[i], readyNs[i], REFRESH));
                assertTrue(mode + i, stamps[i] > stamps[i - 1]);
            }
            for (int i = newest + 1; i < all; i++) {
                assertEquals(mode + i, (i - first + 1) * 2 * REFRESH, shownAt(stamps[i], readyNs[i], REFRESH) -
                        shownAt(stamps[first - 1], readyNs[first - 1], REFRESH), 2);
            }
        }
    }

    /**
     * Pictures out of the decoder 3 ms before the last moment for a refresh, in one stream written only 4 ms later. That
     * is no hand-over a picture may just make: with Lowest latency too the first of the rhythm goes to the next one.
     */
    @Test public void aPictureStillBeingWrittenWaitsForTheRefreshItReaches() {
        for (int pacing : MODES) {
            long[] refresh = new long[2];
            for (int written = 0; written < 2; written++) {
                MediaCodecDecoderRenderer renderer = renderer(pacing, REFRESH);
                renderer.writtenTimes.start(written * 4_000_000L, null, renderer.vsyncPacer);
                for (int i = 0; i <= LEARNING; i++) {
                    long readyNs = START - 3_000_000L + i * 2 * REFRESH;
                    showTimeline(renderer, readyNs);
                    renderer.hostFrameClock.onQueued(i, 5_000_000L + i * 2 * REFRESH / 1000);
                    refresh[written] = renderer.vsyncPacer.beatDisplayNs(i, readyNs);
                }
                assertNotEquals("mode " + pacing, 0, refresh[written]);
            }
            assertEquals("mode " + pacing, REFRESH, refresh[1] - refresh[0], 2);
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
            slots.plan(readyNs, tick + LEAD - intervalNs, intervalNs, LEAD, RefreshSlots.WHILE_NEEDED, slot);
            if (i > 0) assertEquals((i % 2 == 0 ? 1 : 3) * intervalNs, slot.vsyncNs - last, 2);
            last = slot.vsyncNs;
        }
        slots.close();
    }

    @Test public void aGameAtTheStreamsRateKeepsTheModesOwnRule() {
        for (int pacing : MODES) {
            MediaCodecDecoderRenderer renderer = renderer(pacing, REFRESH);
            for (long refresh : refreshes(renderer, REFRESH)) assertEquals("mode " + pacing, 0, refresh);
            assertFalse("no reason to leave slower games to the PC", renderer.leavesSlowerGamesToPc());
        }
    }

    /** Lowest latency's time stamps without the rule and with it, for a game whose steps take turns. */
    private static long[][] latencyStamps(int pictures, boolean phaseLock, long... stepsNs) throws Exception {
        long[] readyNs = new long[pictures], hostNs = new long[pictures];
        for (int i = 0; i < pictures; i++) {
            if (i > 0) hostNs[i] = hostNs[i - 1] + stepsNs[i % stepsNs.length];
            readyNs[i] = readyNs(i, 0) + hostNs[i];
        }
        return latencyStamps(readyNs, hostNs, phaseLock);
    }

    /** The stream is at the screen's rate. */
    private static long[][] latencyStamps(long[] readyNs, long[] hostNs, boolean phaseLock) throws Exception {
        long[][] stamps = new long[2][];
        for (int on = 0; on < 2; on++) {
            MediaCodecDecoderRenderer renderer = renderer(FRAME_PACING_MIN_LATENCY, REFRESH);
            renderer.sourceBeatEnabled = on == 1;
            renderer.hostPhaseLock = phaseLock;
            stamps[on] = stamps(renderer, readyNs, hostNs);
            assertFalse("the PC isn't asked for repeats", renderer.leavesSlowerGamesToPc());
        }
        return stamps;
    }

    /**
     * Without a steady rhythm Lowest latency gives every picture the very time stamp it gets without the rule: nothing is
     * held back to find one, not in a minute of an uneven emulator (25, 42 and 33 ms in turn) either.
     */
    @Test public void lowestLatencyHoldsNothingBackWithoutARhythm() throws Exception {
        for (boolean phaseLock : new boolean[] {false, true}) {
            String when = "phase lock " + phaseLock;
            long[][] full = latencyStamps(PICTURES, phaseLock, REFRESH);
            assertArrayEquals("full rate, " + when, full[0], full[1]);
            long[][] uneven = latencyStamps(1800, phaseLock, 25_000_000L, 42_000_000L, 33_000_000L);
            assertArrayEquals("an uneven emulator, " + when, uneven[0], uneven[1]);
            long[][] forty = latencyStamps(PICTURES, phaseLock, 25_000_000L);
            assertArrayEquals("40 fps, " + when, forty[0], forty[1]);
            long[][] even = latencyStamps(PICTURES, phaseLock, 2 * REFRESH);
            assertArrayEquals("while it learns an even game, " + when, Arrays.copyOf(even[0], LEARNING),
                    Arrays.copyOf(even[1], LEARNING));
            assertNotEquals("then the rhythm is kept, " + when, even[0][KNOWN], even[1][KNOWN]);
        }
    }

    /**
     * From the first uneven step on every picture gets the time stamp it gets without the rule. The first one can come while
     * the last even one still waits for its refresh: then it isn't stamped before that one, and still reaches the refresh it
     * reaches without the rule.
     */
    @Test public void aGameThatTurnsUnevenIsReleasedAsWithoutTheRuleAtOnce() throws Exception {
        long[] uneven = {20_000_000L, 47_000_000L, 33_000_000L};
        int early = 0;
        // The last even picture is one that waits for its refresh, and one that doesn't.
        for (int turn : new int[] {KNOWN + 10, KNOWN + 11}) {
            long[] readyNs = new long[PICTURES], hostNs = new long[PICTURES];
            for (int i = 0; i < PICTURES; i++) {
                if (i > 0) hostNs[i] = hostNs[i - 1] + (i <= turn ? 2 * REFRESH : uneven[(i - turn - 1) % 3]);
                readyNs[i] = readyNs(i, 0) + hostNs[i];
            }
            long[][] stamps = latencyStamps(readyNs, hostNs, false);
            assertNotEquals("in the rhythm until then", stamps[0][turn], stamps[1][turn]);
            int first = turn + 1;
            if (stamps[0][first] <= stamps[1][turn]) early++;
            assertEquals("not before the one that waits",
                    Math.max(stamps[0][first], stamps[1][turn] + 1), stamps[1][first]);
            long refreshNs = shownAt(stamps[1][first], readyNs[first], REFRESH);
            assertEquals("the same refresh", shownAt(stamps[0][first], readyNs[first], REFRESH), refreshNs);
            assertTrue("a refresh of its own", refreshNs > shownAt(stamps[1][turn], readyNs[turn], REFRESH));
            for (int i = first + 1; i < PICTURES; i++) assertEquals("picture " + i, stamps[0][i], stamps[1][i]);
        }
        assertTrue("one comes while the last even one waits", early > 0);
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
        lowestLatency.sourceBeatEnabled = false;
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

    /** Before Android 13 the last moment for a refresh is a configured value that can be off: not for the default. */
    @Test public void beforeAndroid13OnlyTheOtherModesKeepTheRhythm() {
        for (int pacing : MODES) {
            MediaCodecDecoderRenderer renderer = renderer(pacing, REFRESH);
            long[] refreshes = refreshes(renderer, 2 * REFRESH, (i, readyNs) -> showVsync(renderer, readyNs));
            for (int i = pacing == FRAME_PACING_MIN_LATENCY ? 0 : KNOWN; i < PICTURES; i++) {
                assertEquals("mode " + pacing + ", picture " + i, pacing != FRAME_PACING_MIN_LATENCY, refreshes[i] != 0);
            }
        }
    }

    /**
     * A few timelines that can't be right leave the last good deadline, and the rhythm. After more of them it is too old, and
     * a new screen mode has none.
     */
    @Test public void lowestLatencyKeepsTheRhythmThroughOddTimelinesButNotForLongNorThroughANewScreenMode() {
        MediaCodecDecoderRenderer renderer = renderer(FRAME_PACING_MIN_LATENCY, REFRESH);
        int odd = KNOWN + 40;
        long[] refreshes = refreshes(renderer, 2 * REFRESH, (i, readyNs) -> {
            if (i < odd) showTimeline(renderer, readyNs);
            if (i == KNOWN + 20) for (int more = 1; more < TIMELINE_STANDS; more++) showOddTimeline(renderer, readyNs);
            if (i >= odd) showOddTimeline(renderer, readyNs);
        });
        for (int i = KNOWN; i < PICTURES; i++) {
            assertEquals("picture " + i, i < odd + TIMELINE_STANDS - 1, refreshes[i] != 0);
        }

        MediaCodecDecoderRenderer moved = renderer(FRAME_PACING_MIN_LATENCY, REFRESH);
        moved.streamDisplay = moved.activity.getWindowManager().getDefaultDisplay();
        refreshes = refreshes(moved, 2 * REFRESH, (i, readyNs) -> {
            if (i < odd) {
                showTimeline(moved, readyNs);
                return;
            }
            if (i == odd) {
                moved.vsyncPacer.updateDisplayTiming();
                moved.vsyncIntervalNs = REFRESH; // another mode with the same rate
            }
            showVsync(moved, readyNs);
        });
        for (int i = KNOWN; i < PICTURES; i++) assertEquals("new mode, picture " + i, i < odd, refreshes[i] != 0);
    }

    /** No picture is placed, and the PC isn't asked for repeats either, not even where the app can't use its rule. */
    @Test public void lowestLatencyKeepsItsOwnRuleWithAnUpscalerABluetoothDelayOrAnotherReleaseMethod() throws Exception {
        MediaCodecDecoderRenderer upscaled = renderer(FRAME_PACING_MIN_LATENCY, REFRESH);
        upscaled.upscaler = unconstructed(GlesUpscaler.class);
        MediaCodecDecoderRenderer fast = renderer(FRAME_PACING_MIN_LATENCY, REFRESH);
        fast.prefs.lowLatencyReleaseMode = LOW_LATENCY_RELEASE_FAST_VSYNC;
        MediaCodecDecoderRenderer immediate = renderer(FRAME_PACING_MIN_LATENCY, REFRESH);
        immediate.prefs.lowLatencyReleaseMode = LOW_LATENCY_RELEASE_IMMEDIATE;
        for (MediaCodecDecoderRenderer renderer : new MediaCodecDecoderRenderer[] {upscaled, fast, immediate}) {
            for (long refresh : refreshes(renderer, 2 * REFRESH)) assertEquals(0, refresh);
            assertFalse(renderer.leavesSlowerGamesToPc());
        }
        MediaCodecDecoderRenderer renderer = renderer(FRAME_PACING_MIN_LATENCY, REFRESH);
        try {
            AvSyncOffset.updateAvOffset(true, 150);
            for (long refresh : refreshes(renderer, 2 * REFRESH)) assertEquals("Bluetooth delay", 0, refresh);
            assertFalse("Bluetooth delay", renderer.leavesSlowerGamesToPc());
        } finally {
            AvSyncOffset.clearAvOffset();
        }
        // A release method kept from Lowest latency means nothing to the other modes.
        MediaCodecDecoderRenderer balanced = renderer(FRAME_PACING_BALANCED, REFRESH);
        balanced.prefs.lowLatencyReleaseMode = LOW_LATENCY_RELEASE_IMMEDIATE;
        assertNotEquals("Balanced", 0, refreshes(balanced, 2 * REFRESH)[KNOWN]);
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
