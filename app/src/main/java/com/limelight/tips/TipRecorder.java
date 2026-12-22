package com.limelight.tips;

import android.content.Context;

import androidx.annotation.VisibleForTesting;

import com.limelight.LimeLog;
import com.limelight.nvstream.jni.HandleReaper;
import com.limelight.nvstream.jni.NightjarAdviceJni;
import com.limelight.nvstream.jni.NightjarJni;
import com.limelight.preferences.StreamLayers;
import com.limelight.preferences.TipSettings;
import com.limelight.utils.StreamHealth;

import org.json.JSONException;
import org.json.JSONObject;

import java.net.InetAddress;
import java.util.List;

/**
 * One stream's measurements for the stream tips: the Stream Doctor's sample goes to the shared meter once a second, and
 * the end makes one small record of it, completed with where the stream ran and which settings were in force. Used from
 * the main thread. What reads settings, the network or a file runs on {@link StreamTips}' thread.
 */
public final class TipRecorder {
    /** What the stream runs with now, not what was asked for. */
    public static final class Setup {
        /** {@code h264}, {@code hevc}, {@code av1} or {@code pyrowave}. */
        public String codec = "unknown";
        public int width, height, fps;
        public boolean hdr;
        /** The bitrate that was set, in the settings or by hand in the stream, not what an automatic made of it. */
        public int bitrateKbps;
        /** {@link TipSettings#pacing}. */
        public String pacing = "other";

        JSONObject json() throws JSONException {
            return new JSONObject().put("codec", codec).put("width", width).put("height", height).put("fps", fps)
                    .put("hdr", hdr).put("bitrate_kbps", bitrateKbps).put("pacing", pacing);
        }
    }

    private final Context context;
    private final String pcUuid;
    private final InetAddress host;
    private final StreamLayers.Result layers;
    private final boolean temporary;
    private final long meter;
    private final HandleReaper.Token reaper;
    private String decoder;
    private boolean finished;
    /** Read at the start, on the tips' thread; null until then, or when unknown. */
    private volatile TipPlace.Way way;
    private volatile String settings;

    /**
     * @param host the address the stream really uses; null when unknown, and then nothing is recorded
     * @param temporary the stream began with something the player set for this evening only
     */
    public static TipRecorder start(Context context, String pcUuid, InetAddress host, StreamLayers.Result layers,
                                    boolean temporary) {
        if (pcUuid == null || host == null || layers == null || !NightjarJni.isAvailable() || !TipBook.enabled(context)) {
            return null;
        }
        TipRecorder recorder = new TipRecorder(context, pcUuid, host, layers, temporary);
        StreamTips.run(recorder::readStart);
        return recorder;
    }

    private TipRecorder(Context context, String pcUuid, InetAddress host, StreamLayers.Result layers, boolean temporary) {
        this.context = context;
        this.pcUuid = pcUuid;
        this.host = host;
        this.layers = layers;
        this.temporary = temporary;
        meter = NightjarAdviceJni.meterCreate();
        reaper = HandleReaper.register(this, meter, NightjarAdviceJni::meterDestroy);
    }

    private void readStart() {
        way = TipPlace.way(context, host);
        settings = TipSettings.mark(TipSettings.forPc(context, pcUuid, layers.network, layers.screen));
    }

    /** One second of the stream. */
    public void tick(StreamHealth.Sample sample, int fps, Setup setup, String decoderName) {
        if (finished) return;
        if (decoderName != null) decoder = decoderName;
        try {
            NightjarAdviceJni.meterTick(meter, tick(sample, fps, setup).toString());
        } catch (JSONException e) {
            LimeLog.warning("Stream tips: " + e);
        }
    }

    @VisibleForTesting
    static JSONObject tick(StreamHealth.Sample sample, int fps, Setup setup) throws JSONException {
        StreamHealth.Pictures pictures = sample.pictures;
        JSONObject tick = new JSONObject().put("now_ms", sample.atMs).put("recent_video", sample.fresh).put("fps", fps)
                .put("large_bytes", pictures.largeBytes).put("large_us", pictures.largeUs).put("setup", setup.json());
        measured(tick, "loss_percent", sample.lossPercent);
        measured(tick, "decode_ms", sample.decodeMs);
        measured(tick, "received_fps", sample.receivedFps);
        measured(tick, "shown_fps", sample.shownFps);
        measured(tick, "shown_ms", pictures.shownMs);
        tick.put("shown_at", pictures.onScreen ? "screen" : "hand_off");
        if (pictures.thermalKnown) tick.put("thermal", sample.thermal);
        if (sample.channelScan != null) tick.put("router_scan_ms", sample.channelScan.returnsMs);
        return tick;
    }

    private static void measured(JSONObject tick, String key, float value) throws JSONException {
        if (Float.isFinite(value) && value >= 0) tick.put(key, (double) value);
    }

    /**
     * The stream ended.
     * @param hostCodecModes the codecs the PC offered, as it announced them
     * @param automaticBitrate whether an automatic lowered the bitrate by itself
     */
    public void finish(int hostCodecModes, boolean hdr, boolean automaticBitrate) {
        if (finished) return;
        finished = true;
        String usedDecoder = decoder;
        long ended = StreamTips.now();
        StreamTips.run(() -> {
            String measured = NightjarAdviceJni.meterFinish(meter);
            reaper.close();
            if (measured == null) return;
            // Another network than at the start: the numbers belong to neither.
            if (way == null || settings == null || !way.equals(TipPlace.way(context, host))) return;
            boolean own = temporary || TipSettings.gameSetsOne(layers);
            List<String> codecs = TipSettings.codecs(hostCodecModes, hdr);
            try {
                JSONObject record = complete(new JSONObject(measured), ended,
                        TipPlace.json(pcUuid, way, layers.screen == null ? null : layers.screen.id, usedDecoder), settings, own);
                TipBook.LastPc last = record.getBoolean("own_settings") ? null
                        : new TipBook.LastPc(pcUuid, codecs, automaticBitrate);
                // Home came back before the stream was taken down: it shows this the next time it opens.
                if (TipBook.add(context, record, last, ended)) StreamTips.prepare(context, null);
            } catch (JSONException e) {
                LimeLog.warning("Stream tips: " + e);
            }
        });
    }

    /**
     * What only the app knows, added to the meter's numbers. The meter already says {@code own_settings} when most of
     * the stream ran with something changed during it.
     */
    @VisibleForTesting
    static JSONObject complete(JSONObject measured, long ended, JSONObject place, String settings, boolean own)
            throws JSONException {
        return measured.put("ended", ended).put("place", place).put("settings", settings)
                .put("own_settings", own || measured.optBoolean("own_settings"));
    }
}
