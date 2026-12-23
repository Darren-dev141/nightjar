package com.limelight.binding.video;

import static org.junit.Assert.assertEquals;

import org.junit.Test;

/** Which looks at the screen show that Android's refresh rate setting doesn't hold it. */
public class UserLimitProofTest {
    @Test
    public void looksOfTwoStreamsArentTwoInARow() {
        // Each stream comes back from the lock screen, which ran at 120 Hz for a moment.
        UserLimitProof proof = new UserLimitProof();
        proof.note(10_000, false, 60f, 120f);
        proof.note(90_000, false, 60f, 120f);
        proof.note(91_000, false, 60f, 60f);
        assertEquals("one look in each stream", 60f, proof.limitHz(), 0f);

        proof.note(150_000, false, 60f, 120f);
        proof.note(151_000, false, 60f, 120f);
        assertEquals("two in the same stream", 0f, proof.limitHz(), 0f);
    }
}
