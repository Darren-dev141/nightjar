/**
 * Unit and Robolectric tests for Android HDR display calibration: PQ/F16 swatch conversion,
 * unobstructed viewport geometry, SharedPreferences + JNI store persistence, controller/D-pad
 * activity navigation, and calibrated DisplayCaps reporting.
 */
package com.limelight;

import android.app.Application;
import android.content.Context;
import android.view.KeyEvent;
import android.view.View;

import com.limelight.binding.video.DisplayCapsReporter;
import com.limelight.nvstream.jni.Json;
import com.limelight.preferences.StreamScreen;
import com.limelight.ui.HdrCalibrationPatternView;
import com.limelight.utils.HdrBrightness;
import com.limelight.utils.HdrCalibrationStore;

import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;

import java.util.concurrent.atomic.AtomicReference;

import static org.junit.Assert.*;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class,
        shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class HdrCalibrationTest {
    private static Context app() {
        return RuntimeEnvironment.getApplication();
    }

    @After
    public void tearDown() {
        app().getSharedPreferences("hdr_calibration", Context.MODE_PRIVATE).edit().clear().commit();
    }

    @Test
    public void floatToHalfMatchesIeee754Binary16() {
        assertEquals((short) 0x0000, HdrCalibrationPatternView.floatToHalf(0.0f));
        assertEquals((short) 0x3C00, HdrCalibrationPatternView.floatToHalf(1.0f));
        assertEquals((short) 0x3800, HdrCalibrationPatternView.floatToHalf(0.5f));
        assertEquals((short) 0xBC00, HdrCalibrationPatternView.floatToHalf(-1.0f));
        assertEquals((short) 0x4A40, HdrCalibrationPatternView.floatToHalf(12.5f));
        assertEquals((short) 0x7C00, HdrCalibrationPatternView.floatToHalf(Float.POSITIVE_INFINITY));
        assertEquals((short) 0x7C00, HdrCalibrationPatternView.floatToHalf(100000.0f));
    }

    @Test
    public void patternRectsRespectHudInsetAndFullFrameMode() {
        HdrCalibrationPatternView.PatternRects windowed =
                HdrCalibrationPatternView.computeRects(1920, 1080, 320, false);
        assertTrue("10% window stays above bottom HUD", windowed.outer.bottom <= 1080 - 320);
        assertTrue("inner target fits inside outer patch", windowed.outer.contains(windowed.inner));
        assertTrue("outer width positive", windowed.outer.width() > 100);
        assertTrue("inner width smaller than outer", windowed.inner.width() < windowed.outer.width());

        HdrCalibrationPatternView.PatternRects fullFrame =
                HdrCalibrationPatternView.computeRects(1920, 1080, 320, true);
        assertEquals(0, fullFrame.outer.left);
        assertEquals(0, fullFrame.outer.top);
        assertEquals(1920, fullFrame.outer.right);
        assertEquals(1080, fullFrame.outer.bottom);
        assertTrue("full-frame inner target stays above HUD", fullFrame.inner.bottom <= 1080 - 320);
        assertTrue("full-frame inner square is non-empty", fullFrame.inner.width() >= 100);
    }

    @Test
    public void storePersistsPerDisplayAndNormalizesBounds() {
        assertNull(HdrCalibrationStore.get(app(), StreamScreen.BUILT_IN));
        HdrCalibrationStore.Volume oled = new HdrCalibrationStore.Volume(0, 1450, 260);
        HdrCalibrationStore.save(app(), StreamScreen.BUILT_IN, "OLED Panel", oled);
        assertEquals(oled, HdrCalibrationStore.get(app(), StreamScreen.BUILT_IN));

        HdrCalibrationStore.Volume tv = new HdrCalibrationStore.Volume(50, 3500, 1200);
        HdrCalibrationStore.save(app(), "external:LG OLED", "LG OLED", tv);
        assertEquals(tv, HdrCalibrationStore.get(app(), "external:LG OLED"));
        assertEquals(oled, HdrCalibrationStore.get(app(), StreamScreen.BUILT_IN));

        // Clamped invariants: peak 200..=4000, max_fall 100..=min(2000, peak), min 0..=500.
        HdrCalibrationStore.Volume clamped = new HdrCalibrationStore.Volume(999, 300, 1800);
        assertEquals(500, clamped.minMillinits);
        assertEquals(300, clamped.peakNits);
        assertEquals(300, clamped.maxFallNits);

        HdrBrightness brightness = tv.toHdrBrightness();
        assertNotNull(brightness);
        assertEquals(3500f, brightness.maxNits, 0.01f);
        assertEquals(1200f, brightness.maxFullFrameNits, 0.01f);

        HdrCalibrationStore.clear(app(), StreamScreen.BUILT_IN);
        assertNull(HdrCalibrationStore.get(app(), StreamScreen.BUILT_IN));
        assertEquals(tv, HdrCalibrationStore.get(app(), "external:LG OLED"));
    }

    @Test
    public void jniPatternPolicyMatchesExpectedStepsAndMonotonicPq() {
        HdrCalibrationStore.PatternState minStep =
                HdrCalibrationStore.pattern(HdrCalibrationStore.STEP_MIN_LUMINANCE, HdrCalibrationStore.Volume.DEFAULT);
        assertNotNull(minStep);
        assertFalse(minStep.fullFrame);
        assertEquals("min step inner target is pure black", 0, minStep.innerTarget.pq10);
        assertTrue("min step outer patch brighter than pure black inner target",
                minStep.outerPatch.pq10 > minStep.innerTarget.pq10);

        HdrCalibrationStore.PatternState peakStep =
                HdrCalibrationStore.pattern(HdrCalibrationStore.STEP_PEAK_LUMINANCE,
                        new HdrCalibrationStore.Volume(0, 1000, 400));
        assertNotNull(peakStep);
        assertFalse(peakStep.fullFrame);
        assertTrue("1000 nits PQ10 near 769", Math.abs(peakStep.outerPatch.pq10 - 769) <= 2);
        assertTrue("peak clip target exceeds outer patch",
                peakStep.innerTarget.nits > peakStep.outerPatch.nits);

        HdrCalibrationStore.PatternState fallStep =
                HdrCalibrationStore.pattern(HdrCalibrationStore.STEP_MAX_FULL_FRAME,
                        new HdrCalibrationStore.Volume(0, 1000, 400));
        assertNotNull(fallStep);
        assertTrue(fallStep.fullFrame);
        assertEquals(400, fallStep.currentRaw);
        assertEquals(1000, fallStep.maxRaw);
    }

    /** Next is the only way on by touch: long labels, a saved calibration and large text must leave it on the screen. */
    @Test
    @Config(qualifiers = "de-w360dp-h740dp-port-xhdpi")
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    public void nextStaysOnANarrowScreen() {
        assertEveryButtonIsOnTheScreen();
        assertWordsAreAStopOnlyToScrollThem(false);
    }

    @Test
    @Config(qualifiers = "de-w740dp-h360dp-land-xhdpi", fontScale = 1.5f)
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    public void nextStaysOnALowScreenWithLargeText() {
        assertEveryButtonIsOnTheScreen();
        assertWordsAreAStopOnlyToScrollThem(true);
    }

    /** A remote or a pad stops on the words only while some are out of sight, and then its keys scroll them (nightjar#448). */
    private static void assertWordsAreAStopOnlyToScrollThem(boolean outOfSight) {
        try (ActivityController<HdrCalibrationActivity> controller =
                     Robolectric.buildActivity(HdrCalibrationActivity.class).setup().visible()) {
            org.robolectric.shadows.ShadowLooper.idleMainLooper();
            android.widget.ScrollView words = controller.get().findViewById(R.id.hdr_cal_words);
            words.setSmoothScrollingEnabled(false);
            assertEquals(outOfSight, words.canScrollVertically(1));
            assertEquals(outOfSight, words.isFocusable());
            if (!outOfSight) return;
            com.limelight.ui.TvScreensPreviewTest.leaveTouchMode(controller.get());
            assertTrue(words.requestFocus());
            controller.get().dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_DOWN));
            assertTrue(words.getScrollY() > 0);
        }
    }

    private static void assertEveryButtonIsOnTheScreen() {
        try (ActivityController<HdrCalibrationActivity> controller =
                     Robolectric.buildActivity(HdrCalibrationActivity.class).setup().visible()) {
            HdrCalibrationActivity activity = controller.get();
            activity.findViewById(R.id.hdr_cal_clear).setVisibility(View.VISIBLE);
            org.robolectric.shadows.ShadowLooper.idleMainLooper();
            View root = activity.findViewById(R.id.hdr_cal_root);
            for (int id : new int[] {R.id.hdr_cal_fine_down, R.id.hdr_cal_fine_up, R.id.hdr_cal_back,
                    R.id.hdr_cal_reset, R.id.hdr_cal_enter_values, R.id.hdr_cal_clear, R.id.hdr_cal_next}) {
                android.widget.TextView button = activity.findViewById(id);
                android.graphics.Rect seen = new android.graphics.Rect();
                assertTrue(button.getText().toString(), button.getLocalVisibleRect(seen));
                assertEquals(button.getText().toString(), button.getWidth(), seen.width());
                assertEquals(button.getText().toString(), button.getHeight(), seen.height());
                assertEquals("on one line: " + button.getText(), 1, button.getLineCount());
            }
            assertTrue(root.getHeight() > 0);
        }
    }

    @Test
    public void activitySupportsDpadGamepadSteppingSaveReloadAndClear() {
        try (ActivityController<HdrCalibrationActivity> controller =
                     Robolectric.buildActivity(HdrCalibrationActivity.class).setup()) {
            HdrCalibrationActivity activity = controller.get();
            assertEquals(HdrCalibrationStore.STEP_MIN_LUMINANCE, activity.currentStep());
            assertEquals(5, activity.currentVolume().minMillinits);
            assertEquals(View.GONE, activity.findViewById(R.id.hdr_cal_clear).getVisibility());
            assertEquals("TalkBack names the slider", activity.getString(R.string.hdr_calibration_step_min_title),
                    String.valueOf(activity.findViewById(R.id.hdr_cal_slider).getContentDescription()));

            // Fine (+1 millinit below 20) and coarse (+10 millinits below 50) stepping via D-pad / shoulder buttons.
            assertTrue(activity.onKeyDown(KeyEvent.KEYCODE_DPAD_RIGHT,
                    new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_RIGHT)));
            assertEquals(6, activity.currentVolume().minMillinits);

            assertTrue(activity.onKeyDown(KeyEvent.KEYCODE_BUTTON_R1,
                    new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_R1)));
            assertEquals(16, activity.currentVolume().minMillinits);

            // Reset step restores default min_millinits = 5.
            assertTrue(activity.onKeyDown(KeyEvent.KEYCODE_BUTTON_X,
                    new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_X)));
            assertEquals(5, activity.currentVolume().minMillinits);

            // Coarse step down clamps to true OLED 0.000 nits.
            assertTrue(activity.onKeyDown(KeyEvent.KEYCODE_BUTTON_L1,
                    new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_L1)));
            assertEquals(0, activity.currentVolume().minMillinits);

            // Advance to Step 2 (Peak) via A / OK.
            assertTrue(activity.onKeyDown(KeyEvent.KEYCODE_BUTTON_A,
                    new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_A)));
            assertEquals(HdrCalibrationStore.STEP_PEAK_LUMINANCE, activity.currentStep());

            // Raise peak coarse +100 (1000 -> 1100) then fine +10 (1110).
            assertTrue(activity.onKeyDown(KeyEvent.KEYCODE_BUTTON_R1,
                    new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_R1)));
            assertTrue(activity.onKeyDown(KeyEvent.KEYCODE_DPAD_RIGHT,
                    new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_RIGHT)));
            assertEquals(1110, activity.currentVolume().peakNits);

            // Advance to Step 3 (Full-frame) and go back once via B, then forward again.
            assertTrue(activity.onKeyDown(KeyEvent.KEYCODE_DPAD_CENTER,
                    new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_CENTER)));
            assertEquals(HdrCalibrationStore.STEP_MAX_FULL_FRAME, activity.currentStep());
            assertTrue(activity.onKeyDown(KeyEvent.KEYCODE_BUTTON_B,
                    new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_B)));
            assertEquals(HdrCalibrationStore.STEP_PEAK_LUMINANCE, activity.currentStep());
            assertTrue(activity.onKeyDown(KeyEvent.KEYCODE_DPAD_CENTER,
                    new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_CENTER)));
            assertEquals(HdrCalibrationStore.STEP_MAX_FULL_FRAME, activity.currentStep());

            // Raise full-frame coarse +100 (400 -> 500) and save on Step 3.
            assertTrue(activity.onKeyDown(KeyEvent.KEYCODE_BUTTON_R1,
                    new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_R1)));
            assertEquals(500, activity.currentVolume().maxFallNits);

            assertTrue(activity.onKeyDown(KeyEvent.KEYCODE_BUTTON_A,
                    new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_A)));
            assertTrue(activity.isFinishing());
        }

        HdrCalibrationStore.Volume saved = HdrCalibrationStore.getForCurrentDisplay(app());
        assertEquals(new HdrCalibrationStore.Volume(0, 1110, 500), saved);

        // Re-opening loads saved values, shows Clear saved, and clearing wipes persistence.
        try (ActivityController<HdrCalibrationActivity> controller =
                     Robolectric.buildActivity(HdrCalibrationActivity.class).setup()) {
            HdrCalibrationActivity activity = controller.get();
            assertEquals(new HdrCalibrationStore.Volume(0, 1110, 500), activity.currentVolume());
            View clearBtn = activity.findViewById(R.id.hdr_cal_clear);
            assertEquals(View.VISIBLE, clearBtn.getVisibility());
            clearBtn.performClick();
            assertEquals(View.GONE, clearBtn.getVisibility());
            assertNull(HdrCalibrationStore.getForCurrentDisplay(app()));
        }
    }

    @Test
    public void displayCapsReporterUpdateCalibratedPreservesHighPeakAndOledBlack() {
        AtomicReference<float[]> sent = new AtomicReference<>();
        DisplayCapsReporter reporter = new DisplayCapsReporter((hdr, max, avg, min) -> {
            sent.set(new float[] {hdr ? 1f : 0f, max, avg, min});
            return true;
        });
        DisplayCapsReporter.Caps caps = reporter.updateCalibrated("0:1080x1920", true, 3500f, 1200f, 0f);
        assertNotNull(caps);
        assertTrue(caps.hdr);
        assertEquals(3500f, caps.maxNits, 0.01f);
        assertEquals(1200f, caps.maxAverageNits, 0.01f);
        assertEquals(0f, caps.minNits, 0.0001f);
        assertNotNull(sent.get());
        assertEquals(3500f, sent.get()[1], 0.01f);
        assertEquals(1200f, sent.get()[2], 0.01f);
        assertEquals(0f, sent.get()[3], 0.0001f);
    }

    @Test
    public void patternFromReplyHandlesNullErrorAndIncompleteJniPayloadsWithoutThrowing() {
        assertNull(HdrCalibrationStore.patternFromReply(null));
        assertNull(HdrCalibrationStore.patternFromReply(Json.parseObject("{\"error\":\"jni failure\"}")));
        assertNull(HdrCalibrationStore.patternFromReply(Json.parseObject("{\"ok\":null}")));
        assertNull(HdrCalibrationStore.patternFromReply(Json.parseObject("{\"ok\":\"not-an-object\"}")));
        assertNull(HdrCalibrationStore.patternFromReply(Json.parseObject("{\"ok\":{\"step\":0}}")));
    }

    @Test
    public void directNumericInputParsesClampsAndAppliesCalibrationVolume() {
        HdrCalibrationStore.Volume base = HdrCalibrationStore.Volume.DEFAULT;
        assertEquals(new HdrCalibrationStore.Volume(200, 600, 400),
                HdrCalibrationActivity.parseNumericVolume("0.200", "600", "400", base));
        // European decimal comma and blank fallback fields.
        assertEquals(new HdrCalibrationStore.Volume(2, 800, 400),
                HdrCalibrationActivity.parseNumericVolume("0,002", "800", "", base));
        // Out-of-range values (including numbers exceeding 32-bit int max) clamp to maximums;
        // negative or non-numeric values reject.
        assertEquals(new HdrCalibrationStore.Volume(500, 4000, 2000),
                HdrCalibrationActivity.parseNumericVolume("9.0", "9000", "5000", base));
        assertEquals(new HdrCalibrationStore.Volume(500, 4000, 2000),
                HdrCalibrationActivity.parseNumericVolume("3000000", "3000000000", "3000000000", base));
        assertNull(HdrCalibrationActivity.parseNumericVolume("-0.1", "800", "400", base));
        assertNull(HdrCalibrationActivity.parseNumericVolume("0.002", "abc", "400", base));

        try (ActivityController<HdrCalibrationActivity> controller =
                     Robolectric.buildActivity(HdrCalibrationActivity.class).setup()) {
            HdrCalibrationActivity activity = controller.get();
            assertTrue(activity.applyNumericValues("0.002", "800", "400"));
            assertEquals(new HdrCalibrationStore.Volume(2, 800, 400), activity.currentVolume());
            assertFalse(activity.applyNumericValues("bad", "800", "400"));
            assertEquals(new HdrCalibrationStore.Volume(2, 800, 400), activity.currentVolume());
        }
    }
}
