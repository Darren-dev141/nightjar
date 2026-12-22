package com.limelight.preferences;

import android.content.Context;
import android.preference.PreferenceCategory;

import com.limelight.R;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * Essentials, the first of Settings' sections: the few settings most people change, in groups of their own. They are the rows of Video,
 * Display, Controller and Audio themselves, with their listeners, not copies (StreamSettingsFragment.place).
 */
final class SettingsEssentials {
    static final String SECTION = "essentials";
    /** Each group's rows, in the page's order. */
    private static final List<List<String>> ROWS = Arrays.asList(
            Arrays.asList(PreferenceConfiguration.RESOLUTION_PREF_STRING, PreferenceConfiguration.FPS_PREF_STRING, SettingsPreviews.HDR,
                    PreferenceConfiguration.VIDEO_FORMAT_PREF_STRING, SettingRules.FRAME_PACING),
            Arrays.asList(StreamSettings.AUTOMATIC_BITRATE_KEY, PreferenceConfiguration.BITRATE_PREF_STRING, AutoBitrateChoice.SETTINGS_KEY),
            Arrays.asList(PreferenceConfiguration.AUDIO_CONFIG_PREF_STRING, StreamSettings.CONTROLLERS_KEY));
    private static final int[] TITLES = {R.string.control_center_picture, R.string.settings_category_connection, R.string.settings_group_sound_input};
    static final List<String> KEYS = new ArrayList<>();
    static {
        for (List<String> rows : ROWS) KEYS.addAll(rows);
    }

    private SettingsEssentials() { }

    static boolean showing(StreamSettings activity) {
        return SECTION.equals(activity.section) && activity.searchQuery.isEmpty();
    }

    /** The place of a row's group in {@link #groups}. */
    static int groupOf(String key) {
        for (int i = 0; i < ROWS.size(); i++) if (ROWS.get(i).contains(key)) return i;
        throw new IllegalArgumentException(key);
    }

    static List<PreferenceCategory> groups(Context context) {
        List<PreferenceCategory> groups = new ArrayList<>();
        for (int i = 0; i < TITLES.length; i++) {
            PreferenceCategory group = new PreferenceCategory(context);
            group.setKey("essentials_" + i);
            group.setTitle(TITLES[i]);
            group.setOrder(i);
            groups.add(group);
        }
        return groups;
    }
}
