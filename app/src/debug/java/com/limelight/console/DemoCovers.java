package com.limelight.console;

import android.content.Context;
import android.net.Uri;

import com.limelight.grid.assets.ChosenPictures;
import com.limelight.nvstream.http.NvApp;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * A made-up SteamGridDB for the demo, so "Choose picture" shows covers without a key and without a network: the demo's
 * own covers under made-up names. Without {@code --es covers ...} there is no key, as after installing Nightjar.
 */
public final class DemoCovers {
    /** demo/art/1.jpg to this. */
    private static final int PICTURES = 36;
    private static final String SERVER = "https://cdn2.steamgriddb.com/";
    /** What a name finds: a game of just that name, unless it is an entry every PC has, and games that have it in theirs. */
    private static final String[] GAMES = {"%s", "%s Quest", "%s Builder", "My Little %s"};
    private static final int[] YEARS = {2016, 2021, 2024, 0};

    private DemoCovers() {
    }

    /**
     * What the sheet finds: list, none, offline, refused; and what somebody chose for the {@code app} of this PC: chosen, a
     * cover, or own, Nightjar's tile. Null stands for no key and no choice.
     */
    public static void use(Context demo, String state, String hostUuid, NvApp app) throws IOException {
        GameInfo.keyPrefs(demo).edit().putString(GameInfo.KEY_STEAMGRIDDB, state == null ? "" : "demo").commit();
        CoverSearch.transport = request -> answer(request.optString("url"), state);
        CoverSearch.fetch = (url, to) -> {
            try (OutputStream out = new FileOutputStream(to)) {
                copy(demo, Integer.parseInt(url.replaceAll(".*/|\\..*", "")), out);
                return true;
            } catch (IOException e) {
                return false;
            }
        };
        ChosenPictures.automatic(demo, hostUuid, app);
        if ("chosen".equals(state)) {
            ByteArrayOutputStream picture = new ByteArrayOutputStream();
            copy(demo, 14, picture);
            ChosenPictures.choose(demo, hostUuid, app, picture.toByteArray());
        } else if ("own".equals(state)) {
            ChosenPictures.choose(demo, hostUuid, app, null);
        }
    }

    private static void copy(Context demo, int number, OutputStream out) throws IOException {
        try (InputStream in = demo.getAssets().open("demo/art/" + number + ".jpg")) {
            byte[] buffer = new byte[8192];
            for (int count; (count = in.read(buffer)) != -1;) out.write(buffer, 0, count);
        }
    }

    private static GameInfoModel.Reply answer(String url, String state) {
        if ("offline".equals(state)) return new GameInfoModel.Reply(0, "", null);
        if ("refused".equals(state)) return new GameInfoModel.Reply(401, "", null);
        if (!url.contains("/grids/")) {
            StringBuilder games = new StringBuilder();
            String words = Uri.decode(url.substring(url.lastIndexOf('/') + 1));
            for (int i = "Desktop".equals(words) ? 1 : 0; i < GAMES.length && !"none".equals(state); i++) {
                if (games.length() > 0) games.append(',');
                games.append("{\"id\":").append(i + 1).append(",\"name\":").append(JSONObject.quote(String.format(GAMES[i], words)))
                        .append(",\"release_date\":").append(YEARS[i] == 0 ? 0 : (YEARS[i] - 1970) * 31_556_952L + 15_000_000L).append('}');
            }
            return new GameInfoModel.Reply(200, "{\"success\":true,\"data\":[" + games + "]}", null);
        }
        StringBuilder covers = new StringBuilder("{\"success\":true,\"page\":0,\"limit\":50,\"total\":" + PICTURES + ",\"data\":[");
        for (int i = 0; i < PICTURES; i++) {
            // Not in the order the library has them.
            int number = (i * 7 + 13) % PICTURES + 1;
            if (i > 0) covers.append(',');
            covers.append("{\"id\":").append(number).append(",\"url\":\"").append(SERVER).append("grid/").append(number)
                    .append(".jpg\",\"thumb\":\"").append(SERVER).append("thumb/").append(number)
                    .append(".jpg\",\"author\":{\"name\":\"Alex\"}}");
        }
        return new GameInfoModel.Reply(200, covers.append("]}").toString(), null);
    }
}
