/**
 * The TV home screen's Continue playing channel: the games played last on any PC, each with its cover, started by a
 * press. A channel of the app's own and not the system's Watch Next row, which Google keeps for films and series.
 */
package com.limelight.utils;

import android.app.Activity;
import android.content.ContentUris;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.media.tv.TvContract;
import android.net.Uri;
import android.os.Build;

import androidx.annotation.ChecksSdkIntAtLeast;
import androidx.annotation.RequiresApi;

import com.limelight.LimeLog;
import com.limelight.PcView;
import com.limelight.R;
import com.limelight.console.KnownGames;
import com.limelight.nvstream.http.NvApp;

import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

public final class ContinueChannel {
    /** No PC's id, which the channels of the PCs go by. */
    static final String ID = "nightjar:continue";

    /** What this process put there last: the system slows an app down that writes too often. */
    private static String shown;

    private static final class Row {
        long id;
        boolean removedByPlayer;
        int weight;
    }

    private ContinueChannel() {
    }

    @ChecksSdkIntAtLeast(api = Build.VERSION_CODES.O)
    private static boolean here(Context context) {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && TvChannelHelper.isTv(context);
    }

    /** The channel there is, or null. */
    public static Long id(Context context) {
        if (!here(context)) return null;
        try (Cursor cursor = context.getContentResolver().query(TvContract.Channels.CONTENT_URI,
                new String[]{TvContract.Channels._ID, TvContract.Channels.COLUMN_INTERNAL_PROVIDER_ID},
                null, null, null)) {
            while (cursor != null && cursor.moveToNext()) {
                if (ID.equals(cursor.getString(1))) return cursor.getLong(0);
            }
        }
        return null;
    }

    /** Has the TV ask whether the channel may stand on its home screen. */
    public static void ask(Activity activity, long channel) {
        try {
            activity.startActivityForResult(new Intent(TvContract.ACTION_REQUEST_CHANNEL_BROWSABLE)
                    .putExtra(TvContract.EXTRA_CHANNEL_ID, channel), 0);
        } catch (RuntimeException e) {
            // Google TV has no channels, and some makers' TVs refuse in ways of their own.
            LimeLog.info("Continue playing: this TV asks for no channel: " + e.getClass().getSimpleName());
        }
    }

    /** Shows {@code games}, newest first; null takes the channel away. */
    public static synchronized void show(Context context, List<KnownGames.Game> games) {
        if (!here(context)) return;
        Long channel = id(context);
        if (games == null) {
            shown = null;
            if (channel != null) {
                context.getContentResolver().delete(TvContract.buildChannelUri(channel), null, null);
            }
            return;
        }
        StringBuilder state = new StringBuilder();
        for (KnownGames.Game game : games) {
            state.append(key(game)).append('\n').append(game.title()).append('\n').append(game.playedAtMs)
                    .append('\n').append(game.artKey(context)).append('\n');
        }
        if (channel == null ? games.isEmpty() : state.toString().equals(shown)) return;

        boolean created = channel == null;
        if (created) channel = create(context);
        if (channel == null) return;
        Map<String, Row> rows = rows(context, channel);
        for (KnownGames.Game game : games) {
            Row row = rows.remove(key(game));
            int weight = TvChannelHelper.weight(game.playedAtMs);
            // Taken off the row by the player: it comes back only once it was played again.
            if (row != null && row.removedByPlayer) {
                if (weight <= row.weight) continue;
                delete(context, row);
                row = null;
            }
            ContentValues program = program(context, channel, game, weight);
            if (row == null) context.getContentResolver().insert(TvContract.PreviewPrograms.CONTENT_URI, program);
            else context.getContentResolver().update(TvContract.buildPreviewProgramUri(row.id), program, null, null);
        }
        for (Row row : rows.values()) {
            if (!row.removedByPlayer) delete(context, row);
        }
        // An app's first channel shows at once; the TV leaves a later one to its settings, or to ask().
        if (created) TvContract.requestChannelBrowsable(context, channel);
        shown = state.toString();
    }

    /** Whether a game of this app stands on the TV's home screen, in whichever of its channels that is shown there. */
    public static boolean anyGame(Context context) {
        if (!here(context)) return false;
        // The TV lets no app select rows, so this goes through them.
        Set<Long> channels = new HashSet<>();
        try (Cursor cursor = context.getContentResolver().query(TvContract.Channels.CONTENT_URI,
                new String[]{TvContract.Channels._ID, TvContract.Channels.COLUMN_BROWSABLE}, null, null, null)) {
            while (cursor != null && cursor.moveToNext()) {
                if (cursor.getInt(1) != 0) channels.add(cursor.getLong(0));
            }
        }
        try (Cursor cursor = context.getContentResolver().query(TvContract.PreviewPrograms.CONTENT_URI,
                new String[]{TvContract.PreviewPrograms.COLUMN_CHANNEL_ID, TvContract.PreviewPrograms.COLUMN_BROWSABLE},
                null, null, null)) {
            while (cursor != null && cursor.moveToNext()) {
                if (cursor.getInt(1) != 0 && channels.contains(cursor.getLong(0))) return true;
            }
        }
        return false;
    }

    /** Takes every game off the home screen, those in the channels of the PCs too. */
    public static void removeAllGames(Context context) {
        // The TV hands an app its own rows only.
        if (here(context)) context.getContentResolver().delete(TvContract.PreviewPrograms.CONTENT_URI, null, null);
    }

    private static String key(KnownGames.Game game) {
        String id = game.app.getStableId();
        return game.pc.uuid + "/" + (id.isEmpty() ? Integer.toString(game.app.getAppId()) : id);
    }

    private static Long create(Context context) {
        ContentValues values = new ContentValues();
        values.put(TvContract.Channels.COLUMN_TYPE, TvContract.Channels.TYPE_PREVIEW);
        values.put(TvContract.Channels.COLUMN_DISPLAY_NAME, context.getString(R.string.console_section_continue));
        values.put(TvContract.Channels.COLUMN_INTERNAL_PROVIDER_ID, ID);
        values.put(TvContract.Channels.COLUMN_APP_LINK_INTENT_URI,
                new Intent(context, PcView.class).toUri(Intent.URI_INTENT_SCHEME));
        Uri made = context.getContentResolver().insert(TvContract.Channels.CONTENT_URI, values);
        if (made == null) return null;
        long id = ContentUris.parseId(made);
        TvChannelHelper.updateChannelIcon(context, id);
        return id;
    }

    private static ContentValues program(Context context, long channel, KnownGames.Game game, int weight) {
        String artKey = game.artKey(context);
        NvApp app = game.forShortcut(context);
        ContentValues values = new ContentValues();
        values.put(TvContract.PreviewPrograms.COLUMN_CHANNEL_ID, channel);
        values.put(TvContract.PreviewPrograms.COLUMN_TYPE, TvChannelHelper.TYPE_GAME);
        values.put(TvContract.PreviewPrograms.COLUMN_TITLE, game.title());
        values.put(TvContract.PreviewPrograms.COLUMN_SHORT_DESCRIPTION, game.pc.displayName());
        values.put(TvContract.PreviewPrograms.COLUMN_POSTER_ART_ASPECT_RATIO,
                TvChannelHelper.ASPECT_RATIO_MOVIE_POSTER);
        values.put(TvContract.PreviewPrograms.COLUMN_POSTER_ART_URI,
                TvChannelHelper.posterUri(context, game.pc.uuid, artKey, game.title()).toString());
        values.put(TvContract.PreviewPrograms.COLUMN_INTENT_URI,
                ServerHelper.createAppShortcutIntent(context, game.pc, app, artKey).toUri(Intent.URI_INTENT_SCHEME));
        values.put(TvContract.PreviewPrograms.COLUMN_INTERNAL_PROVIDER_ID, key(game));
        values.put(TvContract.PreviewPrograms.COLUMN_WEIGHT, weight);
        return values;
    }

    @RequiresApi(Build.VERSION_CODES.O)
    private static Map<String, Row> rows(Context context, long channel) {
        Map<String, Row> rows = new HashMap<>();
        try (Cursor cursor = context.getContentResolver().query(TvContract.buildPreviewProgramsUriForChannel(channel),
                new String[]{TvContract.PreviewPrograms._ID, TvContract.PreviewPrograms.COLUMN_INTERNAL_PROVIDER_ID,
                        TvContract.PreviewPrograms.COLUMN_BROWSABLE, TvContract.PreviewPrograms.COLUMN_WEIGHT},
                null, null, null)) {
            while (cursor != null && cursor.moveToNext()) {
                Row row = new Row();
                row.id = cursor.getLong(0);
                row.removedByPlayer = cursor.getInt(2) == 0;
                row.weight = cursor.getInt(3);
                Row twin = rows.put(String.valueOf(cursor.getString(1)), row);
                if (twin != null) delete(context, twin);
            }
        }
        return rows;
    }

    @RequiresApi(Build.VERSION_CODES.O)
    private static void delete(Context context, Row row) {
        context.getContentResolver().delete(TvContract.buildPreviewProgramUri(row.id), null, null);
    }
}
