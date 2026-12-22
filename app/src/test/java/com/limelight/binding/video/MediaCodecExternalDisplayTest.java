package com.limelight.binding.video;

import android.app.Activity;
import android.app.Application;
import android.hardware.display.DisplayManager;
import android.preference.PreferenceManager;
import android.view.Display;

import com.limelight.nvstream.jni.MoonBridge;
import com.limelight.preferences.PreferenceConfiguration;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowDisplayManager;
import org.robolectric.util.ReflectionHelpers;

import static org.junit.Assert.*;

@RunWith(org.robolectric.RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class MediaCodecExternalDisplayTest {
    @Test public void externalPyrowaveRetainsBalancedModeBeforeAndAfterNegotiation() {
        try (ActivityController<Activity> activity = Robolectric.buildActivity(Activity.class).create()) {
            PreferenceConfiguration prefs = new PreferenceConfiguration();
            prefs.framePacing = PreferenceConfiguration.FRAME_PACING_BALANCED;
            int externalId = ShadowDisplayManager.addDisplay("w1920dp-h1080dp");
            Display external = activity.get().getSystemService(DisplayManager.class).getDisplay(externalId);
            MediaCodecDecoderRenderer renderer = renderer(activity.get(), prefs, external);
            prefs.videoFormat = PreferenceConfiguration.FormatOption.FORCE_PYROWAVE;

            // Game applies this policy before the host selects the actual codec.
            assertFalse(renderer.applyOutputPacingFallback());
            assertEquals(PreferenceConfiguration.FRAME_PACING_BALANCED, prefs.framePacing);
            ReflectionHelpers.setField(renderer, "videoFormat", MoonBridge.VIDEO_FORMAT_PYROWAVE);
            assertFalse(renderer.applyOutputPacingFallback());
            assertEquals(PreferenceConfiguration.FRAME_PACING_BALANCED, prefs.framePacing);
            renderer.doFrame(1_000_000_000L);
            PyroWaveDisplayClock clock = ReflectionHelpers.getField(renderer, "pyroWaveDisplayClock");
            assertSame(PyroWaveDisplayClock.Snapshot.UNAVAILABLE, clock.snapshot());

            // A host which falls back to a conventional codec still needs the existing policy.
            ReflectionHelpers.setField(renderer, "videoFormat", MoonBridge.VIDEO_FORMAT_H264);
            assertTrue(renderer.applyOutputPacingFallback());
            assertEquals(PreferenceConfiguration.FRAME_PACING_MIN_LATENCY, prefs.framePacing);
        }
    }

    @Test public void externalBalancedPacingFallsBackWithoutChangingSavedSettingsOrStreamRate() {
        try (ActivityController<Activity> activity = Robolectric.buildActivity(Activity.class).create()) {
            PreferenceManager.getDefaultSharedPreferences(activity.get()).edit()
                    .putString("frame_pacing", "balanced").commit();
            PreferenceConfiguration prefs = new PreferenceConfiguration();
            prefs.framePacing = PreferenceConfiguration.FRAME_PACING_BALANCED;
            prefs.fps = 120;
            prefs.launchRefreshRateX100 = 12000;
            int externalId = ShadowDisplayManager.addDisplay("w1920dp-h1080dp");
            Display external = activity.get().getSystemService(DisplayManager.class).getDisplay(externalId);
            MediaCodecDecoderRenderer renderer = renderer(activity.get(), prefs, external);

            assertTrue(renderer.applyOutputPacingFallback());
            assertEquals(PreferenceConfiguration.FRAME_PACING_MIN_LATENCY, prefs.framePacing);
            assertFalse(renderer.applyOutputPacingFallback());
            assertEquals(120, prefs.fps);
            assertEquals(12000, prefs.launchRefreshRateX100);
            assertFalse(prefs.vrr);
            assertEquals("balanced", PreferenceManager.getDefaultSharedPreferences(activity.get())
                    .getString("frame_pacing", null));

            // Neither MediaCodec nor PyroWave may interpret phone-vsync timestamps
            // as the external display's phase. No codec, GPU or native stream is started.
            for (int format : new int[] {MoonBridge.VIDEO_FORMAT_H264, MoonBridge.VIDEO_FORMAT_PYROWAVE}) {
                ReflectionHelpers.setField(renderer, "videoFormat", format);
                ReflectionHelpers.setField(renderer, "vsyncTimeNs", 0L);
                renderer.doFrame(1_000_000_000L);
                assertEquals(0L, (long) ReflectionHelpers.getField(renderer, "vsyncTimeNs"));
                // Even a stale phase must never be sent to the native host protocol.
                ReflectionHelpers.setField(renderer, "vsyncTimeNs", 1_000_000_000L);
                ReflectionHelpers.setField(renderer, "vsyncIntervalNs", 16_666_666L);
                ReflectionHelpers.callInstanceMethod(renderer, "reportPhaseSlack",
                        ReflectionHelpers.ClassParameter.from(long.class, 1_005_000_000L));
            }
        }
    }

    /** nightjar#334: about 4 of 60 pictures a second fell into the refresh of the one before them. */
    @Test public void externalBalancedKeepsTwoPicturesOutOfOneRefresh() {
        try (ActivityController<Activity> activity = Robolectric.buildActivity(Activity.class).create()) {
            int balanced = refreshesWithTwoPictures(activity.get(), PreferenceConfiguration.FRAME_PACING_BALANCED, true);
            int lowestLatency = refreshesWithTwoPictures(activity.get(),
                    PreferenceConfiguration.FRAME_PACING_MIN_LATENCY, false);
            assertTrue("the model has to show the defect: " + lowestLatency, lowestLatency > 60);
            assertTrue("held " + balanced + " against " + lowestLatency, balanced * 5 < lowestLatency);
        }
    }

    @Test public void externalBalancedLeavesEveryOtherOutputAlone() {
        try (ActivityController<Activity> activity = Robolectric.buildActivity(Activity.class).create()) {
            for (int other = 0; other < 3; other++) {
                PreferenceConfiguration prefs = new PreferenceConfiguration();
                prefs.framePacing = PreferenceConfiguration.FRAME_PACING_BALANCED;
                MediaCodecDecoderRenderer renderer = external(activity.get(), prefs);
                assertTrue(renderer.applyOutputPacingFallback());
                assertTrue(renderer.willHoldForExternalDisplay(60, 60f));
                assertFalse("no picture of its own for every refresh", renderer.willHoldForExternalDisplay(60, 120f));
                if (other == 0) prefs.vrr = true;
                else if (other == 1) renderer.wantVulkan = true;
                else prefs.vulkanRender = true;
                assertFalse(renderer.willHoldForExternalDisplay(60, 60f));
                assertEquals("Vulkan asked for but not in use holds as well", other == 2,
                        renderer.vsyncPacer.holdsForExternalDisplay());
            }
        }
    }

    /**
     * 20 s of 60 pictures a second around the limit of a 60 Hz screen, which shows the newest picture handed over
     * 8 ms before a refresh, through the calls the decoder thread and the render callback make.
     */
    private static int refreshesWithTwoPictures(Activity activity, int pacing, boolean holds) {
        final long refresh = 16_666_666L, limit = 8_000_000L, start = 1_000_000_000L;
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.framePacing = pacing;
        MediaCodecDecoderRenderer renderer = external(activity, prefs);
        assertEquals(holds, renderer.applyOutputPacingFallback());
        renderer.vsyncIntervalNs = refresh;
        renderer.streamFrameRateMilliHz = 60_000;
        renderer.session.frameRenderedListenerSet = true;
        java.util.Random random = new java.util.Random(334);
        int shared = 0;
        long lastRefresh = -1, lastPts = 0, held = 0;
        for (int frame = 1; frame <= 1200; frame++) {
            long ready = start + frame * refresh - limit + (long) (random.nextGaussian() * 1_000_000.0);
            long pts = frame * 16_667L;
            long displayAt = renderer.vsyncPacer.directDisplayNs(pts, ready, false);
            long handoff = renderer.vsyncPacer.directHandoffNs(ready, displayAt);
            assertTrue("one refresh at most", handoff - ready <= refresh);
            if (!holds) assertEquals("Lowest latency waits for nothing", ready, displayAt);
            held += handoff - ready;
            // The first refresh the picture reaches, and not before the time it was given.
            long reached = Math.floorDiv(ready + limit - start + refresh - 1, refresh);
            if (displayAt > ready) reached = Math.max(reached, Math.floorDiv(displayAt - start + refresh - 1, refresh));
            if (reached == lastRefresh) {
                shared++;
            } else if (lastRefresh >= 0) {
                renderer.vsyncPacer.onFrameShown(lastPts, start + lastRefresh * refresh);
            }
            lastRefresh = reached;
            lastPts = pts;
        }
        assertTrue("half a refresh on average at most", held <= 1200 * refresh / 2 + 120 * refresh);
        return shared;
    }

    @Test public void deviceBalancedAndOtherExternalModesKeepTheirPacing() {
        try (ActivityController<Activity> activity = Robolectric.buildActivity(Activity.class).create()) {
            PreferenceConfiguration prefs = new PreferenceConfiguration();
            prefs.framePacing = PreferenceConfiguration.FRAME_PACING_BALANCED;
            MediaCodecDecoderRenderer local = renderer(activity.get(), prefs,
                    activity.get().getWindowManager().getDefaultDisplay());
            assertFalse(local.applyOutputPacingFallback());
            assertEquals(PreferenceConfiguration.FRAME_PACING_BALANCED, prefs.framePacing);

            int externalId = ShadowDisplayManager.addDisplay("w1920dp-h1080dp");
            Display external = activity.get().getSystemService(DisplayManager.class).getDisplay(externalId);
            MediaCodecDecoderRenderer externalRenderer = renderer(activity.get(), prefs, external);
            for (int mode : new int[] {PreferenceConfiguration.FRAME_PACING_MIN_LATENCY,
                    PreferenceConfiguration.FRAME_PACING_CAP_FPS, PreferenceConfiguration.FRAME_PACING_MAX_SMOOTHNESS}) {
                prefs.framePacing = mode;
                assertFalse(externalRenderer.applyOutputPacingFallback());
                assertEquals(mode, prefs.framePacing);
            }
        }
    }

    private static MediaCodecDecoderRenderer external(Activity activity, PreferenceConfiguration prefs) {
        int externalId = ShadowDisplayManager.addDisplay("w1920dp-h1080dp");
        return renderer(activity, prefs, activity.getSystemService(DisplayManager.class).getDisplay(externalId));
    }

    private static MediaCodecDecoderRenderer renderer(Activity activity, PreferenceConfiguration prefs, Display display) {
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
        prefs.upscalingMode = UpscalingPolicy.Mode.OFF;
        prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
        return new MediaCodecDecoderRenderer(activity, prefs, null, 0, false, false, "", null, display);
    }
}
