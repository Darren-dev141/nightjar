package com.limelight.nvstream;

import org.junit.Test;

import static org.junit.Assert.*;

public class NvConnectionMuteAudioTest {
    @Test public void aMutedStreamAsksForNoPassthroughWithUncompressedAudioOn() {
        for (int channels : new int[] {2, 6, 8}) {
            assertEquals(0, NvConnection.audioPassthroughCodecs(true, true, channels));
            assertEquals(0, NvConnection.audioPassthroughCodecs(false, true, channels));
        }
    }
}
