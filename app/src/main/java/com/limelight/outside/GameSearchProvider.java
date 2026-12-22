/**
 * Answers the device's own search with the games of the paired PCs, from what is saved on this device. The manifest
 * lets only the system's search ask (GLOBAL_SEARCH), and each question looks at the switch and the PIN lock again.
 * An answer holds the link to the game's page. Neither the answer nor the question is ever logged.
 */
package com.limelight.outside;

import android.app.SearchManager;
import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.SystemClock;
import android.provider.BaseColumns;

import com.limelight.LimeLog;
import com.limelight.console.KnownGames;
import com.limelight.utils.TvChannelHelper;

public class GameSearchProvider extends ContentProvider {
    /** Google marks year and length as required; they match films to Google's catalogue and mean nothing for a game. */
    private static final String[] COLUMNS = {
            BaseColumns._ID,
            SearchManager.SUGGEST_COLUMN_TEXT_1,
            SearchManager.SUGGEST_COLUMN_TEXT_2,
            SearchManager.SUGGEST_COLUMN_RESULT_CARD_IMAGE,
            SearchManager.SUGGEST_COLUMN_PRODUCTION_YEAR,
            SearchManager.SUGGEST_COLUMN_DURATION,
            SearchManager.SUGGEST_COLUMN_INTENT_ACTION,
            SearchManager.SUGGEST_COLUMN_INTENT_DATA,
            SearchManager.SUGGEST_COLUMN_LAST_ACCESS_HINT,
            SearchManager.SUGGEST_COLUMN_SHORTCUT_ID,
    };
    private static final int MOST_HITS = 10;
    /** A question comes for every letter; the files behind the answers are read again after this. */
    private static final long KEEP_MS = 30_000;

    private static KnownGames kept;
    private static long keptAt;

    static synchronized void forget() {
        kept = null;
    }

    private static synchronized KnownGames known(Context context) {
        long now = SystemClock.elapsedRealtime();
        if (kept == null || now - keptAt > KEEP_MS) {
            kept = KnownGames.read(context);
            keptAt = now;
        }
        return kept;
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] selectionArgs, String sortOrder) {
        MatrixCursor answer = new MatrixCursor(COLUMNS);
        Context context = getContext();
        // `search_suggest_query/<words>`; without words the search shows what it likes, and games do not push in.
        if (context == null || uri.getPathSegments().size() != 2
                || !SearchManager.SUGGEST_URI_PATH_QUERY.equals(uri.getPathSegments().get(0))) {
            return answer;
        }
        try {
            if (!GamesOutside.allowed(context)) return answer;
            long id = 0;
            for (KnownGames.Game game : OutsideRules.find(known(context).games, uri.getLastPathSegment(), limit(uri))) {
                String link = game.link(context);
                if (link == null) continue;
                answer.addRow(new Object[]{
                        id++,
                        game.title(),
                        game.pc.displayName(),
                        TvChannelHelper.posterUri(context, game.pc.uuid, game.artKey(context), game.title()).toString(),
                        0,
                        0,
                        Intent.ACTION_VIEW,
                        link,
                        game.playedAtMs,
                        // The search must not keep an answer that the switch or a PIN lock takes back.
                        SearchManager.SUGGEST_NEVER_MAKE_SHORTCUT,
                });
            }
        } catch (RuntimeException e) {
            LimeLog.warning("Search outside the app: " + e.getClass().getSimpleName());
        }
        return answer;
    }

    private static int limit(Uri uri) {
        try {
            return Math.max(0, Math.min(MOST_HITS,
                    Integer.parseInt(uri.getQueryParameter(SearchManager.SUGGEST_PARAMETER_LIMIT))));
        } catch (NumberFormatException none) {
            return MOST_HITS;
        }
    }

    @Override
    public String getType(Uri uri) {
        return SearchManager.SUGGEST_MIME_TYPE;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] selectionArgs) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int delete(Uri uri, String selection, String[] selectionArgs) {
        throw new UnsupportedOperationException();
    }
}
