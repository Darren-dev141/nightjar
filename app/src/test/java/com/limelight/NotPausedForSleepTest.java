package com.limelight;

import android.app.Activity;
import android.app.Application;
import android.app.KeyguardManager;
import android.content.Context;
import android.os.PowerManager;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowLooper;
import org.robolectric.shadows.ShadowToast;

import java.util.concurrent.TimeUnit;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

/** A game the PC would not pause for sleep: said once, on the first screen somebody sees, with the anti-cheat's name. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class NotPausedForSleepTest {
    private static final String BATTLEYE = "Game not paused: anti-cheat (BattlEye) runs on the PC.";

    private final Application app = RuntimeEnvironment.getApplication();
    private final ActivityController<Activity> list = Robolectric.buildActivity(Activity.class);

    @Before
    public void install() {
        NotPausedForSleep.install(app);
        device(false, true);
    }

    @After
    public void leave() {
        list.pause();
    }

    private void device(boolean awake, boolean locked) {
        Shadows.shadowOf((PowerManager) app.getSystemService(Context.POWER_SERVICE)).setIsInteractive(awake);
        Shadows.shadowOf((KeyguardManager) app.getSystemService(Context.KEYGUARD_SERVICE)).setKeyguardLocked(locked);
    }

    private static String said() {
        ShadowLooper.idleMainLooper(2 * NotPausedForSleep.LOOK_MS, TimeUnit.MILLISECONDS);
        return ShadowToast.getTextOfLatestToast();
    }

    @Test
    public void itWaitsForTheUnlockAndIsSaidOnceOnWhicheverScreenIsInFront() {
        NotPausedForSleep.keep(app, "anti_cheat_detected", "BattlEye");
        assertNull("nothing of Nightjar is in front", said());
        list.setup();
        assertNull("in front, but the device sleeps", said());
        device(true, true);
        assertNull("in front behind the lock screen", said());
        device(true, false);
        assertEquals(BATTLEYE, said());

        ShadowToast.reset();
        list.pause().resume();
        assertNull("once", said());
    }

    @Test
    public void anAnswerThatComesAfterWakingUpIsSaidAtOnce() {
        device(true, false);
        list.setup();
        NotPausedForSleep.keep(app, "anti_cheat_detected", "BattlEye");
        assertEquals(BATTLEYE, said());
    }

    @Test
    public void aRefusalWithoutAnAntiCheatsNameIsStillSaid() {
        device(true, false);
        NotPausedForSleep.keep(app, "guests_active", "");
        list.setup();
        assertEquals(app.getString(R.string.quick_suspend_not_paused_for_sleep), said());
    }

    @Test
    public void nothingIsSaidWhereNoGameKeptRunning() {
        device(true, false);
        list.setup();
        for (String reason : new String[] {"no_session", "no_owned_process", "disabled_for_app"}) {
            NotPausedForSleep.keep(app, reason, "");
            assertNull(reason, said());
        }
    }

    @Test
    public void itIsSaidForADayAndNotLater() {
        device(true, false);
        long minute = TimeUnit.MINUTES.toMillis(1);
        keptBefore(NotPausedForSleep.KEPT_MS - minute);
        list.setup();
        assertEquals(BATTLEYE, said());

        ShadowToast.reset();
        list.pause();
        keptBefore(NotPausedForSleep.KEPT_MS + minute);
        list.resume();
        assertNull(said());
    }

    /** The refusal came that long ago by the clock on the wall, which Robolectric does not move for the app's own code. */
    private void keptBefore(long ms) {
        NotPausedForSleep.keep(app, "anti_cheat_detected", "BattlEye");
        app.getSharedPreferences(NotPausedForSleep.FILE, Context.MODE_PRIVATE).edit()
                .putLong(NotPausedForSleep.AT, System.currentTimeMillis() - ms).apply();
    }
}
