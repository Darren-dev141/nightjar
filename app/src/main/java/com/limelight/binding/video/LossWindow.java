package com.limelight.binding.video;

import com.limelight.nvstream.jni.HandleReaper;
import com.limelight.nvstream.jni.NightjarPolicyJni;

/**
 * Which frame loss may be judged, decided by {@code nightjar_policy::stats::LossWindow} as on the
 * desktop. A PC may send a picture that stands still only twice a second, where one lost frame reads
 * as 33 to 100% loss.
 */
final class LossWindow implements AutoCloseable {
    private final long handle = NightjarPolicyJni.lossWindowCreate();
    private final HandleReaper.Token reaper =
            HandleReaper.register(this, handle, NightjarPolicyJni::lossWindowDestroy);

    /**
     * The loss to judge after a stats window in percent, -1 while too few frames came to say. Call it for every
     * window with the frames the PC sent, how many of them were lost, and the share as measured.
     */
    float judge(int sent, int lost, float percent) {
        return NightjarPolicyJni.lossWindowJudge(handle, sent, lost, percent);
    }

    @Override public void close() { reaper.close(); }
}
