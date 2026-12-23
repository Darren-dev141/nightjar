/** What the Work video decoder asks of Android's decoder: when it feeds it, and which pictures it shows. */
package com.limelight.workstation;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.graphics.SurfaceTexture;
import android.media.MediaCodec;
import android.media.MediaCrypto;
import android.media.MediaFormat;
import android.view.Surface;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.shadows.ShadowMediaCodec;
import org.robolectric.util.ReflectionHelpers;

import java.nio.ByteBuffer;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Deque;
import java.util.List;
import java.util.Map;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class, shadows = WorkMediaCodecTest.FakeCodec.class)
public class WorkMediaCodecTest {
    /** Decodes a picture into the buffer of its number, once {@link #decodes} lets it. */
    @Implements(MediaCodec.class)
    public static class FakeCodec extends ShadowMediaCodec {
        static boolean decodes;
        // How long after its start it has the first input buffer, and how long it was waited for.
        static long startupUs;
        static long waitedUs;
        // Started, then broken: every call for an input buffer throws, as Android's decoder does after an error.
        static boolean broken;
        static int released;
        static final Deque<Long> decoded = new ArrayDeque<>();
        static final List<Long> shown = new ArrayList<>();
        static final List<Long> skipped = new ArrayList<>();
        static final List<Long> shownAt = new ArrayList<>();

        static void reset() {
            decodes = true;
            startupUs = 0;
            waitedUs = 0;
            broken = false;
            released = 0;
            decoded.clear();
            shown.clear();
            skipped.clear();
            shownAt.clear();
        }

        @Implementation public void configure(MediaFormat format, Surface surface, MediaCrypto crypto, int flags) {}
        @Implementation public void start() {}
        @Implementation public void stop() {}
        @Implementation public void release() {
            released++;
        }
        @Implementation public int dequeueInputBuffer(long timeoutUs) {
            if (broken) throw new IllegalStateException("decoder error");
            waitedUs = Math.min(startupUs, waitedUs + timeoutUs);
            return waitedUs < startupUs ? MediaCodec.INFO_TRY_AGAIN_LATER : 0;
        }
        @Implementation public ByteBuffer getInputBuffer(int index) {
            return ByteBuffer.allocate(4096);
        }
        @Implementation public void queueInputBuffer(int index, int offset, int size, long timeUs, int flags) {
            decoded.addLast(timeUs);
        }
        @Implementation public int dequeueOutputBuffer(MediaCodec.BufferInfo info, long timeoutUs) {
            if (!decodes || decoded.isEmpty()) return MediaCodec.INFO_TRY_AGAIN_LATER;
            long number = decoded.removeFirst();
            info.set(0, 1, number, 0);
            return (int) number;
        }
        @Implementation public void releaseOutputBuffer(int index, boolean render) {
            (render ? shown : skipped).add((long) index);
        }
        @Implementation public void releaseOutputBuffer(int index, long timeNs) {
            shown.add((long) index);
            shownAt.add(timeNs);
        }
    }

    private final SurfaceTexture texture = new SurfaceTexture(0);
    private final Surface surface = new Surface(texture);
    private final List<Integer> asked = new ArrayList<>();
    private final WorkVideoDecoder decoder = new WorkVideoDecoder(() -> asked.add(1));

    @Before
    public void start() {
        FakeCodec.reset();
        decoder.setSurface(7, surface);
        asked.clear();
    }

    @After
    public void stop() {
        decoder.release();
        surface.release();
        texture.release();
    }

    private void picture(int number) {
        byte[] bytes = {0, 0, 0, 1, (byte) (number == 1 ? 0x65 : 0x41), 1};
        decoder.decode(new WorkVideoDecoder.Frame(7, 1, "h264", 1280, 720, 16_000L * number, number == 1,
                100L + number, number, bytes, 0, bytes.length));
    }

    /** Closing it would cost a new video, whose decoder starts just as slowly. */
    @Test
    public void aDecoderThatStartsSlowlyStillGetsItsKeyframe() {
        FakeCodec.startupUs = 50_000;
        picture(1);
        assertEquals(Collections.singletonList(1L), FakeCodec.shown);
        assertEquals(0, FakeCodec.released);
        assertEquals("nobody asks for another keyframe", 0, asked.size());

        picture(2);
        assertEquals(Arrays.asList(1L, 2L), FakeCodec.shown);
    }

    @Test
    public void aDecoderThatNeverTakesAPictureIsGivenUpOnce() {
        FakeCodec.startupUs = 10_000_000;
        picture(1);
        assertEquals(1, FakeCodec.released);
        assertEquals(1, asked.size());
        assertTrue("it had half a second", FakeCodec.waitedUs >= 500_000 && FakeCodec.waitedUs < 600_000);
    }

    /** Its keyframe is lost with it. Without another one the window would stay black. */
    @Test
    public void aDecoderThatFailsWhileItStartsIsReplaced() {
        FakeCodec.broken = true;
        picture(1);
        assertEquals(1, FakeCodec.released);
        assertEquals("another keyframe is asked for", 1, asked.size());

        FakeCodec.broken = false;
        picture(2);
        assertTrue("a delta can't open the next decoder", FakeCodec.shown.isEmpty());
        picture(1);
        assertEquals(1, FakeCodec.shown.size());
        assertEquals(1, FakeCodec.released);
        assertEquals(1, asked.size());
    }

    /** After a hiccup many pictures are ready at once. Shown one per refresh, the delay would stay. */
    @Test
    public void ofPicturesReadyTogetherOnlyTheNewestIsShown() {
        List<Long> confirmed = new ArrayList<>();
        decoder.setPresentationListener(new WorkVideoDecoder.FramePresentationListener() {
            @Override public boolean onFrameRendered(long window, long incarnation, long revision, int width, int height,
                    int frameWidth, int frameHeight) {
                confirmed.add(revision);
                return true;
            }
            @Override public void onPresentationBlanked(long window) { }
        });
        FakeCodec.decodes = false;
        for (int number = 1; number <= 8; number++) picture(number);
        assertTrue(FakeCodec.shown.isEmpty());

        FakeCodec.decodes = true;
        long before = System.nanoTime();
        decoder.drainOutput();
        assertEquals(Collections.singletonList(8L), FakeCodec.shown);
        assertEquals(Arrays.asList(1L, 2L, 3L, 4L, 5L, 6L, 7L), FakeCodec.skipped);
        assertEquals("the PC hears of the one on the screen", Collections.singletonList(108L), confirmed);
        assertTrue("those before it are done with",
                ReflectionHelpers.<Map<?, ?>>getField(decoder, "pendingSubmissions").isEmpty());
        assertEquals("with a time Android can compare", 1, FakeCodec.shownAt.size());
        assertTrue(FakeCodec.shownAt.get(0) >= before && FakeCodec.shownAt.get(0) <= System.nanoTime());

        picture(9);
        assertEquals(Arrays.asList(8L, 9L), FakeCodec.shown);
        assertEquals(Arrays.asList(108L, 109L), confirmed);
    }
}
