package com.limelight.ui;

import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.app.Application;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.drawable.ColorDrawable;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;

import androidx.test.platform.app.InstrumentationRegistry;

import com.google.android.material.color.MaterialColors;
import com.limelight.LatencyBenchmarkActivity;
import com.limelight.PcViewLifecycleTest;
import com.limelight.R;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

/** A page that is longer than a TV's screen, walked with the remote: Down never leads back up, and the way back keeps its whole ring. */
@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, application = Application.class, shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni", qualifiers = "w960dp-h540dp-land-television-night-xhdpi")
public class PageScrollTest {
    @Before public void withKeys() {
        InstrumentationRegistry.getInstrumentation().setInTouchMode(false);
    }

    @After public void backToTouch() {
        InstrumentationRegistry.getInstrumentation().setInTouchMode(true);
    }

    /** A head with the way back, a page that ends when its last control has gone out at the top, and a bar under it if asked for. */
    private static PageScroll page(Activity screen, boolean bar) {
        float dp = screen.getResources().getDisplayMetrics().density;
        LinearLayout all = new LinearLayout(screen);
        all.setOrientation(LinearLayout.VERTICAL);
        all.addView(button(screen, "Back"), new LinearLayout.LayoutParams(Math.round(200 * dp), Math.round(48 * dp)));
        PageScroll scroll = new PageScroll(screen);
        LinearLayout rows = new LinearLayout(screen);
        rows.setOrientation(LinearLayout.VERTICAL);
        rows.addView(button(screen, "Last"), new LinearLayout.LayoutParams(Math.round(200 * dp), Math.round(48 * dp)));
        View words = new View(screen);
        rows.addView(words, new LinearLayout.LayoutParams(1, 0));
        scroll.addView(rows, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        all.addView(scroll, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1));
        if (bar) all.addView(button(screen, "Bar"), new LinearLayout.LayoutParams(Math.round(200 * dp), Math.round(48 * dp)));
        screen.setContentView(all, new ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        TvScreensPreviewTest.settle(screen);
        words.getLayoutParams().height = scroll.getHeight() + Math.round(16 * dp);
        words.requestLayout();
        TvScreensPreviewTest.settle(screen);
        return scroll;
    }

    private static Button button(Activity screen, String text) {
        Button button = new Button(screen);
        button.setText(text);
        button.setTag(text);
        button.setFocusable(true);
        return button;
    }

    /** Stands on the page's last control with the page scrolled to its end, and presses Down. */
    private static View downAtTheFoot(Activity screen, boolean bar) {
        PageScroll scroll = page(screen, bar);
        View last = scroll.findViewWithTag("Last");
        assertTrue(last.requestFocus());
        scroll.scrollTo(0, 10_000);
        assertTrue("the last control has gone out at the top", scroll.getScrollY() > last.getHeight());
        TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_DOWN);
        return screen.getWindow().getDecorView().findFocus();
    }

    @Test public void downAtTheFootOfAPageDoesNotJumpToItsHead() {
        try (ActivityController<Activity> controller = Robolectric.buildActivity(Activity.class).setup().visible()) {
            View focus = downAtTheFoot(controller.get(), false);
            assertNotNull(focus);
            assertSame("Last", focus.getTag());
        }
    }

    @Test public void downAtTheFootOfAPageReachesTheBarUnderIt() {
        try (ActivityController<Activity> controller = Robolectric.buildActivity(Activity.class).setup().visible()) {
            View focus = downAtTheFoot(controller.get(), true);
            assertNotNull(focus);
            assertSame("Bar", focus.getTag());
        }
    }

    /** The scrolled page was drawn over the lower edge of the ring around the way back. */
    @Test public void theWayBackKeepsItsRingOverAScrolledPage() {
        try (ActivityController<LatencyBenchmarkActivity> controller = Robolectric.buildActivity(LatencyBenchmarkActivity.class).setup().visible()) {
            Activity screen = controller.get();
            TvScreensPreviewTest.settle(screen);
            View back = screen.findViewById(R.id.page_navigate_up);
            FrameLayout content = screen.findViewById(R.id.page_content);
            // Whatever the scrolled page shows there: a group's panel covered the ring, the gap between two did not.
            content.getChildAt(0).setForeground(new ColorDrawable(Color.BLACK));
            assertTrue(back.requestFocus());
            TvScreensPreviewTest.settle(screen);
            View root = screen.getWindow().getDecorView();
            Bitmap drawn = Bitmap.createBitmap(root.getWidth(), root.getHeight(), Bitmap.Config.ARGB_8888);
            root.draw(new Canvas(drawn));
            int[] at = new int[2];
            back.getLocationInWindow(at);
            int ring = MaterialColors.getColor(back, R.attr.glassRing, Color.WHITE), middle = at[0] + back.getWidth() / 2;
            float dp = screen.getResources().getDisplayMetrics().density;
            assertTrue("above", ringBetween(drawn, middle, at[1] - Math.round(8 * dp), at[1], ring));
            assertTrue("below", ringBetween(drawn, middle, at[1] + back.getHeight(), at[1] + back.getHeight() + Math.round(8 * dp), ring));
            assertNull("the head casts no shadow on the page", screen.findViewById(R.id.page_toolbar).getOutlineProvider());
        }
    }

    private static boolean ringBetween(Bitmap drawn, int x, int from, int to, int ring) {
        for (int y = Math.max(0, from); y < to; y++) {
            int pixel = drawn.getPixel(x, y);
            if (Math.abs(Color.red(pixel) - Color.red(ring)) < 56 && Math.abs(Color.green(pixel) - Color.green(ring)) < 56
                    && Math.abs(Color.blue(pixel) - Color.blue(ring)) < 56) return true;
        }
        return false;
    }
}
