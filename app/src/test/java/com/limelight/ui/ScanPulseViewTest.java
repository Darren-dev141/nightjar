package com.limelight.ui;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.preference.PreferenceManager;
import android.view.View;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;
import org.robolectric.shadows.ShadowLooper;

import java.util.ArrayList;
import java.util.List;

/**
 * First run's scan: still rings around the bird, each fainter than the one inside it, and a ruby one that runs outwards only
 * while the search runs, the view is shown and motion is allowed; a green dot for each PC found; one plain ring in high contrast.
 */
@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, application = Application.class, qualifiers = "w412dp-h915dp-port-night-mdpi")
public class ScanPulseViewTest {
    private static final int SIZE = 400;
    private static final int STEP = 18;

    private static Bitmap drawn(ScanPulseView pulse) {
        pulse.measure(View.MeasureSpec.makeMeasureSpec(SIZE, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(SIZE, View.MeasureSpec.EXACTLY));
        pulse.layout(0, 0, SIZE, SIZE);
        pulse.place(SIZE / 2f, SIZE / 2f, STEP);
        Bitmap out = Bitmap.createBitmap(SIZE, SIZE, Bitmap.Config.ARGB_8888);
        pulse.draw(new Canvas(out));
        return out;
    }

    /** The strongest alpha of each ring that a line straight down from the bird crosses. */
    private static List<Integer> crossed(Bitmap picture) {
        List<Integer> rings = new ArrayList<>();
        int most = 0;
        for (int y = SIZE / 2 + STEP - 3; y < SIZE; y++) {
            int alpha = picture.getPixel(SIZE / 2, y) >>> 24;
            if (alpha > 2) {
                most = Math.max(most, alpha);
            } else if (most > 0) {
                rings.add(most);
                most = 0;
            }
        }
        return rings;
    }

    private static int green(ScanPulseView pulse, Bitmap picture) {
        int color = MaterialColors.getColor(pulse, R.attr.glassOk);
        int count = 0;
        for (int x = 0; x < SIZE; x++) {
            for (int y = 0; y < SIZE; y++) if (picture.getPixel(x, y) == color) count++;
        }
        return count;
    }

    @Test
    public void theRubyRingLeavesTheBirdsOwnRingAndEndsAtTheLast() {
        assertEquals(40f, ScanPulseView.sweep(0f, 40f), 0f);
        assertEquals(400f, ScanPulseView.sweep(1f, 40f), 1e-3f);
        for (int i = 1; i <= 100; i++) {
            assertTrue("only outward", ScanPulseView.sweep(i / 100f, 40f) > ScanPulseView.sweep((i - 1) / 100f, 40f));
        }
        assertEquals("slow: its way takes 4.2 s", 4200, ScanPulseView.LOOP_MS);
    }

    @Test
    public void ringsGetFainterTowardsTheEdge() {
        assertEquals(1f, ScanPulseView.strength(0f), 0f);
        assertEquals(0f, ScanPulseView.strength(1f), 0f);
        for (int i = 1; i <= 100; i++) {
            assertTrue(ScanPulseView.strength(i / 100f) < ScanPulseView.strength((i - 1) / 100f));
        }
    }

    @Test
    public void atRestTheRingsStandAroundTheBird() {
        try (var controller = Robolectric.buildActivity(MotionTest.Screen.class).setup()) {
            ScanPulseView pulse = new ScanPulseView(controller.get());
            Bitmap picture = drawn(pulse);
            assertEquals("the bird is solid", 255, picture.getPixel(SIZE / 2, SIZE / 2) >>> 24);
            List<Integer> rings = crossed(picture);
            assertTrue("the last may be too faint to count: " + rings, rings.size() >= ScanPulseView.RINGS - 1);
            assertTrue("fainter outwards: " + rings, rings.get(0) > rings.get(rings.size() - 1));
            assertFalse(pulse.isPulsing());
        }
    }

    @Test
    public void aPageWithoutRoomForItStaysEmpty() {
        try (var controller = Robolectric.buildActivity(MotionTest.Screen.class).setup()) {
            ScanPulseView pulse = new ScanPulseView(controller.get());
            drawn(pulse);
            pulse.place(SIZE / 2f, SIZE / 2f, 0f);
            Bitmap out = Bitmap.createBitmap(SIZE, SIZE, Bitmap.Config.ARGB_8888);
            pulse.draw(new Canvas(out));
            assertEquals(0, out.getPixel(SIZE / 2, SIZE / 2));
        }
    }

    @Test
    public void eachFoundPcIsAGreenDot() {
        try (var controller = Robolectric.buildActivity(MotionTest.Screen.class).setup()) {
            ScanPulseView pulse = new ScanPulseView(controller.get());
            assertEquals(0, green(pulse, drawn(pulse)));
            int before = 0;
            for (int found = 1; found <= 3; found++) {
                pulse.setFound(found);
                int now = green(pulse, drawn(pulse));
                assertTrue("one more dot with PC " + found, now > before + 50);
                before = now;
            }
            pulse.setFound(12);
            assertEquals("a long list adds no more", before, green(pulse, drawn(pulse)));
        }
    }

    @Test
    public void inHighContrastItIsOnePlainRing() {
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication())
                .edit().putBoolean(AppTheme.HIGH_CONTRAST, true).commit();
        try (var controller = Robolectric.buildActivity(MotionTest.Screen.class).setup().visible()) {
            ScanPulseView pulse = new ScanPulseView(controller.get());
            controller.get().setContentView(pulse);
            pulse.setScanning(true);
            ShadowLooper.idleMainLooper();
            assertFalse("and it does not move", pulse.isPulsing());
            List<Integer> rings = crossed(drawn(pulse));
            assertEquals(1, rings.size());
            assertTrue(rings.get(0) > 200);
        }
    }

    @Test
    public void itMovesOnlyWhileItScansAndIsShown() {
        try (var controller = Robolectric.buildActivity(MotionTest.Screen.class).setup().visible()) {
            ScanPulseView pulse = new ScanPulseView(controller.get());
            pulse.setScanning(true);
            assertFalse("not off screen", pulse.isPulsing());
            controller.get().setContentView(pulse);
            ShadowLooper.idleMainLooper();
            assertTrue(pulse.isPulsing());
            pulse.setVisibility(View.GONE);
            assertFalse("a PC was found: the page with the pulse is gone", pulse.isPulsing());
            pulse.setVisibility(View.VISIBLE);
            assertTrue(pulse.isPulsing());
            pulse.setScanning(false);
            assertFalse("discovery stopped", pulse.isPulsing());
        }
    }

    @Test
    public void withReducedMotionItStandsStill() {
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication())
                .edit().putString(Motion.REDUCE_MOTION, Motion.REDUCE).commit();
        try (var controller = Robolectric.buildActivity(MotionTest.Screen.class).setup().visible()) {
            ScanPulseView pulse = new ScanPulseView(controller.get());
            controller.get().setContentView(pulse);
            pulse.setScanning(true);
            ShadowLooper.idleMainLooper();
            assertFalse(pulse.isPulsing());
            int still = crossed(drawn(pulse)).size();
            pulse.setScanning(false);
            assertEquals("the ruby ring stands among the others while the search runs", crossed(drawn(pulse)).size() + 1, still);
        }
    }
}
