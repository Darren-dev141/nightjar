package com.limelight.binding.video;

import com.limelight.nvstream.jni.HandleReaper;
import com.limelight.nvstream.jni.NightjarPolicyJni;

/**
 * Lowest latency, Balanced, and Smoothest (relative-only): a buffer too many in the display's
 * queue (nightjar#7), backed by {@code nightjar_policy::video_queue::DisplayQueueWatch}.
 */
final class DisplayQueueWatch implements AutoCloseable {
    private final long handle = NightjarPolicyJni.queueSlabCreate(NightjarPolicyJni.QUEUE_SLAB_DISPLAY_WATCH);
    private final HandleReaper.Token reaper = HandleReaper.register(
            this,
            handle,
            h -> NightjarPolicyJni.queueSlabDestroy(NightjarPolicyJni.QUEUE_SLAB_DISPLAY_WATCH, h));

    @Override
    public void close() {
        reaper.close();
    }

    static boolean applies(boolean settingOn, boolean latencyOrBalanced, boolean scheduled, boolean renderCallbacks,
                           boolean vrr, int streamFrameRateMilliHz, long refreshNs) {
        return NightjarPolicyJni.displayQueueApplies(settingOn, latencyOrBalanced, scheduled, renderCallbacks, vrr,
                streamFrameRateMilliHz, refreshNs);
    }

    /** Called with each frame's state; a change of either starts over. */
    synchronized void configure(boolean enabled, long refreshNs) {
        configure(enabled, refreshNs, false);
    }

    private boolean pendingEvent;
    private boolean relativeOnly;

    /** Called with each frame's state; {@code relativeOnly} skips the startup probe (Smoothest mode). */
    synchronized void configure(boolean enabled, long refreshNs, boolean relativeOnly) {
        this.relativeOnly = relativeOnly;
        if (NightjarPolicyJni.displayQueueOp(0, handle, refreshNs, relativeOnly ? 1L : 0L, enabled) != 0) {
            pendingEvent = true;
        }
    }

    /**
     * One frame the display showed: {@code waitNs} from its hand-off to its render time
     * {@code renderNs} (the platform's, so callback batching does not matter).
     */
    synchronized void onRendered(long waitNs, long renderNs) {
        if (NightjarPolicyJni.displayQueueOp(1, handle, waitNs, renderNs, false) != 0) {
            pendingEvent = true;
        }
    }

    /**
     * The same from what the app knows of a frame. Smoothest holds a frame for its turn, and for how long changes with
     * its reserve: there the wait runs from the time the frame was planned for, so that hold is not taken for a queue
     * (nightjar#450). {@code plannedNs} is 0 for a frame without a plan.
     */
    synchronized void onShown(long handoffNs, long plannedNs, long renderNs) {
        onRendered(renderNs - (relativeOnly && plannedNs > 0 ? plannedNs : handoffNs), renderNs);
    }

    /** Whether the frame about to be shown is dropped instead; true once per decision. */
    synchronized boolean takeDrop(long nowNs) {
        long res = NightjarPolicyJni.displayQueueOp(2, handle, nowNs, 0, false);
        if ((res & 2L) != 0) {
            pendingEvent = true;
        }
        return (res & 1L) != 0;
    }

    /** The line to log about the last decision, once, or null. */
    synchronized String takeEvent() {
        if (!pendingEvent) {
            return null;
        }
        pendingEvent = false;
        return NightjarPolicyJni.displayQueueTakeEvent(handle);
    }
}
