/**
 * Thin JNI delegate for a link to a game: {@code rubylight_protocol::play_uri} and what an opened one does
 * ({@code nightjar_policy::play_link}). A link only ever shows the game; Play is the player's own press.
 */
package com.limelight.nvstream.http;

import com.limelight.nvstream.jni.Json;
import com.limelight.nvstream.jni.NightjarJni;

public final class PlayLink {
    /** What an opened link does; the names are the shared decision's. */
    public enum Action {
        GAME("game"), NO_GAME("no_game"), NOT_PAIRED("not_paired"), ADD_PC("add_pc");

        private final String id;

        Action(String id) {
            this.id = id;
        }

        static Action of(String id) {
            for (Action action : values()) {
                if (action.id.equals(id)) return action;
            }
            // A word this version does not know opens nothing.
            return NO_GAME;
        }
    }

    /** What this device knows of the PC a link names. */
    public enum Pc { UNKNOWN, NOT_PAIRED, PAIRED }

    public final String pc;
    /** The game's UUID, or its number as text. */
    public final String app;
    /** The game's number, or 0 when the link names it by its UUID. */
    public final int appNumber;

    private PlayLink(Json.Obj o) {
        this.pc = o.getString("pc");
        this.app = o.getString("app");
        this.appNumber = o.optInt("app_number", 0);
    }

    private static Json.Obj call(Json.Obj request) {
        return Json.parseObject(NightjarJni.uriCall(request.toString()));
    }

    /** Whether the text is meant as a link to a game, whole or not. */
    public static boolean looksLikeLink(String text) {
        return text != null && call(Json.obj().put("op", "play_is_link").put("text", text)).optBoolean("ok", false);
    }

    /** Whether a newer Nightjar made this link, which {@link #parse} refuses then. */
    public static boolean fromNewer(String text) {
        return text != null && call(Json.obj().put("op", "play_is_newer").put("text", text)).optBoolean("ok", false);
    }

    /** The link, or null when it is not a whole one. */
    public static PlayLink parse(String text) {
        if (text == null) return null;
        Json.Obj reply = call(Json.obj().put("op", "play_parse").put("text", text));
        return reply.isNull("ok") ? null : new PlayLink(reply.getObject("ok"));
    }

    /** A link to the game's page, or null when none can be made. */
    public static String make(String pc, String app, String name) {
        Json.Obj reply = call(Json.obj().put("op", "play_make").put("pc", pc).put("app", app).put("name", name));
        return reply.isNull("ok") ? null : reply.getString("ok");
    }

    /** {@code listed}: the game is in the list this device last read from the PC. */
    public static Action action(Pc pc, boolean listed) {
        return Action.of(call(Json.obj().put("op", "play_action").put("pc", pc.name()).put("listed", listed))
                .optString("ok"));
    }
}
