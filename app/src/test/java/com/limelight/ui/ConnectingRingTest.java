package com.limelight.ui;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.view.View;

import android.preference.PreferenceManager;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

/** The small ring before the PC's name: a faint track, one ruby arc about its top, and nothing in the middle. */
@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, application = Application.class, qualifiers = "w412dp-h915dp-port-night-mdpi")
public class ConnectingRingTest {
    private static final int SIZE = 64;
    private static final float RADIUS = ConnectingRing.radius(SIZE, SIZE, ConnectingRing.STROKE_DP);

    private static Bitmap drawn(ConnectingRing ring) {
        ring.measure(View.MeasureSpec.makeMeasureSpec(SIZE, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(SIZE, View.MeasureSpec.EXACTLY));
        ring.layout(0, 0, SIZE, SIZE);
        Bitmap out = Bitmap.createBitmap(SIZE, SIZE, Bitmap.Config.ARGB_8888);
        ring.draw(new Canvas(out));
        return out;
    }

    /** The strongest alpha across the ring's stroke on the line from the middle at {@code degrees} (0 is the top, clockwise). */
    private static int inkAt(Bitmap picture, float degrees) {
        int most = 0;
        for (float r = RADIUS - 2f; r <= RADIUS + 1f; r += .5f) {
            int x = (int) (SIZE / 2f + r * (float) Math.sin(Math.toRadians(degrees)));
            int y = (int) (SIZE / 2f - r * (float) Math.cos(Math.toRadians(degrees)));
            most = Math.max(most, picture.getPixel(x, y) >>> 24);
        }
        return most;
    }

    @Test
    public void theRingKeepsItsStrokeInsideTheView() {
        assertEquals(6.75f, ConnectingRing.radius(16, 16, 2.5f), 0f);
        assertEquals("the shorter side decides", 4.75f, ConnectingRing.radius(16, 12, 2.5f), 0f);
        assertEquals(0f, ConnectingRing.radius(0, 0, 2.5f), 0f);
    }

    @Test
    public void aFaintTrackAndAnArcAboutTheTop() {
        try (var controller = Robolectric.buildActivity(MotionTest.Screen.class).setup()) {
            Bitmap picture = drawn(new ConnectingRing(controller.get()));
            int track = inkAt(picture, 180f);
            assertTrue("a whole ring is there, faint: " + track, track > 0 && track < 60);
            assertEquals("the same all round, away from the arc", track, inkAt(picture, 120f), 4);
            for (float at : new float[] {0f, -ConnectingRing.ARC_DEGREES / 2f + 8f, ConnectingRing.ARC_DEGREES / 2f - 8f}) {
                assertTrue("the arc is ink at " + at, inkAt(picture, at) > 200);
            }
            assertEquals("nothing in the middle", 0, picture.getPixel(SIZE / 2, SIZE / 2) >>> 24);
        }
    }

    @Test
    public void inHighContrastTheTrackIsPlainToSee() {
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication())
                .edit().putBoolean(AppTheme.HIGH_CONTRAST, true).commit();
        try (var controller = Robolectric.buildActivity(MotionTest.Screen.class).setup()) {
            Bitmap picture = drawn(new ConnectingRing(controller.get()));
            assertTrue(inkAt(picture, 0f) > 200);
            assertTrue("the track is the rim", inkAt(picture, 180f) > 100);
        }
    }

    @Test
    public void itTurnsOnlyWhileItIsShownAndMotionIsOn() {
        try (var controller = Robolectric.buildActivity(MotionTest.Screen.class).setup().visible()) {
            ConnectingRing ring = new ConnectingRing(controller.get());
            assertFalse("not before it is asked to", ring.isTurning());
            ring.setMoving(true);
            assertFalse("not off screen", ring.isTurning());
            controller.get().setContentView(ring);
            org.robolectric.shadows.ShadowLooper.idleMainLooper();
            assertTrue(ring.isTurning());
            ring.setVisibility(View.INVISIBLE);
            assertFalse("a hidden ring costs nothing", ring.isTurning());
            ring.setVisibility(View.VISIBLE);
            ring.setMoving(false);
            assertFalse(ring.isTurning());
        }
    }

    @Test
    public void withReducedMotionItRests() {
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication())
                .edit().putString(Motion.REDUCE_MOTION, Motion.REDUCE).commit();
        try (var controller = Robolectric.buildActivity(MotionTest.Screen.class).setup().visible()) {
            ConnectingRing ring = new ConnectingRing(controller.get());
            controller.get().setContentView(ring);
            ring.setMoving(true);
            org.robolectric.shadows.ShadowLooper.idleMainLooper();
            assertFalse(ring.isTurning());
        }
    }
}
