package com.limelight;

import android.app.Application;
import android.content.Context;
import android.graphics.SurfaceTexture;
import android.media.MediaFormat;
import android.os.PowerManager;
import android.provider.Settings;
import android.view.Display;
import android.view.Surface;
import android.view.SurfaceHolder;

import com.limelight.binding.video.DisplayFrameRatePolicy;
import com.limelight.binding.video.MediaCodecDecoderRenderer;
import com.limelight.binding.video.MediaCodecHelper;
import com.limelight.binding.video.RefreshSwitchMonitorTest;
import com.limelight.nvstream.AdaptiveBitrateController;
import com.limelight.nvstream.jni.MoonBridge;
import com.limelight.preferences.PreferenceConfiguration;
import com.limelight.ui.StreamView;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.shadow.api.Shadow;
import org.robolectric.shadows.ShadowSurface;
import org.robolectric.shadows.ShadowSurfaceView;
import org.robolectric.shadows.ShadowSystemClock;
import org.robolectric.util.ReflectionHelpers;

import java.time.Duration;

import static org.junit.Assert.*;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class, shadows = GameFrameRateTest.ReconfigureBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class GameFrameRateTest {
    @Test
    @Config(sdk = 36, shadows = FrameRateSurface.class)
    public void automaticArrReplacesTheMaximumRefreshVoteWithASeamlessOne() {
        Game activity = Robolectric.buildActivity(Game.class).get();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.vrr = true;
        ReflectionHelpers.setField(activity, "prefConfig", prefs);
        ReflectionHelpers.setField(activity, "panelMaxRefreshRate", 120f);
        SurfaceTexture texture = new SurfaceTexture(0);
        Surface surface = new Surface(texture);
        try {
            FrameRateSurface vote = Shadow.extract(surface);
            ReflectionHelpers.callInstanceMethod(activity.videoOutput, "voteSurfaceFrameRate",
                    ReflectionHelpers.ClassParameter.from(Surface.class, surface));
            assertEquals(120, vote.frameRate, 0);
            assertEquals(Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE, vote.compatibility);
            assertEquals(Surface.CHANGE_FRAME_RATE_ALWAYS, vote.strategy);

            // No stream rate known yet: ARR votes the panel's top rate, seamless only.
            ReflectionHelpers.setField(activity, "useArr", true);
            ReflectionHelpers.callInstanceMethod(activity.videoOutput, "voteSurfaceFrameRate",
                    ReflectionHelpers.ClassParameter.from(Surface.class, surface));
            assertEquals(120, vote.frameRate, 0);
            assertEquals(Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE, vote.compatibility);
            assertEquals(Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS, vote.strategy);
        } finally {
            surface.release();
            texture.release();
        }
    }

    @Test
    @Config(sdk = {30, 36}, shadows = FrameRateSurface.class)
    public void trueFpsSurfaceVoteUsesExactNegotiatedRateAndFallsBackBeforeNegotiation() {
        for (int exactRate : new int[] {59_940, 119_880}) {
            Game activity = Robolectric.buildActivity(Game.class).get();
            PreferenceConfiguration prefs = new PreferenceConfiguration();
            prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
            prefs.fps = (exactRate + 500) / 1000;
            prefs.framePacing = PreferenceConfiguration.FRAME_PACING_BALANCED;
            prefs.reduceRefreshRate = true;
            ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
            ReconfigurableRenderer renderer = new ReconfigurableRenderer(activity, prefs);
            ReflectionHelpers.setField(activity, "prefConfig", prefs);
            ReflectionHelpers.setField(activity, "decoderRenderer", renderer);
            ReflectionHelpers.setField(activity, "desiredRefreshRate", 144f);
            SurfaceTexture texture = new SurfaceTexture(0);
            Surface surface = new Surface(texture);
            try {
                FrameRateSurface vote = Shadow.extract(surface);
                vote(activity, surface);
                assertEquals(prefs.fps, vote.frameRate, 0);

                renderer.setStreamFrameRateMilliHz(exactRate);
                vote(activity, surface);
                assertEquals(exactRate / 1000f, vote.frameRate, 0);
                assertEquals(Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE, vote.compatibility);
                assertEquals(exactRate / 1000f,
                        (float) ReflectionHelpers.getField(activity, "appSurfaceFrameRateVote"), 0);

                // An output slower than the requested stream also takes the true-FPS branch.
                prefs.reduceRefreshRate = false;
                ReflectionHelpers.setField(activity, "desiredRefreshRate", 50f);
                vote(activity, surface);
                assertEquals(exactRate / 1000f, vote.frameRate, 0);
            } finally {
                surface.release();
                texture.release();
            }
        }
    }

    @Test
    @Config(sdk = 36, shadows = FrameRateSurface.class)
    public void exactStreamRateIsTheArrVoteButNotThePanelVote() {
        Game activity = Robolectric.buildActivity(Game.class).get();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
        prefs.fps = 60;
        prefs.framePacing = PreferenceConfiguration.FRAME_PACING_BALANCED;
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
        ReconfigurableRenderer renderer = new ReconfigurableRenderer(activity, prefs);
        renderer.setStreamFrameRateMilliHz(59_940);
        ReflectionHelpers.setField(activity, "prefConfig", prefs);
        ReflectionHelpers.setField(activity, "decoderRenderer", renderer);
        ReflectionHelpers.setField(activity, "desiredRefreshRate", 120f);
        ReflectionHelpers.setField(activity, "panelMaxRefreshRate", 144f);
        SurfaceTexture texture = new SurfaceTexture(0);
        Surface surface = new Surface(texture);
        try {
            FrameRateSurface vote = Shadow.extract(surface);
            vote(activity, surface);
            assertEquals(120f, vote.frameRate, 0);

            prefs.vrr = true;
            vote(activity, surface);
            assertEquals(144f, vote.frameRate, 0);
            assertEquals(Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE, vote.compatibility);
            assertEquals(Surface.CHANGE_FRAME_RATE_ALWAYS, vote.strategy);

            // ARR votes the exact stream rate, seamless only: a 0 vote would leave a game at
            // Android's 60 Hz default.
            ReflectionHelpers.setField(activity, "useArr", true);
            vote(activity, surface);
            assertEquals(59.94f, vote.frameRate, 0.001f);
            assertEquals(Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE, vote.compatibility);
            assertEquals(Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS, vote.strategy);
        } finally {
            surface.release();
            texture.release();
        }
    }

    @Test
    @Config(sdk = {30, 36}, shadows = FrameRateSurface.class)
    public void completedNegotiationRefreshesTheProvisionalSurfaceVote() {
        Game activity = Robolectric.buildActivity(Game.class).get();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
        prefs.fps = 60;
        prefs.framePacing = PreferenceConfiguration.FRAME_PACING_BALANCED;
        prefs.reduceRefreshRate = true;
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
        ReconfigurableRenderer renderer = new ReconfigurableRenderer(activity, prefs);
        ReflectionHelpers.setField(activity, "prefConfig", prefs);
        ReflectionHelpers.setField(activity, "decoderRenderer", renderer);
        ReflectionHelpers.setField(activity, "streamFps", 60);
        ReflectionHelpers.setField(activity, "desiredRefreshRate", 120f);
        ReflectionHelpers.setField(activity, "panelMaxRefreshRate", 120f);
        SurfaceTexture texture = new SurfaceTexture(0);
        Surface surface = new Surface(texture);
        try {
            FrameRateSurface vote = Shadow.extract(surface);
            ReflectionHelpers.setField(activity, "videoSurface", surface);
            ReflectionHelpers.setField(activity, "surfaceCreated", true);
            vote(activity, surface);
            assertEquals(60f, vote.frameRate, 0);

            // NvConnection supplies the negotiated rate after surface creation, before startup
            // tracking begins. Tracking must update the real surface, not only its stored FPS.
            renderer.setStreamFrameRateMilliHz(59_940);
            assertEquals(60f, vote.frameRate, 0);
            ReflectionHelpers.callInstanceMethod(activity.videoOutput, "startReconfigureTracking");

            assertEquals(59.94f, vote.frameRate, 0);
            assertEquals(59.94f, (float) ReflectionHelpers.getField(activity, "appSurfaceFrameRateVote"), 0);
            StreamReconfigureRequester requester = ReflectionHelpers.getField(activity, "reconfigureRequester");
            assertEquals(59_940, requester.fpsMillihz());
        } finally {
            surface.release();
            texture.release();
        }
    }

    @Test
    @Config(sdk = 36, shadows = FrameRateSurface.class)
    public void aStreamRateChangeRedoesTheArrVote() {
        Game activity = Robolectric.buildActivity(Game.class).get();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
        prefs.vrr = true;
        prefs.fps = 120;
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
        ReconfigurableRenderer renderer = new ReconfigurableRenderer(activity, prefs);
        renderer.setStreamFrameRateMilliHz(120_000);
        ReflectionHelpers.setField(activity, "prefConfig", prefs);
        ReflectionHelpers.setField(activity, "decoderRenderer", renderer);
        ReflectionHelpers.setField(activity, "useArr", true);
        ReflectionHelpers.setField(activity, "panelMaxRefreshRate", 120f);
        SurfaceTexture texture = new SurfaceTexture(0);
        Surface surface = new Surface(texture);
        try {
            FrameRateSurface vote = Shadow.extract(surface);
            ReflectionHelpers.setField(activity, "videoSurface", surface);
            ReflectionHelpers.setField(activity, "surfaceCreated", true);
            vote(activity, surface);
            assertEquals(120f, vote.frameRate, 0);

            // A half-rate verdict on the old vote does not carry over to the new one.
            DisplayFrameRatePolicy.ArrHalfRateCheck check = ReflectionHelpers.getField(activity.videoOutput, "arrHalfRate");
            for (long t = 0; t <= DisplayFrameRatePolicy.ArrHalfRateCheck.HOLD_MS; t += 1000) {
                check.update(t, 120f, 60f, 60f, 120f);
            }
            assertTrue(check.flagged());

            // A 0x553C rate change or a reconfigure moves the stream to 90 fps: ARR is told at once.
            ReflectionHelpers.callInstanceMethod(activity.videoOutput, "setStreamFrameRate",
                    ReflectionHelpers.ClassParameter.from(int.class, 90_000));
            assertEquals(90f, vote.frameRate, 0);
            assertEquals(Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE, vote.compatibility);
            assertEquals(Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS, vote.strategy);
            assertFalse(check.flagged());

            ReflectionHelpers.callInstanceMethod(activity.videoOutput, "setStreamFrameRate",
                    ReflectionHelpers.ClassParameter.from(int.class, 59_940));
            assertEquals(59.94f, vote.frameRate, 0.001f);
            assertEquals(Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS, vote.strategy);
        } finally {
            surface.release();
            texture.release();
        }
    }

    @Test
    @Config(sdk = 34, shadows = {FrameRateSurface.class, RefreshSwitchMonitorTest.FakePanel.class})
    public void vrrContentVoteLowersOnlyForJudderOrWithTheOptIn() {
        // VRR streams use Low latency (PreferenceConfiguration), but the two pacings that once
        // counted as the opt-in (GameVideoOutput.mayReduceRefreshRate) must not lower the vote either.
        for (int pacing : new int[] {PreferenceConfiguration.FRAME_PACING_MIN_LATENCY,
                PreferenceConfiguration.FRAME_PACING_MAX_SMOOTHNESS, PreferenceConfiguration.FRAME_PACING_CAP_FPS}) {
            vrrContentVoteLowersOnlyForJudderOrWithTheOptIn(pacing);
        }
    }

    private void vrrContentVoteLowersOnlyForJudderOrWithTheOptIn(int pacing) {
        // A 60/90/120 phone at 120, VRR without ARR, a host that sends frame times.
        RefreshSwitchMonitorTest.FakePanel.set(RefreshSwitchMonitorTest.mode(3, 120f, 60f, 90f),
                RefreshSwitchMonitorTest.mode(1, 60f, 90f, 120f), RefreshSwitchMonitorTest.mode(2, 90f, 60f, 120f),
                RefreshSwitchMonitorTest.mode(3, 120f, 60f, 90f));
        Game activity = Robolectric.buildActivity(Game.class).get();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
        prefs.vrr = true;
        prefs.framePacing = pacing;
        prefs.fps = 120;
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
        ReconfigurableRenderer renderer = new ReconfigurableRenderer(activity, prefs);
        ReflectionHelpers.setField(activity, "prefConfig", prefs);
        ReflectionHelpers.setField(activity, "decoderRenderer", renderer);
        ReflectionHelpers.setField(activity, "panelMaxRefreshRate", 120f);
        SurfaceTexture texture = new SurfaceTexture(0);
        Surface surface = new Surface(texture);
        try {
            FrameRateSurface vote = Shadow.extract(surface);
            ReflectionHelpers.setField(activity, "videoSurface", surface);
            ReflectionHelpers.setField(activity, "surfaceCreated", true);
            vote(activity, surface);
            assertEquals(120f, vote.frameRate, 0);
            assertEquals(Surface.CHANGE_FRAME_RATE_ALWAYS, vote.strategy);

            // No lower refresh rate allowed. A 60 fps game: 120 is a multiple, so the panel stays,
            // and the start-of-stream vote is not made again seamless-only (the status line keeps
            // its reason).
            renderer.contentMilliHz = 60_000;
            ReflectionHelpers.callInstanceMethod(activity.videoOutput, "voteContentRate");
            assertEquals(120f, vote.frameRate, 0);
            assertEquals(Surface.CHANGE_FRAME_RATE_ALWAYS, vote.strategy);
            assertFalse((boolean) ReflectionHelpers.getField(activity.videoOutput, "appSurfaceSeamlessOnly"));

            // A 90 fps game would judder at 120: 90 is a seamless alternative.
            ShadowSystemClock.advanceBy(Duration.ofSeconds(3));
            renderer.contentMilliHz = 90_000;
            ReflectionHelpers.callInstanceMethod(activity.videoOutput, "voteContentRate");
            assertEquals(90f, vote.frameRate, 0);
            assertEquals(Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS, vote.strategy);

            // A fixed 120 Hz panel: a 45 fps game would want 90, which it lacks.
            RefreshSwitchMonitorTest.FakePanel.set(RefreshSwitchMonitorTest.mode(3, 120f),
                    RefreshSwitchMonitorTest.mode(3, 120f));
            ShadowSystemClock.advanceBy(Duration.ofSeconds(3));
            renderer.contentMilliHz = 45_000;
            ReflectionHelpers.callInstanceMethod(activity.videoOutput, "voteContentRate");
            assertEquals(120f, vote.frameRate, 0);

            // A lower refresh rate allowed: the vote without VRR, the game's own 60.
            prefs.reduceRefreshRate = true;
            ShadowSystemClock.advanceBy(Duration.ofSeconds(3));
            renderer.contentMilliHz = 60_000;
            ReflectionHelpers.callInstanceMethod(activity.videoOutput, "voteContentRate");
            assertEquals(60f, vote.frameRate, 0);
            assertEquals(Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS, vote.strategy);
        } finally {
            RefreshSwitchMonitorTest.FakePanel.clear();
            surface.release();
            texture.release();
        }
    }

    /**
     * nightjar#231: VRR on a TV whose mode list reports only its current 60 Hz mode (or 120 Hz at a
     * size a 1440p stream does not fit) voted 60 and asked the PC for 60, so a screen that can do
     * 120 never saw the request. The vote and the stream rate keep the rate chosen in Settings.
     */
    @Test
    @Config(sdk = 34, shadows = {FrameRateSurface.class, RefreshSwitchMonitorTest.FakePanel.class})
    public void vrrKeepsTheRateChosenInSettingsWhenTheModeListOnlyReportsTheCurrent60() {
        RefreshSwitchMonitorTest.FakePanel.set(RefreshSwitchMonitorTest.mode(1, 3840, 2160, 60.000004f),
                RefreshSwitchMonitorTest.mode(1, 3840, 2160, 60.000004f),
                RefreshSwitchMonitorTest.mode(2, 1920, 1080, 120f));
        Game activity = Robolectric.buildActivity(Game.class).get();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
        prefs.width = 2560;
        prefs.height = 1440;
        prefs.fps = 120;
        prefs.vrr = true;
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
        ReconfigurableRenderer renderer = new ReconfigurableRenderer(activity, prefs);
        ReflectionHelpers.setField(activity, "prefConfig", prefs);
        ReflectionHelpers.setField(activity, "decoderRenderer", renderer);
        ReflectionHelpers.setField(activity, "panelMaxRefreshRate", 60.000004f);
        ReflectionHelpers.setField(activity, "requestedFrameRate", 120);
        giveStreamView(activity);
        try {
            ReflectionHelpers.callInstanceMethod(activity.videoOutput, "prepareDisplayForRendering");
            assertEquals("the chosen rate keeps the 120 asked for, not the current 60",
                    120f, (float) ReflectionHelpers.getField(activity, "desiredRefreshRate"), 0f);
            assertEquals(120f, (float) ReflectionHelpers.getField(activity, "vrrRefreshRate"), 0f);
            SurfaceTexture texture = new SurfaceTexture(0);
            Surface surface = new Surface(texture);
            try {
                FrameRateSurface vote = Shadow.extract(surface);
                vote(activity, surface);
                assertEquals(120f, vote.frameRate, 0f);
                assertEquals(Surface.CHANGE_FRAME_RATE_ALWAYS, vote.strategy);
                assertEquals(120, activity.streamConnection.streamFrameRate(60.000004f));
            } finally {
                surface.release();
                texture.release();
            }
        } finally {
            RefreshSwitchMonitorTest.FakePanel.clear();
        }
    }

    /**
     * The reported defect: Smoothest video and Balanced with FPS limit at 60 fps took 60 Hz on a 60/120 Hz
     * screen set to 120. Only Lower refresh rate takes a lower whole multiple; without it every pacing
     * keeps 120 Hz and votes it, and the FPS limit leaves 60 fps even where the screen still shows 60 when
     * the stream starts. A top rate that would judder still gives way: 60 fps on a 60/90 Hz screen.
     */
    @Test
    @Config(sdk = {30, 34}, shadows = {FrameRateSurface.class, RefreshSwitchMonitorTest.FakePanel.class})
    public void onlyLowerRefreshRateLowersTheRefreshForAWholeMultiple() {
        int[] pacings = {PreferenceConfiguration.FRAME_PACING_MAX_SMOOTHNESS, PreferenceConfiguration.FRAME_PACING_CAP_FPS,
                PreferenceConfiguration.FRAME_PACING_MIN_LATENCY, PreferenceConfiguration.FRAME_PACING_BALANCED};
        try {
            for (int pacing : pacings) {
                String name = "pacing " + pacing;
                boolean limit = pacing == PreferenceConfiguration.FRAME_PACING_CAP_FPS;
                StreamStart top = startStream(pacing, false, 60, 120f, 60f, 120f);
                assertArrayEquals(name, new float[] {120f, 120f, 120f}, top.screen, 0f);
                assertEquals(name, 60, top.fps);

                // Still at 60 when the stream starts: the stream asks for 120 all the same, uncapped.
                StreamStart rising = startStream(pacing, false, 60, 60f, 60f, 120f);
                assertArrayEquals(name, new float[] {120f, 120f, 60f}, rising.screen, 0f);
                assertEquals(name, 60, rising.fps);

                // Lower refresh rate: the lowest multiple, the stream's own rate as the vote, the limit at 59.
                StreamStart lowered = startStream(pacing, true, 60, 120f, 60f, 120f);
                assertArrayEquals(name, new float[] {60f, 60f, 60f}, lowered.screen, 0f);
                assertEquals(name, limit ? 59 : 60, lowered.fps);

                // 90 Hz would judder at 60 fps: 60 Hz without the opt-in.
                StreamStart judder = startStream(pacing, false, 60, 90f, 60f, 90f);
                assertArrayEquals(name, new float[] {60f, 60f, 60f}, judder.screen, 0f);
                assertEquals(name, limit ? 59 : 60, judder.fps);
                assertEquals(name, pacing, judder.pacing);
            }
        } finally {
            RefreshSwitchMonitorTest.FakePanel.clear();
        }
    }

    /**
     * Balanced with FPS limit takes the refresh the stream asks for only on a screen resting at the
     * stream's rate (GameConnection.streamFrameRate): a 60/120 Hz screen resting at 60 when the stream
     * starts is asked for 120, so 60 fps stays uncapped. 120 fps keeps Moonlight's rule there and goes to
     * Balanced, as the screen may stay at 60 for reasons the app can't see. Battery saver or a 60 Hz peak
     * setting may hold the screen at 60, where 60 fps is capped at 59.
     */
    @Test
    @Config(sdk = 34, shadows = {FrameRateSurface.class, RefreshSwitchMonitorTest.FakePanel.class})
    public void theFpsLimitTakesTheAskedRefreshOnlyWhereTheScreenRestsAtTheStreamsRate() {
        int limit = PreferenceConfiguration.FRAME_PACING_CAP_FPS;
        Application context = RuntimeEnvironment.getApplication();
        PowerManager power = (PowerManager) context.getSystemService(Context.POWER_SERVICE);
        try {
            assertEquals(60, startStream(limit, false, 60, 60f, 60f, 120f).fps);
            StreamStart fast = startStream(limit, false, 120, 60f, 60f, 120f);
            assertEquals(120, fast.fps);
            assertEquals(PreferenceConfiguration.FRAME_PACING_BALANCED, fast.pacing);
            assertEquals("at a screen already at 120", 119, startStream(limit, false, 120, 120f, 60f, 120f).fps);

            Shadows.shadowOf(power).setIsPowerSaveMode(true);
            assertEquals(59, startStream(limit, false, 60, 60f, 60f, 120f).fps);
            StreamStart held = startStream(limit, false, 120, 60f, 60f, 120f);
            assertEquals(120, held.fps);
            assertEquals(PreferenceConfiguration.FRAME_PACING_BALANCED, held.pacing);
            Shadows.shadowOf(power).setIsPowerSaveMode(false);

            Settings.System.putFloat(context.getContentResolver(), "peak_refresh_rate", 60f);
            assertEquals(59, startStream(limit, false, 60, 60f, 60f, 120f).fps);
            Settings.System.putFloat(context.getContentResolver(), "peak_refresh_rate", 120f);
            assertEquals(60, startStream(limit, false, 60, 60f, 60f, 120f).fps);
        } finally {
            RefreshSwitchMonitorTest.FakePanel.clear();
        }
    }

    /**
     * Without Lower refresh rate the content rate vote stays at the base vote: a 60 fps game in a 120 fps
     * stream keeps a 60/120 Hz screen at 120 in Smoothest video and Balanced with FPS limit too. The app
     * makes no content vote there (it needs the opt-in or VRR, PreferenceConfiguration); this pins the
     * pacings that once counted as the opt-in.
     */
    @Test
    @Config(sdk = 34, shadows = {FrameRateSurface.class, RefreshSwitchMonitorTest.FakePanel.class})
    public void withoutTheOptInTheContentVoteStaysAtTheBaseVote() {
        for (int pacing : new int[] {PreferenceConfiguration.FRAME_PACING_MAX_SMOOTHNESS,
                PreferenceConfiguration.FRAME_PACING_CAP_FPS}) {
            RefreshSwitchMonitorTest.FakePanel.set(RefreshSwitchMonitorTest.mode(2, 120f, 60f),
                    RefreshSwitchMonitorTest.mode(1, 60f, 120f), RefreshSwitchMonitorTest.mode(2, 120f, 60f));
            Game activity = Robolectric.buildActivity(Game.class).get();
            PreferenceConfiguration prefs = new PreferenceConfiguration();
            prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
            prefs.width = 1920;
            prefs.height = 1080;
            prefs.fps = 120;
            prefs.framePacing = pacing;
            prefs.contentRateFrameRate = true;
            ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
            ReconfigurableRenderer renderer = new ReconfigurableRenderer(activity, prefs);
            ReflectionHelpers.setField(activity, "prefConfig", prefs);
            ReflectionHelpers.setField(activity, "decoderRenderer", renderer);
            ReflectionHelpers.setField(activity, "panelMaxRefreshRate", 120f);
            giveStreamView(activity);
            ReflectionHelpers.callInstanceMethod(activity.videoOutput, "prepareDisplayForRendering");
            SurfaceTexture texture = new SurfaceTexture(0);
            Surface surface = new Surface(texture);
            try {
                FrameRateSurface vote = Shadow.extract(surface);
                ReflectionHelpers.setField(activity, "videoSurface", surface);
                ReflectionHelpers.setField(activity, "surfaceCreated", true);
                vote(activity, surface);
                assertEquals(120f, vote.frameRate, 0);
                renderer.contentMilliHz = 60_000;
                ReflectionHelpers.callInstanceMethod(activity.videoOutput, "voteContentRate");
                assertEquals("pacing " + pacing, 120f, vote.frameRate, 0);

                // With the opt-in the vote follows the game down to 60.
                prefs.reduceRefreshRate = true;
                vote(activity, surface);
                ShadowSystemClock.advanceBy(Duration.ofSeconds(3));
                ReflectionHelpers.callInstanceMethod(activity.videoOutput, "voteContentRate");
                assertEquals("pacing " + pacing, 60f, vote.frameRate, 0);
            } finally {
                RefreshSwitchMonitorTest.FakePanel.clear();
                surface.release();
                texture.release();
            }
        }
    }

    /** What a stream start gave, see startStream. */
    private static final class StreamStart {
        /** The chosen mode's refresh (desiredRefreshRate), the surface vote, what prepareDisplayForRendering gave. */
        final float[] screen;
        /** The frame rate GameConnection asks the PC for, and the pacing after it. */
        final int fps, pacing;

        StreamStart(float[] screen, int fps, int pacing) {
            this.screen = screen;
            this.fps = fps;
            this.pacing = pacing;
        }
    }

    /**
     * prepareDisplayForRendering, the base surface vote and the frame rate GameConnection asks for, for a
     * 1080p stream at fps on a screen now at nowHz whose modes, all of one size, refresh at ratesHz.
     */
    private static StreamStart startStream(int pacing, boolean lowerRefresh, int fps, float nowHz, float... ratesHz) {
        Display.Mode[] modes = new Display.Mode[ratesHz.length];
        Display.Mode now = null;
        for (int i = 0; i < ratesHz.length; i++) {
            modes[i] = RefreshSwitchMonitorTest.mode(i + 1, ratesHz[i]);
            if (ratesHz[i] == nowHz) now = modes[i];
        }
        RefreshSwitchMonitorTest.FakePanel.set(now, modes);
        Game activity = Robolectric.buildActivity(Game.class).get();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.width = 1920;
        prefs.height = 1080;
        prefs.fps = fps;
        prefs.framePacing = pacing;
        prefs.reduceRefreshRate = lowerRefresh;
        ReflectionHelpers.setField(activity, "prefConfig", prefs);
        giveStreamView(activity);
        float judged = ReflectionHelpers.callInstanceMethod(activity.videoOutput, "prepareDisplayForRendering");
        SurfaceTexture texture = new SurfaceTexture(0);
        Surface surface = new Surface(texture);
        try {
            FrameRateSurface vote = Shadow.extract(surface);
            vote(activity, surface);
            float[] screen = {(float) ReflectionHelpers.getField(activity, "desiredRefreshRate"), vote.frameRate, judged};
            return new StreamStart(screen, activity.streamConnection.streamFrameRate(judged), prefs.framePacing);
        } finally {
            surface.release();
            texture.release();
        }
    }

    /** A stream view whose buffers prepareDisplayForRendering can size, and that reads the default display. */
    private static void giveStreamView(Game activity) {
        SurfaceHolder holder = new ShadowSurfaceView.FakeSurfaceHolder();
        StreamView view = new StreamView(activity) {
            @Override public SurfaceHolder getHolder() { return holder; }
        };
        ReflectionHelpers.setField(activity, "streamView", view);
        ReflectionHelpers.setField(activity, "renderView", view);
    }

    private static void vote(Game activity, Surface surface) {
        ReflectionHelpers.callInstanceMethod(activity.videoOutput, "voteSurfaceFrameRate",
                ReflectionHelpers.ClassParameter.from(Surface.class, surface));
    }

    @Test
    public void failedReconfigureKeepsFrameRateAndSuccessfulRetryUpdatesExistingPolicies() {
        Game activity = Robolectric.buildActivity(Game.class).get();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
        prefs.fps = 60;
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
        ReconfigurableRenderer renderer = new ReconfigurableRenderer(activity, prefs);
        AdaptiveBitrateController bitrate = new AdaptiveBitrateController(20000, 16000, 60, 0);
        ReflectionHelpers.setField(activity, "prefConfig", prefs);
        ReflectionHelpers.setField(activity, "decoderRenderer", renderer);
        ReflectionHelpers.setField(activity, "adaptiveBitrate", bitrate);
        ReflectionHelpers.setField(activity, "connected", true);
        ReflectionHelpers.setField(activity, "fpsFollowsDisplay", true);
        ReflectionHelpers.setField(activity, "streamFps", 60);
        ReflectionHelpers.setField(activity, "streamPanelHz", 60f);
        ReflectionHelpers.setField(activity, "panelMaxRefreshRate", 120f);
        StreamReconfigureRequester requester = ReflectionHelpers.getField(activity, "reconfigureRequester");
        requester.start(1280, 720, 60000, 1280, 720, 60000);

        ReconfigureBridge.send = false;
        ReflectionHelpers.callInstanceMethod(activity.videoOutput, "checkStreamReconfigure");
        assertEquals(60, (int) ReflectionHelpers.getField(activity, "streamFps"));
        assertEquals(60, prefs.fps);
        assertEquals(60, (int) ReflectionHelpers.getField(renderer, "refreshRate"));
        assertEquals(60000, requester.fpsMillihz());
        assertEquals(0, bitrate.sample(16000, true, false, 0, 10));

        ReconfigureBridge.send = true;
        ReflectionHelpers.callInstanceMethod(activity.videoOutput, "checkStreamReconfigure");
        int streamFps = ReflectionHelpers.getField(activity, "streamFps");
        assertEquals(120, streamFps);
        assertEquals(120, prefs.fps);
        assertEquals(120, (int) ReflectionHelpers.getField(renderer, "refreshRate"));
        assertEquals(120000, requester.fpsMillihz());
        assertSame(bitrate, ReflectionHelpers.getField(activity, "adaptiveBitrate"));
        assertEquals(0, bitrate.sample(17000, true, false, 0, 10));
        assertEquals(12800, bitrate.sample(18000, true, false, 0, 10));
    }

    @Implements(Surface.class)
    public static class FrameRateSurface extends ShadowSurface {
        float frameRate;
        int compatibility;
        int strategy;

        @Implementation
        protected boolean isValid() {
            return true;
        }

        @Implementation
        protected void setFrameRate(float frameRate, int compatibility) {
            this.frameRate = frameRate;
            this.compatibility = compatibility;
        }

        @Implementation
        protected void setFrameRate(float frameRate, int compatibility, int strategy) {
            this.frameRate = frameRate;
            this.compatibility = compatibility;
            this.strategy = strategy;
        }
    }

    private static class ReconfigurableRenderer extends MediaCodecDecoderRenderer {
        int contentMilliHz;

        ReconfigurableRenderer(Game activity, PreferenceConfiguration prefs) {
            super(activity, prefs, null, 0, false, false, "", null);
            ReflectionHelpers.setField(this, "refreshRate", prefs.fps);
            ReflectionHelpers.setField(this, "configuredFormat", MediaFormat.createVideoFormat("video/avc", 1280, 720));
        }

        @Override public int[] getReconfigureLimits() {
            return new int[] {4096, 4096, 2, 2};
        }

        @Override public int[] getStreamSize() {
            return new int[] {1280, 720};
        }

        @Override public boolean prepareForReconfigure(int width, int height) {
            return true;
        }

        @Override public int getContentRateMilliHz() {
            return contentMilliHz;
        }
    }

    @Implements(value = MoonBridge.class, isInAndroidSdk = false)
    public static class ReconfigureBridge {
        static boolean send;

        @Implementation protected static void __staticInitializer__() { }

        @Implementation public static boolean hostSupportsControlMessage(int messageType) {
            return true;
        }

        @Implementation public static boolean requestReconfigure(int width, int height, int fpsMillihz) {
            return send;
        }
    }
}
