package com.limelight;

import android.graphics.Bitmap;
import android.os.SystemClock;

/**
 * The last frame of a stream that dropped, which its automatic reconnect keeps on screen with a
 * small banner instead of the reconnect screen: a blip of a few seconds (the PC switching Windows
 * sessions, a short network drop) then reads as a pause. It lasts until the next stream's first
 * frame, or for {@link #HOLD_MS}, after which the reconnect screen shows as before. Kept here so it
 * survives the hand-off to the next stream screen.
 */
final class RecoveryHold {
    /**
     * The longest a drop may hold the last frame. Not the "Network dropout timeout": that is the silence before a stream
     * counts as lost, up to 60 s, and the reconnect gives up after 60 s too, so its screen with Cancel would never come.
     */
    static final long HOLD_MS = 10_000;

    private static Bitmap frame;
    private static long until;

    private RecoveryHold() {}

    /** A drop begins a hold; the frame comes when the capture finishes ({@link #setFrame}). */
    static synchronized void begin() {
        frame = null;
        until = SystemClock.elapsedRealtime() + HOLD_MS;
    }

    static synchronized void setFrame(Bitmap captured) {
        if (until != 0) frame = captured;
    }

    static synchronized boolean active() {
        return until != 0 && SystemClock.elapsedRealtime() < until;
    }

    static synchronized Bitmap frame() {
        return active() ? frame : null;
    }

    static synchronized long remainingMs() {
        return Math.max(0, until - SystemClock.elapsedRealtime());
    }

    static synchronized void clear() {
        frame = null;
        until = 0;
    }
}
