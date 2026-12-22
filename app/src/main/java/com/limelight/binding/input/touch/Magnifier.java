package com.limelight.binding.input.touch;

import com.limelight.binding.video.MagnifierLens;
import com.limelight.nvstream.jni.HandleReaper;
import com.limelight.nvstream.jni.NightjarInputJni;

/**
 * The magnifier's geometry, gestures and pointer ownership (docs/designs/38-magnifier.md): the shared
 * {@code nightjar_policy::magnifier::Magnifier}, held by handle through {@link NightjarInputJni}. Lengths are
 * pixels of the stream's parent view. UI thread only.
 */
public final class Magnifier implements AutoCloseable {
    /** What {@link #up} says about a lifted pointer. */
    public static final int ELSEWHERE = 0;
    public static final int OWN = 1;
    public static final int CLOSED = 2;

    /** Where the lens, its close button and its corner handle are ({x, y, width, height}), and what to draw in it. */
    public static final class Placement {
        public final float[] lens, close, handle;
        public final MagnifierLens draw;

        Placement(float[] f) {
            lens = java.util.Arrays.copyOfRange(f, 0, 4);
            close = java.util.Arrays.copyOfRange(f, 4, 8);
            handle = java.util.Arrays.copyOfRange(f, 8, 12);
            draw = new MagnifierLens(f[12], f[13], f[14], f[15], f[16], f[17], f[18]);
        }
    }

    private final long handle;
    private final HandleReaper.Token reaper;
    private boolean closed;

    /** @param saved what {@link #saved} returned in an earlier stream; NaN asks for the default of a value */
    public Magnifier(float[] saved) {
        handle = NightjarInputJni.magnifierCreate(saved[0], saved[1], saved[2], saved[3], saved[4]);
        reaper = HandleReaper.register(this, handle, NightjarInputJni::magnifierDestroy);
    }

    @Override
    public void close() {
        if (!closed) {
            closed = true;
            reaper.close();
        }
    }

    /** The spot in the picture, the lens's size and the zoom, five numbers to keep for the next stream. */
    public float[] saved() {
        float[] out = {Float.NaN, Float.NaN, Float.NaN, Float.NaN, Float.NaN};
        if (!closed) NightjarInputJni.magnifierSaved(handle, out);
        return out;
    }

    public void setOpen(boolean open) {
        if (!closed) NightjarInputJni.magnifierSetOpen(handle, open);
    }

    /** The whole drawn picture and the part of the view it can be seen in, {x, y, width, height} each. */
    public void setView(float[] picture, float[] screen, float density) {
        if (closed) return;
        NightjarInputJni.magnifierSetView(handle, picture[0], picture[1], picture[2], picture[3],
                screen[0], screen[1], screen[2], screen[3], density);
    }

    /** The lens for a presenter whose output covers {@code surface}; null while closed or without room for one. */
    public Placement placement(float[] surface) {
        float[] out = new float[19];
        return !closed && NightjarInputJni.magnifierPlacement(handle, surface[0], surface[1], surface[2], surface[3], out)
                ? new Placement(out) : null;
    }

    /** A pointer went down: whether it is the lens's until it lifts, wherever it goes. */
    public boolean down(int id, float x, float y) {
        return !closed && NightjarInputJni.magnifierDown(handle, id, x, y);
    }

    public void moved(int id, float x, float y) {
        if (!closed) NightjarInputJni.magnifierMoved(handle, id, x, y);
    }

    /** A pointer lifted; at NaN one that was taken away, which never presses the close button. */
    public int up(int id, float x, float y) {
        return closed ? ELSEWHERE : NightjarInputJni.magnifierUp(handle, id, x, y);
    }

    /** The system took the gesture away: no pointer is the lens's any more, and nothing is undone. */
    public void cancel() {
        if (!closed) NightjarInputJni.magnifierCancel(handle);
    }

    public boolean holdsPointers() {
        return !closed && NightjarInputJni.magnifierHoldsPointers(handle);
    }

    /** The mouse wheel: whether it was over the lens. */
    public boolean wheel(float x, float y, float steps) {
        return !closed && NightjarInputJni.magnifierWheel(handle, x, y, steps);
    }
}
