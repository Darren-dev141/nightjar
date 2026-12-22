package com.limelight.computers;

import android.content.Context;
import android.preference.PreferenceManager;

import com.limelight.R;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.jni.NightjarPolicyJni;
import com.limelight.preferences.PreferenceConfiguration;

/**
 * Playing a PC from outside its home network, in the player's words: whether the PC is set up for it, and what to do
 * when it cannot be reached from the network this device is on. nightjar-policy's away.rs decides both, for desktop
 * Nightjar too.
 */
public final class Away {
    /** No advice: at home, or nothing better to say than that the PC is offline. */
    public static final int NONE = -1;

    private Away() {
    }

    private static boolean onHere(Context context) {
        return PreferenceManager.getDefaultSharedPreferences(context)
                .getBoolean(PreferenceConfiguration.INTERNET_PLAY_PREF_STRING, true);
    }

    /** The advice ({@link ComputerDetails#awayAdvice}) for a PC as last polled. Reads the network interfaces. */
    static int advice(Context context, ComputerDetails computer, boolean ownWay) {
        // A pinned address is the only one tried, wherever this device is.
        if (computer.state != ComputerDetails.State.OFFLINE || computer.serverCert == null
                || computer.pinnedAddress != null || computer.anotherCertificate) {
            return NONE;
        }
        return NightjarPolicyJni.awayAdvice(AwayWake.isAway(context, computer), ownWay, onHere(context),
                computer.caps.internetPlayVersion(), computer.internetKey, computer.unreachable);
    }

    /** What to do about the unreachable {@code computer}, or {@code otherwise} without advice. */
    public static int adviceText(ComputerDetails computer, int otherwise) {
        if (computer == null || computer.state != ComputerDetails.State.OFFLINE) return otherwise;
        switch (computer.awayAdvice) {
            case 0: return R.string.away_set_up_at_home;
            case 1: return R.string.away_check_vpn;
            case 2: return R.string.away_turn_on_here;
            case 3: return R.string.away_pc_silent;
            case 4: return R.string.away_network_blocks;
            default: return otherwise;
        }
    }
}
