package com.limelight.preferences;

import android.content.Context;
import android.content.SharedPreferences;
import android.preference.PreferenceManager;

import com.limelight.R;
import com.limelight.nvstream.jni.NightjarPolicyJni;

import java.util.TimeZone;

/**
 * The word at a stream's start that this network may charge for data. When it is said and whether it names the
 * limit or a lower bitrate is {@code nightjar_policy::metered}'s; "Hide connection warnings" does not hide it.
 */
public final class MeteredNotice {
    private static final String PREFS = "stream_hints";
    private static final String TOLD_AT = "metered_told_at";
    private static final int NONE = 0;
    private static final int NAME_THE_CAP = 2;
    private static final int LOWER_BITRATE = 3;

    private MeteredNotice() {
    }

    /** The notice for a stream that starts now, or null; it counts as told. */
    public static String take(Context context, PreferenceConfiguration config, boolean metered) {
        SharedPreferences hints = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        long now = System.currentTimeMillis();
        int notice = NightjarPolicyJni.meteredNotice(metered,
                config.layers != null && config.layers.network == StreamLayers.Network.MOBILE,
                config.mobileBitrateLimit,
                SettingRules.mobileBitrateShown(context, PreferenceManager.getDefaultSharedPreferences(context)),
                config.layers != null && config.layers.bitrateLowered,
                hints.getLong(TOLD_AT, 0), now, TimeZone.getDefault().getOffset(now));
        if (notice == NONE) return null;
        hints.edit().putLong(TOLD_AT, now).apply();
        String text = context.getString(R.string.conn_metered);
        if (notice == LOWER_BITRATE) {
            return text + " " + context.getString(R.string.conn_metered_bitrate, context.getString(R.string.title_seekbar_bitrate));
        }
        return notice == NAME_THE_CAP
                ? text + " " + context.getString(R.string.conn_metered_cap, context.getString(R.string.title_mobile_bitrate))
                : text;
    }
}
