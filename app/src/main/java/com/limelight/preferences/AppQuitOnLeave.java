package com.limelight.preferences;

import android.content.Context;
import android.content.SharedPreferences;

import java.util.HashSet;
import java.util.Set;

/**
 * The games, per PC, whose stream quits them on the PC when the player leaves it. A game is kept
 * under its UUID and its numeric ID: hosts that report UUIDs are matched by UUID, others by ID.
 */
public final class AppQuitOnLeave {
    private static final String PREFERENCES = "AppQuitOnLeave";

    private AppQuitOnLeave() {}

    static Set<String> keys(String appUuid, int appId) {
        Set<String> keys = new HashSet<>();
        if (appUuid != null && !appUuid.isEmpty()) {
            keys.add("uuid:" + appUuid);
            // Since 8.0.2: every switch writes and clears all of these.
            keys.add("both:" + appUuid);
        }
        if (appId > 0) keys.add("id:" + appId);
        return keys;
    }

    static boolean contains(Set<String> stored, String appUuid, int appId) {
        if (stored == null) return false;
        // An ID can be reused for another game on hosts with UUIDs, so a known UUID decides alone.
        if (appUuid != null && !appUuid.isEmpty()) return stored.contains("uuid:" + appUuid);
        return appId > 0 && stored.contains("id:" + appId);
    }

    /**
     * As above for a game of a native library, which has no {@code appUuid}: {@code stableId} is the UUID then. Such a
     * host derives an ID from the game's UUID and cover, so the ID is never another game's and counts by itself. The
     * UUID counts without it, after a new cover changed the ID, only if both were written: up to 8.0.1 the game's page
     * switched off the ID alone and left the UUID behind.
     */
    static boolean contains(Set<String> stored, String appUuid, String stableId, int appId) {
        if (stored == null || appUuid != null && !appUuid.isEmpty() || stableId == null || stableId.isEmpty()
                || contains(stored, null, appId)) {
            return contains(stored, appUuid, appId);
        }
        boolean uuid = false, both = false;
        for (String key : stored) {
            uuid |= key.equalsIgnoreCase("uuid:" + stableId);
            both |= key.equalsIgnoreCase("both:" + stableId);
        }
        return uuid && both;
    }

    static Set<String> with(Set<String> stored, String appUuid, int appId, boolean enabled) {
        Set<String> next = stored == null ? new HashSet<>() : new HashSet<>(stored);
        if (enabled) next.addAll(keys(appUuid, appId));
        else next.removeAll(keys(appUuid, appId));
        return next;
    }

    private static SharedPreferences prefs(Context context) {
        return context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE);
    }

    public static boolean isEnabled(Context context, String pcUuid, String appUuid, int appId) {
        return pcUuid != null && contains(prefs(context).getStringSet(pcUuid, null), appUuid, appId);
    }

    public static boolean isEnabled(Context context, String pcUuid, String appUuid, String stableId, int appId) {
        return pcUuid != null && contains(prefs(context).getStringSet(pcUuid, null), appUuid, stableId, appId);
    }

    /** Writes a native library's choice kept under the ID also under the UUID; see {@link AppStreamSettings#adoptIdOnly}. */
    public static void adoptIdOnly(Context context, String pcUuid, String appUuid, int appId) {
        if (appUuid != null && !appUuid.isEmpty() && isEnabled(context, pcUuid, null, appId)) {
            setEnabled(context, pcUuid, appUuid, appId, true);
        }
    }

    public static void setEnabled(Context context, String pcUuid, String appUuid, int appId, boolean enabled) {
        if (pcUuid == null) return;
        Set<String> next = with(prefs(context).getStringSet(pcUuid, null), appUuid, appId, enabled);
        SharedPreferences.Editor editor = prefs(context).edit();
        if (next.isEmpty()) editor.remove(pcUuid);
        else editor.putStringSet(pcUuid, next);
        editor.apply();
    }

    public static void forget(Context context, String pcUuid) {
        if (pcUuid != null) prefs(context).edit().remove(pcUuid).apply();
    }
}
