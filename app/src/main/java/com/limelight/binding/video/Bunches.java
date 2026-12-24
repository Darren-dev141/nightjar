package com.limelight.binding.video;

import com.limelight.nvstream.jni.HandleReaper;
import com.limelight.nvstream.jni.NightjarPolicyJni;

/**
 * Whether Balanced lets a second picture wait for the vsync callback: only while the line delivers pictures in bunches
 * ({@code nightjar_policy::video_queue::bunches::Bunches}). Every call holds the lock of the queue it describes, except for
 * the two counts at the end, which the report reads whenever it is written.
 */
final class Bunches implements AutoCloseable {
    private final long handle;
    private final HandleReaper.Token reaper;
    private boolean inBunches;

    Bunches() {
        this.handle = NightjarPolicyJni.pacingSlabCreate(NightjarPolicyJni.PACING_SLAB_BUNCHES);
        this.reaper = HandleReaper.register(this, handle,
                h -> NightjarPolicyJni.pacingSlabDestroy(NightjarPolicyJni.PACING_SLAB_BUNCHES, h));
    }

    @Override
    public void close() {
        reaper.close();
    }

    /** A picture joins the queue: how many may wait, this one included. frameNs: the stream's frame interval. */
    int queued(long nowNs, long frameNs) {
        long room = NightjarPolicyJni.bunchesOp(0, handle, nowNs, frameNs);
        inBunches = (room & 2) != 0;
        return (room & 1) != 0 ? 2 : 1;
    }

    /** Whether the line came in bunches when the last picture joined. */
    boolean inBunches() {
        return inBunches;
    }

    /**
     * The display was due for a picture and took the oldest one, if there was any; waiting: another one waits behind it.
     * True if the one taken had itself waited behind another.
     */
    boolean shown(long nowNs, boolean waiting) {
        return NightjarPolicyJni.bunchesOp(1, handle, nowNs, waiting ? 1 : 0) != 0;
    }

    /** What waited was thrown away. */
    void emptied() {
        NightjarPolicyJni.bunchesOp(2, handle, 0, 0);
    }

    /** Forgets the line, for a new decoder. */
    void reset() {
        NightjarPolicyJni.bunchesOp(3, handle, 0, 0);
        inBunches = false;
    }

    /** Pictures shown that waited behind another, and how often the line began to come in bunches, for the report row. */
    long waited() {
        return NightjarPolicyJni.bunchesOp(4, handle, 0, 0);
    }

    long opened() {
        return NightjarPolicyJni.bunchesOp(5, handle, 0, 0);
    }
}
