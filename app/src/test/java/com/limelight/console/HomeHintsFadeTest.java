package com.limelight.console;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.view.ContextThemeWrapper;
import android.view.View;
import android.widget.TextView;

import com.limelight.R;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

/** The canvas behind the key hints: the page under it has gone where the words begin. */
@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 28, application = Application.class)
public class HomeHintsFadeTest {
    /** A gesture bar makes the line higher. The fade grew with it, and a heading of the page stood behind the words. */
    @Test
    public void thePageIsGoneWhereTheWordsBeginHoweverMuchTheWindowTakes() {
        for (int window : new int[] {0, 24, 48}) {
            TextView line = new TextView(new ContextThemeWrapper(RuntimeEnvironment.getApplication(), R.style.AppTheme));
            HomeHints.fade(line);
            line.setPadding(0, 16, 0, 18 + window);
            int height = 16 + 26 + 18 + window;
            line.measure(View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY));
            line.layout(0, 0, 100, height);
            Bitmap bitmap = Bitmap.createBitmap(100, height, Bitmap.Config.ARGB_8888);
            line.draw(new Canvas(bitmap));
            assertTrue("it starts clear", Color.alpha(bitmap.getPixel(50, 0)) < 40);
            for (int y = 17; y < height; y++) assertEquals("opaque at " + y + " over " + window, 255, Color.alpha(bitmap.getPixel(50, y)));
        }
    }
}
