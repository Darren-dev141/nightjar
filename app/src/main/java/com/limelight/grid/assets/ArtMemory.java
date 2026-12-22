package com.limelight.grid.assets;

import android.app.Activity;
import android.app.ActivityManager;
import android.app.Application;
import android.content.ComponentCallbacks2;
import android.content.Context;
import android.content.res.Configuration;
import android.os.Build;
import android.os.Bundle;

import androidx.annotation.VisibleForTesting;

import java.util.ArrayList;
import java.util.EnumMap;
import java.util.List;
import java.util.Map;

/**
 * How much decoded artwork the app keeps on this device, and when it lets go of it: under memory pressure, in the background and
 * when a stream starts. A TV box with 2 GB gets a small share, a phone with room keeps enough to scroll back without decoding.
 */
public final class ArtMemory {
    /** What a cache holds: a library's covers, the wide pictures of the stage, looked-up covers, the PC tiles' covers. */
    public enum Kind { COVERS, WIDE, LOOKED_UP, TILES }

    private static final int MB = 1024 * 1024;
    /** What Android reports as total memory on a device sold with 2 GB and with 4 GB is a little less than that. */
    static final long SMALL_DEVICE = 2304L * MB, MEDIUM_DEVICE = 4352L * MB;

    private static final List<ArtCache> CACHES = new ArrayList<>();
    private static final List<Kind> KINDS = new ArrayList<>();
    /** Until the device was asked, the smallest shares hold. */
    private static Map<Kind, Integer> shares = shares(0, true, Runtime.getRuntime().maxMemory(), Build.VERSION.SDK_INT);
    private static boolean small = true;
    private static boolean watching;

    private ArtMemory() { }

    /** A device with little memory: what it can decode again it lets go of sooner. */
    static boolean isSmall(long totalBytes, boolean lowRam) {
        return lowRam || totalBytes <= SMALL_DEVICE;
    }

    /**
     * The bytes for each cache. A cover takes 0.5 MB decoded, so 24 MB hold 46 of them, twice what a TV shows at once. Before
     * Android 8 bitmaps are on the Java heap, and the artwork never takes more than a quarter of that.
     */
    static Map<Kind, Integer> shares(long totalBytes, boolean lowRam, long heapBytes, int sdk) {
        boolean small = isSmall(totalBytes, lowRam);
        boolean medium = !small && totalBytes <= MEDIUM_DEVICE;
        Map<Kind, Integer> out = new EnumMap<>(Kind.class);
        out.put(Kind.COVERS, (small ? 24 : medium ? 48 : 96) * MB);
        out.put(Kind.WIDE, (small ? 12 : 24) * MB);
        out.put(Kind.LOOKED_UP, (small ? 8 : 16) * MB);
        out.put(Kind.TILES, (small ? 2 : 5) * MB);
        if (sdk < Build.VERSION_CODES.O) {
            long limit = heapBytes / 4;
            long all = 0;
            for (int bytes : out.values()) all += bytes;
            if (all > limit) {
                for (Map.Entry<Kind, Integer> share : out.entrySet()) {
                    share.setValue((int) Math.max(1, share.getValue() * limit / all));
                }
            }
        }
        return out;
    }

    static synchronized int bytesFor(Kind kind) {
        return shares.get(kind);
    }

    static synchronized void add(Kind kind, ArtCache cache) {
        CACHES.add(cache);
        KINDS.add(kind);
    }

    /** Asks the device for its memory and follows its pressure and the streams, once per process. */
    public static void watch(Context context) {
        Context app = context == null ? null : context.getApplicationContext();
        if (!(app instanceof Application)) return;
        synchronized (ArtMemory.class) {
            if (watching) return;
            watching = true;
            ActivityManager manager = (ActivityManager) app.getSystemService(Context.ACTIVITY_SERVICE);
            if (manager != null) {
                ActivityManager.MemoryInfo info = new ActivityManager.MemoryInfo();
                manager.getMemoryInfo(info);
                fit(info.totalMem, manager.isLowRamDevice(), Runtime.getRuntime().maxMemory(), Build.VERSION.SDK_INT);
            }
        }
        ((Application) app).registerComponentCallbacks(new ComponentCallbacks2() {
            @Override public void onTrimMemory(int level) { trim(level); }
            @Override public void onConfigurationChanged(Configuration newConfig) { }
            @Override public void onLowMemory() { release(0, 0); }
        });
        ((Application) app).registerActivityLifecycleCallbacks(new Application.ActivityLifecycleCallbacks() {
            @Override public void onActivityCreated(Activity activity, Bundle state) {
                Class<?> type = activity.getClass();
                // By name: the artwork has nothing else to do with the stream's screen.
                if (type.getPackage() != null && "com.limelight".equals(type.getPackage().getName())
                        && "Game".equals(type.getSimpleName())) streamStarts();
            }
            @Override public void onActivityStarted(Activity activity) { }
            @Override public void onActivityResumed(Activity activity) { }
            @Override public void onActivityPaused(Activity activity) { }
            @Override public void onActivityStopped(Activity activity) { }
            @Override public void onActivitySaveInstanceState(Activity activity, Bundle state) { }
            @Override public void onActivityDestroyed(Activity activity) { }
        });
    }

    @VisibleForTesting
    static synchronized void fit(long totalBytes, boolean lowRam, long heapBytes, int sdk) {
        small = isSmall(totalBytes, lowRam);
        shares = shares(totalBytes, lowRam, heapBytes, sdk);
        for (int i = 0; i < CACHES.size(); i++) CACHES.get(i).resize(shares.get(KINDS.get(i)));
    }

    /** Android asks for memory back, or the app went to the background. */
    public static void trim(int level) {
        boolean urgent = level >= ComponentCallbacks2.TRIM_MEMORY_BACKGROUND
                || level == ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL;
        if (urgent) release(0, 0);
        else if (level >= ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN || level == ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW) release(2, 0);
        else if (level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_MODERATE) release(2, 2);
    }

    /** The decoder and the picture need the memory now. Of the covers a device with room keeps some for the way back. */
    static void streamStarts() {
        boolean all;
        synchronized (ArtMemory.class) {
            all = small;
        }
        release(all ? 0 : 4, 0);
    }

    /** Keeps the covers' and the other caches' share divided by these; 0 keeps nothing but what is on the screen. */
    private static synchronized void release(int coversBy, int othersBy) {
        for (int i = 0; i < CACHES.size(); i++) {
            int by = KINDS.get(i) == Kind.COVERS ? coversBy : othersBy;
            CACHES.get(i).release(by == 0 ? 0 : shares.get(KINDS.get(i)) / by);
        }
    }
}
