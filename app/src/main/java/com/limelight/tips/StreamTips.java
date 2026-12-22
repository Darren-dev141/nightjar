package com.limelight.tips;

import android.content.Context;
import android.content.SharedPreferences;
import android.os.Handler;
import android.os.Looper;
import android.preference.PreferenceManager;

import androidx.annotation.VisibleForTesting;

import com.limelight.LimeLog;
import com.limelight.computers.ComputerDatabaseManager;
import com.limelight.computers.HostNames;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.preferences.TipSettings;

import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.RejectedExecutionException;

/**
 * Stream tips between the stream that measures, the book that decides ({@link TipBook}) and the card that shows
 * ({@link TipCard}). Everything with a file runs on one thread of its own, one after the other. Nothing here changes a
 * setting unless the player chose it on the card.
 */
public final class StreamTips {
    private static final ExecutorService WORKER = Executors.newSingleThreadExecutor(task -> {
        Thread thread = new Thread(task, "Stream tips");
        thread.setDaemon(true);
        return thread;
    });
    private static final Handler MAIN = new Handler(Looper.getMainLooper());

    /** What there is to say about a PC: a tip, or a change that was made and can be undone. */
    static final class Shown {
        /** Null for a change that was made. */
        final TipCalls.Tip tip;
        /** The value a change set, and what it replaced; null for a tip. */
        final TipCalls.Arg made;
        final TipSettings.Undo undo;
        final String pcName;
        /** The PC of the last stream, and the mark of its settings when this was found. */
        private final TipBook.LastPc last;
        private final String settings;

        private Shown(TipCalls.Tip tip, TipCalls.Arg made, TipSettings.Undo undo, String pcName, TipBook.LastPc last,
                      String settings) {
            this.tip = tip;
            this.made = made;
            this.undo = undo;
            this.pcName = pcName;
            this.last = last;
            this.settings = settings;
        }

        static Shown tip(TipCalls.Tip tip, String pcName, TipBook.LastPc last, String settings) {
            return new Shown(tip, null, null, pcName, last, settings);
        }

        static Shown made(TipCalls.Arg made, TipSettings.Undo undo, String pcName) {
            return new Shown(null, made, undo, pcName, null, null);
        }

        /** Whether the settings are still those it was found with. */
        private boolean holds(Context context) {
            return tip == null ? TipSettings.stands(context, undo)
                    : tip.missed || settings.equals(TipSettings.here(context, last.uuid).settings);
        }
    }

    enum Taken { DONE, GONE, FAILED }

    /** The last stream of this run ended with an error: the player has something else to think about. */
    private static volatile boolean lastFailed;
    /**
     * Main thread: what a page says when it opens, found before that. Found any later, it would push the games down under
     * a finger that is on its way to Play.
     */
    private static Shown ready;
    /** Held here, as preferences hold their listeners weakly. */
    private static SharedPreferences.OnSharedPreferenceChangeListener setting;

    private StreamTips() { }

    static void run(Runnable task) {
        try {
            WORKER.execute(() -> {
                try {
                    task.run();
                } catch (RuntimeException e) {
                    // On this thread it would end the app over a tip.
                    LimeLog.warning("Stream tips: " + e);
                }
            });
        } catch (RejectedExecutionException e) {
            LimeLog.warning("Stream tips: " + e);
        }
    }

    static void post(Runnable task) {
        MAIN.post(task);
    }

    static long now() {
        return System.currentTimeMillis() / 1000;
    }

    /** Off deletes the measurements at once, however the setting was turned off. Called once, at the app's start. */
    public static void followSetting(Context context) {
        Context app = context.getApplicationContext() == null ? context : context.getApplicationContext();
        // For the first page of this run, if it is quick enough.
        prepare(app, null);
        run(() -> {
            SharedPreferences preferences = PreferenceManager.getDefaultSharedPreferences(app);
            setting = (changed, key) -> {
                // Null: everything was cleared, which is the default again.
                if (TipBook.SETTING.equals(key) && !TipBook.enabled(app)) {
                    run(() -> TipBook.delete(app));
                    post(() -> ready = null);
                }
            };
            preferences.registerOnSharedPreferenceChangeListener(setting);
            if (!TipBook.enabled(app)) TipBook.delete(app);
        });
    }

    /** Whether the stream ended with an error. A stream that starts clears it. */
    public static void failed(boolean failed) {
        lastFailed = failed;
    }

    /** Main thread: what a page that opens now has to say, or null. */
    static Shown ready(Context context) {
        return ready == null || lastFailed || !TipBook.enabled(context) || !ready.holds(context) ? null : ready;
    }

    /** Finds out what the next page that opens has to say. {@code then}, if any, runs on the main thread after it. */
    static void prepare(Context context, Runnable then) {
        run(() -> {
            Shown found = find(context, now());
            post(() -> {
                ready = found;
                if (then != null) then.run();
            });
        });
    }

    interface Work {
        /** False when a setting could not be written. */
        boolean done();
    }

    interface After {
        void done(boolean fine, Shown next);
    }

    /** Main thread: the player's answer. {@code after} hears on the main thread what there is to say then. */
    static void act(Context context, Work work, After after) {
        ready = null;
        run(() -> {
            boolean fine;
            try {
                fine = work.done();
            } catch (RuntimeException e) {
                LimeLog.warning("Stream tips: " + e);
                fine = false;
            }
            boolean went = fine;
            Shown next = find(context, now());
            post(() -> {
                ready = next;
                after.done(went, next);
            });
        });
    }

    /** The tip is on the screen. */
    static void seen(Context context, Shown shown) {
        run(() -> TipBook.show(context, here(context, shown.last), now()));
    }

    /** What can be suggested for the PC of the last stream. */
    private static TipCalls.Here here(Context context, TipBook.LastPc last) {
        TipCalls.Here here = TipSettings.here(context, last.uuid);
        here.codecs = last.codecs;
        here.automaticBitrate = last.automaticBitrate;
        return here;
    }

    /** This thread's work: what there is to say now, or null. Nothing is changed by it, but for a PC that is gone. */
    @VisibleForTesting
    static Shown find(Context context, long nowSeconds) {
        try {
            TipBook.LastPc last = TipBook.lastPc(context);
            if (last == null) return null;
            TipCalls.Here here = here(context, last);
            // A tip goes first: it may be that the change did not help.
            TipCalls.Tip tip = TipBook.peek(context, here, nowSeconds);
            if (tip == null) return made(context, nowSeconds);
            String name = pcName(context, tip.peer);
            if (name != null) return Shown.tip(tip, name, last, here.settings);
            // Only a tip that was shown can be answered.
            if (TipBook.show(context, here, nowSeconds) != null) TipBook.answer(context, tip.id, TipCalls.DISMISS, nowSeconds);
        } catch (RuntimeException e) {
            // The list of PCs could not be read, for one: that says nothing about the PC.
            LimeLog.warning("Stream tips: " + e);
        }
        return null;
    }

    /** The change being checked, until the player closed it, and while the setting still has its value. */
    private static Shown made(Context context, long nowSeconds) {
        org.json.JSONObject replaced = TipBook.replaced(context);
        if (replaced == null || replaced.optBoolean("closed")) return null;
        TipSettings.Undo undo = TipSettings.Undo.of(replaced);
        TipCalls.Change back = TipBook.checking(context, nowSeconds);
        if (undo == null || back == null || !TipSettings.covers(undo, undo.pc, back) || !TipSettings.stands(context, undo)) {
            return null;
        }
        String name = pcName(context, undo.pc);
        return name == null ? null : Shown.made(back.start(), undo, name);
    }

    /** The PC's name as the app shows it, or null when it was removed. */
    private static String pcName(Context context, String uuid) {
        ComputerDetails pc = savedPc(context, uuid);
        if (pc == null) return null;
        pc.alias = HostNames.get(context, uuid);
        return pc.displayName();
    }

    private static ComputerDetails savedPc(Context context, String uuid) {
        ComputerDatabaseManager saved = new ComputerDatabaseManager(context);
        try {
            return saved.getComputerByUUID(uuid);
        } finally {
            saved.close();
        }
    }

    /** The player takes the tip. The setting is written only once the book has the answer. */
    @VisibleForTesting
    static Taken take(Context context, TipCalls.Tip tip, long nowSeconds) {
        if (!TipBook.answer(context, tip.id, TipCalls.ACCEPT, nowSeconds)) return Taken.GONE;
        TipSettings.Undo before = tip.missed ? TipSettings.Undo.of(TipBook.replaced(context)) : null;
        if (TipSettings.covers(before, tip.peer, tip.change) && TipSettings.stands(context, before)) {
            // Back to what stood there: a value that followed the main settings does so again.
            if (!TipSettings.restore(context, before)) return Taken.FAILED;
            TipBook.keepReplaced(context, null);
            return Taken.DONE;
        }
        TipSettings.Undo undo = TipSettings.apply(context, tip.peer, tip.change);
        if (undo == null) {
            TipBook.undo(context, nowSeconds);
            return Taken.FAILED;
        }
        try {
            // There is no way back from the way back.
            TipBook.keepReplaced(context, tip.missed ? null : undo.json());
        } catch (org.json.JSONException e) {
            LimeLog.warning("Stream tips: " + e);
        }
        return Taken.DONE;
    }

    /** The player takes a change back. False when the setting could not be written. */
    @VisibleForTesting
    static boolean undo(Context context, TipSettings.Undo undo, long nowSeconds) {
        if (!TipSettings.restore(context, undo)) return false;
        TipBook.undo(context, nowSeconds);
        TipBook.keepReplaced(context, null);
        return true;
    }
}
