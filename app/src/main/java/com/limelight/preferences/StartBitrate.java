package com.limelight.preferences;

import android.content.Context;
import android.preference.PreferenceManager;

import com.limelight.nvstream.http.NvApp;

/**
 * Keeps a bitrate the player set during a stream for the next ones, where this stream's came from: the own bitrate of its
 * game, of its PC or of the profile in use, else the main settings; but never below a layer that chose PyroWave or left it
 * ({@link StreamLayers.Result#bitrateLayer}). As desktop's {@code config::keep_start_bitrate}.
 */
public final class StartBitrate {
    private StartBitrate() {}

    /**
     * Whether a start with the settings {@code next} takes a kept bitrate as it is: no limit for mobile data lowers it, and
     * the settings are not about another codec's bitrate.
     */
    public static boolean keepable(PreferenceConfiguration next, boolean pyroWave) {
        if (next.layers == null) return false;
        boolean limited = next.layers.network == StreamLayers.Network.MOBILE && next.mobileBitrateLimit > 0;
        return !limited && pyroWave == (next.videoFormat == PreferenceConfiguration.FormatOption.FORCE_PYROWAVE);
    }

    /** {@code next}: the settings the next start of {@code app} on this PC would use. */
    public static void keep(Context context, PreferenceConfiguration next, String pcUuid, NvApp app, int kbps) {
        switch (next.layers.bitrateLayer) {
            case GAME:
                AppStreamSettings.saveBitrate(context, pcUuid, app, kbps);
                break;
            case PC:
                HostStreamProfile pc = HostStreamProfile.load(context, pcUuid);
                if (pc == null) break;
                pc.bitrate = kbps;
                pc.save(context, pcUuid);
                break;
            case PROFILE:
                String id = next.layers.profileId;
                HostStreamProfile profile = HostStreamProfile.deserializeLenient(StreamProfiles.load(context).rawValues(id));
                profile.bitrate = kbps;
                StreamProfiles.saveValues(context, id, profile);
                break;
            default:
                PreferenceManager.getDefaultSharedPreferences(context).edit()
                        .putInt(PreferenceConfiguration.BITRATE_PREF_STRING, kbps)
                        .putBoolean(PreferenceConfiguration.BITRATE_USER_SET_PREF_STRING, true).apply();
        }
    }
}
