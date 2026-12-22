/**
 * Hands Android's microphone permission back while nothing here uses it and Bluetooth LE Audio plays the sound
 * (nightjar#441).
 *
 * <p>Measured on a Pixel 9 Pro XL: with Microphone forwarding off and nothing recording, Android still opened the
 * earbuds' microphone channel for a stream's sound, as for a game with voice chat, and lowered all sound to 32 kHz for
 * it. It did so only while the app held the permission; without it the sound stayed at 48 kHz, as low in delay. So with
 * forwarding off the app does not keep it. Turning forwarding on, Microphone only and Workstation ask for it again.
 */
package com.limelight.binding.audio;

import android.Manifest;
import android.content.Context;
import android.content.pm.PackageManager;
import android.media.AudioManager;
import android.os.Build;
import android.preference.PreferenceManager;

import com.limelight.LimeLog;
import com.limelight.binding.video.DecoderBenchmark;
import com.limelight.mic.MicOnlyService;
import com.limelight.preferences.PreferenceConfiguration;

public final class MicrophoneHandBack {
    private MicrophoneHandBack() { }

    /**
     * The app's last screen was left. Android takes the permission once the app has been in the background for a while,
     * and ends the process with it, so never with a stream or Microphone only running.
     */
    public static void whenLeft(Context app) {
        if (DecoderBenchmark.isStreamActive() || MicOnlyService.isRunning()) return;
        AudioManager audio = (AudioManager) app.getSystemService(Context.AUDIO_SERVICE);
        if (audio != null && MicRoute.leAudioOutput(audio)) whenUnused(app);
    }

    static void whenUnused(Context app) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU
                || PreferenceManager.getDefaultSharedPreferences(app)
                        .getBoolean(PreferenceConfiguration.ENABLE_MIC_PREF_STRING, false)
                || app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            return;
        }
        LimeLog.info("Microphone: forwarding is off and LE Audio is connected; handing the permission back");
        try {
            app.revokeSelfPermissionOnKill(Manifest.permission.RECORD_AUDIO);
        } catch (RuntimeException e) {
            LimeLog.warning("Microphone: the permission stays: " + e);
        }
    }
}
