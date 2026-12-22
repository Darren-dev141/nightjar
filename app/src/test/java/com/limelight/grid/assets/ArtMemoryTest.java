/** How much decoded artwork each kind of device keeps, and that letting go of it frees everything but what a screen shows. */
package com.limelight.grid.assets;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.ComponentCallbacks2;
import android.graphics.Bitmap;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.util.Map;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class)
public class ArtMemoryTest {
    private static final long MB = 1024 * 1024;
    private static final long HEAP = 256 * MB;
    /** What a cover takes decoded: 300 x 450 in 32 bits. */
    private static final int COVER = 300 * 450 * 4;

    private final ArtCache covers = new ArtCache(ArtMemory.Kind.COVERS);
    private final ArtCache wide = new ArtCache(ArtMemory.Kind.WIDE);

    @Before
    public void aBoxWithTwoGigabytes() {
        ArtMemory.fit(1900 * MB, false, HEAP, 34);
    }

    @After
    public void forget() {
        covers.clear();
        wide.clear();
        ArtMemory.fit(0, true, HEAP, 34);
    }

    private static Bitmap cover() {
        return Bitmap.createBitmap(300, 450, Bitmap.Config.ARGB_8888);
    }

    @Test
    public void aSmallDeviceKeepsLessThanOneWithRoom() {
        Map<ArtMemory.Kind, Integer> small = ArtMemory.shares(1900 * MB, false, HEAP, 34);
        Map<ArtMemory.Kind, Integer> medium = ArtMemory.shares(3700 * MB, false, HEAP, 34);
        Map<ArtMemory.Kind, Integer> large = ArtMemory.shares(7600 * MB, false, HEAP, 34);
        for (ArtMemory.Kind kind : ArtMemory.Kind.values()) {
            assertTrue(kind.name(), small.get(kind) < large.get(kind));
            assertTrue(kind.name(), medium.get(kind) <= large.get(kind));
        }
        assertTrue("two screens of a TV's covers", small.get(ArtMemory.Kind.COVERS) >= 42 * COVER);
        assertEquals("Android's own low memory mark counts whatever the total says", small,
                ArtMemory.shares(3700 * MB, true, HEAP, 34));
    }

    @Test
    public void beforeAndroid8TheArtworkTakesAQuarterOfTheJavaHeapAtMost() {
        long all = 0;
        for (int bytes : ArtMemory.shares(1900 * MB, false, 96 * MB, 25).values()) all += bytes;
        assertTrue(String.valueOf(all), all <= 24 * MB);
    }

    @Test
    public void theCoversOfALongLibraryStayWithinTheShare() {
        for (int i = 0; i < 300; i++) covers.put("game-" + i, cover());
        assertTrue(covers.size() <= ArtMemory.bytesFor(ArtMemory.Kind.COVERS));
    }

    /** A screen keeps drawing what Android made the cache drop; binding its cards again must not decode and fade it in. */
    @Test
    public void whatAScreenShowsIsStillFoundAfterMemoryWasReleased() {
        Bitmap onScreen = cover();
        covers.put("shown", onScreen);
        Bitmap stage = cover();
        wide.put("stage", stage);

        ArtMemory.streamStarts();
        assertEquals("the stream has the memory", 0, covers.size());
        assertEquals(0, wide.size());

        assertSame(onScreen, covers.find("shown"));
        assertSame(stage, wide.find("stage"));
        assertEquals("and is kept again", COVER, covers.size());
    }

    @Test
    public void aStartedOverCacheForgetsWhatIsOnTheScreenToo() {
        Bitmap onScreen = cover();
        covers.put("shown", onScreen);
        covers.clear();
        assertNull(covers.find("shown"));
    }

    @Test
    public void theMorePressureTheMoreGoes() {
        fill();
        ArtMemory.trim(ComponentCallbacks2.TRIM_MEMORY_RUNNING_MODERATE);
        assertTrue(covers.size() > 0 && covers.size() <= ArtMemory.bytesFor(ArtMemory.Kind.COVERS) / 2);
        assertTrue(wide.size() > 0);
        fill();
        ArtMemory.trim(ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN);
        assertTrue("the way back to the library stays short", covers.size() > 0);
        assertEquals(0, wide.size());
        fill();
        ArtMemory.trim(ComponentCallbacks2.TRIM_MEMORY_BACKGROUND);
        assertEquals(0, covers.size());
    }

    @Test
    public void aDeviceWithRoomKeepsSomeCoversThroughAStream() {
        ArtMemory.fit(7600 * MB, false, HEAP, 34);
        fill();
        ArtMemory.streamStarts();
        assertTrue(covers.size() > 0);
        assertEquals(0, wide.size());
    }

    private void fill() {
        for (int i = 0; i < 60; i++) covers.put("game-" + i, cover());
        for (int i = 0; i < 8; i++) wide.put("wide-" + i, cover());
    }
}
