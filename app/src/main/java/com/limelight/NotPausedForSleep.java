package com.limelight;

import android.app.Activity;
import android.app.Application;
import android.app.KeyguardManager;
import android.content.Context;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.util.AtomicFile;
import android.widget.Toast;

import com.limelight.ui.StreamMenuSuspendSection;
import com.limelight.ui.StreamMessages;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.lang.ref.WeakReference;
import java.nio.charset.StandardCharsets;

/**
 * The PC did not pause the game as this device went to sleep. Nobody looks at the screen then, and the stream, or all of
 * Nightjar, can be gone by the time somebody does: it is kept, and said once on the first screen of Nightjar that is in
 * front and unlocked, whichever that is. In one short line, which names an anti-cheat: a toast shows no more than two.
 * It is kept in a file read each time: a side of a split screen is a process of its own, which can be gone by then, and
 * what it wrote to shared preferences another process that had read them before would not see.
 */
final class NotPausedForSleep {
    private static final String FILE = "not_paused_for_sleep";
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
        // Nothing ran that the PC could pause (the Desktop, a game that just ended): nobody misses the pause.
        if (StreamMenuSuspendSection.refusedForNothing(reason)) return;
        write(context, antiCheat, System.currentTimeMillis());
        // The answer can come after the device woke up again.
        main.post(look);
    }

    /** Written before this returns: the process of a side that ends is killed. */
    static void write(Context context, String antiCheat, long at) {
        AtomicFile file = saved(context);
        FileOutputStream out = null;
        try {
            out = file.startWrite();
            out.write((at + "\n" + antiCheat).getBytes(StandardCharsets.UTF_8));
            file.finishWrite(out);
        } catch (IOException e) {
            if (out != null) file.failWrite(out);
            LimeLog.warning("The refused pause could not be kept: " + e);
        }
    }

    private static AtomicFile saved(Context context) {
        return new AtomicFile(new File(context.getApplicationContext().getFilesDir(), FILE));
    }

    private static void sayWhenSeen() {
        main.removeCallbacks(look);
        Activity activity = front.get();
        if (activity == null || activity.isFinishing() || DualScreen.isSecond(activity.getIntent())) return;
        AtomicFile saved = saved(activity);
        String[] kept;
        try {
            kept = new String(saved.readFully(), StandardCharsets.UTF_8).split("\n", 2);
        } catch (IOException e) {
            return; // Nothing is kept.
        }
        if (!seen(activity)) {
            main.postDelayed(look, LOOK_MS);
            return;
        }
        saved.delete();
        if (kept.length != 2 || !kept[0].matches("[0-9]{1,18}")) return;
        long age = System.currentTimeMillis() - Long.parseLong(kept[0]);
        if (age < 0 || age > KEPT_MS) return;
        String antiCheat = kept[1];
        String text = antiCheat.isEmpty() ? activity.getString(R.string.quick_suspend_not_paused_for_sleep)
                : activity.getString(R.string.quick_suspend_not_paused_for_sleep_named, antiCheat);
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
