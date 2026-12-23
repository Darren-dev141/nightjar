package com.limelight.nativeapi;

import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.HostCapabilities;
import com.limelight.nvstream.jni.Json;

import org.json.JSONException;

/**
 * Generated frames as the stream menu shows them ({@code session.frame_generation}, behind
 * {@link HostCapabilities.Feature#FRAME_GENERATION}): Lossless Scaling on the PC, on or off for the game this device
 * streams, and the frame rate the PC holds the game at. The rules are {@code nightjar_policy::frame_generation}'s, applied
 * before the reply reaches Java.
 */
public final class NativeFrameGeneration {
    /** A base frame rate that is half of what frames are generated up to. */
    public static final int HALF = 0;

    /** The menu has the switch: this stream plays a game that can take generated frames. */
    public final boolean shown;
    public final boolean on;
    /** This device may switch it. */
    public final boolean canChange;
    /** The key of the line that says how it stands: the {@code frame_generation_<note>} string. */
    public final String note;
    /** Turning it on would replace the game's own generated frames, which the menu says beforehand. */
    public final boolean replaces;
    /** The frame rate frames are generated up to. */
    public final int targetFps;
    /** Half of it, as text: it may end in .5. */
    public final String half;
    /** The frame rate the game is held at, or {@link #HALF}. */
    public final int baseFps;
    private final int[] bases;
    /** The key of the line that says why it does not run, as {@link #note}; null for none. */
    public final String why;

    private NativeFrameGeneration(Json.Obj json) {
        shown = json.optBoolean("shown");
        on = json.optBoolean("on");
        canChange = json.optBoolean("can_change");
        note = json.optString("note");
        replaces = json.optBoolean("replaces");
        targetFps = json.optInt("target_fps", 0);
        half = json.optString("half");
        baseFps = json.optInt("base_fps", HALF);
        Json.Arr offered = json.optArray("bases");
        bases = new int[offered == null ? 0 : offered.length()];
        for (int i = 0; i < bases.length; i++) bases[i] = offered.getInt(i);
        why = json.isNull("why") ? null : json.optString("why");
    }

    static NativeFrameGeneration parse(Json.Obj json) {
        return new NativeFrameGeneration(json);
    }

    /** The base frame rates to choose from, {@link #HALF} among them; empty where there is nothing to choose. */
    public int[] bases() {
        return bases.clone();
    }

    /** Lossless Scaling is on its way: how that ends is worth asking again. */
    public boolean starting() {
        return "starting".equals(note);
    }

    /** Lossless Scaling did not start, or did not stay. */
    public boolean failed() {
        return "failed".equals(note);
    }

    /** Whether {@code host} has Lossless Scaling and lets this device ask about it. */
    public static boolean hostOffers(ComputerDetails host) {
        if (host == null || host.caps == null) return false;
        if (host.caps.has(HostCapabilities.Feature.FRAME_GENERATION)) return true;
        String known = KnownCapabilities.of(host.uuid);
        if (known == null) return false;
        try {
            return host.caps.withNativeCapabilities(known).has(HostCapabilities.Feature.FRAME_GENERATION);
        } catch (JSONException e) {
            com.limelight.LimeLog.warning("Generated frames: unreadable native capabilities: " + e.getMessage());
            return false;
        }
    }
}
