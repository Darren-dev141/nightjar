package com.limelight;

import android.content.Intent;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;

import com.limelight.ui.StreamView;

/**
 * The last picture of a stream that dropped, which its automatic reconnect keeps on screen with a
 * small banner instead of the reconnect screen: a blip of a few seconds (the PC switching Windows
 * sessions, a short network drop) then reads as a pause. It lasts until the next stream's first
 * picture, or for {@link #HOLD_MS}, after which the reconnect screen shows as before. It belongs to
 * the one reconnect it began with, whose stream screens hand it on. UI thread only.
 */
final class RecoveryHold {
    /**
     * The longest a drop may hold the last picture. Not the "Network dropout timeout": that is the silence before a stream
     * counts as lost, up to 60 s, and the reconnect gives up after 60 s too, so its screen with Cancel would never come.
     */
    static final long HOLD_MS = 10_000;
    /** How long the copy of the last picture may take: without one there is nothing to hold. */
    static final long COPY_MS = 500;

    private static final String EXTRA_ID = "rubylight.recoveryHold";

    private static long lastId = System.currentTimeMillis();
    // Only between two stream screens of one reconnect: from handOver to the next screen's take.
    private static RecoveryHold next;

    private final long id = ++lastId;
    private final long until = SystemClock.elapsedRealtime() + HOLD_MS;
    /** Null until the copy is there. */
    StreamView.HeldPicture picture;

    long remainingMs() {
        return Math.max(0, until - SystemClock.elapsedRealtime());
    }

    /** To the stream screen that {@code reconnect} is about to start, and to no other. */
    void handOver(Intent reconnect) {
        reconnect.putExtra(EXTRA_ID, id);
        next = this;
        // A screen that Android never starts must not keep the picture.
        new Handler(Looper.getMainLooper()).postDelayed(() -> {
            if (next != null && next.remainingMs() == 0) next = null;
        }, remainingMs());
    }

    /** Whether {@code start} is the reconnect that a held picture was handed to. */
    static boolean goesWith(Intent start) {
        return start.hasExtra(EXTRA_ID);
    }

    /**
     * From every stream screen as it starts, with the intent that started it: whatever waits here goes, and only the
     * reconnect it was meant for gets it. Null for any other.
     */
    static RecoveryHold take(Intent started) {
        RecoveryHold hold = next;
        next = null;
        long id = started.getLongExtra(EXTRA_ID, 0);
        started.removeExtra(EXTRA_ID);
        return hold != null && hold.id == id && hold.remainingMs() > 0 ? hold : null;
    }
}
