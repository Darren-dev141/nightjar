package com.limelight;

import android.app.Activity;
import android.app.Application;
import android.app.KeyguardManager;
import android.content.Context;
import android.content.SharedPreferences;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.widget.Toast;

import com.limelight.ui.StreamMenuSuspendSection;
import com.limelight.ui.StreamMessages;

import java.lang.ref.WeakReference;

/**
 * Why the PC did not pause the game as this device went to sleep. Nobody looks at the screen then, and the stream, or all
 * of Nightjar, can be gone by the time somebody does: the reason is kept, and said once on the first screen of Nightjar
 * that is in front and unlocked, whichever that is.
 */
final class NotPausedForSleep {
    private static final String FILE = "not_paused_for_sleep";
    private static final String REASON = "reason";
    private static final String ANTI_CHEAT = "anti_cheat";
    private static final String AT = "at";
    /** Later nobody connects it with that evening's game. */
    static final long KEPT_MS = 24 * 60 * 60 * 1000L;
    /** How often a screen that is in front looks whether the device is awake and unlocked. */
    static final long LOOK_MS = 500;

    private static final Handler main = new Handler(Looper.getMainLooper());
    private static final Runnable look = NotPausedForSleep::sayWhenSeen;
    // The screen of Nightjar in front. UI thread.
    private static WeakReference<Activity> front = new WeakReference<>(null);

    private NotPausedForSleep() { }

    static void install(Application application) {
        application.registerActivityLifecycleCallbacks(new Application.ActivityLifecycleCallbacks() {
            @Override public void onActivityCreated(Activity activity, Bundle state) { }
            @Override public void onActivityStarted(Activity activity) { }
            @Override public void onActivityResumed(Activity activity) {
                front = new WeakReference<>(activity);
                sayWhenSeen();
            }
            @Override public void onActivityPaused(Activity activity) {
                if (front.get() == activity) front.clear();
            }
            @Override public void onActivityStopped(Activity activity) { }
            @Override public void onActivitySaveInstanceState(Activity activity, Bundle state) { }
            @Override public void onActivityDestroyed(Activity activity) { }
        });
    }

    /** The PC refused with {@code reason}, for the anti-cheat it names (empty for none). Any thread. */
    static void keep(Context context, String reason, String antiCheat) {
        // Nothing ran that the PC could pause (the Desktop, a game that just ended): nothing kept running either.
        if (StreamMenuSuspendSection.refusedForNothing(reason)) return;
        saved(context).edit().putString(REASON, reason).putString(ANTI_CHEAT, antiCheat)
                .putLong(AT, System.currentTimeMillis()).apply();
        // The answer can come after the device woke up again.
        main.post(look);
    }

    private static SharedPreferences saved(Context context) {
        return context.getApplicationContext().getSharedPreferences(FILE, Context.MODE_PRIVATE);
    }

    private static void sayWhenSeen() {
        main.removeCallbacks(look);
        Activity activity = front.get();
        if (activity == null || activity.isFinishing() || DualScreen.isSecond(activity.getIntent())) return;
        SharedPreferences saved = saved(activity);
        String reason = saved.getString(REASON, null);
        if (reason == null) return;
        if (!seen(activity)) {
            main.postDelayed(look, LOOK_MS);
            return;
        }
        String antiCheat = saved.getString(ANTI_CHEAT, "");
        long age = System.currentTimeMillis() - saved.getLong(AT, 0);
        saved.edit().clear().apply();
        if (age < 0 || age > KEPT_MS) return;
        String text = activity.getString(R.string.quick_suspend_not_paused_for_sleep) + " "
                + StreamMenuSuspendSection.refusal(activity, reason, antiCheat);
        // A stream that connects again now may do so on a new screen, which takes its messages along.
        StreamMessages stream = activity instanceof Game && ((Game) activity).connected ? StreamMessages.activeFor(activity) : null;
        if (stream != null) stream.alertForce(text, Toast.LENGTH_LONG);
        else Toast.makeText(activity.getApplicationContext(), text, Toast.LENGTH_LONG).show();
    }

    /** A screen can be in front behind the lock screen, or while the display is still off. */
    private static boolean seen(Activity activity) {
        PowerManager power = (PowerManager) activity.getSystemService(Context.POWER_SERVICE);
        KeyguardManager keyguard = (KeyguardManager) activity.getSystemService(Context.KEYGUARD_SERVICE);
        return (power == null || power.isInteractive()) && (keyguard == null || !keyguard.isKeyguardLocked());
    }
}
