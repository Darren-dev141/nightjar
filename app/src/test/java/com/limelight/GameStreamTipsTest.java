package com.limelight;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import com.limelight.nvstream.jni.MoonBridge;

import org.junit.Test;

/** From when on a stream tells the stream tips what it runs with. */
public class GameStreamTipsTest {
    @Test
    public void whatTheStreamBeginsWithIsKnownBeforeItCounts() {
        int sdr = MoonBridge.VIDEO_FORMAT_MASK_H265 & ~MoonBridge.VIDEO_FORMAT_MASK_10BIT;
        int hdr = MoonBridge.VIDEO_FORMAT_MASK_10BIT;
        assertTrue(GameStreamTips.tellsSetup(sdr, 1920, false, 1));
        assertFalse("no decoder yet", GameStreamTips.tellsSetup(0, 1920, true, 60));
        assertFalse("no size yet", GameStreamTips.tellsSetup(sdr, 0, false, 1));
        assertFalse("HDR or not comes a moment later", GameStreamTips.tellsSetup(hdr, 1920, false, 1));
        assertTrue(GameStreamTips.tellsSetup(hdr, 1920, true, 2));
        assertTrue("a PC that never says", GameStreamTips.tellsSetup(hdr, 1920, false, 10));
    }
}
