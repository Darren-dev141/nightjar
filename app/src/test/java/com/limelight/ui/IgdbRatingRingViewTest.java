package com.limelight.ui;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.view.View;

import androidx.appcompat.view.ContextThemeWrapper;

import com.limelight.R;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

import java.util.Locale;

/**
 * Unit tests for {@link IgdbRatingRingView} covering Bug #7: the compact rating row, rating counts in few characters, safe
 * drawing, and {@link AppTheme#figtreeCovers(Locale)} script gating.
 */
@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, application = Application.class, qualifiers = "night-xhdpi")
public class IgdbRatingRingViewTest {
    /** The page's row of a rating: the ring with its number, who rated and how many, heard as one line and no higher than a row. */
    @Test
    public void aRatingIsCompactDrawsAndIsHeardAsOne() {
        Context themed = new ContextThemeWrapper(RuntimeEnvironment.getApplication(), R.style.AppTheme);
        View row = android.view.LayoutInflater.from(themed).inflate(R.layout.view_game_rating, new android.widget.FrameLayout(themed), false);
        IgdbRatingRingView ring = row.findViewById(R.id.rating_ring);
        ring.setScore(88);
        float density = themed.getResources().getDisplayMetrics().density;
        row.measure(View.MeasureSpec.makeMeasureSpec(Math.round(340 * density), View.MeasureSpec.AT_MOST),
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED));
        assertTrue("compact height stays <= 52dp, got " + (row.getMeasuredHeight() / density),
                row.getMeasuredHeight() <= Math.round(52 * density));
        row.layout(0, 0, row.getMeasuredWidth(), row.getMeasuredHeight());
        Bitmap high = drawn(ring);
        ring.setScore(20);
        assertFalse("the ring and its number say the score", high.sameAs(drawn(ring)));
    }

    private static Bitmap drawn(View view) {
        Bitmap bitmap = Bitmap.createBitmap(view.getWidth(), view.getHeight(), Bitmap.Config.ARGB_8888);
        view.draw(new Canvas(bitmap));
        return bitmap;
    }

    @Test
    public void formatCountProducesCompactTabularCounts() {
        assertEquals("394k", IgdbRatingRingView.formatCount(394200));
        assertEquals("1.4k", IgdbRatingRingView.formatCount(1420));
        assertEquals("142", IgdbRatingRingView.formatCount(142));
        assertEquals("1M", IgdbRatingRingView.formatCount(999_960));
        assertEquals("1.5M", IgdbRatingRingView.formatCount(1_450_000));
    }

    @Test
    public void figtreeLocaleGateExcludesPolishTurkishAndVietnamese() {
        assertTrue(AppTheme.figtreeCovers(Locale.US));
        assertTrue(AppTheme.figtreeCovers(Locale.GERMANY));
        assertTrue(AppTheme.figtreeCovers(Locale.FRANCE));
        assertFalse("Polish uses system bold fallback", AppTheme.figtreeCovers(new Locale("pl", "PL")));
        assertFalse("Turkish uses system bold fallback", AppTheme.figtreeCovers(new Locale("tr", "TR")));
        assertFalse("Vietnamese uses system bold fallback", AppTheme.figtreeCovers(new Locale("vi", "VN")));
    }
}
