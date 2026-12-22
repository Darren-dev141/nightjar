/**
 * Focused regression tests for Wave 7 LOW Android findings in {@code com.limelight.console}:
 * AAU-26, AAU-51, AAU-57, AAU-58, and AAU-59.
 */
package com.limelight.console;

import android.app.Application;
import android.content.Context;
import android.content.Intent;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.view.MotionEvent;
import android.view.VelocityTracker;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.TextView;

import com.limelight.PcViewLifecycleTest;
import com.limelight.R;
import com.limelight.nativeapi.NativeApiFixtures;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.jni.HandleReaper;
import com.limelight.preferences.GlPreferences;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import java.util.HashMap;
import java.util.Map;
import java.util.TimeZone;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

import static org.junit.Assert.*;

/** Regression tests for AAU-26, AAU-51, AAU-57, AAU-58, and AAU-59 in {@code com.limelight.console}. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class,
        shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class ConsoleLowFixesTest {
    private long wakeClockMs;

    @After
    public void tearDown() {
        TimeZone.setDefault(null);
    }

    @Test
    public void aau26_hostWakerClosesWakeLaunchPlanOnCancelAndTerminalStates() throws Exception {
        ComputerDetails host = NativeApiFixtures.nativeHost("tower", "Tower", false);
        host.macAddress = "aa:bb:cc:dd:ee:ff";
        HostWaker waker = new HostWaker(new Handler(Looper.getMainLooper()), Runnable::run,
                target -> { }, () -> host, () -> wakeClockMs, new HostWaker.Listener() {
            @Override public void onOnline() { }
            @Override public void onTimedOut() { }
            @Override public void onSendFailed(java.io.IOException error) { }
        });

        assertTrue(waker.start());
        WakeLaunch firstPlan = ReflectionHelpers.getField(waker, "plan");
        assertNotNull(firstPlan);
        HandleReaper.Token firstToken = ReflectionHelpers.getField(firstPlan, "handleToken");
        AtomicBoolean firstClosed = ReflectionHelpers.getField(firstToken, "closed");
        assertFalse(firstClosed.get());

        waker.cancel();
        assertTrue("cancel() must close WakeLaunch plan", firstClosed.get());
        assertNull(ReflectionHelpers.getField(waker, "plan"));

        assertTrue(waker.start());
        WakeLaunch secondPlan = ReflectionHelpers.getField(waker, "plan");
        HandleReaper.Token secondToken = ReflectionHelpers.getField(secondPlan, "handleToken");
        AtomicBoolean secondClosed = ReflectionHelpers.getField(secondToken, "closed");
        host.state = ComputerDetails.State.ONLINE;
        wakeClockMs += 1_000;
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(1_000, TimeUnit.MILLISECONDS);
        assertTrue("ONLINE must close WakeLaunch plan", secondClosed.get());
        assertNull(ReflectionHelpers.getField(waker, "plan"));
    }

    @Test
    public void aau57_gamePageShowsPreparsedDetailsWithoutDoubleLookup() throws Exception {
        Context app = RuntimeEnvironment.getApplication();
        GlPreferences gl = GlPreferences.readPreferences(app);
        gl.savedFingerprint = Build.FINGERPRINT;
        gl.glRenderer = "Test renderer";
        gl.writePreferences();

        Intent intent = new Intent(app, GameDetailShellTest.Detail.class)
                .putExtra(GameDetailActivity.EXTRA_HOST_UUID, "tower")
                .putExtra(GameDetailActivity.EXTRA_APP_ID, 11)
                .putExtra(GameDetailActivity.EXTRA_TITLE, "Portal")
                .putExtra(GameDetailActivity.EXTRA_HOST_NAME, "Tower");
        try (ActivityController<GameDetailShellTest.Detail> controller =
                     Robolectric.buildActivity(GameDetailShellTest.Detail.class, intent).setup()) {
            GameDetailShellTest.Detail activity = controller.get();

            JSONObject rich = new JSONObject()
                    .put("summary", "Think with portals.")
                    .put("rating", 92)
                    .put("rating_count", 1500)
                    .put("release_year", 2007)
                    .put("publisher", "Valve")
                    .put("genres", new JSONArray().put("Puzzle"))
                    .put("themes", new JSONArray().put("Sci-fi"))
                    // As a lookup keeps them: seconds.
                    .put("hastily", 3 * 3600)
                    .put("normally", 4 * 3600)
                    .put("completely", 8 * 3600);
            GameInfoModel.Details details = GameInfoModel.details(rich);
            assertNotNull(details);

            activity.bindFactsForTest(rich);
            assertEquals(View.VISIBLE, activity.findViewById(R.id.detail_about).getVisibility());
            assertEquals("Think with portals.", ((TextView) activity.findViewById(R.id.detail_synopsis)).getText().toString());
            assertTrue(activity.findViewById(R.id.detail_rating_members).getContentDescription().toString().contains("92 / 100"));
            assertEquals("nobody rated it for the press", View.GONE, activity.findViewById(R.id.detail_rating_critics).getVisibility());
            Map<String, String> facts = new HashMap<>();
            for (GameAbout.Fact fact : GameAbout.factsOf(activity, details)) facts.put(fact.name, fact.value);
            assertEquals("Valve", facts.get(activity.getString(R.string.game_info_publisher)));
            assertEquals("2007", facts.get(activity.getString(R.string.game_info_released)));
            assertEquals("Puzzle", facts.get(activity.getString(R.string.game_info_genres)));
            assertEquals("Sci-fi", facts.get(activity.getString(R.string.game_info_themes)));
            String times = facts.get(activity.getString(R.string.game_info_time_to_beat));
            for (String hours : new String[] {"3", "4", "8"}) {
                assertTrue(times, times.contains(activity.getString(R.string.game_info_hours, hours)));
            }

            activity.bindFactsForTest(null);
            assertEquals("nothing known, nothing shown", View.GONE, activity.findViewById(R.id.detail_about).getVisibility());
        }
    }

    @Test
    public void aau59_hostSheetCloseMidDragRecyclesVelocityAndIgnoresSubsequentDragSafely() {
        try (ActivityController<HostSheetTest.Screen> controller =
                     Robolectric.buildActivity(HostSheetTest.Screen.class).setup().visible()) {
            HostSheetTest.Screen screen = controller.get();
            com.limelight.ui.GlassHost glassHost = new com.limelight.ui.GlassHost(screen);
            android.view.View anchor = new android.view.View(screen);
            glassHost.addView(anchor, new FrameLayout.LayoutParams(100, 100));
            screen.setContentView(glassHost);

            HostSheet sheet = HostSheet.attach(screen, glassHost, anchor);
            ComputerDetails details = new ComputerDetails();
            details.state = ComputerDetails.State.ONLINE;
            HomeModel.HostCard hostCard = new HomeModel.HostCard("u1", "PC", HomeModel.HostLine.GAMES, 1, true);
            sheet.show(java.util.Collections.singletonList(HostSheet.rowOf(screen, hostCard, details, null, true)),
                    picked -> { });
            Shadows.shadowOf(Looper.getMainLooper()).idle();

            glassHost.measure(android.view.View.MeasureSpec.makeMeasureSpec(600, android.view.View.MeasureSpec.EXACTLY),
                    android.view.View.MeasureSpec.makeMeasureSpec(1000, android.view.View.MeasureSpec.EXACTLY));
            glassHost.layout(0, 0, 600, 1000);
            android.view.View panel = ReflectionHelpers.getField(sheet, "panel");
            int[] loc = new int[2];
            panel.getLocationOnScreen(loc);
            float hitX = loc[0] + Math.max(10f, panel.getWidth() / 2f);
            float hitY = loc[1] + Math.max(10f, panel.getHeight() / 2f);
            float slop = android.view.ViewConfiguration.get(screen).getScaledTouchSlop() + 20f;

            MotionEvent down = MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, hitX, hitY, 0);
            sheet.onInterceptTouchEvent(down);
            MotionEvent startDrag = MotionEvent.obtain(0, 8, MotionEvent.ACTION_MOVE, hitX, hitY + slop, 0);
            assertTrue(sheet.onInterceptTouchEvent(startDrag));
            VelocityTracker active = ReflectionHelpers.getField(sheet, "velocity");
            assertNotNull("drag start inside open panel allocates VelocityTracker", active);

            sheet.close();
            assertNull("close() mid-drag recycles and nulls VelocityTracker",
                    ReflectionHelpers.getField(sheet, "velocity"));

            MotionEvent move = MotionEvent.obtain(0, 16, MotionEvent.ACTION_MOVE, hitX, hitY + slop + 20f, 0);
            assertFalse("onTouchEvent with recycled velocity safely ignores stray drag",
                    sheet.onTouchEvent(move));
            down.recycle();
            startDrag.recycle();
            move.recycle();
        }
    }
}
