package com.limelight.binding.video;

import com.limelight.nvstream.jni.HandleReaper;
import com.limelight.nvstream.jni.NightjarPolicyJni;

/**
 * A game that runs steadily below the screen's rate keeps its own rhythm: at 30 fps on 60 Hz every picture stays for
 * two refreshes, also while pictures arrive close to the last moment for one
 * ({@code nightjar_policy::source_beat::SourceBeat}).
 */
final class SourceBeat implements AutoCloseable {
    private final long handle;
    private final HandleReaper.Token reaper;
    private final long[] out = new long[2];

    SourceBeat() {
        this.handle = NightjarPolicyJni.pacingSlabCreate(NightjarPolicyJni.PACING_SLAB_SOURCE_BEAT);
        this.reaper = HandleReaper.register(this, handle,
                h -> NightjarPolicyJni.pacingSlabDestroy(NightjarPolicyJni.PACING_SLAB_SOURCE_BEAT, h));
    }

    @Override
    public void close() {
        reaper.close();
    }

    /**
     * Plans the picture the PC gave the time sourceNs, ready at readyNs, and claims its refresh in slots: fills slot and
     * returns true. False, leaving slot alone, where the pacing mode's own rule applies. Called once for every picture,
     * in order. gentle: for Lowest latency, which waits less readily.
     */
    boolean plan(RefreshSlots slots, long sourceNs, long readyNs, long frameNs, long vsyncNs, long intervalNs,
                 long leadNs, boolean gentle, RefreshSlots.Slot slot) {
        if (!NightjarPolicyJni.sourceBeatPlan(handle, slots.handle(), sourceNs, readyNs, frameNs, vsyncNs, intervalNs,
                leadNs, gentle, out)) return false;
        slot.vsyncNs = out[0];
        slot.targetNs = out[0] - intervalNs / 2;
        slot.shared = false;
        slot.holdNs = out[1];
        return true;
    }

    /**
     * Whether this device goes on evening out the stream's slower games by itself, or leaves them to the PC, which then
     * fills them up with repeated pictures ({@code nightjar_policy::slower_games::OwnRhythm}). Any thread.
     */
    boolean keeps() {
        return NightjarPolicyJni.sourceBeatOp(3, handle) == 1;
    }

    /** Forgets the rhythm, for a new decoder or where it does not apply. */
    void reset() {
        NightjarPolicyJni.sourceBeatOp(0, handle);
    }

    /** Pictures placed by the game's rhythm, and those of them that waited a refresh, for the report row. */
    long planned() {
        return NightjarPolicyJni.sourceBeatOp(1, handle);
    }

    long held() {
        return NightjarPolicyJni.sourceBeatOp(2, handle);
    }
}
