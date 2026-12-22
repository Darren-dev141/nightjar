package com.limelight.tips;

import androidx.annotation.VisibleForTesting;

import com.limelight.LimeLog;
import com.limelight.nvstream.jni.NightjarAdviceJni;
import com.limelight.nvstream.jni.NightjarJni;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * What the app says to the shared stream tips ({@code nightjar_policy::advice}, through
 * {@code protocol/android/src/advice.rs}) and hears back. {@code advice_contract.json} there holds both sides. Whether
 * there is a tip, and which, is decided there.
 */
public final class TipCalls {
    static final String ACCEPT = "accept", DISMISS = "dismiss";

    private TipCalls() { }

    /** A value in a sentence: its kind and the number, name or switch it stands for. */
    static final class Arg {
        final String is;
        final Object value;

        Arg(JSONObject json) throws JSONException {
            this(json.getString("is"), json.get("value"));
        }

        private Arg(String is, Object value) {
            this.is = is;
            this.value = value;
        }

        private static Arg optional(JSONObject json, String key) throws JSONException {
            return json.isNull(key) ? null : new Arg(json.getJSONObject(key));
        }

        double number() {
            return value instanceof Number ? ((Number) value).doubleValue() : 0;
        }
    }

    /**
     * One setting's change: {@code codec}, {@code bitrate}, {@code frame_rate}, {@code pacing} or {@code hdr}; or
     * {@code router}, which Nightjar cannot set and which has no values.
     */
    public static final class Change {
        public final String setting;
        public final Object from, to;

        public Change(String setting, Object from, Object to) {
            this.setting = setting;
            this.from = from;
            this.to = to;
        }

        private Change(JSONObject json) throws JSONException {
            this(json.getString("setting"), json.opt("from"), json.opt("to"));
        }

        /** The value it starts from, for a sentence; null for a setting without words. */
        Arg start() {
            switch (setting) {
                case "bitrate": return new Arg("kbps", from);
                case "frame_rate": return new Arg("fps", from);
                case "codec":
                case "pacing":
                case "hdr": return new Arg(setting, from);
                default: return null;
            }
        }
    }

    /** The numbers of the streams with one value. A measurement that was not taken is null. */
    static final class Side {
        /** Null for a hint without a setting. */
        final Arg value;
        /** {@code troubled}: how many of the streams had the problem. */
        final int streams, minutes, troubled;
        final Double shownMs, decodeMs, uneven, lossy, roomKbps, hotAfterMinutes;

        private Side(JSONObject json) throws JSONException {
            value = Arg.optional(json, "value");
            streams = json.getInt("streams");
            minutes = json.getInt("minutes");
            troubled = json.getInt("troubled");
            shownMs = optional(json, "shown_ms");
            decodeMs = optional(json, "decode_ms");
            uneven = optional(json, "uneven");
            lossy = optional(json, "lossy");
            roomKbps = optional(json, "room_kbps");
            hotAfterMinutes = optional(json, "hot_after_minutes");
        }

        private static Double optional(JSONObject json, String key) throws JSONException {
            return json.isNull(key) ? null : (Double) json.getDouble(key);
        }
    }

    /** One tip, ready to be put into words ({@link TipText}). */
    static final class Tip {
        final String id;
        /** The change was made and did not keep its promise: {@link #change} is the way back. */
        final boolean missed;
        /** The PC's UUID. */
        final String peer;
        final String template;
        final List<Arg> args;
        /** Null for a hint without a setting. */
        final Arg from, to;
        /** The streams in use first, then those with the suggested value, if there were any. */
        final List<Side> sides;
        final Change change;

        Tip(JSONObject json) throws JSONException {
            id = json.getString("id");
            missed = json.getBoolean("missed");
            peer = json.getString("peer");
            template = json.getString("template");
            from = Arg.optional(json, "from");
            to = Arg.optional(json, "to");
            change = new Change(json.getJSONObject("change"));
            List<Arg> values = new ArrayList<>();
            JSONArray array = json.getJSONArray("args");
            for (int i = 0; i < array.length(); i++) values.add(new Arg(array.getJSONObject(i)));
            args = Collections.unmodifiableList(values);
            List<Side> both = new ArrayList<>();
            array = json.getJSONArray("sides");
            for (int i = 0; i < array.length(); i++) both.add(new Side(array.getJSONObject(i)));
            sides = Collections.unmodifiableList(both);
        }

        /** Whether streams with the suggested value were measured as well; otherwise it is a try. */
        boolean measured() {
            return sides.size() > 1;
        }

        /** Nothing here can be set: the player reads it, and that is all. */
        boolean hint() {
            return to == null;
        }
    }

    /** What can be suggested for the PC of the last stream. */
    public static final class Here {
        /** The mark of the settings as they are now. */
        public String settings = "";
        public List<String> codecs = new ArrayList<>();
        public List<Integer> frameRates = new ArrayList<>();
        /** The refresh rates of the screen: only frame rates that fit one evenly are suggested, unless it follows them. */
        public List<Integer> screenHz = new ArrayList<>();
        public boolean vrr;
        public List<String> pacings = new ArrayList<>();
        /** The app's own bitrate for the stream's size and rate. */
        public int usualKbps;
        public boolean automaticBitrate;

        JSONObject json() throws JSONException {
            return new JSONObject().put("settings", settings).put("codecs", new JSONArray(codecs))
                    .put("frame_rates", new JSONArray(frameRates)).put("screen_hz", new JSONArray(screenHz))
                    .put("vrr", vrr).put("pacings", new JSONArray(pacings))
                    .put("usual_kbps", usualKbps).put("automatic_bitrate", automaticBitrate);
        }
    }

    static JSONObject add(JSONObject record) throws JSONException {
        return new JSONObject().put("do", "add").put("record", record);
    }

    static JSONObject show(Here here) throws JSONException {
        return new JSONObject().put("do", "show").put("here", here.json());
    }

    static JSONObject answer(String id, String answer) throws JSONException {
        return new JSONObject().put("do", "answer").put("id", id).put("answer", answer);
    }

    static JSONObject undo() throws JSONException {
        return new JSONObject().put("do", "undo");
    }

    /** The tip in the answer to {@link #show}, or null. */
    static Tip tip(JSONObject answer) throws JSONException {
        return answer.isNull("tip") ? null : new Tip(answer.getJSONObject("tip"));
    }

    /** The way back in the answer to {@link #undo}, or null. */
    static Change change(JSONObject answer) throws JSONException {
        return answer.isNull("change") ? null : new Change(answer.getJSONObject("change"));
    }

    /** Sends a call about the saved {@code book} (null for none). Null when it was not understood: nothing changed. */
    static JSONObject ask(JSONObject request, String book, long nowSeconds) throws JSONException {
        request.put("book", book == null ? JSONObject.NULL : book).put("now", nowSeconds);
        if (!NightjarJni.isAvailable()) return null;
        JSONObject answer = new JSONObject(NightjarAdviceJni.adviceCall(request.toString()));
        if (answer.optString("book").isEmpty()) {
            LimeLog.warning("Stream tips: the call was not understood: " + answer.optString("error"));
            return null;
        }
        return answer;
    }

    /** The shared mark for these texts: equal texts, equal mark, and nothing to read in it. */
    @VisibleForTesting
    public static String mark(String... parts) {
        JSONArray list = new JSONArray();
        for (String part : parts) list.put(part == null ? "" : part);
        return NightjarJni.isAvailable() ? NightjarAdviceJni.adviceMark(list.toString()) : "";
    }
}
