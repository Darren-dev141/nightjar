package com.limelight.preferences;

import android.content.SharedPreferences;

/**
 * Frame pacing choices: Ultra low latency, Low latency, Balanced, Balanced with FPS limit, or
 * Smoothest video, stored directly under {@code frame_pacing}.
 */
final class FramePacingChoice {
    /**
     * Every picture goes to the screen at once and none waits for a turn of its own. The stream runs it as
     * {@link #LATENCY} with {@link PreferenceConfiguration#ultraLowLatency} set. A version before 8.1.3
     * reads the value as Low latency.
     */
    static final String ULTRA = "ultra";
    static final String LATENCY = "latency";
    static final String BALANCED = "balanced";
    static final String CAP_FPS = "cap-fps";
    static final String SMOOTHNESS = "smoothness";
    /** The values of {@code frame_pacing_choice_values}, in the order of the picker. */
    static final String[] VALUES = {ULTRA, LATENCY, BALANCED, CAP_FPS, SMOOTHNESS};

    private FramePacingChoice() { }

    /** Normalizes a stored pacing value to one of {@link #VALUES}. */
    static String of(String pacing) {
        for (String known : HostStreamProfile.PACING_VALUES) {
            if (known.equals(pacing)) return pacing;
        }
        // PreferenceConfiguration.framePacingValue reads anything else as Low latency.
        return LATENCY;
    }

    /** The stored choice. */
    static String read(SharedPreferences prefs) {
        return of(prefs.getString(PreferenceConfiguration.FRAME_PACING_PREF_STRING, PreferenceConfiguration.DEFAULT_FRAME_PACING));
    }

    /** The choice a stream's configuration runs, after VRR and every layer. */
    static String of(PreferenceConfiguration config) {
        switch (config.framePacing) {
            case PreferenceConfiguration.FRAME_PACING_BALANCED:
                return BALANCED;
            case PreferenceConfiguration.FRAME_PACING_CAP_FPS:
                return CAP_FPS;
            case PreferenceConfiguration.FRAME_PACING_MAX_SMOOTHNESS:
                return SMOOTHNESS;
            default:
                return config.ultraLowLatency ? ULTRA : LATENCY;
        }
    }

    /** Whether a stored value is Ultra low latency. */
    static boolean isUltra(String pacing) {
        return ULTRA.equals(pacing);
    }

    /** Whether {@code value} is one of {@link #VALUES}. */
    static boolean known(String value) {
        return index(value) >= 0;
    }

    /** The position of {@code value} in {@link #VALUES}, or -1. */
    static int index(String value) {
        for (int i = 0; i < VALUES.length; i++) {
            if (VALUES[i].equals(value)) return i;
        }
        return -1;
    }

    /** Writes a choice of {@link #VALUES}; anything else writes nothing. */
    static void save(SharedPreferences.Editor editor, String choice) {
        if (!known(choice)) return;
        editor.putString(PreferenceConfiguration.FRAME_PACING_PREF_STRING, choice);
    }

    /** Puts the choice on a PC, game or profile layer, or follows the layers below when null. */
    static void save(HostStreamProfile own, String choice) {
        own.pacing = (choice == null || !known(choice)) ? null : choice;
    }
}
