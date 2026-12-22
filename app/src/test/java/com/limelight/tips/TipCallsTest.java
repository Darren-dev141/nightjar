package com.limelight.tips;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import com.limelight.utils.ChannelScan;
import com.limelight.utils.StreamHealth;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.Test;

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;

/**
 * The stream tips' calls against {@code protocol/android/src/advice_contract.json}, which the Rust side reads as well:
 * the requests exactly as the app builds them, and the answers as it understands them.
 */
public class TipCallsTest {
    static JSONObject contract() throws Exception {
        File file = new File("../protocol/android/src/advice_contract.json");
        if (!file.isFile()) file = new File("protocol/android/src/advice_contract.json");
        return new JSONObject(new String(Files.readAllBytes(file.toPath()), StandardCharsets.UTF_8));
    }

    /** The first difference between two JSON values, or null. Numbers count by value, not by type. */
    private static String difference(Object a, Object b, String at) throws Exception {
        if (a instanceof JSONObject && b instanceof JSONObject) {
            JSONObject left = (JSONObject) a, right = (JSONObject) b;
            if (left.length() != right.length()) return at + ": " + left + " | " + right;
            for (Iterator<String> keys = left.keys(); keys.hasNext();) {
                String key = keys.next();
                if (!right.has(key)) return at + "." + key + " is missing";
                String found = difference(left.get(key), right.get(key), at + "." + key);
                if (found != null) return found;
            }
            return null;
        }
        if (a instanceof JSONArray && b instanceof JSONArray) {
            JSONArray left = (JSONArray) a, right = (JSONArray) b;
            if (left.length() != right.length()) return at + ": " + left + " | " + right;
            for (int i = 0; i < left.length(); i++) {
                String found = difference(left.get(i), right.get(i), at + "[" + i + "]");
                if (found != null) return found;
            }
            return null;
        }
        boolean same = a instanceof Number && b instanceof Number
                ? ((Number) a).doubleValue() == ((Number) b).doubleValue() : a.equals(b);
        return same ? null : at + ": " + a + " | " + b;
    }

    static TipCalls.Here here(JSONObject json) throws Exception {
        TipCalls.Here here = new TipCalls.Here();
        here.settings = json.getString("settings");
        for (int i = 0; i < json.getJSONArray("codecs").length(); i++) here.codecs.add(json.getJSONArray("codecs").getString(i));
        for (int i = 0; i < json.getJSONArray("frame_rates").length(); i++) {
            here.frameRates.add(json.getJSONArray("frame_rates").getInt(i));
        }
        for (int i = 0; i < json.getJSONArray("screen_hz").length(); i++) here.screenHz.add(json.getJSONArray("screen_hz").getInt(i));
        here.vrr = json.getBoolean("vrr");
        for (int i = 0; i < json.getJSONArray("pacings").length(); i++) here.pacings.add(json.getJSONArray("pacings").getString(i));
        here.usualKbps = json.getInt("usual_kbps");
        here.automaticBitrate = json.getBoolean("automatic_bitrate");
        return here;
    }

    private static JSONObject built(JSONObject request) throws Exception {
        switch (request.getString("do")) {
            case "add": {
                // The meter's part of the record, completed as the end of a stream does it.
                JSONObject expected = request.getJSONObject("record");
                JSONObject measured = new JSONObject(expected.toString());
                for (String key : new String[] {"ended", "place", "settings", "own_settings"}) measured.remove(key);
                return TipCalls.add(TipRecorder.complete(measured, expected.getLong("ended"), expected.getJSONObject("place"),
                        expected.getString("settings"), expected.getBoolean("own_settings")));
            }
            case "show": return TipCalls.show(here(request.getJSONObject("here")));
            case "answer": return TipCalls.answer(request.getString("id"), request.getString("answer"));
            default: return TipCalls.undo();
        }
    }

    @Test
    public void theCallsFollowTheContractStepByStep() throws Exception {
        JSONArray calls = contract().getJSONArray("calls");
        String book = null;
        List<TipCalls.Tip> tips = new ArrayList<>();
        for (int i = 0; i < calls.length(); i++) {
            JSONObject step = calls.getJSONObject(i);
            String name = step.getString("name");
            JSONObject request = built(step.getJSONObject("request"));
            JSONObject answer = TipCalls.ask(request, book, step.getJSONObject("request").getLong("now"));
            request.remove("book");
            assertNull(name, difference(step.getJSONObject("request"), request, name));
            assertNotNull(name, answer);
            book = answer.getString("book");
            answer.remove("book");
            assertNull(name, difference(step.getJSONObject("response"), answer, name));
            if (answer.has("tip")) tips.add(TipCalls.tip(answer));
        }
        assertEquals(2, tips.size());
        TipCalls.Tip tip = tips.get(0);
        assertEquals("pc-1", tip.peer);
        assertFalse("no stream ran with the new bitrate: a try", tip.measured());
        assertEquals("bitrate", tip.change.setting);
        assertEquals(40_000, ((Number) tip.change.to).intValue());
        assertEquals(60_000, tip.args.get(0).number(), 0);
        assertNull("not measured is not zero", tip.sides.get(0).shownMs);
        assertEquals(0, tip.sides.get(0).lossy, 0);
        assertFalse(tip.hint());

        TipCalls.Tip router = tips.get(1);
        assertTrue("nothing here can be set", router.hint());
        assertNull(router.sides.get(0).value);
        assertEquals(4, router.sides.get(0).troubled);
        assertEquals("router", router.change.setting);
    }

    @Test
    public void whatWasChangedForOneEveningIsNotTheSettings() throws Exception {
        for (boolean[] each : new boolean[][] {{false, false, false}, {true, false, true}, {false, true, true}}) {
            JSONObject measured = new JSONObject().put("own_settings", each[0]);
            assertEquals(each[2], TipRecorder.complete(measured, 1, new JSONObject(), "s", each[1]).getBoolean("own_settings"));
        }
    }

    @Test
    public void aSecondOfAStreamFollowsTheContract() throws Exception {
        TipRecorder.Setup setup = new TipRecorder.Setup();
        setup.codec = "hevc";
        setup.width = 1920;
        setup.height = 1080;
        setup.fps = 60;
        setup.bitrateKbps = 20_000;
        setup.pacing = "balanced";
        JSONObject expected = contract().getJSONObject("tick");
        StreamHealth.Pictures pictures = new StreamHealth.Pictures(12.5f, true, 100_000, 10_000, true);
        JSONObject tick = TipRecorder.tick(new StreamHealth.Sample(1_000, true, 60, 0, 3, 4.5f, -1, -1, 60, 60, 59.5f, 0,
                false, -1, -1, pictures, new ChannelScan.Beat(5_013, 225, 28)), 60, setup);
        // As the Stream Doctor found it, not measured a second time.
        expected.put("router_scan_ms", 5_013);
        assertNull(difference(expected, tick, "tick"));

        JSONObject unknown = TipRecorder.tick(new StreamHealth.Sample(1_000, true, 60, -1, -1, Float.NaN, -1, -1, 60, 60, -1, 0,
                false), 60, setup);
        for (String key : new String[] {"loss_percent", "decode_ms", "shown_fps", "shown_ms", "thermal", "router_scan_ms"}) {
            assertFalse("not measured is left out: " + key, unknown.has(key));
        }
    }

    @Test
    public void aCallThatIsNotUnderstoodChangesNothing() throws Exception {
        assertNull(TipCalls.ask(new JSONObject().put("do", "something else"), null, 1));
        assertTrue(TipCalls.mark("a", "b").matches("[0-9a-f]{16}"));
        assertFalse(TipCalls.mark("ab", "").equals(TipCalls.mark("a", "b")));
    }
}
