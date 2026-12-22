package com.limelight.nativeapi;

import android.content.res.Resources;

import com.limelight.R;
import com.limelight.nvstream.jni.Json;
import com.limelight.nvstream.jni.NightjarPolicyJni;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * What the PC says is wrong with the stream right now: no sound, a controller games do not see, a picture that stands
 * still. The shared policy ({@code nightjar_policy::stream_problems}) picks what this device shows of the PC's
 * {@code GET /stream/doctor} answer, so the desktop app shows the same; the texts are here.
 */
public final class StreamProblems {
    public static final StreamProblems NONE = new StreamProblems(Collections.emptyList(), false);

    /** The problems by the PC's names, in the order to show them. */
    public final List<String> names;
    /** The texts end in a reconnect, so the page offers one. */
    public final boolean reconnect;

    private StreamProblems(List<String> names, boolean reconnect) {
        this.names = names;
        this.reconnect = reconnect;
    }

    /** {@code picture}, {@code sound}, {@code input} and {@code controller} are what this device uses of the stream. */
    public static StreamProblems of(NativeStreamDoctor pc, boolean picture, boolean sound, boolean input, boolean controller) {
        return parse(NightjarPolicyJni.streamProblems(pc.json, picture, sound, input, controller));
    }

    static StreamProblems parse(String answer) {
        if (answer == null) return NONE;
        Json.Obj json = Json.parseObject(answer);
        Json.Arr found = json.optArray("problems");
        List<String> names = new ArrayList<>();
        for (int i = 0; found != null && i < found.length(); i++) {
            String name = found.optString(i, "");
            if (textOf(name) != 0) names.add(name);
        }
        return names.isEmpty() ? NONE : new StreamProblems(Collections.unmodifiableList(names), json.optBoolean("reconnect"));
    }

    /** One paragraph for each problem, or null when nothing is wrong. */
    public String text(Resources resources) {
        if (names.isEmpty()) return null;
        StringBuilder text = new StringBuilder();
        for (String name : names) {
            if (text.length() > 0) text.append("\n\n");
            text.append(resources.getString(textOf(name)));
        }
        return text.toString();
    }

    private static int textOf(String name) {
        switch (name) {
            case "picture_stopped": return R.string.pc_problem_picture_stopped;
            case "display_lost": return R.string.pc_problem_display_lost;
            case "sound_stopped": return R.string.pc_problem_sound_stopped;
            case "sound_unavailable": return R.string.pc_problem_sound_unavailable;
            case "app_sound_missing": return R.string.pc_problem_app_sound_missing;
            case "sound_not_connected": return R.string.pc_problem_sound_not_connected;
            case "controller_driver": return R.string.pc_problem_controller_driver;
            case "input_not_ready": return R.string.pc_problem_input_not_ready;
            case "input_blocked": return R.string.pc_problem_input_blocked;
            case "input_not_allowed": return R.string.pc_problem_input_not_allowed;
            case "games_on_monitor": return R.string.pc_problem_games_on_monitor;
            case "xbox_controllers_full": return R.string.pc_problem_xbox_controllers_full;
            default: return 0;
        }
    }

    @Override public boolean equals(Object other) {
        return other instanceof StreamProblems && names.equals(((StreamProblems) other).names)
                && reconnect == ((StreamProblems) other).reconnect;
    }

    @Override public int hashCode() {
        return names.hashCode();
    }
}
