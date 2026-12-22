package com.limelight.tips;

import android.content.Context;
import android.content.res.Resources;

import com.limelight.R;

import java.text.NumberFormat;

/** What a stream tip says in the player's language. The sentences are the same on every Nightjar. */
final class TipText {
    private final Resources res;

    TipText(Context context) {
        res = context.getResources();
    }

    /** The card's one sentence, or null for one a newer version brought. */
    String sentence(TipCalls.Tip tip) {
        int text = template(tip.template);
        if (text == 0) return null;
        Object[] values = new Object[tip.args.size()];
        for (int i = 0; i < values.length; i++) values[i] = value(tip.args.get(i));
        return res.getString(text, values);
    }

    private static int template(String name) {
        switch (name) {
            case "sooner": return R.string.stream_tip_sooner;
            case "sooner_pacing": return R.string.stream_tip_sooner_pacing;
            case "steadier": return R.string.stream_tip_steadier;
            case "loss": return R.string.stream_tip_loss;
            case "decoder": return R.string.stream_tip_decoder;
            case "heat": return R.string.stream_tip_heat;
            case "heat_steady": return R.string.stream_tip_heat_steady;
            case "room_wifi": return R.string.stream_tip_room_wifi;
            case "room": return R.string.stream_tip_room;
            case "missed": return R.string.stream_tip_missed;
            case "router": return R.string.stream_tip_router;
            default: return 0;
        }
    }

    /** The button that makes the change. */
    String change(TipCalls.Tip tip) {
        if (tip.hint()) return res.getString(R.string.guide_done);
        return res.getString(tip.missed ? R.string.stream_tip_back : tip.measured() ? R.string.stream_tip_switch
                : R.string.stream_tip_try, value(tip.to));
    }

    /** What to do about it outside Nightjar, or null. */
    String hint(TipCalls.Tip tip) {
        return tip.hint() ? res.getString(R.string.stream_tip_router_hint) : null;
    }

    /** The button that leaves everything as it is; null for a hint, which changes nothing anyway. */
    String leave(TipCalls.Tip tip) {
        if (tip.hint()) return null;
        return tip.missed ? res.getString(R.string.stream_tip_keep, value(tip.from)) : res.getString(R.string.stream_tip_not_now);
    }

    String made(StreamTips.Shown shown) {
        return res.getString(R.string.stream_tip_done, value(shown.made), shown.pcName);
    }

    /** "Why?": the numbers of both sides, where they come from and what the change means. */
    String why(StreamTips.Shown shown) {
        StringBuilder text = new StringBuilder();
        for (TipCalls.Side side : shown.tip.sides) text.append(side(side)).append("\n\n");
        text.append(res.getString(R.string.stream_tip_source, shown.pcName));
        // The way back is not checked, and a hint changes nothing.
        if (!shown.tip.missed && !shown.tip.hint()) {
            text.append("\n\n").append(res.getString(R.string.stream_tip_promise, shown.pcName));
        }
        return text.toString();
    }

    private String side(TipCalls.Side side) {
        if (side.value == null) return res.getString(R.string.stream_tip_seen, whole(side.troubled), whole(side.streams));
        StringBuilder text = new StringBuilder(res.getString(R.string.stream_tip_side, value(side.value),
                whole(side.streams), whole(side.minutes)));
        line(text, R.string.stream_tip_shown, side.shownMs, 1);
        line(text, R.string.stream_tip_decoded, side.decodeMs, 1);
        // Kept per thousand, said in percent.
        line(text, R.string.stream_tip_uneven, side.uneven, 10);
        line(text, R.string.stream_tip_lossy, side.lossy, 10);
        line(text, R.string.stream_tip_hot, side.hotAfterMinutes, 1);
        if (side.roomKbps != null) text.append('\n').append(res.getString(R.string.stream_tip_large, mbps(side.roomKbps)));
        return text.toString();
    }

    private void line(StringBuilder text, int line, Double value, int parts) {
        if (value != null) text.append('\n').append(res.getString(line, number(value / parts)));
    }

    String value(TipCalls.Arg arg) {
        switch (arg.is) {
            case "ms": return number(arg.number());
            case "count": return whole(Math.round(arg.number()));
            case "fps": return res.getString(R.string.stream_tip_fps, whole(Math.round(arg.number())));
            case "kbps": return mbps(arg.number());
            case "hdr": return Boolean.TRUE.equals(arg.value) ? "HDR" : "SDR";
            case "codec":
                switch (String.valueOf(arg.value)) {
                    case "h264": return "H.264";
                    case "hevc": return "HEVC";
                    case "av1": return "AV1";
                    case "pyrowave": return "PyroWave";
                    default: return "?";
                }
            case "pacing":
                switch (String.valueOf(arg.value)) {
                    case "latency": return res.getString(R.string.pacing_latency);
                    case "balanced": return res.getString(R.string.pacing_balanced);
                    case "capped": return res.getString(R.string.pacing_balanced_alt);
                    case "smoothest": return res.getString(R.string.pacing_smoothness);
                    default: return "?";
                }
            default: return "?";
        }
    }

    private String mbps(double kbps) {
        return res.getString(R.string.stream_tip_mbps, number(kbps / 1000));
    }

    private String whole(long number) {
        return format(number, 0);
    }

    /** One decimal below 10, where a tenth still says something, in the app's own language. */
    private String number(double value) {
        return format(value, Math.abs(value) < 9.95 ? 1 : 0);
    }

    private String format(double value, int decimals) {
        NumberFormat format = NumberFormat.getInstance(res.getConfiguration().getLocales().get(0));
        format.setMaximumFractionDigits(decimals);
        return format.format(value);
    }
}
