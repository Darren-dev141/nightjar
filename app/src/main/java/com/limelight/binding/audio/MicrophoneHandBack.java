/**
 * Settings' "Give back the microphone permission": for Bluetooth LE Audio earbuds while Microphone forwarding is off
 * (nightjar#441).
 *
 * <p>Measured on a Pixel 9 Pro XL: with forwarding off and nothing recording, Android still opened the earbuds'
 * microphone channel for a stream's sound, as for a game with voice chat, and lowered all sound to 32 kHz for it. It did
 * so only while the app held the permission; without it the sound stayed at 48 kHz, as low in delay.
 *
 * <p>Only the person's press gives it back. Android takes it from an app in the background, about a minute after its
 * screens closed, ends the process with it, and the call can't be undone: so the press closes the screens itself, and
 * there is none while a stream, Workstation or Microphone only runs.
 */
package com.limelight.binding.audio;

import android.Manifest;
import android.app.Activity;
import android.app.ActivityManager;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.media.AudioManager;
import android.os.Build;
import android.preference.PreferenceManager;

import com.limelight.LimeLog;
import com.limelight.binding.video.DecoderBenchmark;
import com.limelight.mic.MicOnlyService;
import com.limelight.preferences.PreferenceConfiguration;
import com.limelight.workstation.WorkSessionController;

public final class MicrophoneHandBack {
    /** Answered by the screen's next resume, which reads the permission again. */
    private static final int REQUEST = 0x4D42;
    private static final String PREFS = "microphone_hand_back";
    private static final String PRESSED = "pressed";
    /** Android's question is in front, so forwarding stays on until the answer. */
    private static boolean asking;

    private MicrophoneHandBack() { }

    /** Whether Settings shows the row. */
    public static boolean offered(Context context) {
        if (!canGiveBack(context)) return false;
        AudioManager audio = (AudioManager) context.getSystemService(Context.AUDIO_SERVICE);
        return audio != null && MicRoute.leHeadsetConnected(audio);
    }

    private static boolean canGiveBack(Context context) {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !forwarding(context) && granted(context)
                && !DecoderBenchmark.isStreamActive() && !MicOnlyService.isRunning() && !WorkSessionController.isAnyLive();
    }

    /** Gives the permission back and closes Nightjar; false, with nothing done, when something started since the row was drawn. */
    public static boolean press(Context context) {
        // canGiveBack asks for the version too; lint only sees it here, in front of the call.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || !canGiveBack(context)) return false;
        LimeLog.info("Microphone: the permission goes back to Android");
        try {
            context.revokeSelfPermissionOnKill(Manifest.permission.RECORD_AUDIO);
        } catch (RuntimeException e) {
            LimeLog.warning("Microphone: the permission stays: " + e);
            return false;
        }
        prefs(context).edit().putBoolean(PRESSED, true).apply();
        ActivityManager screens = (ActivityManager) context.getSystemService(Context.ACTIVITY_SERVICE);
        for (ActivityManager.AppTask task : screens.getAppTasks()) task.finishAndRemoveTask();
        return true;
    }

    /**
     * A screen of the app is in front. When forwarding was turned on before Android had taken the permission, nobody
     * refused the microphone: ask for it again, once. Workstation and Microphone only ask by themselves. Once the
     * permission is gone the press is forgotten, so one withdrawn in Android's settings later is not asked for.
     */
    public static void resumed(Activity activity) {
        asking = false;
        if (granted(activity) || !prefs(activity).getBoolean(PRESSED, false)) return;
        prefs(activity).edit().remove(PRESSED).apply();
        if (!forwarding(activity)) return;
        asking = true;
        activity.requestPermissions(new String[] {Manifest.permission.RECORD_AUDIO}, REQUEST);
    }

    /** Whether {@link #resumed} has just asked: the missing permission is no refusal yet. */
    public static boolean isAsking() {
        return asking;
    }

    private static SharedPreferences prefs(Context context) {
        return context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    private static boolean forwarding(Context context) {
        return PreferenceManager.getDefaultSharedPreferences(context)
                .getBoolean(PreferenceConfiguration.ENABLE_MIC_PREF_STRING, false);
    }

    private static boolean granted(Context context) {
        return context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED;
    }
}
