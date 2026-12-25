package com.limelight.preferences;

import android.app.Activity;
import android.app.Application;

import com.limelight.R;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import static org.junit.Assert.*;

/** Scrolled, a settings list fades out at its top as it does into the page's foot (Nightjar #61), never cut off under the title. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class)
public class GroupedListViewTest {
    /** nightjar#445: coming from touch, and on a tall row, the row keys are on stood with its ring in the fade. */
    @Test
    public void theRowKeysAreOnComesClearOfTheFadeWithItsRing() {
        try (var controller = Robolectric.buildActivity(Activity.class).setup().visible()) {
            Activity activity = controller.get();
            activity.setTheme(R.style.StreamTheme);
            GroupedListView list = new GroupedListView(activity);
            String[] rows = new String[30];
            java.util.Arrays.fill(rows, "Row");
            list.setAdapter(new android.widget.ArrayAdapter<>(activity, android.R.layout.simple_list_item_1, rows));
            activity.setContentView(list, new android.view.ViewGroup.LayoutParams(600, 600));
            layOut(list);
            Object root = org.robolectric.util.ReflectionHelpers.callInstanceMethod(list.getRootView(), "getViewRootImpl");
            org.robolectric.util.ReflectionHelpers.callInstanceMethod(root, "ensureTouchMode",
                    org.robolectric.util.ReflectionHelpers.ClassParameter.from(boolean.class, false));
            assertTrue(list.requestFocus());
            // Selected flush with the top edge, as the platform leaves it.
            list.setSelectionFromTop(10, 0);
            layOut(list);
            list.draw(new android.graphics.Canvas(android.graphics.Bitmap.createBitmap(600, 600, android.graphics.Bitmap.Config.ARGB_8888)));
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle();
            android.view.View row = list.getSelectedView();
            int clear = list.getListPaddingTop() + list.getVerticalFadingEdgeLength() + com.limelight.ui.PageMetrics.ringReach(activity);
            assertTrue("row at " + row.getTop() + ", clear from " + clear, row.getTop() >= clear);
        }
    }

    private static void layOut(android.view.View view) {
        view.measure(android.view.View.MeasureSpec.makeMeasureSpec(600, android.view.View.MeasureSpec.EXACTLY),
                android.view.View.MeasureSpec.makeMeasureSpec(600, android.view.View.MeasureSpec.EXACTLY));
        view.layout(0, 0, 600, 600);
    }

    @Test
    public void theTopFadesAndTheBottomIsLeftToThePage() {
        try (var controller = Robolectric.buildActivity(Activity.class).setup()) {
            Activity activity = controller.get();
            activity.setTheme(R.style.StreamTheme);
            GroupedListView list = new GroupedListView(activity);
            assertTrue(list.isVerticalFadingEdgeEnabled());
            assertEquals(activity.getResources().getDimensionPixelSize(R.dimen.settings_top_fade), list.getVerticalFadingEdgeLength());
            assertEquals(0f, list.getBottomFadingEdgeStrength(), 0f);
        }
    }
}
