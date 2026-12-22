/**
 * Where the device's search leads. A result carries the link to a game's page, which goes on to
 * {@link PairLinkActivity} as text and is checked there like any link. "Search for Hades on Nightjar" opens All games
 * with these words. Any app can open this screen, so it starts nothing and asks no PC for anything by itself.
 */
package com.limelight.outside;

import android.app.Activity;
import android.app.SearchManager;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;

import com.limelight.PcView;
import com.limelight.console.AllGamesActivity;
import com.limelight.console.HomeSettings;
import com.limelight.nvstream.http.PlayLink;
import com.limelight.preferences.LinkGate;
import com.limelight.preferences.PairLinkActivity;

public class GameSearchActivity extends Activity {
    /** Google's documented action for "search for … on …". */
    static final String VOICE_SEARCH = "com.google.android.gms.actions.SEARCH_ACTION";
    private static final int MOST_LETTERS = 100;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        // It never shows, so it must be over before it would.
        finish();
        // Opened again from Recents: whoever does that has not asked for this game now.
        if (state != null || (getIntent().getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) return;
        Intent[] next = next(this, getIntent());
        if (next.length > 0) startActivities(next);
    }

    /** What opens, the last one on top; nothing while a stream or a question must not be left. */
    static Intent[] next(Context context, Intent asked) {
        String action = asked.getAction();
        if (Intent.ACTION_VIEW.equals(action)) {
            String link = asked.getDataString();
            // A new intent: nothing but the text comes along from outside. A stream holds the link up by itself.
            return PlayLink.looksLikeLink(link)
                    ? new Intent[]{new Intent(Intent.ACTION_VIEW, Uri.parse(link), context, PairLinkActivity.class)
                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)}
                    : new Intent[0];
        }
        if (!Intent.ACTION_SEARCH.equals(action) && !VOICE_SEARCH.equals(action) || LinkGate.held()) {
            return new Intent[0];
        }
        // As from the launcher: brings the app back as it was, or starts it.
        Intent app = new Intent(context, PcView.class).setAction(Intent.ACTION_MAIN)
                .addCategory(Intent.CATEGORY_LAUNCHER).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        String words = asked.getStringExtra(SearchManager.QUERY);
        // The list of PCs has no search of its own.
        if (words == null || words.trim().isEmpty() || !HomeSettings.opensOnHome(context)) return new Intent[]{app};
        words = words.trim();
        return new Intent[]{app, new Intent(context, AllGamesActivity.class).putExtra(AllGamesActivity.EXTRA_QUERY,
                words.substring(0, Math.min(words.length(), MOST_LETTERS)))};
    }
}
