/** Thin JNI delegate for {@code nightjar_policy::games_outside}: which games may show outside the app. */
package com.limelight.outside;

import com.limelight.console.KnownGames;
import com.limelight.nvstream.jni.Json;
import com.limelight.nvstream.jni.NightjarJni;

import java.util.ArrayList;
import java.util.List;

final class OutsideRules {
    /** Where the games played last stand; the names are the shared rules'. */
    enum Place { ICON, CHANNEL }

    private OutsideRules() {
    }

    static boolean allowed(boolean wanted, boolean pinLock) {
        return call(Json.obj().put("op", "allowed").put("wanted", wanted).put("pin_lock", pinLock))
                .optBoolean("ok", false);
    }

    /** What a search of the system finds among {@code games}, best first. */
    static List<KnownGames.Game> find(List<KnownGames.Game> games, String query, int limit) {
        Json.Arr titles = Json.arr();
        for (KnownGames.Game game : games) titles.add(game.title());
        return pick(games, call(Json.obj().put("op", "find").put("titles", titles).put("query", query)
                .put("limit", Math.max(0, limit))));
    }

    static List<KnownGames.Game> lastPlayed(KnownGames known, Place place) {
        Json.Arr unread = Json.arr();
        for (String pc : known.unread) unread.add(pc);
        return pick(known.recents, call(Json.obj().put("op", "last_played")
                .put("place", place == Place.ICON ? "icon" : "channel")
                .put("recents", describe(known.recents)).put("known", describe(known.games)).put("unread", unread)));
    }

    private static Json.Arr describe(List<KnownGames.Game> games) {
        Json.Arr out = Json.arr();
        for (KnownGames.Game game : games) {
            out.add(Json.obj().put("pc", game.pc.uuid).put("id", game.app.getStableId())
                    .put("number", game.app.getAppId()).put("title", game.title()));
        }
        return out;
    }

    private static List<KnownGames.Game> pick(List<KnownGames.Game> from, Json.Obj reply) {
        List<KnownGames.Game> out = new ArrayList<>();
        Json.Arr places = reply.optArray("ok");
        for (int i = 0; places != null && i < places.length(); i++) out.add(from.get(places.getInt(i)));
        return out;
    }

    private static Json.Obj call(Json.Obj request) {
        return Json.parseObject(NightjarJni.gamesOutsideCall(request.toString()));
    }
}
