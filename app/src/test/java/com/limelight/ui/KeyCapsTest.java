/**
 * Unit tests for {@link KeyCaps}, verifying keycap metrics never clip vertically (nightjar#247).
 */
package com.limelight.ui;

import android.content.Context;
import android.graphics.Paint;

import androidx.appcompat.view.ContextThemeWrapper;

import com.limelight.R;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import static org.junit.Assert.assertTrue;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class KeyCapsTest {
    @Test
    public void getSizeReservesFullCapHeightWithoutVerticalClipping() {
        for (float density : new float[] {1f, 2f, 3f}) {
            RuntimeEnvironment.setQualifiers(density == 1f ? "mdpi" : density == 2f ? "xhdpi" : "xxhdpi");
            Context themed = new ContextThemeWrapper(RuntimeEnvironment.getApplication(), R.style.AppTheme);
            KeyCaps.KeyCapSpan span = new KeyCaps.KeyCapSpan(themed);
            for (float textSize : new float[] {14f * density, 16f * density, 20f * density}) {
                Paint paint = new Paint();
                paint.setTextSize(textSize);
                Paint.FontMetricsInt base = paint.getFontMetricsInt();
                Paint.FontMetricsInt fm = new Paint.FontMetricsInt();
                span.getSize(paint, "X", 0, 1, fm);

                float capHeight = KeyCaps.KeyCapSpan.height(textSize);
                assertTrue("a cap stands clear of its letters", capHeight >= textSize * 1.4f);
                float middle = (base.ascent + base.descent) / 2f;
                float capTop = middle - capHeight / 2f;
                float capBottom = middle + capHeight / 2f;

                assertTrue("fm.ascent (" + fm.ascent + ") must cover capTop (" + capTop + ")", fm.ascent <= capTop);
                assertTrue("fm.top (" + fm.top + ") must cover capTop (" + capTop + ")", fm.top <= capTop);
                assertTrue("fm.descent (" + fm.descent + ") must cover capBottom (" + capBottom + ")", fm.descent >= capBottom);
                assertTrue("fm.bottom (" + fm.bottom + ") must cover capBottom (" + capBottom + ")", fm.bottom >= capBottom);
            }
        }
    }
}
