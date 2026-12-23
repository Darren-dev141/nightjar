package com.limelight.binding.video;

import android.view.Surface;

import com.limelight.LimeLog;

import java.util.ArrayDeque;

/**
 * HDR10+ of a packed 4:4:4 stream (nightjar#315). Its decoder gives sample data, not a picture, so
 * the metadata bypasses it: the input thread notes each frame's payload by its timestamp, and the
 * GL thread that unpacks the picture hands the payload to the output window right before the
 * picture is queued there, through the call MediaCodec uses for its own output
 * (jni/vulkan/hdr10plus_window.h).
 */
final class PackedHdr10Plus implements AutoCloseable {
    /** The output window's HDR10+ entry point; replaced in tests. */
    interface Window {
        /** Sets the payload for the buffers queued from now on, null for none: 0, or why it was refused. */
        int set(byte[] t35);

        void close();
    }

    enum State {
        /** Nothing handed over: no metadata yet, or the picture goes out without it on purpose. */
        NONE,
        /** The window carries the payload of the picture on screen. */
        PASSED,
        /** The window cannot take HDR10+; HDR10 with static metadata stays. */
        REFUSED
    }

    /** {@link Window#set}'s answer for a window that is not the ANativeWindow this build knows. */
    static final int NOT_MIRRORED = 1;
    private static final int CAPACITY = 64;

    private static final class Change {
        final long ptsUs;
        final byte[] t35;

        Change(long ptsUs, byte[] t35) {
            this.ptsUs = ptsUs;
            this.t35 = t35;
        }
    }

    private final Window window;
    private final ArrayDeque<Change> changes = new ArrayDeque<>();
    private byte[] noted;
    // The GL thread's: the payload of the latched picture, and the one the window holds.
    private byte[] decoded, shown;
    private volatile State state;
    private volatile boolean passed;

    /** {@code window} is null where the app cannot reach it. */
    PackedHdr10Plus(Window window) {
        this.window = window;
        state = window == null ? State.REFUSED : State.NONE;
    }

    static PackedHdr10Plus open(Surface surface) {
        return new PackedHdr10Plus(NativeWindow.open(surface));
    }

    State state() {
        return state;
    }

    /** Whether the window ever took a payload: {@link #state()} is about the picture on screen. */
    boolean hasPassed() {
        return passed;
    }

    /** The payload noted last, which {@link Hdr10PlusSei} compares the next one with. */
    synchronized byte[] noted() {
        return noted;
    }

    /** The payload from the frame at {@code ptsUs} on, null for none, until another one is noted. */
    synchronized void note(long ptsUs, byte[] t35) {
        if (noted == null && t35 != null) LimeLog.info("HDR10+ metadata in the packed 4:4:4 stream (" + t35.length + " bytes)");
        noted = t35;
        if (changes.size() == CAPACITY) changes.removeFirst();
        changes.addLast(new Change(ptsUs, t35));
    }

    /**
     * On the GL thread, right before the picture decoded at {@code ptsUs} is queued: gives its
     * payload to the window. Without {@code describesPicture} (SDR, or a colour LUT changed the PQ
     * values the payload is about) the window gets none.
     */
    void present(long ptsUs, boolean describesPicture) {
        synchronized (this) {
            while (!changes.isEmpty() && changes.peekFirst().ptsUs <= ptsUs) decoded = changes.removeFirst().t35;
        }
        if (state == State.REFUSED) return;
        byte[] wanted = describesPicture ? decoded : null;
        if (wanted == shown) return;
        int result = window.set(wanted);
        if (result != 0) {
            shown = null;
            state = State.REFUSED;
            LimeLog.severe("HDR10+ not passed on with packed 4:4:4: the output window " + (result == NOT_MIRRORED ?
                    "is not the ANativeWindow this build knows" : "refused it (" + result + ")") +
                    "; HDR10 static metadata stays");
            return;
        }
        if (shown == null) LimeLog.info("HDR10+ metadata passed to the packed 4:4:4 output window");
        shown = wanted;
        if (wanted != null) passed = true;
        state = wanted == null ? State.NONE : State.PASSED;
    }

    /** On the GL thread, after the last picture: the window may outlive this stream's drawing. */
    @Override
    public void close() {
        if (window == null) return;
        if (shown != null && state != State.REFUSED) window.set(null);
        shown = null;
        window.close();
    }

    /**
     * The stream details' word for a packed picture shown as HDR10: HDR10+, or why not.
     * @param hdr10Only  "HDR10 only" is the chosen HDR format
     * @param screen     the screen reports HDR10+
     * @param asked      this stream's ANNOUNCE asked for it, so the PC offers it
     * @param colorLut   a colour LUT is applied to the picture
     * @param state      the presenter's, null before there is one
     * @param ended      the stream is over: these are the words for all of it
     */
    static String describe(boolean hdr10Only, boolean screen, boolean asked, boolean colorLut, State state,
                           boolean ended) {
        if (hdr10Only) return "HDR10 (HDR10 only is chosen)";
        if (!screen) return "HDR10, this screen reports no HDR10+";
        if (!asked) return "HDR10, this PC sends no HDR10+ with packed 4:4:4";
        if (state == State.REFUSED) return "HDR10, this device's window does not take HDR10+ from an app";
        if (colorLut) return "HDR10, the color LUT leaves HDR10+ out";
        return state == State.PASSED ? "HDR10+" : "HDR10, no HDR10+ in the stream" + (ended ? "" : " yet");
    }

    /** The ANativeWindow behind a Surface (jni/window-dataspace/hdr10plus_surface_jni.cpp). */
    private static final class NativeWindow implements Window {
        private long handle;

        private NativeWindow(long handle) {
            this.handle = handle;
        }

        static NativeWindow open(Surface surface) {
            if (surface == null || !WindowDataspace.load()) return null;
            long handle = nativeOpen(surface);
            return handle == 0 ? null : new NativeWindow(handle);
        }

        @Override
        public int set(byte[] t35) {
            return handle == 0 ? 0 : nativeSet(handle, t35);
        }

        @Override
        public void close() {
            long closing = handle;
            handle = 0;
            if (closing != 0) nativeClose(closing);
        }
    }

    private static native long nativeOpen(Surface surface);

    /** 0, {@link #NOT_MIRRORED}, or the negative error the window answered. */
    private static native int nativeSet(long handle, byte[] t35);

    private static native void nativeClose(long handle);
}
