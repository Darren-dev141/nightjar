package com.limelight;

import android.content.Intent;
import android.os.Handler;
import android.os.Looper;
import android.view.Window;

import java.util.ArrayDeque;

/**
 * Where a split screen side's dialogs stand: over the whole screen, on a {@link SplitOverlay} it opens for them and closes
 * with the last. What needs it waits for it ({@link #with}); should it not come, that opens in the side's half. A side
 * alone has the whole screen already. Main thread only.
 */
final class SplitStage {
    /** How long a dialog waits for the screen before it opens in the half. */
    private static final long WAIT_MS = 1500;

    /** This process's side; a side made again in place takes over from the one before. */
    private static SplitStage current;

    private final GameSplitSide game;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final ArrayDeque<Runnable> waiting = new ArrayDeque<>();
    private SplitOverlay screen;
    /** The wait is over. If the screen came at that very moment, dialogs stand on it all the same: under it nobody could touch them. */
    private final Runnable giveUp = () -> {
        if (screen != null) runWaiting();
        else inHalf(this::runWaiting);
    };
    /** What opens now opens in the side's half: {@link #inHalf(Runnable)}. */
    private boolean inHalf;

    SplitStage(GameSplitSide game) {
        this.game = game;
        current = this;
    }

    static SplitStage current() {
        return current;
    }

    GameSplitSide game() {
        return game;
    }

    /** Something waits for the screen to open. */
    boolean opening() {
        return !waiting.isEmpty();
    }

    /** A dialog can open now: over the whole screen, or in the half once the wait for that was over. */
    boolean ready() {
        return screen != null || inHalf || game.split.alone();
    }

    /** The window a dialog of this side's stands on, or null for its own half. */
    Window window() {
        return screen == null || inHalf ? null : screen.getWindow();
    }

    /** Runs {@code show} once dialogs stand over the whole screen: now, if they do. */
    void with(Runnable show) {
        if (ready()) {
            show.run();
            return;
        }
        boolean asked = opening();
        waiting.add(show);
        if (asked) return;
        handler.postDelayed(giveUp, WAIT_MS);
        game.startActivity(new Intent(game, game.split.side() == 0 ? SplitOverlayFirst.class : SplitOverlaySecond.class)
                .addFlags(Intent.FLAG_ACTIVITY_NO_ANIMATION));
    }

    void opened(SplitOverlay opened) {
        // Too late, or a second one: it would only lie over the games.
        if (screen != null || !opening()) {
            opened.finish();
            return;
        }
        screen = opened;
        // Its window has its token once it is attached; the dialogs come after this pass.
        handler.post(() -> {
            if (screen == opened) runWaiting();
        });
    }

    /** Runs {@code show} with dialogs standing in the side's half: what says how its stream ended, or when the screen did not come. */
    void inHalf(Runnable show) {
        inHalf = true;
        try {
            show.run();
        } finally {
            inHalf = false;
        }
    }

    private void runWaiting() {
        handler.removeCallbacks(giveUp);
        ArrayDeque<Runnable> shows = new ArrayDeque<>(waiting);
        waiting.clear();
        if (!game.isFinishing() && !game.isDestroyed()) while (!shows.isEmpty()) shows.removeFirst().run();
        leaveIfUnused();
    }

    /** The Control Center or a dialog of the stream's stands on it. How the stream ended is said in the side's half. */
    private boolean hasDialog() {
        return game.streamMenu != null && !game.menuActions.isTerminalDialog();
    }

    /** Closes the screen once neither the Control Center, a dialog of the stream's nor the selector stands on it. */
    void leaveIfUnused() {
        if (screen == null || opening() || hasDialog() || game.splitSelector.showing()) return;
        SplitOverlay leaving = screen;
        screen = null;
        leaving.finish();
    }

    void closed(SplitOverlay gone) {
        if (screen != gone) return;
        // It went on its own (Home): what stood on it goes too.
        screen = null;
        if (hasDialog()) game.streamMenu.dismiss();
        game.splitSelector.dismiss();
    }

    /** The side goes. */
    void release() {
        handler.removeCallbacksAndMessages(null);
        waiting.clear();
        if (screen != null) screen.finish();
        screen = null;
        if (current == this) current = null;
    }
}
