package com.limelight.binding.input;

import com.limelight.nvstream.jni.HandleReaper;
import com.limelight.nvstream.jni.NightjarInputJni;

/**
 * Automatic mouse mode for one stream (docs/designs/30-automatic-mouse-mode.md §5.2): the shared
 * {@code nightjar_policy::cursor_mode::AutomaticMouse}, held by handle through
 * {@link NightjarInputJni} like {@code CompositorWatch}. It decides when a physical mouse sends
 * absolute positions with the PC's cursor drawn on this device, and when relative motion; the
 * caller ({@code TrackpadPointer}) moves its local cursor and sends. UI thread only.
 *
 * <p>Positions are normalized like {@code 0x5542} (0..65535 across the stream), points are packed
 * as {@code x << 16 | y} or {@link #NONE}, and every {@code nowMs} is
 * {@code SystemClock.uptimeMillis()}.
 */
public final class AutomaticMouse implements AutoCloseable {
    /** The {@code 0x5542} version 2 flags, as {@code MoonBridge.bridgeClCursorState} passes them on. */
    public static final int VISIBLE = 1;
    public static final int CLIPPED = 2;
    public static final int COMPOSITED = 4;
    /** Added on this device: a finger or a controller moves the PC's cursor, so its steps are followed pixel by pixel. */
    public static final int OTHER_POINTER = 8;

    /** {@link #mode} of a decision. Fallback is the player's own mode: Captured. */
    public static final int MODE_FALLBACK = 0;
    public static final int MODE_ABSOLUTE = 1;
    public static final int MODE_RELATIVE = 2;
    /** {@link #source} of a decision. */
    public static final int SOURCE_FALLBACK = 0;
    public static final int SOURCE_AUTOMATIC = 1;
    public static final int SOURCE_LOCKED = 2;
    static final int DRAWS_LOCAL_CURSOR = 1 << 4;
    static final int DRAWS_SPRITE = 1 << 5;
    /** No point: no follow, no warp target. */
    public static final long NONE = -1;

    private final long handle;
    private final HandleReaper.Token reaper;
    private boolean closed;

    /** {@code streamWidth} by {@code streamHeight} is the picture {@code 0x5542} normalizes across. */
    public AutomaticMouse(int streamWidth, int streamHeight) {
        handle = NightjarInputJni.cursorModeCreate(streamWidth, streamHeight);
        reaper = HandleReaper.register(this, handle, NightjarInputJni::cursorModeDestroy);
    }

    public static int mode(int decision) {
        return decision & 3;
    }

    public static int source(int decision) {
        return (decision >> 2) & 3;
    }

    /** Absolute input with a visible host cursor that the video leaves out: draw it as this device's pointer. */
    public static boolean drawsLocalCursor(int decision) {
        return (decision & DRAWS_LOCAL_CURSOR) != 0;
    }

    /** Relative input with a visible host cursor that the video leaves out: draw it where the PC reports it. */
    public static boolean drawsSprite(int decision) {
        return (decision & DRAWS_SPRITE) != 0;
    }

    public static int x(long point) {
        return (int) ((point >> 16) & 0xFFFF);
    }

    public static int y(long point) {
        return (int) (point & 0xFFFF);
    }

    /** The echo tolerance (packed) for a stream drawn at {@code streamPixelsPerViewPixel}. */
    public static long echoTolerance(int streamWidth, int streamHeight, float streamPixelsPerViewPixel) {
        return NightjarInputJni.cursorModeEchoTolerance(streamWidth, streamHeight, streamPixelsPerViewPixel);
    }

    @Override
    public void close() {
        if (!closed) {
            closed = true;
            reaper.close();
        }
    }

    public boolean isClosed() {
        return closed;
    }

    /** The stream's size changed. */
    public void setPicture(int width, int height) {
        if (closed) return;
        NightjarInputJni.cursorModeSetPicture(handle, width, height);
    }

    /** The host's cursor session ended: the player's own mode until the next state. Returns the decision. */
    public int unavailable(long nowMs) {
        if (closed) return 0;
        return NightjarInputJni.cursorModeUnavailable(handle, nowMs);
    }

    /**
     * Applies a state ({@code 0x5542} version 2). {@code localX}/{@code localY} is where the local cursor
     * is, normalized, or -1 when none is over the picture. Returns where the local cursor follows the
     * host to, or {@link #NONE}.
     */
    public long state(long nowMs, int flags, int x, int y, int clipLeft, int clipTop, int clipRight, int clipBottom,
                      int localX, int localY, long tolerance) {
        if (closed) return NONE;
        return NightjarInputJni.cursorModeState(handle, nowMs, flags, x, y, clipLeft, clipTop, clipRight, clipBottom,
                localX, localY, tolerance);
    }

    /** Local mouse motion: true when the mode switched to relative before it, so it goes out as relative motion. */
    public boolean localMotion(long nowMs) {
        return !closed && NightjarInputJni.cursorModeLocalMotion(handle, nowMs);
    }

    /** An absolute position was sent, normalized. */
    public void noteSent(int x, int y) {
        if (closed) return;
        NightjarInputJni.cursorModeNoteSent(handle, x, y);
    }

    /** After each button change is sent. Returns the decision. */
    public int buttonsHeld(long nowMs, boolean held) {
        if (closed) return 0;
        return NightjarInputJni.cursorModeButtonsHeld(handle, nowMs, held);
    }

    /** The mouse mode hotkey: the other mode, locked. False while automatic mode is unavailable. */
    public boolean flipAndLock(long nowMs) {
        return !closed && NightjarInputJni.cursorModeFlipAndLock(handle, nowMs);
    }

    /** The lock hotkey: lock the current mode or return to automatic. False while unavailable. */
    public boolean toggleLock(long nowMs) {
        return !closed && NightjarInputJni.cursorModeToggleLock(handle, nowMs);
    }

    /** The lock to carry into a reconnect: 0 none, else {@link #MODE_ABSOLUTE} or {@link #MODE_RELATIVE}. */
    public int locked() {
        if (closed) return 0;
        return NightjarInputJni.cursorModeLocked(handle);
    }

    public void restoreLock(int locked) {
        if (closed) return;
        NightjarInputJni.cursorModeRestoreLock(handle, locked);
    }

    /** Runs the policy when {@link #nextUpdate} falls due. Returns the decision. */
    public int update(long nowMs) {
        if (closed) return 0;
        return NightjarInputJni.cursorModeUpdate(handle, nowMs);
    }

    public int decision() {
        if (closed) return 0;
        return NightjarInputJni.cursorModeDecision(handle);
    }

    /** The controller mouse sent a relative move. */
    public void stickMoved(long nowMs, int dx, int dy) {
        if (closed) return;
        NightjarInputJni.cursorModeStickMoved(handle, nowMs, dx, dy);
    }

    /** Whether the PC's cursor goes along with the controller mouse, and no game holds it or puts it back. */
    public boolean stickMovesDesktop(long nowMs) {
        return !closed && NightjarInputJni.cursorModeStickMovesDesktop(handle, nowMs);
    }

    /** When {@link #update} must run again without input (uptime ms), or -1. */
    public long nextUpdate() {
        if (closed) return -1;
        return NightjarInputJni.cursorModeNextUpdate(handle);
    }

    /** Where the local cursor goes on a return to absolute input, or {@link #NONE}. */
    public long warpTarget() {
        if (closed) return NONE;
        return NightjarInputJni.cursorModeWarpTarget(handle);
    }

    /** Writes the rect the local cursor stays in (left, top, right, bottom, normalized, inclusive), or returns false. */
    public boolean confinement(long nowMs, int[] out) {
        return !closed && NightjarInputJni.cursorModeConfinement(handle, nowMs, out);
    }
}
