package com.limelight.binding.video;

import com.limelight.nvstream.jni.HandleReaper;
import com.limelight.nvstream.jni.NightjarPolicyJni;

/**
 * Balanced on an external display, whose refreshes Android tells an app nothing about: a frame that would
 * share a refresh waits for the next one, timed from when earlier frames were shown
 * ({@code nightjar_policy::external_hold}, nightjar#334). Frames are released on the decoder thread and
 * reported shown on the render callback's.
 */
final class ExternalHold implements AutoCloseable {
    private final long handle;
    private final HandleReaper.Token reaper;
    private final long[] out = new long[2];
    /** How much longer the last released frame waits than it would without the hold: 0 or one refresh. */
    private long holdNs;

    ExternalHold() {
        this.handle = NightjarPolicyJni.pacingSlabCreate(NightjarPolicyJni.PACING_SLAB_EXTERNAL_HOLD);
        this.reaper = HandleReaper.register(this, handle,
                h -> NightjarPolicyJni.pacingSlabDestroy(NightjarPolicyJni.PACING_SLAB_EXTERNAL_HOLD, h));
    }

    @Override
    public void close() {
        reaper.close();
    }

    /** The timestamp to release this frame with; nowNs when it need not wait. */
    long releaseNs(long ptsUs, long nowNs, long intervalNs, long frameNs) {
        holdNs = 0;
        if (!NightjarPolicyJni.externalHoldRelease(handle, ptsUs, nowNs, intervalNs, frameNs, out)) return nowNs;
        holdNs = out[1];
        return out[0];
    }

    long holdNs() {
        return holdNs;
    }

    void shown(long ptsUs, long shownNs) {
        NightjarPolicyJni.externalHoldOp(0, handle, ptsUs, shownNs);
    }

    /** Forgets the display, for a new mode or decoder. */
    void reset() {
        NightjarPolicyJni.externalHoldOp(1, handle, 0, 0);
    }

    /** How long before a refresh a frame has to be handed over, or -1 while that is not known. */
    long limitNs() {
        return NightjarPolicyJni.externalHoldOp(2, handle, 0, 0);
    }

    long held() {
        return NightjarPolicyJni.externalHoldOp(3, handle, 0, 0);
    }
}
