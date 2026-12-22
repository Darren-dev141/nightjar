package com.limelight;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import com.limelight.nvstream.jni.MoonBridge;

import org.junit.Test;

/** From when on a stream tells the stream tips what it runs with. */
public class GameStreamTipsTest {
    @Test
    public void whatTheStreamBeginsWithIsKnownBeforeItCounts() {
        int hevc = MoonBridge.VIDEO_FORMAT_MASK_H265;
        assertTrue(GameStreamTips.tellsSetup(hevc, 1920, 1));
        assertFalse("no decoder yet", GameStreamTips.tellsSetup(0, 1920, 60));
        assertFalse("no size yet", GameStreamTips.tellsSetup(hevc, 0, 1));
        assertTrue("a decoder that never tells its size", GameStreamTips.tellsSetup(hevc, 0, 10));
    }
}
