package com.limelight.preferences;

import android.content.SharedPreferences;

import com.limelight.nvstream.jni.NightjarPolicyJni;

/**
 * The performance overlay's size as it is stored and used: "auto" or a percentage of its full text size, which
 * {@code R.array.overlay_size_values} lists. In code Automatic is 0.
 */
public final class OverlaySizeChoice {
    public static final String AUTOMATIC = "auto";

    private OverlaySizeChoice() { }

    static int read(SharedPreferences prefs) {
        return percent(prefs.getString(PreferenceConfiguration.OVERLAY_SIZE_PREF_STRING, AUTOMATIC));
    }

    /** A stored value in percent; "auto" and anything that is no size count as Automatic. */
    public static int percent(String value) {
        try {
            return Math.max(0, Integer.parseInt(value));
        } catch (NumberFormatException e) {
            return 0;
        }
    }

    public static void save(SharedPreferences.Editor editor, int percent) {
        editor.putString(PreferenceConfiguration.OVERLAY_SIZE_PREF_STRING, percent == 0 ? AUTOMATIC : Integer.toString(percent));
    }

    /** Text that is {@code sp} high at 100%, at this size: {@code nightjar_policy::overlay::text_sp}. */
    public static float textSp(float sp, int percent) {
        return NightjarPolicyJni.overlayTextSp(sp, percent);
    }
}
