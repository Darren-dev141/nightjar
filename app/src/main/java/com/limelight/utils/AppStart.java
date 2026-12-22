package com.limelight.utils;

import android.app.Activity;
import android.app.Application;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.Process;
import android.os.SystemClock;
import android.view.View;
import android.view.ViewTreeObserver;

import androidx.annotation.VisibleForTesting;

import com.limelight.LimeLog;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * The app's start: how long it took, for a problem report ("Start: ..."), and work that waits until the first screen is usable,
 * so it doesn't take a slow device's few cores from it. Use it from the main thread.
 */
public final class AppStart {
    /** A process this much older than its first screen was there already, for a widget or a service: nobody waited for it. */
    private static final long STARTED_FOR_A_SCREEN_MS = 5_000;
    /** The waiting work starts this long after Home is usable, and at the latest this long after the first frame. */
    static final long AFTER_USABLE_MS = 1_000, AFTER_FRAME_MS = 4_000;

    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static final List<Runnable> WAITING = new ArrayList<>();
    private static final Runnable RUN_WAITING = AppStart::runWaiting;

    private static long attachedAt, openedAt, frameAt;
    private static boolean installed, usable, left, ran, menuOpened;

    private AppStart() { }

    /** The process has its application: what came before is Android's part. */
    public static void attached() {
        attachedAt = SystemClock.elapsedRealtime();
    }

    public static void install(Application application) {
        installed = true;
        application.registerActivityLifecycleCallbacks(new Application.ActivityLifecycleCallbacks() {
            @Override public void onActivityCreated(Activity activity, Bundle state) {
                if (openedAt == 0) openedAt = SystemClock.elapsedRealtime();
            }
            @Override public void onActivityResumed(Activity activity) {
                // A screen that only passes the start on never draws: then the next one is the first.
                if (frameAt == 0) afterNextFrame(activity, () -> firstFrame(activity));
            }
            // Another screen, such as the PIN's, came between the start and Home: the time after it is the player's.
            @Override public void onActivityPaused(Activity activity) { left = true; }
            @Override public void onActivityStarted(Activity activity) { }
            @Override public void onActivityStopped(Activity activity) { }
            @Override public void onActivitySaveInstanceState(Activity activity, Bundle state) { }
            @Override public void onActivityDestroyed(Activity activity) { }
        });
    }

    private static void afterNextFrame(Activity activity, Runnable then) {
        afterNextFrame(activity.getWindow().getDecorView(), then);
    }

    private static void afterNextFrame(View view, Runnable then) {
        view.getViewTreeObserver().addOnPreDrawListener(new ViewTreeObserver.OnPreDrawListener() {
            @Override public boolean onPreDraw() {
                view.getViewTreeObserver().removeOnPreDrawListener(this);
                // The frame is drawn in this same message: the next one runs right after it.
                MAIN.postAtFrontOfQueue(then);
                return true;
            }
        });
        view.invalidate();
    }

    private static void firstFrame(Activity activity) {
        if (frameAt != 0) return;
        frameAt = SystemClock.elapsedRealtime();
        LimeLog.info("Start: Android " + Build.VERSION.RELEASE + ", " + Runtime.getRuntime().availableProcessors() + " cores, "
                + Runtime.getRuntime().maxMemory() / (1024 * 1024) + " MB heap");
        LimeLog.info(frameLine(Process.getStartElapsedRealtime(), attachedAt, openedAt, frameAt)
                + " (" + activity.getClass().getSimpleName() + ")");
        MAIN.postDelayed(RUN_WAITING, AFTER_FRAME_MS);
    }

    /** Home shows its games, or says why there are none, and takes keys. Only the first time in a process counts. */
    public static void homeUsable(Activity activity, int games) {
        if (!installed || usable || left) return;
        usable = true;
        afterNextFrame(activity, () -> {
            LimeLog.info(usableLine(Process.getStartElapsedRealtime(), openedAt, SystemClock.elapsedRealtime(), games));
            activity.reportFullyDrawn();
            if (ran) return;
            MAIN.removeCallbacks(RUN_WAITING);
            MAIN.postDelayed(RUN_WAITING, AFTER_USABLE_MS);
        });
    }

    /** The Control Center just opened over a stream; {@code since} is when it was asked for ({@link SystemClock#elapsedRealtime}). */
    public static void controlCenterOpened(View panel, long since) {
        if (!installed || menuOpened) return;
        menuOpened = true;
        afterNextFrame(panel, () -> LimeLog.info("Start: first Control Center "
                + (SystemClock.elapsedRealtime() - since) + " ms"));
    }

    /** Runs {@code work} on the main thread once the first screen is usable, or now when it has been for a while. */
    public static void whenUsable(Runnable work) {
        if (!installed || ran) work.run();
        else WAITING.add(work);
    }

    private static void runWaiting() {
        ran = true;
        List<Runnable> work = new ArrayList<>(WAITING);
        WAITING.clear();
        for (Runnable each : work) each.run();
    }

    private static boolean startedForAScreen(long process, long opened) {
        return opened - process <= STARTED_FOR_A_SCREEN_MS;
    }

    /** All times are {@link SystemClock#elapsedRealtime}. */
    static String frameLine(long process, long attached, long opened, long frame) {
        return startedForAScreen(process, opened)
                ? String.format(Locale.ROOT, "Start: process %d ms, first screen %d ms, first frame %d ms",
                        attached - process, opened - process, frame - process)
                : String.format(Locale.ROOT, "Start: process was there, first frame %d ms", frame - opened);
    }

    static String usableLine(long process, long opened, long now, int games) {
        return String.format(Locale.ROOT, "Start: usable Home %d ms, %d games",
                now - (startedForAScreen(process, opened) ? process : opened), games);
    }

    @VisibleForTesting
    static void resetForTests() {
        MAIN.removeCallbacks(RUN_WAITING);
        WAITING.clear();
        attachedAt = openedAt = frameAt = 0;
        installed = usable = left = ran = menuOpened = false;
    }
}
