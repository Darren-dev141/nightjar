/**
 * What "Choose picture" gets from SteamGridDB while its sheet is open: the games of a name, a game's covers and the
 * pictures. It has its own threads, so a list never waits behind the library's lookups. The key is only in the requests
 * the shared rules plan, all to SteamGridDB's own address; pictures come from its servers without it, and no redirect is
 * followed. The small copies lie in a folder that goes with the sheet.
 */
package com.limelight.console;

import android.content.Context;
import android.graphics.Bitmap;
import android.os.Handler;
import android.os.Looper;
import android.os.Process;

import com.limelight.LimeLog;
import com.limelight.grid.assets.DiskAssetLoader;
import com.limelight.grid.assets.ScaledBitmap;
import com.limelight.nvstream.jni.NightjarHttpJni;

import org.json.JSONException;

import java.io.File;
import java.util.concurrent.Callable;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Consumer;

final class CoverSearch {
    /** Fetches one picture into a file. */
    interface Fetch {
        boolean picture(String url, File to);
    }

    private static final int LOADING = 4;
    /** The pause after a fault of Nightjar's own; every other one comes with the answer. */
    private static final long PAUSE_MS = 5_000;
    private static final AtomicInteger OPENED = new AtomicInteger();
    /** Where the sheet's pictures come from; tests put their own here. */
    static GameInfoModel.Transport transport = planned -> GameInfo.send(planned, false);
    static Fetch fetch = (url, to) -> NightjarHttpJni.gameInfoDownload(url, to.getAbsolutePath(), false);

    private final Context context;
    private final File folder;
    private final ExecutorService asking = Executors.newSingleThreadExecutor(task -> daemon(task, "cover-search"));
    private final ExecutorService loading = Executors.newFixedThreadPool(LOADING, task -> daemon(task, "cover-load"));
    private final Handler main = new Handler(Looper.getMainLooper());
    private volatile boolean closed;

    CoverSearch(Context context) {
        this.context = context.getApplicationContext();
        File parent = new File(this.context.getCacheDir(), "covers-to-choose");
        String ours = Process.myPid() + "-";
        folder = new File(parent, ours + OPENED.incrementAndGet());
        asking.execute(() -> {
            // What a stopped app left.
            File[] left = parent.listFiles();
            for (File old : left == null ? new File[0] : left) {
                if (!old.getName().startsWith(ours)) delete(old);
            }
        });
    }

    private static Thread daemon(Runnable task, String name) {
        Thread thread = new Thread(task, name);
        thread.setDaemon(true);
        return thread;
    }

    /** Whether there is a key to ask with. */
    boolean ready() {
        return GameInfo.coverWanted(context);
    }

    /** The games for {@code words}; {@code steam} is the game's Steam number while the words are its own name, else null. */
    void games(String words, Long steam, Consumer<GameInfoModel.Answer<GameInfoModel.FoundGames>> done) {
        run(asking, () -> GameInfoModel.findGames(transport, GameInfo.keys(context), words, steam), answer -> done.accept(orBusy(answer)));
    }

    /** One page of a game's covers, the first being 0. */
    void covers(long game, int page, Consumer<GameInfoModel.Answer<GameInfoModel.Covers>> done) {
        run(asking, () -> GameInfoModel.findCovers(transport, GameInfo.keys(context), game, page), answer -> done.accept(orBusy(answer)));
    }

    private static <T> GameInfoModel.Answer<T> orBusy(GameInfoModel.Answer<T> answer) {
        return answer != null ? answer : new GameInfoModel.Answer<>(null, GameInfoModel.Trouble.BUSY, PAUSE_MS);
    }

    /** The small copy of a cover at a cover's size, or null; a copy already here is not fetched again. */
    void small(GameInfoModel.Cover cover, Consumer<Bitmap> done) {
        run(loading, () -> {
            File file = new File(folder, Long.toString(cover.id));
            if (!file.isFile() && !load(cover.thumb, file)) return null;
            ScaledBitmap art = new DiskAssetLoader(context).decodeCover(file);
            return art == null ? null : art.bitmap;
        }, done);
    }

    /** The picture of a cover as it is kept once chosen, or null. */
    void whole(GameInfoModel.Cover cover, Consumer<byte[]> done) {
        run(loading, () -> {
            File file = new File(folder(), "whole-" + cover.id);
            try {
                return load(cover.url, file) ? CoverPicture.of(file) : null;
            } finally {
                file.delete();
            }
        }, done);
    }

    private File folder() {
        if (!folder.isDirectory() && !folder.mkdirs()) LimeLog.warning("No room for covers to choose from");
        return folder;
    }

    /** Whoever reads a file must only ever see a whole one. */
    private boolean load(String url, File target) throws java.io.IOException {
        File partly = File.createTempFile("part-", "", folder());
        try {
            return !closed && fetch.picture(url, partly) && partly.length() > 0 && partly.renameTo(target);
        } finally {
            partly.delete();
        }
    }

    /** Runs {@code work} on {@code on} and hands its result, null after a fault, to {@code done} on the main thread while the sheet is open. */
    private <T> void run(ExecutorService on, Callable<T> work, Consumer<T> done) {
        try {
            on.execute(() -> {
                T result = null;
                try {
                    if (!closed) result = work.call();
                } catch (JSONException e) {
                    // Its text could hold what was asked.
                    LimeLog.warning("Cover search failed: " + e.getClass().getSimpleName());
                } catch (Exception | LinkageError | OutOfMemoryError e) {
                    LimeLog.warning("Cover search failed: " + e.getClass().getSimpleName());
                }
                T got = result;
                main.post(() -> {
                    if (!closed) done.accept(got);
                });
            });
        } catch (RejectedExecutionException e) {
            // Closed.
        }
    }

    /** Ends with the sheet; what still loads is dropped. */
    void close() {
        if (closed) return;
        closed = true;
        loading.shutdownNow();
        asking.execute(() -> {
            try {
                // A picture on its way would put the folder there again.
                loading.awaitTermination(30, TimeUnit.SECONDS);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
            delete(folder);
        });
        asking.shutdown();
    }

    private static void delete(File folder) {
        File[] files = folder.listFiles();
        for (File file : files == null ? new File[0] : files) file.delete();
        folder.delete();
    }
}
