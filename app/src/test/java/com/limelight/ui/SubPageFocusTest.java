package com.limelight.ui;

import android.app.Activity;
import android.app.Application;
import android.content.Intent;
import android.graphics.Rect;
import android.os.Looper;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.ScrollView;
import android.widget.TextView;

import com.google.android.material.appbar.MaterialToolbar;
import com.google.android.material.button.MaterialButton;
import com.limelight.ClipPages;
import com.limelight.DvrClipsActivity;
import com.limelight.FolderBrowserActivity;
import com.limelight.FolderPages;
import com.limelight.LatencyBenchmarkActivity;
import com.limelight.R;
import com.limelight.binding.video.GpuDriverStore;
import com.limelight.files.FilePages;
import com.limelight.files.FileTransferActivity;
import com.limelight.preferences.ControllerMappingActivity;
import com.limelight.preferences.GpuDriverSettings;
import com.limelight.preferences.KeyboardShortcutsActivity;
import com.limelight.preferences.StreamProfilesActivity;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.Shadows;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;

import java.util.Collections;
import java.util.function.BiConsumer;

import static org.junit.Assert.*;

/** On a TV every Settings sub-page starts with focus on its content, and each focusable shows the same outline. */
@RunWith(org.robolectric.RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class, qualifiers = "w960dp-h540dp-land-television-xhdpi",
        shadows = {com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class, SubPageFocusTest.SupportedDriverStore.class},
        instrumentedPackages = {"com.limelight.nvstream.jni", "com.limelight.binding.video"})
public class SubPageFocusTest {
    @Implements(value = GpuDriverStore.class, isInAndroidSdk = false)
    public static class SupportedDriverStore {
        @Implementation
        protected static boolean isSupported() {
            return true;
        }
    }

    private static boolean within(Class<?> type, View view) {
        for (Object p = view; p instanceof View; p = ((View) p).getParent()) {
            if (type.isInstance(p)) return true;
        }
        return false;
    }

    private static void collect(View view, java.util.List<View> out) {
        // The frame's bar is the same on every page and draws its own rings.
        if (view.getId() == R.id.shell_top || view.getId() == R.id.shell_bottom) return;
        // A Material button draws its own focus stroke; the page adds no ring over it.
        if (view.isFocusable() && view.getVisibility() == View.VISIBLE && !(view instanceof android.widget.AbsListView)
                && !(view instanceof android.widget.EditText) && !within(MaterialToolbar.class, view)
                && !(view instanceof android.widget.ScrollView) && !(view instanceof androidx.appcompat.widget.SearchView)
                && !(view instanceof MaterialButton)) {
            out.add(view);
        }
        if (view instanceof ViewGroup && !(view instanceof android.widget.AbsListView)) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) collect(group.getChildAt(i), out);
        }
    }

    private static <T extends Activity> void check(Class<T> page) {
        ActivityController<T> controller = Robolectric.buildActivity(page).setup().visible();
        try {
            Shadows.shadowOf(Looper.getMainLooper()).idle();
            Activity screen = controller.get();
            // getCurrentFocus() needs a focused window, which Robolectric does not give; the view tree holds the focus.
            View focus = screen.findViewById(android.R.id.content).findFocus();
            assertNotNull(page.getSimpleName() + " starts with focus", focus);
            assertFalse(page.getSimpleName() + " does not start on the toolbar", within(MaterialToolbar.class, focus));
            java.util.List<View> focusables = new java.util.ArrayList<>();
            collect(screen.findViewById(android.R.id.content), focusables);
            for (View view : focusables) {
                assertNotNull(page.getSimpleName() + " outlines " + view, view.getTag(R.id.focus_ring));
                assertNotNull(page.getSimpleName() + " outlines " + view, view.getForeground());
            }
        } finally {
            controller.pause().stop().destroy();
        }
    }

    @Test public void theLatencyBenchmarkStartsOnItsContent() { check(LatencyBenchmarkActivity.class); }

    /** A ring stood around the benchmark's results and cut their first letters, though nothing there can be pressed. */
    @Test public void theBenchmarkResultsTakeNoFocus() {
        ActivityController<LatencyBenchmarkActivity> controller =
                Robolectric.buildActivity(LatencyBenchmarkActivity.class).setup().visible();
        try {
            Shadows.shadowOf(Looper.getMainLooper()).idle();
            ViewGroup results = controller.get().findViewById(R.id.benchmark_results);
            assertTrue(results.getChildCount() > 0);
            assertFalse(results.hasFocusable());
            assertNull(results.getTag(R.id.focus_ring));
        } finally {
            controller.pause().stop().destroy();
        }
    }

    @Test public void theControllerPageStartsOnItsContent() { check(ControllerMappingActivity.class); }

    @Test public void theShortcutsPageStartsOnItsContent() { check(KeyboardShortcutsActivity.class); }

    @Test public void theGpuDriverPageStartsOnItsContent() { check(GpuDriverSettings.class); }

    @Test public void theProfilesPageStartsOnItsContent() { check(StreamProfilesActivity.class); }

    /**
     * A page of a PC's own things holds mere words until the PC has answered, and again when it has nothing. Android gave them the focus,
     * with a grey box around the page, and kept it there when rows came (nightjar#448).
     */
    @Test public void savedClipsGiveTheFocusToRowsNotToWords() {
        focusGoesToRowsNotToWords(DvrClipsActivity.class, new Intent().putExtra(DvrClipsActivity.EXTRA_PC_NAME, "Studio PC"), ClipPages::fill);
    }

    @Test public void sharedFoldersGiveTheFocusToRowsNotToWords() {
        focusGoesToRowsNotToWords(FolderBrowserActivity.class, new Intent().putExtra(FolderBrowserActivity.EXTRA_PC_NAME, "Studio PC"), FolderPages::fill);
    }

    @Test public void filesOnThePcGiveTheFocusToRowsNotToWords() {
        focusGoesToRowsNotToWords(FileTransferActivity.class, new Intent().putExtra(FileTransferActivity.EXTRA_PC_UUID, "studio"), FilePages::fill);
    }

    private static <T extends Activity> void focusGoesToRowsNotToWords(Class<T> page, Intent intent, BiConsumer<T, Boolean> answer) {
        try (ActivityController<T> controller = Robolectric.buildActivity(page, intent).setup().visible()) {
            T screen = controller.get();
            TvScreensPreviewTest.leaveTouchMode(screen);
            for (String state : new String[] {"waiting for the PC", "with nothing on the PC", "with rows"}) {
                if (!state.startsWith("waiting")) answer.accept(screen, state.endsWith("rows"));
                TvScreensPreviewTest.settle(screen);
                View content = screen.findViewById(R.id.page_content);
                // From the way back, where a page without rows leaves the focus, a remote's Down must not go to the words either.
                if (!within(content, focusOf(screen))) TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_DOWN);
                View focus = focusOf(screen);
                assertNotNull(state, focus);
                assertFalse(state + ": the focus is on " + focus, focus instanceof ScrollView);
                assertEquals(state, Collections.emptyList(), TvAudit.idleStops(screen.getWindow().getDecorView()));
                if (state.endsWith("rows")) {
                    assertTrue(state + ": the focus is on " + focus, within(content, focus));
                    Rect ring = new Rect();
                    assertTrue(focus.getGlobalVisibleRect(ring));
                    int out = (int) Math.ceil(new FocusRing(screen).outset());
                    ring.inset(-out, -out);
                    assertEquals("words the ring of " + focus + " lies on", Collections.emptyList(), wordsUnder(ring, content, focus));
                    assertEquals("rings that are cut", Collections.emptyList(), cutRings(content, out));
                }
            }
        }
    }

    /** A row right under a line of text has its ring across those words. */
    private static java.util.List<CharSequence> wordsUnder(Rect ring, View view, View focus) {
        java.util.List<CharSequence> words = new java.util.ArrayList<>();
        Rect box = new Rect();
        if (view == focus || view.getVisibility() != View.VISIBLE) return words;
        if (view instanceof ViewGroup) {
            for (int i = 0; i < ((ViewGroup) view).getChildCount(); i++) words.addAll(wordsUnder(ring, ((ViewGroup) view).getChildAt(i), focus));
        } else if (view instanceof TextView && !(view instanceof MaterialButton) && view.getGlobalVisibleRect(box)) {
            // A heading holds its distance to the group before it inside itself: only its letters count.
            box.top += ((TextView) view).getTotalPaddingTop();
            box.bottom -= ((TextView) view).getTotalPaddingBottom();
            if (Rect.intersects(box, ring)) words.add(((TextView) view).getText());
        }
        return words;
    }

    /** Every control whose ring something on the page cuts off: Cancel on a running transfer showed only its corners. */
    private static java.util.List<String> cutRings(View view, int out) {
        java.util.List<String> cut = new java.util.ArrayList<>();
        if (view.getVisibility() != View.VISIBLE) return cut;
        if (view.isFocusable() && view.isEnabled() && !(view instanceof ScrollView)) {
            Rect ring = new Rect(-out, -out, view.getWidth() + out, view.getHeight() + out);
            View inner = view;
            while (inner.getParent() instanceof ViewGroup && !(inner.getParent() instanceof ScrollView)) {
                ViewGroup outer = (ViewGroup) inner.getParent();
                boolean whole = !outer.getClipChildren() || new Rect(0, 0, inner.getWidth(), inner.getHeight()).contains(ring);
                ring.offset(inner.getLeft(), inner.getTop());
                Rect room = new Rect(outer.getPaddingLeft(), outer.getPaddingTop(),
                        outer.getWidth() - outer.getPaddingRight(), outer.getHeight() - outer.getPaddingBottom());
                boolean padded = room.width() < outer.getWidth() || room.height() < outer.getHeight();
                if (!whole || padded && outer.getClipToPadding() && !room.contains(ring)) {
                    cut.add(view + " by " + outer);
                    break;
                }
                inner = outer;
            }
        }
        for (int i = 0; view instanceof ViewGroup && i < ((ViewGroup) view).getChildCount(); i++) {
            cut.addAll(cutRings(((ViewGroup) view).getChildAt(i), out));
        }
        return cut;
    }

    /** While a clip is deleted no row can be pressed: the keys scroll the long list. Then a row in sight has the focus, not the list's first. */
    @Test public void aLongListGivesTheFocusBackToARowInSight() {
        try (ActivityController<DvrClipsActivity> controller = Robolectric.buildActivity(DvrClipsActivity.class).setup().visible()) {
            DvrClipsActivity screen = controller.get();
            TvScreensPreviewTest.leaveTouchMode(screen);
            ClipPages.fillLong(screen, false);
            TvScreensPreviewTest.settle(screen);
            ScrollView scroll = screen.findViewById(R.id.page_scroll);
            assertTrue(scroll.findViewWithTag("clip:long20").requestFocus());
            ClipPages.fillLong(screen, true);
            TvScreensPreviewTest.settle(screen);
            assertSame(scroll, focusOf(screen));
            ClipPages.fillLong(screen, false);
            TvScreensPreviewTest.settle(screen);
            View row = focusOf(screen);
            assertTrue("the focus is on " + row, row != scroll && within(scroll, row));
            assertTrue("the page stays where it was", scroll.getScrollY() > 0);
        }
    }

    @Test public void decoratedRowsGetTheOutline() {
        ActivityController<KeyboardShortcutsActivity> controller =
                Robolectric.buildActivity(KeyboardShortcutsActivity.class).setup().visible();
        try {
            Shadows.shadowOf(Looper.getMainLooper()).idle();
            android.widget.TextView row = new android.widget.TextView(controller.get());
            row.setFocusable(true);
            SubPageFocus.decorate(row);
            assertNotNull("outline on the row", row.getTag(R.id.focus_ring));
            assertNotNull(row.getForeground());
        } finally {
            controller.pause().stop().destroy();
        }
    }

    /** The shared folders' Retry showed two amber rings: the tonal button's focus stroke and the row ring over it. */
    @Test public void aTonalButtonKeepsItsOwnSingleRing() {
        ActivityController<KeyboardShortcutsActivity> controller =
                Robolectric.buildActivity(KeyboardShortcutsActivity.class).setup().visible();
        try {
            MaterialButton button = new MaterialButton(controller.get(), null, R.attr.nightjarButtonTonalStyle);
            assertTrue("the tonal style draws the ring itself", drawsRingOnFocus(button));
            SubPageFocus.decorate(button);
            assertNull("no second ring on top", button.getTag(R.id.focus_ring));
            assertNull(button.getForeground());
        } finally {
            controller.pause().stop().destroy();
        }
    }

    /** Whether the button's own background shows the app's ring once the button has focus, and not before. */
    private static boolean drawsRingOnFocus(MaterialButton button) {
        android.graphics.drawable.LayerDrawable layers = (android.graphics.drawable.LayerDrawable) button.getBackground();
        android.graphics.drawable.Drawable ring = layers.getDrawable(layers.getNumberOfLayers() - 1);
        ring.setState(new int[] {android.R.attr.state_enabled});
        boolean atRest = ring.getCurrent() instanceof android.graphics.drawable.ColorDrawable;
        ring.setState(new int[] {android.R.attr.state_enabled, android.R.attr.state_focused});
        return atRest && !(ring.getCurrent() instanceof android.graphics.drawable.ColorDrawable);
    }

    private static View focusOf(Activity screen) {
        return screen.findViewById(android.R.id.content).findFocus();
    }

    private static <T extends Activity> void refocusesAfterARebuild(Class<T> page, int contentId) throws Exception {
        ActivityController<T> controller = Robolectric.buildActivity(page).setup().visible();
        try {
            Shadows.shadowOf(Looper.getMainLooper()).idle();
            Activity screen = controller.get();
            View content = screen.findViewById(contentId);
            assertNotNull(focusOf(screen));
            java.lang.reflect.Method refresh = page.getDeclaredMethod("refresh");
            refresh.setAccessible(true);
            // A rebuild removes the view that had focus.
            refresh.invoke(screen);
            Shadows.shadowOf(Looper.getMainLooper()).idle();
            View after = focusOf(screen);
            assertNotNull(page.getSimpleName() + " keeps focus after a rebuild", after);
            assertTrue(page.getSimpleName() + " keeps focus on its content", within(content, after));
            // And focus that fell to the toolbar comes back.
            java.util.ArrayList<View> bar = new java.util.ArrayList<>();
            findToolbar(screen.findViewById(android.R.id.content)).addFocusables(bar, View.FOCUS_DOWN, View.FOCUSABLES_ALL);
            assertFalse("the toolbar has a focusable", bar.isEmpty());
            assertTrue(bar.get(0).requestFocus());
            assertTrue(within(MaterialToolbar.class, focusOf(screen)));
            refresh.invoke(screen);
            Shadows.shadowOf(Looper.getMainLooper()).idle();
            assertTrue(page.getSimpleName() + " leaves the toolbar after a rebuild", within(content, focusOf(screen)));
        } finally {
            controller.pause().stop().destroy();
        }
    }

    private static View findToolbar(View view) {
        if (view instanceof MaterialToolbar) return view;
        if (view instanceof ViewGroup) {
            for (int i = 0; i < ((ViewGroup) view).getChildCount(); i++) {
                View found = findToolbar(((ViewGroup) view).getChildAt(i));
                if (found != null) return found;
            }
        }
        return null;
    }

    private static boolean within(View container, View view) {
        for (Object p = view; p instanceof View; p = ((View) p).getParent()) {
            if (p == container) return true;
        }
        return false;
    }

    @Test public void theShortcutsPageRefocusesAfterARebuild() throws Exception {
        refocusesAfterARebuild(KeyboardShortcutsActivity.class, R.id.page_content);
    }

    @Test public void theControllerPageRefocusesAfterARebuild() throws Exception {
        refocusesAfterARebuild(ControllerMappingActivity.class, R.id.page_content);
    }
}
