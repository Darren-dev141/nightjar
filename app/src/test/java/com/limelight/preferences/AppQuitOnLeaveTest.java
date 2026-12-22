package com.limelight.preferences;

import android.app.Application;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.Set;

import static org.junit.Assert.*;

@RunWith(org.robolectric.RobolectricTestRunner.class)
@Config(sdk = 28, application = Application.class)
public class AppQuitOnLeaveTest {
    @Test public void aGameIsStoredUnderItsUuidAndId() {
        Set<String> stored = AppQuitOnLeave.with(null, "abc", 7, true);
        assertEquals(new HashSet<>(Arrays.asList("uuid:abc", "both:abc:7", "id:7")), stored);
        assertTrue(AppQuitOnLeave.contains(stored, "abc", 7));
        assertTrue(AppQuitOnLeave.contains(stored, null, 7));
        assertTrue(AppQuitOnLeave.with(stored, "abc", 7, false).isEmpty());
    }

    @Test public void aKnownUuidDecidesAloneBecauseIdsCanBeReused() {
        Set<String> stored = AppQuitOnLeave.with(null, "abc", 7, true);
        assertFalse(AppQuitOnLeave.contains(stored, "other", 7));
        assertFalse(AppQuitOnLeave.contains(Collections.emptySet(), "abc", 7));
        assertFalse(AppQuitOnLeave.contains(null, "abc", 7));
    }

    @Test public void aNativeLibrarysGameIsFoundByItsStableIdWhateverItsIdIsNow() {
        Set<String> stored = AppQuitOnLeave.with(null, "abc", 7, true);
        assertTrue("its id moved", AppQuitOnLeave.contains(stored, "", "ABC", 9));
        assertFalse(AppQuitOnLeave.contains(stored, null, "other", 9));
        assertFalse("a UUID the start knows decides alone", AppQuitOnLeave.contains(stored, "other", "abc", 7));
        assertTrue(AppQuitOnLeave.contains(Collections.singleton("id:7"), null, "other", 7));
        assertFalse(AppQuitOnLeave.contains(null, null, "abc", 7));
    }

    @Test public void aChoiceKeptUnderTheIdAloneMovesToTheUuidOnce() {
        Application app = RuntimeEnvironment.getApplication();
        AppQuitOnLeave.setEnabled(app, "pc1", null, 7, true);
        AppQuitOnLeave.adoptIdOnly(app, "pc1", "abc", 7);
        assertTrue(AppQuitOnLeave.isEnabled(app, "pc1", "abc", 7));
        assertTrue("its id moved", AppQuitOnLeave.isEnabled(app, "pc1", null, "abc", 9));
        AppQuitOnLeave.setEnabled(app, "pc1", "abc", 7, false);
        AppQuitOnLeave.adoptIdOnly(app, "pc1", "abc", 7);
        assertFalse("switched off stays off", AppQuitOnLeave.isEnabled(app, "pc1", "abc", 7));
    }

    /** 8.0.1's PC list wrote the UUID and the ID, its game page switched off the ID alone. */
    @Test public void whatTheGamePageSwitchedOffIn801StaysOffHoweverManyOthersAreOn() {
        Set<String> stored = new HashSet<>(Arrays.asList("uuid:abc", "id:7"));
        assertTrue("on in the list", AppQuitOnLeave.contains(stored, "", "abc", 7));
        stored.remove("id:7");
        assertFalse("then off on the page", AppQuitOnLeave.contains(stored, "", "abc", 7));

        Application app = RuntimeEnvironment.getApplication();
        stored.addAll(Arrays.asList("id:8", "id:9"));
        app.getSharedPreferences("AppQuitOnLeave", android.content.Context.MODE_PRIVATE).edit()
                .putStringSet("pc1", stored).commit();
        for (int read = 0; read < 2; read++) {
            assertFalse(AppQuitOnLeave.isEnabled(app, "pc1", "", "abc", 7));
            assertTrue("another game's own choice", AppQuitOnLeave.isEnabled(app, "pc1", "", "def", 8));
            assertEquals("until the page was opened", read == 0, AppQuitOnLeave.isEnabled(app, "pc1", "abc", 7));
            AppQuitOnLeave.adoptIdOnly(app, "pc1", "abc", 7);
            AppQuitOnLeave.adoptIdOnly(app, "pc1", "def", 8);
        }
        assertFalse("a start from the list no longer quits it", AppQuitOnLeave.isEnabled(app, "pc1", "abc", 7));
        assertTrue("a start from the list too", AppQuitOnLeave.isEnabled(app, "pc1", "def", 8));
        AppQuitOnLeave.forget(app, "pc1");
    }

    @Test public void offHoldsWhenAnOldCoverBringsTheOldIdBack() {
        Set<String> stored = AppQuitOnLeave.with(null, "abc", 7, true);
        assertTrue("a new cover, so a new id", AppQuitOnLeave.contains(stored, "", "abc", 9));
        assertTrue(AppQuitOnLeave.with(stored, "abc", 9, false).isEmpty());
        assertTrue("switched on under both ids",
                AppQuitOnLeave.with(AppQuitOnLeave.with(stored, "abc", 9, true), "abc", 9, false).isEmpty());
        Set<String> others = AppQuitOnLeave.with(stored, "abcd", 8, true);
        assertEquals("another game keeps its choice", AppQuitOnLeave.with(null, "abcd", 8, true),
                AppQuitOnLeave.with(others, "abc", 9, false));
    }

    /** A backup of 8.0.2 restored in 8.0.1, whose page knows only the ID. */
    @Test public void whatAnOlderVersionSwitchedOffAfterwardsStaysOff() {
        Set<String> stored = AppQuitOnLeave.with(null, "abc", 7, true);
        stored.remove("id:7");
        assertFalse(AppQuitOnLeave.contains(stored, "", "abc", 7));
        assertFalse(AppQuitOnLeave.contains(stored, "", "abc", 9));
    }

    @Test public void hostsWithoutUuidsMatchByIdAndUnknownIdsMatchNothing() {
        Set<String> stored = AppQuitOnLeave.with(null, "", 12, true);
        assertEquals(Collections.singleton("id:12"), stored);
        assertTrue(AppQuitOnLeave.contains(stored, null, 12));
        assertFalse(AppQuitOnLeave.contains(stored, null, 13));
        assertTrue(AppQuitOnLeave.with(null, null, 0, true).isEmpty());
    }

    @Test public void choicesAreKeptPerPcAndForgottenWithThePc() {
        Application app = RuntimeEnvironment.getApplication();
        assertFalse(AppQuitOnLeave.isEnabled(app, "pc1", "abc", 7));
        AppQuitOnLeave.setEnabled(app, "pc1", "abc", 7, true);
        assertTrue(AppQuitOnLeave.isEnabled(app, "pc1", "abc", 7));
        assertFalse(AppQuitOnLeave.isEnabled(app, "pc2", "abc", 7));
        assertFalse(AppQuitOnLeave.isEnabled(app, null, "abc", 7));
        AppQuitOnLeave.setEnabled(app, "pc1", "abc", 7, false);
        assertFalse(AppQuitOnLeave.isEnabled(app, "pc1", "abc", 7));
        AppQuitOnLeave.setEnabled(app, "pc1", null, 9, true);
        AppQuitOnLeave.forget(app, "pc1");
        assertFalse(AppQuitOnLeave.isEnabled(app, "pc1", null, 9));
    }
}
