package com.limelight;

import com.limelight.binding.video.MediaCodecDecoderRenderer;
import com.limelight.nvstream.http.NvApp;
import com.limelight.nvstream.jni.MoonBridge;
import com.limelight.preferences.TipSettings;
import com.limelight.tips.StreamTips;
import com.limelight.tips.TipRecorder;
import com.limelight.utils.StreamHealth;

/** What a video stream tells the stream tips ({@link TipRecorder}). Main thread. */
final class GameStreamTips {
    private final Game game;
    private TipRecorder recorder;
    private boolean automaticBitrate, hdr;
    /** The stream tells what it runs with, and how long that was waited for. */
    private boolean settled;
    private int waited;
    /** Seconds after which a stream that still tells nothing about HDR counts as SDR. */
    private static final int WAIT = 10;

    GameStreamTips(Game game) {
        this.game = game;
    }

    /** The stream runs. */
    void start() {
        recorder = null;
        settled = false;
        waited = 0;
        StreamTips.failed(false);
        if (game.app == null || game.app.getRole() == NvApp.Role.INPUT_ONLY || game.app.isMicOnly()
                || game.app.isControlAction() || DualScreen.isSecond(game.getIntent())
                || game.decoderRenderer == null || game.prefConfig == null) return;
        recorder = TipRecorder.start(game, game.getIntent().getStringExtra(Game.EXTRA_PC_UUID),
                HostLossWatch.parse(MoonBridge.getHostAddress()), game.prefConfig.layers,
                // A bitrate this early comes from the stream before a reconnect, not from the settings.
                game.sessionManualBitrate > 0);
    }

    /** The Stream Doctor's sample, once a second. */
    void sample(StreamHealth.Sample sample) {
        MediaCodecDecoderRenderer renderer = game.decoderRenderer;
        if (recorder == null || renderer == null || !game.connected) return;
        // What the stream begins with counts as the settings', so it has to be known.
        if (!settled && !(settled = tellsSetup(renderer.getActiveVideoFormat(), renderer.getStreamSize()[0],
                renderer.getHostHdrReport() != null, ++waited))) return;
        TipRecorder.Setup setup = setup(renderer);
        hdr = setup.hdr;
        automaticBitrate = automaticLowersBitrate();
        recorder.tick(sample, game.streamFps, setup, renderer.getActiveDecoderName());
    }

    static boolean tellsSetup(int format, int width, boolean hdrReported, int waited) {
        if (format == 0) return false;
        return waited >= WAIT || width > 0 && (hdrReported || (format & MoonBridge.VIDEO_FORMAT_MASK_10BIT) == 0);
    }

    private TipRecorder.Setup setup(MediaCodecDecoderRenderer renderer) {
        TipRecorder.Setup setup = new TipRecorder.Setup();
        int format = renderer.getActiveVideoFormat();
        setup.codec = codec(format);
        int[] size = renderer.getStreamSize();
        setup.width = size[0] > 0 ? size[0] : game.prefConfig.width;
        setup.height = size[1] > 0 ? size[1] : game.prefConfig.height;
        setup.fps = game.streamFps;
        setup.hdr = (format & MoonBridge.VIDEO_FORMAT_MASK_10BIT) != 0 && Boolean.TRUE.equals(renderer.getHostHdrReport());
        setup.bitrateKbps = game.sessionManualBitrate > 0 ? game.sessionManualBitrate
                : game.healthTrialBitrate > 0 ? game.healthTrialBitrate : game.prefConfig.bitrate;
        setup.pacing = TipSettings.pacing(game.prefConfig);
        return setup;
    }

    static String codec(int format) {
        if ((format & MoonBridge.VIDEO_FORMAT_MASK_PYROWAVE) != 0) return "pyrowave";
        if ((format & MoonBridge.VIDEO_FORMAT_MASK_AV1) != 0) return "av1";
        if ((format & MoonBridge.VIDEO_FORMAT_MASK_H265) != 0) return "hevc";
        return (format & MoonBridge.VIDEO_FORMAT_MASK_H264) != 0 ? "h264" : "unknown";
    }

    /** This device's controller, or the PC's own, which stands back for a bitrate the device set. */
    private boolean automaticLowersBitrate() {
        GameAdaptation adaptation = game.adaptation;
        return adaptation.isAdaptiveBitrateEnabled() || adaptation.isRateChangeBitrateOn() || adaptation.hostRunsAbr()
                || MoonBridge.hostSupportsControlMessage(MoonBridge.CONTROL_MESSAGE_LINK_NOTICE)
                && !adaptation.clientTookBitrate && !adaptation.bitrateHeld();
    }

    /** The stream ends, before anything of it is taken down. */
    void stop(boolean failed) {
        TipRecorder ended = recorder;
        recorder = null;
        if (ended != null && game.decoderRenderer != null) {
            ended.finish(game.decoderRenderer.getHostCodecModeSupport(), hdr, automaticBitrate);
        }
        StreamTips.failed(failed);
    }
}
