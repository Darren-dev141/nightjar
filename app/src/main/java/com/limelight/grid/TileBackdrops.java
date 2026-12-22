package com.limelight.grid;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.util.LruCache;
import android.widget.ImageView;


import com.limelight.R;
import com.limelight.grid.assets.DiskAssetLoader;
import com.limelight.grid.assets.PlaceholderArt;
import com.limelight.nvstream.http.NvApp;

import java.io.File;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.Executor;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;

/**
 * The running game's cover, decoded on a worker; the card's square shows its middle. A refresh of the grid costs a cache lookup.
 */
final class TileBackdrops {
    /** Large enough for the card's square on any screen, and small enough to keep a few. */
    private static final int WIDTH = 320, HEIGHT = 480;
    private static final Executor WORKER = worker();
    /** A few PCs, under a megabyte each. */
    private static final LruCache<String, Bitmap> CACHE = new LruCache<>(8);
    /** How long a cover that was not on disk is left alone before the next bind looks again; it may have been fetched since. */
    static final long RETRY_MS = 5000;
    private static Executor executor = WORKER;

    private static final class Miss {
        final long at;
        Miss(long at) {
            this.at = at;
        }
    }

    private final Context context;
    private final Handler main = new Handler(Looper.getMainLooper());
    /** Covers that were not on disk yet, and when: eligible for one delayed retry after {@link #RETRY_MS}. */
    private final Map<String, Miss> missing = new HashMap<>();
    /** Keys whose cover is definitively absent or a host placeholder, cleared only when artKey/game changes. */
    private final Set<String> settledNoArt = new HashSet<>();

    TileBackdrops(Context context) {
        this.context = context.getApplicationContext();
    }

    /** Tests run the decode on their own thread. */
    static void setWorker(Executor worker) {
        executor = worker == null ? WORKER : worker;
    }

    static void clear() {
        CACHE.evictAll();
    }

    static String key(String hostUuid, NvApp running) {
        return running == null ? null : hostUuid + ":" + running.getAssetCacheKey();
    }

    /** Puts the running game's cover on {@code view}, or nothing while there is none, so what lies under it shows. */
    void show(ImageView view, String hostUuid, NvApp running, PcGridAdapter.RowState state) {
        String key = state == PcGridAdapter.RowState.RUNNING ? key(hostUuid, running) : null;
        Object shown = view.getTag(R.id.grid_backdrop);
        if (key == null) {
            cover(view, null, null);
            return;
        }
        Bitmap cached = CACHE.get(key);
        if (cached != null) {
            missing.remove(key);
            settledNoArt.remove(key);
            cover(view, key, cached);
            return;
        }
        if (settledNoArt.contains(key)) {
            cover(view, key, null);
            return;
        }
        Miss missedEntry = missing.get(key);
        boolean retry = missedEntry != null && SystemClock.uptimeMillis() - missedEntry.at >= RETRY_MS;
        if (!retry && (key.equals(shown) || missedEntry != null)) {
            // Already on its way to this view, or not on disk a moment ago.
            if (!key.equals(shown)) cover(view, key, null);
            return;
        }
        final boolean wasRetry = retry;
        missing.remove(key);
        cover(view, key, null);
        File file = new DiskAssetLoader(context).getFile(hostUuid, running.getAssetCacheKey());
        executor.execute(() -> {
            boolean isPlaceholder = file.isFile() && PlaceholderArt.matches(file);
            Bitmap tile = isPlaceholder ? null : decode(file);
            main.post(() -> {
                if (tile == null) {
                    if (isPlaceholder || wasRetry) {
                        missing.remove(key);
                        settledNoArt.add(key);
                    } else {
                        missing.put(key, new Miss(SystemClock.uptimeMillis()));
                    }
                    return;
                }
                missing.remove(key);
                settledNoArt.remove(key);
                CACHE.put(key, tile);
                if (key.equals(view.getTag(R.id.grid_backdrop))) cover(view, key, tile);
            });
        });
    }

    /** True when a running game's missing cover is due for its delayed disk check. */
    boolean missed(String hostUuid, NvApp running) {
        long now = SystemClock.uptimeMillis();
        return retryDue(key(hostUuid, running), now);
    }

    private boolean retryDue(String key, long now) {
        Miss m = missing.get(key);
        return m != null && now - m.at >= RETRY_MS;
    }

    private static void cover(ImageView view, String key, Bitmap tile) {
        view.setTag(R.id.grid_backdrop, key);
        if (tile == null) view.setImageDrawable(null);
        else view.setImageBitmap(tile);
    }

    private static Bitmap decode(File file) {
        // The host's grey stand-in is no cover: the PC keeps its glyph.
        if (!PlaceholderArt.isCover(file)) return null;
        BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeFile(file.getPath(), bounds);
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null;
        BitmapFactory.Options options = new BitmapFactory.Options();
        options.inSampleSize = DiskAssetLoader.calculateInSampleSize(bounds, WIDTH, HEIGHT);
        return BitmapFactory.decodeFile(file.getPath(), options);
    }

    private static Executor worker() {
        ThreadPoolExecutor pool = new ThreadPoolExecutor(1, 1, 5, TimeUnit.SECONDS, new LinkedBlockingQueue<>(), runnable -> {
            Thread thread = new Thread(runnable, "pc-cover");
            thread.setDaemon(true);
            thread.setPriority(Thread.MIN_PRIORITY);
            return thread;
        });
        pool.allowCoreThreadTimeOut(true);
        return pool;
    }
}
