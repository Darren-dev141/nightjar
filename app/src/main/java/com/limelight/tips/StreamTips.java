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

    /** A tip for the player, with its PC's name. */
    static final class Shown {
        final TipCalls.Tip tip;
        final String pcName;

        Shown(TipCalls.Tip tip, String pcName) {
            this.tip = tip;
            this.pcName = pcName;
        }
    }

    /** A change that was made. {@code undo} is null for a way back, which there is no way back from. */
    static final class Done {
        final TipCalls.Arg value;
        final String pcName;
        final TipSettings.Undo undo;

        Done(TipCalls.Arg value, String pcName, TipSettings.Undo undo) {
            this.value = value;
            this.pcName = pcName;
            this.undo = undo;
        }
    }

    enum Taken { DONE, GONE, FAILED }

    /** The last stream of this run ended with an error: the player has something else to think about. */
    private static volatile boolean lastFailed;
    /** Main thread: what the card says after a change, until it is closed, undone or the next stream starts. */
    private static Done done;
    /** Main thread: told when a stream was added, which can be after Home came back. */
    private static Runnable listener;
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
        run(() -> {
            SharedPreferences preferences = PreferenceManager.getDefaultSharedPreferences(app);
            setting = (changed, key) -> {
                // Null: everything was cleared, which is the default again.
                if (TipBook.SETTING.equals(key) && !TipBook.enabled(app)) run(() -> TipBook.delete(app));
            };
            preferences.registerOnSharedPreferenceChangeListener(setting);
            if (!TipBook.enabled(app)) TipBook.delete(app);
        });
    }

    /** Main thread: a stream starts. */
    public static void started() {
        done = null;
    }

    /** A stream ended, with an error or without. */
    public static void ended(boolean failed) {
        lastFailed = failed;
        // Home may be in front already: a stream stops after the screen under it came back.
        added();
    }

    /** Main thread. */
    static void listen(Runnable whenAdded) {
        listener = whenAdded;
    }

    /** Main thread. */
    static void unlisten(Runnable whenAdded) {
        if (listener == whenAdded) listener = null;
    }

    static void added() {
        post(() -> {
            if (listener != null) listener.run();
        });
    }

    static boolean quiet(Context context) {
        return lastFailed || !TipBook.enabled(context);
    }

    static Done done() {
        return done;
    }

    static void setDone(Done now) {
        done = now;
    }

    /** This thread's work: the tip to show now, or null. */
    static Shown load(Context context, long nowSeconds) {
        TipBook.LastPc last = TipBook.lastPc(context);
        if (last == null) return null;
        TipCalls.Here here = TipSettings.here(context, last.uuid);
        here.codecs = last.codecs;
        here.automaticBitrate = last.automaticBitrate;
        TipCalls.Tip tip = TipBook.show(context, here, nowSeconds);
        if (tip == null) return null;
        ComputerDetails pc;
        try {
            pc = savedPc(context, tip.peer);
        } catch (RuntimeException e) {
            // The list could not be read: that says nothing about the PC.
            LimeLog.warning("Stream tips: the saved PCs could not be read: " + e);
            return null;
        }
        if (pc == null) {
            TipBook.answer(context, tip.id, TipCalls.NEVER, nowSeconds);
            return null;
        }
        pc.alias = HostNames.get(context, tip.peer);
        return new Shown(tip, pc.displayName());
    }

    private static ComputerDetails savedPc(Context context, String uuid) {
        ComputerDatabaseManager saved = new ComputerDatabaseManager(context);
        try {
            return saved.getComputerByUUID(uuid);
        } finally {
            saved.close();
        }
    }

    /** The outcome of {@link #take}. */
    static final class Result {
        final Taken taken;
        final TipSettings.Undo undo;

        Result(Taken taken, TipSettings.Undo undo) {
            this.taken = taken;
            this.undo = undo;
        }
    }

    /** The player takes the tip. The setting is written only once the book has the answer. */
    @VisibleForTesting
    static Result take(Context context, TipCalls.Tip tip, long nowSeconds) {
        if (!TipBook.answer(context, tip.id, TipCalls.ACCEPT, nowSeconds)) return new Result(Taken.GONE, null);
        TipSettings.Undo before = tip.missed ? TipSettings.Undo.of(TipBook.replaced(context)) : null;
        if (TipSettings.covers(before, tip.peer, tip.change) && TipSettings.stands(context, before)) {
            // Back to what stood there: a value that followed the main settings does so again.
            if (!TipSettings.restore(context, before)) return new Result(Taken.FAILED, null);
            TipBook.keepReplaced(context, null);
            return new Result(Taken.DONE, null);
        }
        TipSettings.Undo undo = TipSettings.apply(context, tip.peer, tip.change);
        if (undo == null) {
            TipBook.undo(context, nowSeconds);
            return new Result(Taken.FAILED, null);
        }
        try {
            TipBook.keepReplaced(context, tip.missed ? null : undo.json());
        } catch (org.json.JSONException e) {
            LimeLog.warning("Stream tips: " + e);
        }
        return new Result(Taken.DONE, tip.missed ? null : undo);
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
