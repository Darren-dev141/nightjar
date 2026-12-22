package com.limelight.binding.video;

import org.junit.Test;

import static com.limelight.binding.video.StreamMagnifier.Support.*;
import static org.junit.Assert.*;

/** Which presenters can show the magnifier, and what the OpenGL one is told to draw. */
public class StreamMagnifierTest {
    private static final int[] FULL = {0, 0, 2000, 1000};

    @Test
    public void onlyARendererOfNightjarsOwnThatIsNotScannedOutWhileItDrawsHasTheLens() {
        assertEquals(AVAILABLE, StreamMagnifier.support(true, true, false, false));
        assertEquals(FRONT_BUFFER, StreamMagnifier.support(true, true, false, true));
        assertEquals(DIRECT, StreamMagnifier.support(true, false, false, false));
        assertEquals("Vulkan is chosen and not there yet", STARTING, StreamMagnifier.support(true, false, true, false));
        assertEquals("no stream yet", STARTING, StreamMagnifier.support(false, true, true, false));
    }

    @Test
    public void theSecondDrawIsThePictureEnlargedAboutTheSpotAndCutToTheLens() {
        // A lens at the top left enlarged about that corner. OpenGL counts from the bottom.
        assertArrayEquals(new int[] {0, -1000, 4000, 2000, 0, 600, 500, 400},
                new MagnifierLens(0, 0, .25f, .4f, 0, 0, 2).glPass(FULL, 2000, 1000, 16384));
        // At the bottom right that corner stays where it is.
        assertArrayEquals(new int[] {-2000, 0, 4000, 2000, 1500, 0, 500, 400},
                new MagnifierLens(.75f, .6f, .25f, .4f, 1, 1, 2).glPass(FULL, 2000, 1000, 16384));
        // Black bars: the picture's own rectangle grows, not the surface's.
        assertArrayEquals(new int[] {0, 200, 2000, 1200, 750, 300, 500, 400},
                new MagnifierLens(.375f, .3f, .25f, .4f, .5f, .5f, 2).glPass(new int[] {500, 350, 1000, 600}, 2000, 1000, 16384));
    }

    @Test
    public void theZoomStaysWithinTheLargestViewportAndNothingIsDrawnForNoLens() {
        int[] held = new MagnifierLens(0, 0, .25f, .4f, 0, 0, 6).glPass(FULL, 2000, 1000, 4096);
        assertEquals(4096, held[2]);
        assertEquals(2048, held[3]);
        assertNull(MagnifierLens.CLOSED.glPass(FULL, 2000, 1000, 4096));
        assertFalse(MagnifierLens.CLOSED.open());
        assertNull("off the surface", new MagnifierLens(1, 0, .25f, .4f, 1, 0, 2).glPass(FULL, 2000, 1000, 4096));
        assertNull("no picture", new MagnifierLens(0, 0, .25f, .4f, 0, 0, 2).glPass(new int[4], 2000, 1000, 4096));
    }
}
