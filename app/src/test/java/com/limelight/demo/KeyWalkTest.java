package com.limelight.demo;

import static org.junit.Assert.assertEquals;

import android.app.Activity;
import android.app.Application;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Rect;
import android.os.Build;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.AbsListView;
import android.widget.EditText;
import android.widget.ScrollView;

import com.google.android.material.color.MaterialColors;
import com.limelight.PcViewLifecycleTest;
import com.limelight.R;
import com.limelight.ui.TvScreensPreviewTest;

import androidx.recyclerview.widget.RecyclerView;
import androidx.test.platform.app.InstrumentationRegistry;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;
import org.robolectric.shadows.ShadowLooper;
import org.robolectric.util.ReflectionHelpers;

import java.io.File;
import java.io.FileOutputStream;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.TimeUnit;

/**
 * Every page as a controller or a remote meets it: opened with keys it has the focus somewhere on the page, and at each stop on the way
 * down and up the focus ring is there on all four sides. A list or a scroll that ends at the control cut the ring, which only the real
 * device showed. With NIGHTJAR_PREVIEW_OUTPUT set, every stop that fails is drawn there.
 */
@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, application = Application.class, shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni", qualifiers = "w412dp-h915dp-port-night-xhdpi")
public class KeyWalkTest {
    private static final String[] PAGES = {
            "state=home host=native", "state=home host=native view=grid,store,medium", "state=home host=native view=list,none,medium",
            "state=home host=native view=grid,store,large", "state=home host=native view=rows,store,large",
            "state=home host=native view=grid,store,medium font=1.3", "state=home host=native view=rows,store,medium font=1.3",
            "state=home host=native view=grid,store,large font=1.3", "state=home host=native view=rows,store,large font=1.3",
            "state=home host=native view=grid,store,large font=1.5", "state=home host=native view=rows,store,large font=1.5",
            "state=allgames host=native", "state=detail host=native app=3", "state=library host=native", "state=hosts",
            "state=settings", "state=settings page=simple", "state=settings page=video", "state=settings page=display",
            "state=settings page=input", "state=settings page=controller", "state=settings page=audio", "state=settings page=streaming",
            "state=settings page=app", "state=settings page=advanced", "state=pc-settings", "state=controller", "state=gpu-driver",
            "open=backup.BackupSyncActivity", "open=pin.PinLockSettingsActivity", "open=RemoteSetupActivity", "open=HelpTopicsActivity",
            "open=LatencyBenchmarkActivity", "open=preferences.RadialWheelActivity", "open=preferences.StreamHotkeysActivity",
            "open=preferences.KeyboardShortcutsActivity", "open=preferences.StreamProfilesActivity", "open=preferences.ColorLutSettings",
            "open=preferences.AddComputerManually",
    };
    /** The one page that is there to type in: it opens on its field. */
    private static final String TYPED = "open=preferences.AddComputerManually";
    /** No page has more stops in one direction than this many presses reach. */
    private static final int PRESSES = 60;

    private int width, height;
    private float density;

    @Before public void withKeys() {
        InstrumentationRegistry.getInstrumentation().setInTouchMode(false);
        ReflectionHelpers.setStaticField(Build.class, "FINGERPRINT", "shots");
    }

    @After public void backToTouch() {
        InstrumentationRegistry.getInstrumentation().setInTouchMode(true);
    }

    @Test public void onATelevision() throws Exception {
        walkAll("tv");
    }

    @Test public void onAHandheld() throws Exception {
        walkAll("handheld");
    }

    private void walkAll(String device) throws Exception {
        List<String> problems = new ArrayList<>();
        for (String page : PAGES) {
            try {
                walk(device, page, problems);
            } catch (Exception | AssertionError e) {
                problems.add(page + ": " + e);
            }
        }
        assertEquals(problems.size() + " problems on a " + device + ":\n" + String.join("\n", problems), 0, problems.size());
    }

    private void walk(String device, String page, List<String> problems) throws Exception {
        Map<String, String> keys = new HashMap<>();
        keys.put("state", "settings");
        keys.put("input", "tv".equals(device) ? "remote" : "pad");
        for (String part : page.split(" ")) keys.put(part.substring(0, part.indexOf('=')), part.substring(part.indexOf('=') + 1));
        try (ActivityController<? extends Activity> controller = DesignShotsTest.page(device, keys)) {
            controller.setup().visible();
            Activity screen = controller.get();
            android.content.res.Configuration window = screen.getResources().getConfiguration();
            density = screen.getResources().getDisplayMetrics().density;
            width = Math.round(window.screenWidthDp * density);
            height = Math.round(window.screenHeightDp * density);
            settle(screen);
            // A page that still loads has nothing to stand on yet.
            for (int i = 0; i < 40 && empty(stop(screen)); i++) {
                Thread.sleep(25);
                settle(screen);
            }
            View first = stop(screen);
            if (empty(first) || !within(screen.findViewById(android.R.id.content), first)) {
                problems.add(page + ": opened with keys, nothing has the focus");
            } else if (first instanceof EditText != page.equals(TYPED) || within(screen.findViewById(R.id.shell_top), first)
                    || within(screen.findViewById(R.id.shell_bottom), first)) {
                problems.add(page + ": opened with keys, the focus is not on the page but on " + name(first));
            }
            List<String> seen = new ArrayList<>();
            check(screen, page + " as opened", problems, seen);
            // From the sections beside a page into that page. The sections are the same ones each time: once is enough.
            View sections = screen.findViewById(R.id.settings_sections);
            if (sections != null && !page.equals("state=settings")) {
                for (int i = 0; i < 6 && !sections.hasFocus(); i++) press(screen, KeyEvent.KEYCODE_DPAD_DOWN);
                press(screen, KeyEvent.KEYCODE_DPAD_RIGHT);
                if (sections.hasFocus()) problems.add(page + ": Right does not lead into the page");
            }
            go(screen, page, KeyEvent.KEYCODE_DPAD_DOWN, problems, seen);
            go(screen, page, KeyEvent.KEYCODE_DPAD_UP, problems, seen);
        }
        ShadowLooper.idleMainLooper(50, TimeUnit.MILLISECONDS);
    }

    private void go(Activity screen, String page, int key, List<String> problems, List<String> seen) throws Exception {
        View last = stop(screen);
        int[] before = new int[2], at = new int[2];
        int still = 0;
        for (int i = 0; i < PRESSES && still < 2; i++) {
            if (last != null) place(last, before);
            press(screen, key);
            View now = stop(screen);
            boolean moved = now != last;
            if (now != null) place(now, at);
            still = moved || at[1] != before[1] ? 0 : still + 1;
            last = now;
            // A press that finds no further control only scrolls, to read what is left of the page.
            if (!moved || now instanceof ScrollView) continue;
            check(screen, page + (key == KeyEvent.KEYCODE_DPAD_DOWN ? " down " : " up ") + (i + 1), problems, seen);
        }
    }

    private void press(Activity screen, int key) {
        TvScreensPreviewTest.key(screen, key);
        settle(screen);
    }

    /** Until what has the focus stands still: a list scrolls to it for up to a second. */
    private void settle(Activity screen) {
        int[] before = new int[2], now = new int[2];
        View last = null;
        for (int i = 0; i < 8; i++) {
            ShadowLooper.idleMainLooper(200, TimeUnit.MILLISECONDS);
            screen.getFragmentManager().executePendingTransactions();
            DesignShotsTest.layOut(screen.getWindow().getDecorView(), width, height, View.MeasureSpec.EXACTLY, View.MeasureSpec.EXACTLY);
            screen.getWindow().getDecorView().getViewTreeObserver().dispatchOnPreDraw();
            View stop = stop(screen);
            // A scroll moves on only when it is drawn; nothing draws here between two presses.
            for (Object at = stop; at instanceof View; at = ((View) at).getParent()) if (at instanceof ScrollView) ((View) at).computeScroll();
            if (stop != null) place(stop, now);
            if (i > 0 && stop == last && now[0] == before[0] && now[1] == before[1]) return;
            last = stop;
            before = now.clone();
        }
    }

    /** Where it stands in the window; for a page that has the focus itself, how far it has scrolled. */
    private static void place(View stop, int[] into) {
        stop.getLocationInWindow(into);
        if (stop instanceof ScrollView) into[1] -= stop.getScrollY();
    }

    private static boolean empty(View stop) {
        return stop == null || stop instanceof RecyclerView || stop instanceof AbsListView;
    }

    /** What has the focus: a list's selected row for the list. */
    private static View stop(Activity screen) {
        View focus = screen.findViewById(android.R.id.content).findFocus();
        return focus instanceof AbsListView && ((AbsListView) focus).getSelectedView() != null ? ((AbsListView) focus).getSelectedView() : focus;
    }

    /** One line for each place where the ring is not whole, once for each control. */
    private void check(Activity screen, String where, List<String> problems, List<String> seen) throws Exception {
        View stop = stop(screen);
        if (stop == null || stop instanceof ScrollView) return;
        // The ring stands around the control, what holds it (a search field's text) or a part of it (a card's cover).
        List<View> shapes = new ArrayList<>();
        shapes.add(stop);
        parts(stop, 4, shapes);
        View up = stop;
        for (int i = 0; i < 4 && up.getParent() instanceof View; i++) shapes.add(up = (View) up.getParent());
        String best = "";
        int most = -1;
        int[] at = new int[2];
        stop.getLocationInWindow(at);
        int reach = Math.round(72 * density);
        Rect crop = new Rect(at[0] - reach, at[1] - reach, at[0] + stop.getWidth() + reach, at[1] + stop.getHeight() + reach);
        Bitmap drawn = Bitmap.createBitmap(Math.max(1, crop.width()), Math.max(1, crop.height()), Bitmap.Config.ARGB_8888);
        Canvas canvas = new Canvas(drawn);
        canvas.translate(-crop.left, -crop.top);
        canvas.clipRect(0, 0, width, height);
        // What rests is judged, not the first frame after a change: drawn in software, a heading that is back at full alpha goes through a
        // layer of its own size once more (View's PFLAG3_VIEW_IS_ANIMATING_ALPHA), which cut a ring in it. The screen's own drawing does not.
        screen.getWindow().getDecorView().draw(canvas);
        drawn.eraseColor(Color.TRANSPARENT);
        screen.getWindow().getDecorView().draw(canvas);
        int ring = MaterialColors.getColor(stop, R.attr.glassRing, Color.WHITE);
        for (View shape : shapes) {
            int[] corner = new int[2];
            shape.getLocationInWindow(corner);
            Rect box = new Rect(corner[0], corner[1], corner[0] + shape.getWidth(), corner[1] + shape.getHeight());
            box.offset(-crop.left, -crop.top);
            String cut = (side(drawn, box, ring, 0) ? "" : " left") + (side(drawn, box, ring, 1) ? "" : " top")
                    + (side(drawn, box, ring, 2) ? "" : " right") + (side(drawn, box, ring, 3) ? "" : " bottom");
            int whole = 4 - (cut.isEmpty() ? 0 : cut.trim().split(" ").length);
            if (whole > most) {
                most = whole;
                best = cut;
            }
        }
        if (most == 4) return;
        String problem = (most == 0 ? "no ring" : "the ring has no" + best) + " at " + name(stop);
        if (seen.contains(problem)) return;
        seen.add(problem);
        problems.add(where + ": " + problem + " (" + edges(stop) + ")");
        String output = System.getenv("NIGHTJAR_PREVIEW_OUTPUT");
        if (output == null || output.isBlank()) return;
        try (FileOutputStream to = new FileOutputStream(new File(output, (screen.getResources().getConfiguration().screenWidthDp + "-"
                + where + ".png").replaceAll("[ =.]+(?!png$)", "-")))) {
            drawn.compress(Bitmap.CompressFormat.PNG, 100, to);
        }
    }

    /** Where it and the list that holds it stand in the window, what the list cuts, and what comes after it there. */
    private static String edges(View stop) {
        int[] at = new int[2];
        stop.getLocationInWindow(at);
        StringBuilder said = new StringBuilder("stands at " + at[1] + " to " + (at[1] + stop.getHeight()));
        View child = stop;
        while (child.getParent() instanceof View && !(child.getParent() instanceof RecyclerView && (((RecyclerView) child.getParent()).canScrollVertically(1)
                || ((RecyclerView) child.getParent()).canScrollVertically(-1)))
                && !(child.getParent() instanceof ScrollView) && !(child.getParent() instanceof AbsListView)) child = (View) child.getParent();
        if (!(child.getParent() instanceof ViewGroup)) return said.toString();
        ViewGroup list = (ViewGroup) child.getParent();
        list.getLocationInWindow(at);
        said.append(", its list at ").append(at[1]).append(" to ").append(at[1] + list.getHeight());
        Rect clip = list.getClipBounds();
        if (clip != null) said.append(", cut at ").append(at[1] + clip.top).append(" and ").append(at[1] + clip.bottom);
        int next = Integer.MAX_VALUE;
        for (int i = 0; i < list.getChildCount(); i++) if (list.getChildAt(i).getTop() > child.getTop()) next = Math.min(next, list.getChildAt(i).getTop());
        if (next != Integer.MAX_VALUE) said.append(", the next row from ").append(at[1] - list.getScrollY() + next);
        return said.toString();
    }

    private void parts(View view, int depth, List<View> into) {
        if (depth == 0 || !(view instanceof ViewGroup)) return;
        for (int i = 0; i < ((ViewGroup) view).getChildCount(); i++) {
            View child = ((ViewGroup) view).getChildAt(i);
            if (!child.isShown() || child.getHeight() < 24 * density) continue;
            into.add(child);
            parts(child, depth - 1, into);
        }
    }

    /** Whether the ring runs along this side's middle half: 0 left, 1 top, 2 right, 3 bottom. */
    private boolean side(Bitmap drawn, Rect box, int ring, int side) {
        boolean upright = side % 2 == 0;
        int from = upright ? box.top + box.height() / 4 : box.left + box.width() / 4, length = (upright ? box.height() : box.width()) / 2;
        int edge = side == 0 ? box.left : side == 1 ? box.top : side == 2 ? box.right : box.bottom;
        int band = Math.round(10 * density), found = 0, samples = 12;
        for (int i = 0; i < samples; i++) {
            int along = from + length * i / samples;
            for (int across = edge - band; across <= edge + band; across++) {
                int x = upright ? across : along, y = upright ? along : across;
                if (x < 0 || y < 0 || x >= drawn.getWidth() || y >= drawn.getHeight()) continue;
                int pixel = drawn.getPixel(x, y);
                // In a list's long fade the ring may lose a little of its white, not a quarter.
                if (Math.abs(Color.red(pixel) - Color.red(ring)) < 56 && Math.abs(Color.green(pixel) - Color.green(ring)) < 56
                        && Math.abs(Color.blue(pixel) - Color.blue(ring)) < 56) {
                    found++;
                    break;
                }
            }
        }
        return found >= samples - 1;
    }

    private static boolean within(View container, View view) {
        for (Object at = view; container != null && at instanceof View; at = ((View) at).getParent()) if (at == container) return true;
        return false;
    }

    private static String name(View view) {
        String id = view.getId() == View.NO_ID || view.getId() >>> 24 == 0 ? "" : " " + view.getResources().getResourceEntryName(view.getId());
        return view.getClass().getSimpleName() + id + " \"" + words(view) + "\"";
    }

    private static String words(View view) {
        if (view.getContentDescription() != null) return view.getContentDescription().toString();
        if (view instanceof android.widget.TextView) return ((android.widget.TextView) view).getText().toString();
        for (int i = 0; view instanceof ViewGroup && i < ((ViewGroup) view).getChildCount(); i++) {
            String words = words(((ViewGroup) view).getChildAt(i));
            if (!words.isEmpty()) return words;
        }
        return "";
    }
}
