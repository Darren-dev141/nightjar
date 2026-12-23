package com.limelight.grid;

import android.content.Context;
import android.content.SharedPreferences;
import android.preference.PreferenceManager;

import com.limelight.console.HomeView;
import com.limelight.preferences.PreferenceConfiguration;

import java.util.Locale;

/**
 * How a PC's own list shows its games: covers in a grid or a line per game, and how large the covers are. One choice for
 * every PC, whatever streaming software it runs. Until a layout is chosen a handful of games stand as lines and more
 * as covers. Small covers are the setting Compact game grid, so it and this list's options always say the same.
 */
public final class LibraryView {
    public static final String KEY_LAYOUT = "library_view_layout";
    public static final String KEY_SIZE = "library_view_size";
    /** The most games that stand as lines while no layout is chosen. */
    private static final int HANDFUL = 6;
    /** Type larger than this gets a line per game while no layout is chosen: a cover has no room for its name. */
    private static final float LARGE_TYPE = 1.3f;

    /** Null until one is chosen. */
    private final HomeView.Layout layout;
    public final HomeView.Size size;

    private LibraryView(HomeView.Layout layout, HomeView.Size size) {
        this.layout = layout;
        this.size = size;
    }

    public static LibraryView read(Context context) {
        SharedPreferences prefs = PreferenceManager.getDefaultSharedPreferences(context);
        String layout = prefs.getString(KEY_LAYOUT, null);
        boolean small = prefs.getBoolean(PreferenceConfiguration.SMALL_ICONS_PREF_STRING,
                PreferenceConfiguration.getDefaultSmallMode(context));
        return new LibraryView(named(HomeView.Layout.LIST, layout) ? HomeView.Layout.LIST
                : named(HomeView.Layout.GRID, layout) ? HomeView.Layout.GRID : null,
                small ? HomeView.Size.SMALL : named(HomeView.Size.LARGE, prefs.getString(KEY_SIZE, null))
                        ? HomeView.Size.LARGE : HomeView.Size.MEDIUM);
    }

    public void save(Context context) {
        SharedPreferences.Editor edit = PreferenceManager.getDefaultSharedPreferences(context).edit()
                .putBoolean(PreferenceConfiguration.SMALL_ICONS_PREF_STRING, size == HomeView.Size.SMALL)
                .putString(KEY_SIZE, name(size));
        if (layout != null) edit.putString(KEY_LAYOUT, name(layout));
        edit.apply();
    }

    public LibraryView with(HomeView.Layout next) {
        return new LibraryView(next, size);
    }

    public LibraryView with(HomeView.Size next) {
        return new LibraryView(layout, next);
    }

    /** Whether a list of this many games stands as lines. */
    public boolean lines(int games, float fontScale) {
        return layout == null ? games <= HANDFUL || fontScale > LARGE_TYPE : layout == HomeView.Layout.LIST;
    }

    private static String name(Enum<?> value) {
        return value.name().toLowerCase(Locale.ROOT);
    }

    private static boolean named(Enum<?> value, String stored) {
        return value.name().equalsIgnoreCase(stored);
    }
}
