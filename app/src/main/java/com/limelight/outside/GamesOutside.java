/**
 * Games outside the app: in the device's search ({@link GameSearchProvider}), under the app's icon
 * ({@link IconGames}) and in the TV's Continue playing channel. One switch of the player's, without effect while a
 * PIN lock is on. This keeps what the system holds in step with both.
 */
package com.limelight.outside;

import android.app.Activity;
import android.app.Application;
import android.content.Context;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.preference.PreferenceManager;

import com.limelight.LimeLog;
import com.limelight.console.KnownGames;
import com.limelight.pin.PinGate;
import com.limelight.utils.ContinueChannel;

import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

public final class GamesOutside {
    public static final String PREF = "checkbox_games_outside";
    /** After the start's own work; only entries from before an update or a restore can be out of date then. */
    private static final long START_DELAY_MS = 8_000;

    private static final ExecutorService worker = Executors.newSingleThreadExecutor(task -> {
        Thread thread = new Thread(task, "games-outside");
        thread.setPriority(Thread.MIN_PRIORITY);
        thread.setDaemon(true);
        return thread;
    });

    private GamesOutside() {
    }

    /** Whether names of games may show outside the app now. */
    public static boolean allowed(Context context) {
        return OutsideRules.allowed(
                PreferenceManager.getDefaultSharedPreferences(context).getBoolean(PREF, false),
                PinGate.lockOn(context));
    }

    /**
     * Follows the app's screens: whoever looks at the home screen has left the app, so what changed in it (the
     * switch, the PIN lock, a hidden game, a removed PC, a stream) is carried out then.
     */
    public static void install(Application app) {
        new Handler(Looper.getMainLooper()).postDelayed(() -> syncSoon(app), START_DELAY_MS);
        app.registerActivityLifecycleCallbacks(new Application.ActivityLifecycleCallbacks() {
            private int started;

            @Override public void onActivityStarted(Activity activity) {
                started++;
            }

            @Override public void onActivityStopped(Activity activity) {
                started = Math.max(0, started - 1);
                if (started == 0 && !activity.isChangingConfigurations()) syncSoon(app);
            }

            @Override public void onActivityCreated(Activity activity, Bundle state) { }
            @Override public void onActivityResumed(Activity activity) { }
            @Override public void onActivityPaused(Activity activity) { }
            @Override public void onActivitySaveInstanceState(Activity activity, Bundle state) { }
            @Override public void onActivityDestroyed(Activity activity) { }
        });
    }

    /** Brings the entries up to date in the background. */
    public static void syncSoon(Context context) {
        Context app = context.getApplicationContext();
        worker.execute(() -> sync(app));
    }

    /** The player turned the switch: on a TV the system then asks whether the new channel may show. */
    public static void switched(Activity activity) {
        Context app = activity.getApplicationContext();
        worker.execute(() -> {
            sync(app);
            Long channel = allowed(app) ? channelOf(app) : null;
            if (channel == null) return;
            activity.runOnUiThread(() -> {
                if (!activity.isFinishing() && !activity.isDestroyed()) ContinueChannel.ask(activity, channel);
            });
        });
    }

    private static Long channelOf(Context app) {
        try {
            return ContinueChannel.id(app);
        } catch (RuntimeException e) {
            LimeLog.info("Continue playing: no channels here: " + e.getClass().getSimpleName());
            return null;
        }
    }

    /** Reads files and calls the system: not on the main thread. */
    static void sync(Context context) {
        try {
            GameSearchProvider.forget();
            boolean locked = PinGate.lockOn(context);
            List<KnownGames.Game> icon = null;
            List<KnownGames.Game> channel = null;
            if (allowed(context)) {
                KnownGames known = KnownGames.read(context);
                icon = OutsideRules.lastPlayed(known, OutsideRules.Place.ICON);
                channel = OutsideRules.lastPlayed(known, OutsideRules.Place.CHANNEL);
            }
            IconGames.show(context, icon);
            ContinueChannel.show(context, channel);
            if (locked) ContinueChannel.removeAllGames(context);
        } catch (RuntimeException e) {
            // A convenience: the system's services failing must not hurt the app.
            LimeLog.warning("Games outside the app: " + e.getClass().getSimpleName());
        }
    }
}
