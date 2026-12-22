/** What a problem report says of the app's start, and that work which can wait does. */
package com.limelight.utils;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Activity;
import android.app.Application;
import android.os.Looper;

import com.limelight.LimeLog;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;

import java.time.Duration;
import java.util.ArrayList;
import java.util.List;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class)
public class AppStartTest {
    private final List<String> ran = new ArrayList<>();

    @Before
    @After
    public void reset() {
        AppStart.resetForTests();
    }

    private static void idle(long ms) {
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ms));
    }

    private static void draw(Activity activity) {
        activity.getWindow().getDecorView().getViewTreeObserver().dispatchOnPreDraw();
        shadowOf(Looper.getMainLooper()).idle();
    }

    @Test
    public void aColdStartCountsFromTheProcess() {
        assertEquals("Start: process 210 ms, first screen 380 ms, first frame 640 ms",
                AppStart.frameLine(1000, 1210, 1380, 1640));
        assertEquals("Start: usable Home 1300 ms, 300 games", AppStart.usableLine(1000, 1380, 2300, 300));
    }

    @Test
    public void aProcessThatWasThereForAWidgetCountsFromTheScreen() {
        assertEquals("Start: process was there, first frame 260 ms", AppStart.frameLine(1000, 1210, 61_000, 61_260));
        assertEquals("Start: usable Home 900 ms, 3 games", AppStart.usableLine(1000, 61_000, 61_900, 3));
    }

    @Test
    public void workWaitsUntilHomeIsUsableAndTheReportHasTheTimes() {
        AppStart.attached();
        AppStart.install(RuntimeEnvironment.getApplication());
        AppStart.whenUsable(() -> ran.add("waited"));
        try (ActivityController<Activity> home = Robolectric.buildActivity(Activity.class).setup()) {
            draw(home.get());
            AppStart.homeUsable(home.get(), 42);
            draw(home.get());
            assertTrue("the first screen has the cores to itself", ran.isEmpty());
            idle(AppStart.AFTER_USABLE_MS);
            assertEquals(1, ran.size());
            idle(AppStart.AFTER_FRAME_MS);
            assertEquals("once", 1, ran.size());

            AppStart.whenUsable(() -> ran.add("later"));
            assertEquals("a later screen does not wait again", 2, ran.size());
        }
        String report = LimeLog.getRedactedLog();
        assertTrue(report, report.contains("Start: Android "));
        assertTrue(report, report.contains(" ms, 42 games"));
    }

    @Test
    public void workRunsWithoutHomeToo() {
        AppStart.install(RuntimeEnvironment.getApplication());
        AppStart.whenUsable(() -> ran.add("waited"));
        try (ActivityController<Activity> other = Robolectric.buildActivity(Activity.class).setup()) {
            draw(other.get());
            idle(AppStart.AFTER_FRAME_MS);
            assertEquals(1, ran.size());
        }
    }

    /** Behind the PIN's screen the time is the player's, not the device's. */
    @Test
    public void homeAfterAnotherScreenIsNotTimed() {
        AppStart.install(RuntimeEnvironment.getApplication());
        try (ActivityController<Activity> home = Robolectric.buildActivity(Activity.class).setup()) {
            draw(home.get());
            home.pause().resume();
            AppStart.homeUsable(home.get(), 7_777);
            draw(home.get());
        }
        assertFalse(LimeLog.getRedactedLog().contains("7777 games"));
    }

    @Test
    public void withoutTheAppsOwnApplicationNothingWaits() {
        AppStart.whenUsable(() -> ran.add("now"));
        assertEquals(1, ran.size());
    }
}
