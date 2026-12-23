package com.limelight.binding.video;

import android.app.Application;
import android.media.MediaCodecInfo;
import android.media.MediaCodecInfo.CodecCapabilities;
import android.media.MediaCodecInfo.CodecProfileLevel;
import android.media.MediaFormat;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.MediaCodecInfoBuilder;
import org.robolectric.shadows.MediaCodecInfoBuilder.CodecCapabilitiesBuilder;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Map;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

/**
 * Unit tests for {@link PacingCadenceGuard}, {@link Android15ArrCompat}, MediaTek AV1/HEVC/Dolby
 * Vision low-latency key routing, and per-decoder {@link VendorKeyHangs} auto-quarantine
 * (Nightjar #7, #116, #168, #197).
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class PacingCadenceGuardTest {
    private static final long NS_60HZ = 16_666_667L;
    private static final long NS_90HZ = 11_111_111L;
    private static final long NS_120HZ = 8_333_333L;
    private static final long NS_144HZ = 6_944_444L;

    @Before
    public void setUp() {
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
    }

    private static MediaCodecInfo decoder(String name, String mime) {
        Map<String, List<String>> parameters = ReflectionHelpers.getStaticField(MediaCodecHelper.class, "vendorParameterCache");
        parameters.put(name, new ArrayList<>());
        MediaFormat capabilities = MediaFormat.createVideoFormat(mime, 3840, 2160);
        return MediaCodecInfoBuilder.newBuilder().setName(name).setIsHardwareAccelerated(true).setCapabilities(
                CodecCapabilitiesBuilder.newBuilder().setMediaFormat(capabilities)
                        .setProfileLevels(new CodecProfileLevel[0])
                        .setColorFormats(new int[] {CodecCapabilities.COLOR_FormatYUV420Flexible}).build()).build();
    }

    @Test
    public void shieldReconnectAndCadenceShiftRequestOneShotZeroDebtFlush() {
        PacingCadenceGuard guard = new PacingCadenceGuard();
        // Initial cadence baseline setup must not trigger a spurious flush (or wipe Debt).
        assertFalse(guard.onStreamOrDisplayCadence(60_000, NS_60HZ));
        assertFalse(guard.consumePendingFlush());

        // Reconnect marks a fresh zero-debt flush (Nightjar #7).
        guard.onReconnect();
        assertEquals(PacingCadenceGuard.Action.FLUSH_STALE_CADENCE,
                guard.evaluateResidency(20_000_000L, NS_60HZ, NS_60HZ, 1, true));
        assertEquals(PacingCadenceGuard.Action.HOLD,
                guard.evaluateResidency(10_000_000L, NS_60HZ, NS_60HZ, 0, true));

        // Cadence shift from 60 Hz panel to 90 Hz panel triggers a one-shot flush.
        assertTrue(guard.onStreamOrDisplayCadence(60_000, NS_90HZ));
        assertTrue(guard.isLastMismatchedRefresh());
        assertTrue(guard.consumePendingFlush());
        assertFalse(guard.consumePendingFlush());

        // Stream FPS shift triggers a one-shot flush.
        assertTrue(guard.onStreamOrDisplayCadence(120_000, NS_90HZ));
        assertTrue(guard.consumePendingFlush());
        assertFalse(guard.consumePendingFlush());
    }

    @Test
    public void mismatchedRefreshTightensResidencyBudgetAndRequiresSustainedDebt() {
        // 60 fps on 60 Hz and 120 Hz are clean integer multiples; 90 Hz and 144 Hz are mismatched.
        assertFalse(PacingCadenceGuard.isMismatchedRefresh(60_000, NS_60HZ));
        assertFalse(PacingCadenceGuard.isMismatchedRefresh(60_000, NS_120HZ));
        assertTrue(PacingCadenceGuard.isMismatchedRefresh(60_000, NS_90HZ));
        assertTrue(PacingCadenceGuard.isMismatchedRefresh(60_000, NS_144HZ));
        assertTrue(PacingCadenceGuard.isMismatchedRefresh(90_000, NS_120HZ));

        long matchedBudget = PacingCadenceGuard.residencyBudgetNs(NS_60HZ, NS_120HZ, false);
        long mismatchedBudget = PacingCadenceGuard.residencyBudgetNs(NS_60HZ, NS_90HZ, true);
        assertTrue("mismatched budget must be stricter than matched Smoothest budget",
                mismatchedBudget < matchedBudget);

        PacingCadenceGuard guard = new PacingCadenceGuard();
        guard.onStreamOrDisplayCadence(60_000, NS_90HZ);
        guard.consumePendingFlush();

        // Establish a realistic 8 ms steady baseline on mismatched 90 Hz refresh.
        long baselineNs = 8_000_000L;
        assertEquals(PacingCadenceGuard.Action.HOLD,
                guard.evaluateResidency(baselineNs, NS_60HZ, NS_90HZ, 0, true));

        // Transient excess spikes (< SUSTAINED_RESIDENCY_FRAMES) must not drop frames.
        for (int i = 0; i < PacingCadenceGuard.SUSTAINED_RESIDENCY_FRAMES - 1; i++) {
            assertEquals(PacingCadenceGuard.Action.HOLD,
                    guard.evaluateResidency(baselineNs + mismatchedBudget + 4_000_000L, NS_60HZ, NS_90HZ, 1, true));
        }
        // Reset on one good frame.
        assertEquals(PacingCadenceGuard.Action.HOLD,
                guard.evaluateResidency(baselineNs, NS_60HZ, NS_90HZ, 0, true));

        // framesBehind == 0 must NEVER drop even when excess residency exceeds budget.
        for (int i = 0; i < PacingCadenceGuard.SUSTAINED_RESIDENCY_FRAMES + 4; i++) {
            assertEquals(PacingCadenceGuard.Action.HOLD,
                    guard.evaluateResidency(baselineNs + mismatchedBudget + 10_000_000L, NS_60HZ, NS_90HZ, 0, true));
        }
        assertEquals(0, guard.totalTrims());

        // Sustained excess debt with framesBehind >= 1 trims exactly one frame on threshold.
        for (int i = 0; i < PacingCadenceGuard.SUSTAINED_RESIDENCY_FRAMES - 1; i++) {
            assertEquals(PacingCadenceGuard.Action.HOLD,
                    guard.evaluateResidency(baselineNs + mismatchedBudget + 5_000_000L, NS_60HZ, NS_90HZ, 1, true));
        }
        assertEquals(PacingCadenceGuard.Action.TRIM_ONE_FRAME,
                guard.evaluateResidency(baselineNs + mismatchedBudget + 5_000_000L, NS_60HZ, NS_90HZ, 1, true));
        assertEquals(1, guard.totalTrims());
    }

    @Test
    public void matchedRefreshAndHighSteadyLatencyNeverFalseDropAndIneffectiveTrimReanchors() {
        // Matched refresh (120 fps on 120 Hz) with high steady decode latency (30 ms = 3.6x frame)
        // must NEVER drop under PacingCadenceGuard (matched refresh stays owned by Debt).
        PacingCadenceGuard matched = new PacingCadenceGuard();
        matched.onStreamOrDisplayCadence(120_000, NS_120HZ);
        matched.consumePendingFlush();
        for (int i = 0; i < PacingCadenceGuard.SUSTAINED_RESIDENCY_FRAMES * 3; i++) {
            assertEquals(PacingCadenceGuard.Action.HOLD,
                    matched.evaluateResidency(30_000_000L, NS_120HZ, NS_120HZ, 2, true));
        }
        assertEquals(0, matched.totalTrims());

        // Mismatched refresh (60 fps on 90 Hz) with steady high 26 ms decode latency never drops
        // because excess over baseline (26 ms - 26 ms = 0) stays within budget.
        PacingCadenceGuard steadyHigh = new PacingCadenceGuard();
        steadyHigh.onStreamOrDisplayCadence(60_000, NS_90HZ);
        steadyHigh.consumePendingFlush();
        for (int i = 0; i < PacingCadenceGuard.SUSTAINED_RESIDENCY_FRAMES * 3; i++) {
            assertEquals(PacingCadenceGuard.Action.HOLD,
                    steadyHigh.evaluateResidency(26_000_000L, NS_60HZ, NS_90HZ, 1, true));
        }
        assertEquals(0, steadyHigh.totalTrims());

        // If residency jumps from 8 ms to a new steady 38 ms floor and one trim does NOT lower it,
        // the guard re-anchors baseline to 38 ms and stops dropping permanently.
        PacingCadenceGuard reanchor = new PacingCadenceGuard();
        reanchor.onStreamOrDisplayCadence(60_000, NS_90HZ);
        reanchor.consumePendingFlush();
        assertEquals(PacingCadenceGuard.Action.HOLD,
                reanchor.evaluateResidency(8_000_000L, NS_60HZ, NS_90HZ, 0, true));
        int trims = 0;
        for (int i = 0; i < PacingCadenceGuard.SUSTAINED_RESIDENCY_FRAMES * 4; i++) {
            if (reanchor.evaluateResidency(38_000_000L, NS_60HZ, NS_90HZ, 1, true)
                    == PacingCadenceGuard.Action.TRIM_ONE_FRAME) {
                trims++;
            }
        }
        assertEquals("ineffective trim must re-anchor baseline after 1 trim", 1, trims);
    }

    @Test
    public void displayQueueWatchRequiresValidatedCallbacksForNonTegraCodec2() {
        PacingCadenceGuard guard = new PacingCadenceGuard();
        assertFalse(guard.hasValidatedDisplayCallbacks());
        assertFalse(guard.consumeDisplayWatchUpgrade());
        // Codec2 decoders stay off until live OnFrameRenderedListener callbacks are verified.
        assertFalse(PacingCadenceGuard.watchesDisplayQueue("c2.mtk.hevc.decoder", false));
        assertFalse(PacingCadenceGuard.watchesDisplayQueue("c2.qti.hevc.decoder", false));
        // Software decoders never enable display-queue watching even with callbacks.
        assertFalse(PacingCadenceGuard.watchesDisplayQueue("c2.android.hevc.decoder", true));

        for (int i = 0; i < PacingCadenceGuard.VALIDATED_CALLBACK_MIN; i++) {
            guard.onFrameRenderedCallback();
        }
        assertTrue(guard.hasValidatedDisplayCallbacks());
        assertTrue("reaching threshold arms one-shot renderer-thread upgrade",
                guard.consumeDisplayWatchUpgrade());
        assertFalse(guard.consumeDisplayWatchUpgrade());
        assertTrue(PacingCadenceGuard.watchesDisplayQueue("c2.mtk.hevc.decoder", guard.hasValidatedDisplayCallbacks()));
        assertTrue(PacingCadenceGuard.watchesDisplayQueue("c2.qti.hevc.decoder", guard.hasValidatedDisplayCallbacks()));

        // Resetting callbacks on decoder switch clears validation and upgrade flag.
        guard.resetDisplayCallbacks();
        assertFalse(guard.hasValidatedDisplayCallbacks());
        assertFalse(guard.consumeDisplayWatchUpgrade());
    }

    @Test
    public void streamDoctorDisplayPacingSignalDetectsOemSixtyHzClamps() {
        assertEquals(Android15ArrCompat.OemProfile.ORIGIN_OS,
                Android15ArrCompat.detectOemProfile("vivo", "iQOO", 35));
        assertEquals(Android15ArrCompat.OemProfile.SAMSUNG_GOS,
                Android15ArrCompat.detectOemProfile("samsung", "samsung", 35));
        assertEquals(Android15ArrCompat.OemProfile.MIUI_HYPEROS,
                Android15ArrCompat.detectOemProfile("Xiaomi", "Redmi", 34));
        assertEquals(Android15ArrCompat.OemProfile.ANDROID15_GAME_DEFAULT,
                Android15ArrCompat.detectOemProfile("Google", "google", 35));

        // Redmi Note 12 Pro (#197) clamped to 60 Hz while voting 120 Hz.
        Android15ArrCompat.DisplayPacingSignal clamped = Android15ArrCompat.buildSignal(
                34, "Xiaomi", "Redmi", false, false, 120f, 60f, 120f, 2, null);
        assertTrue(clamped.hasWarning());
        assertTrue(clamped.clampedToSixty);
        assertTrue(clamped.oemUnlockHint.contains("MIUI/HyperOS"));
        assertTrue(clamped.technicalSummary().contains("mode=LEGACY_PINNED"));

        // Healthy 120 Hz stream emits no warning or unlock hint.
        Android15ArrCompat.DisplayPacingSignal healthy = Android15ArrCompat.buildSignal(
                35, "vivo", "vivo", false, false, 120f, 120f, 120f, 0, null);
        assertFalse(healthy.hasWarning());
        assertEquals("", healthy.oemUnlockHint);
    }

    @Test
    public void mediaTekAv1AndDolbyVisionAv1StayStrictlyOnSwitchKeysAndQuarantineWorks() {
        // AV1 and AV1 Dolby Vision Profile 10 (c2.mtk.dvav1.10.decoder) must BOTH receive MEDIATEK_AV1 only.
        assertTrue(VendorLowLatencyKeys.isMediaTekAv1("video/av01", "c2.mtk.av1.decoder"));
        assertTrue(VendorLowLatencyKeys.isMediaTekAv1(HdrFormatPolicy.MIME_DOLBY_VISION, "c2.mtk.dvav1.10.decoder"));
        assertFalse(VendorLowLatencyKeys.isMediaTekAv1(HdrFormatPolicy.MIME_DOLBY_VISION, "c2.mtk.dvhe.st.decoder"));
        assertFalse(VendorLowLatencyKeys.isMediaTekAv1("video/hevc", "c2.mtk.hevc.decoder"));

        assertSame(VendorLowLatencyKeys.MEDIATEK_AV1,
                VendorLowLatencyKeys.mediaTekKeys(0, HdrFormatPolicy.MIME_DOLBY_VISION, "c2.mtk.dvav1.10.decoder"));
        assertSame(VendorLowLatencyKeys.MEDIATEK_SHORT,
                VendorLowLatencyKeys.mediaTekKeys(0, HdrFormatPolicy.MIME_DOLBY_VISION, "c2.mtk.dvhe.st.decoder"));

        // Configure format for MediaTek AV1 Dolby Vision carries switches, no queue/preload keys, no vdec-lowlatency.
        MediaFormat dvAv1 = MediaFormat.createVideoFormat(HdrFormatPolicy.MIME_DOLBY_VISION, 3840, 2160);
        dvAv1.setInteger(MediaFormat.KEY_FRAME_RATE, 60);
        MediaCodecHelper.setDecoderLowLatencyOptions(
                dvAv1, decoder("c2.mtk.dvav1.10.decoder", HdrFormatPolicy.MIME_DOLBY_VISION),
                0, true, true, true, false);
        assertEquals(1, dvAv1.getInteger("vendor.mtk.vdec.low-latency.mode"));
        assertFalse(dvAv1.containsKey("vdec-lowlatency"));
        assertFalse(dvAv1.containsKey("vendor.mtk.vdec.preload.frame.count"));
        assertFalse(dvAv1.containsKey("vendor.mtk.vdec.input.max.queue.depth"));

        // MediaTek HEVC (e.g. Dimensity 1080 c2.mtk.hevc.decoder #197) gets try-0 tuning and falls back cleanly on try 1.
        MediaFormat hevcTry0 = MediaFormat.createVideoFormat("video/hevc", 2400, 1080);
        hevcTry0.setInteger(MediaFormat.KEY_FRAME_RATE, 60);
        MediaCodecHelper.setDecoderLowLatencyOptions(
                hevcTry0, decoder("c2.mtk.hevc.decoder", "video/hevc"),
                0, true, true, true, false);
        assertEquals(1, hevcTry0.getInteger("vdec-lowlatency"));
        assertEquals(2, hevcTry0.getInteger("vendor.mtk.vdec.input.max.queue.depth"));

        // Auto-quarantine records per-(decoder, mime, versionCode, Build.FINGERPRINT) and isolates codecs.
        Application app = RuntimeEnvironment.getApplication();
        String mtkHevcKey = VendorKeyHangs.key("c2.mtk.hevc.decoder", "video/hevc");
        String mtkAv1Key = VendorKeyHangs.key("c2.mtk.av1.decoder", "video/av01");
        assertNull(VendorKeyHangs.recorded(app, mtkHevcKey));
        VendorKeyHangs.record(app, mtkHevcKey, Arrays.asList("vdec-lowlatency=1", "vendor.mtk.vdec.low-latency.mode=1"));
        List<String> recorded = VendorKeyHangs.recorded(app, mtkHevcKey);
        assertNotNull(recorded);
        assertTrue(recorded.contains("vdec-lowlatency=1"));
        assertNull("quarantining HEVC must not quarantine AV1", VendorKeyHangs.recorded(app, mtkAv1Key));
    }
}
