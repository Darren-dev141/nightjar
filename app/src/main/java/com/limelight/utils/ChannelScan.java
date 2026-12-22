package com.limelight.utils;

import com.limelight.nvstream.jni.HandleReaper;
import com.limelight.nvstream.jni.NightjarPolicyJni;

/**
 * Whether the Wi-Fi router keeps leaving its channel to listen to others, decided by {@code nightjar_policy::channel_scan}
 * as on the desktop: short stalls at one distance, in series that return at another.
 */
public final class ChannelScan implements LateFrames.Stalls {
    /** The two distances of the stalls and how long one lasts, in milliseconds. */
    public static final class Beat {
        /** From one series of stalls to the next. */
        public final int returnsMs;
        /** From one stall to the next within a series. */
        public final int apartMs;
        public final int pauseMs;

        public Beat(int returnsMs, int apartMs, int pauseMs) {
            this.returnsMs = returnsMs;
            this.apartMs = apartMs;
            this.pauseMs = pauseMs;
        }
    }

    private final long handle = NightjarPolicyJni.channelScanCreate();
    private final HandleReaper.Token reaper =
            HandleReaper.register(this, handle, NightjarPolicyJni::channelScanDestroy);

    @Override public void stall(long dueUs, long lateUs) {
        NightjarPolicyJni.channelScanStall(handle, dueUs, lateUs);
    }

    @Override public Beat tick(long nowUs) {
        int[] beat = NightjarPolicyJni.channelScanTick(handle, nowUs);
        return beat == null || beat.length < 3 ? null : new Beat(beat[0], beat[1], beat[2]);
    }

    @Override public void close() { reaper.close(); }
}
