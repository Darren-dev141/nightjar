package com.limelight.binding.video;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import com.limelight.binding.video.PackedHdr10Plus.State;

import org.junit.Test;

import java.util.ArrayList;
import java.util.List;

/** Which HDR10+ payload the output window of packed 4:4:4 holds when each picture is queued. */
public class PackedHdr10PlusTest {
    private static final byte[] DIM = {1}, BRIGHT = {2};

    private static final class FakeWindow implements PackedHdr10Plus.Window {
        final List<byte[]> calls = new ArrayList<>();
        int answer;
        boolean closed;

        @Override public int set(byte[] t35) {
            calls.add(t35);
            return answer;
        }

        @Override public void close() {
            closed = true;
        }
    }

    private final FakeWindow window = new FakeWindow();
    private final PackedHdr10Plus hdr10Plus = new PackedHdr10Plus(window);

    @Test
    public void everyPictureIsQueuedWithItsOwnFramesPayload() {
        hdr10Plus.note(1000, DIM);
        hdr10Plus.note(3000, BRIGHT);
        assertSame(BRIGHT, hdr10Plus.noted());
        // The decoder is behind the input: the bright scene's payload waits for its picture.
        hdr10Plus.present(1000, true);
        hdr10Plus.present(2000, true);
        assertEquals(1, window.calls.size());
        assertSame(DIM, window.calls.get(0));
        assertEquals(State.PASSED, hdr10Plus.state());
        hdr10Plus.present(3000, true);
        assertEquals(2, window.calls.size());
        assertSame(BRIGHT, window.calls.get(1));
    }

    @Test
    public void skippedPicturesTakeTheirPayloadsAlong() {
        hdr10Plus.note(1000, DIM);
        hdr10Plus.note(2000, BRIGHT);
        hdr10Plus.present(2500, true);
        assertEquals(1, window.calls.size());
        assertSame(BRIGHT, window.calls.get(0));
        // A picture whose time is unknown keeps what the window holds.
        hdr10Plus.present(-1, true);
        assertEquals(1, window.calls.size());
    }

    @Test
    public void aPcThatStopsMeasuringLeavesNoOldSceneBehind() {
        hdr10Plus.note(1000, DIM);
        hdr10Plus.note(2000, null);
        assertNull(hdr10Plus.noted());
        assertFalse(hdr10Plus.hasPassed());
        hdr10Plus.present(1000, true);
        hdr10Plus.present(2000, true);
        assertEquals(2, window.calls.size());
        assertNull(window.calls.get(1));
        assertEquals(State.NONE, hdr10Plus.state());
        assertTrue("the stream had HDR10+ all the same", hdr10Plus.hasPassed());
    }

    @Test
    public void aPictureTheMetadataDoesNotDescribeGoesOutWithoutIt() {
        hdr10Plus.note(1000, DIM);
        hdr10Plus.present(1000, false);
        assertTrue("nothing to clear on a window that never had any", window.calls.isEmpty());
        assertEquals(State.NONE, hdr10Plus.state());
        hdr10Plus.present(2000, true);
        hdr10Plus.present(3000, false);
        assertEquals(2, window.calls.size());
        assertNull(window.calls.get(1));
        assertEquals(State.NONE, hdr10Plus.state());
        hdr10Plus.present(4000, true);
        assertSame(DIM, window.calls.get(2));
    }

    @Test
    public void aRefusalIsKeptAndTheWindowIsLeftAlone() {
        window.answer = -2;
        hdr10Plus.note(1000, DIM);
        hdr10Plus.present(1000, true);
        assertEquals(State.REFUSED, hdr10Plus.state());
        hdr10Plus.note(2000, BRIGHT);
        hdr10Plus.present(2000, true);
        hdr10Plus.close();
        assertEquals(1, window.calls.size());
        assertTrue(window.closed);

        PackedHdr10Plus unreachable = new PackedHdr10Plus(null);
        unreachable.note(1000, DIM);
        unreachable.present(1000, true);
        assertEquals(State.REFUSED, unreachable.state());
        unreachable.close();
    }

    @Test
    public void closingTakesThePayloadOffTheWindow() {
        hdr10Plus.note(1000, DIM);
        hdr10Plus.present(1000, true);
        hdr10Plus.close();
        assertEquals(2, window.calls.size());
        assertNull(window.calls.get(1));
        assertTrue(window.closed);
    }

    @Test
    public void aDecoderThatStopsOutputDoesNotLetTheNotesGrow() {
        for (int i = 0; i < 1000; i++) hdr10Plus.note(i, new byte[] {(byte) i});
        hdr10Plus.present(1000, true);
        assertArrayEquals(new byte[] {(byte) 999}, window.calls.get(0));
    }

    @Test
    public void theStreamDetailsSayWhyThereIsNoHdr10Plus() {
        assertEquals("HDR10+", PackedHdr10Plus.describe(false, true, true, false, State.PASSED, false));
        assertEquals("HDR10, no HDR10+ in the stream yet",
                PackedHdr10Plus.describe(false, true, true, false, State.NONE, false));
        assertEquals("HDR10, no HDR10+ in the stream yet",
                PackedHdr10Plus.describe(false, true, true, false, null, false));
        assertEquals("a finished stream has no yet", "HDR10, no HDR10+ in the stream",
                PackedHdr10Plus.describe(false, true, true, false, State.NONE, true));
        assertEquals("HDR10, the color LUT leaves HDR10+ out",
                PackedHdr10Plus.describe(false, true, true, true, State.NONE, false));
        assertEquals("HDR10, this device's window does not take HDR10+ from an app",
                PackedHdr10Plus.describe(false, true, true, false, State.REFUSED, false));
        assertEquals("HDR10, this PC sends no HDR10+ with packed 4:4:4",
                PackedHdr10Plus.describe(false, true, false, false, null, false));
        assertEquals("HDR10, this screen reports no HDR10+",
                PackedHdr10Plus.describe(false, false, false, false, null, false));
        assertEquals("HDR10 (HDR10 only is chosen)", PackedHdr10Plus.describe(true, true, false, false, null, false));
    }
}
