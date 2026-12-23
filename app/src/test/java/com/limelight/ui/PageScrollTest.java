package com.limelight.ui;

import static org.junit.Assert.assertFalse;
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
import android.view.Gravity;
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
import com.limelight.preferences.ColorLutSettings;
import com.limelight.preferences.GpuDriverSettings;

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
@Config(sdk = 34, application = Application.class, shadows = {PcViewLifecycleTest.NoNativeMoonBridge.class, SubPageFocusTest.SupportedDriverStore.class},
        instrumentedPackages = {"com.limelight.nvstream.jni", "com.limelight.binding.video"}, qualifiers = "w960dp-h540dp-land-television-night-xhdpi")
public class PageScrollTest {
    private enum Bar { NONE, UNDER_THE_PAGE, OVER_ITS_FOOT }

    @Before public void withKeys() {
        InstrumentationRegistry.getInstrumentation().setInTouchMode(false);
    }

    @After public void backToTouch() {
        InstrumentationRegistry.getInstrumentation().setInTouchMode(true);
    }

    /** A head with the way back, a page that ends when its last control has gone out at the top, and perhaps a bar at the window's foot. */
    private static PageScroll page(Activity screen, Bar bar) {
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
        FrameLayout window = new FrameLayout(screen);
        window.addView(all);
        if (bar == Bar.UNDER_THE_PAGE) {
            all.addView(button(screen, "Bar"), new LinearLayout.LayoutParams(Math.round(200 * dp), Math.round(48 * dp)));
        } else if (bar == Bar.OVER_ITS_FOOT) {
            window.addView(button(screen, "Bar"), new FrameLayout.LayoutParams(Math.round(200 * dp), Math.round(48 * dp), Gravity.BOTTOM));
            scroll.setCovered(0, Math.round(48 * dp));
        }
        screen.setContentView(window, new ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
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
    private static View downAtTheFoot(Activity screen, Bar bar) {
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
            View focus = downAtTheFoot(controller.get(), Bar.NONE);
            assertNotNull(focus);
            assertSame("Last", focus.getTag());
        }
    }

    /** The game's page on a phone runs to the window's edge, and the bar stands over its foot. */
    @Test public void downAtTheFootOfAPageReachesTheBar() {
        for (Bar bar : new Bar[] {Bar.UNDER_THE_PAGE, Bar.OVER_ITS_FOOT}) {
            try (ActivityController<Activity> controller = Robolectric.buildActivity(Activity.class).setup().visible()) {
                View focus = downAtTheFoot(controller.get(), bar);
                assertNotNull(bar.name(), focus);
                assertSame(bar.name(), "Bar", focus.getTag());
            }
        }
    }

    /** The scrolled rows ran up into the head and stood behind its title. */
    @Test public void aScrolledPageEndsAtItsHead() {
        endsAtItsHead(LatencyBenchmarkActivity.class, R.id.page_toolbar);
        endsAtItsHead(ColorLutSettings.class, R.id.color_lut_toolbar);
        endsAtItsHead(GpuDriverSettings.class, R.id.gpu_driver_toolbar);
    }

    private static <T extends Activity> void endsAtItsHead(Class<T> page, int headId) {
        try (ActivityController<T> controller = Robolectric.buildActivity(page).setup().visible()) {
            Activity screen = controller.get();
            TvScreensPreviewTest.settle(screen);
            PageScroll scroll = find(screen.getWindow().getDecorView());
            View rows = scroll.getChildAt(0);
            rows.setBackgroundColor(Color.MAGENTA);
            rows.setMinimumHeight(4000);
            TvScreensPreviewTest.settle(screen);
            scroll.scrollTo(0, 500);
            assertTrue(page.getSimpleName() + " scrolls", scroll.getScrollY() == 500);
            Bitmap drawn = draw(screen);
            int[] at = new int[2];
            scroll.getLocationInWindow(at);
            assertTrue(page.getSimpleName() + " shows its rows", hasRows(drawn, at[1] + scroll.getHeight() / 2));
            View head = screen.findViewById(headId);
            head.getLocationInWindow(at);
            for (int y = at[1]; y < at[1] + head.getHeight(); y += 4) assertFalse(page.getSimpleName() + ": rows in the head at " + y, hasRows(drawn, y));
        }
    }

    private static boolean hasRows(Bitmap drawn, int y) {
        for (int x = 0; x < drawn.getWidth(); x += 4) if (drawn.getPixel(x, y) == Color.MAGENTA) return true;
        return false;
    }

    private static PageScroll find(View view) {
        if (view instanceof PageScroll) return (PageScroll) view;
        for (int i = 0; view instanceof ViewGroup && i < ((ViewGroup) view).getChildCount(); i++) {
            PageScroll found = find(((ViewGroup) view).getChildAt(i));
            if (found != null) return found;
        }
        return null;
    }

    private static Bitmap draw(Activity screen) {
        View root = screen.getWindow().getDecorView();
        Bitmap drawn = Bitmap.createBitmap(root.getWidth(), root.getHeight(), Bitmap.Config.ARGB_8888);
        root.draw(new Canvas(drawn));
        return drawn;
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
            Bitmap drawn = draw(screen);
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
