package com.limelight.utils;

import org.junit.Test;

import static org.junit.Assert.*;

/** From the frames' arrivals through {@link LateFrames} to {@code nightjar_policy::channel_scan}, whose rules its own tests cover. */
public class ChannelScanTest {
    /** 60 fps for 130 seconds. Every five seconds the router is away four times for {@code goneUs}, 225 ms apart. */
    private static ChannelScan.Beat watch(long goneUs) {
        try (LateFrames late = new LateFrames(new ChannelScan())) {
            long tickUs = 1_000_000;
            for (int n = 0; n < 130 * 60; n++) {
                long sentUs = n * 1_000_000L / 60, arrivedUs = sentUs;
                for (int away = 0; away < 4; away++) {
                    long leftUs = sentUs / 5_000_000 * 5_000_000 + away * 225_000L;
                    if (sentUs >= leftUs && sentUs < leftUs + goneUs) arrivedUs = leftUs + goneUs;
                }
                for (; tickUs <= arrivedUs; tickUs += 1_000_000) late.tick(tickUs);
                late.push(sentUs, 0, arrivedUs, 60);
            }
            return late.channelScan();
        }
    }

    @Test public void aRouterThatKeepsLeavingItsChannelIsFoundWithItsNumbers() {
        ChannelScan.Beat beat = watch(40_000);
        assertNotNull(beat);
        assertEquals(5_000, beat.returnsMs, 60);
        assertEquals(225, beat.apartMs, 12);
        assertEquals(35, beat.pauseMs, 6);
        assertNull("a steady stream has none", watch(0));
    }
}
