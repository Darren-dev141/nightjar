package com.limelight.preferences;

import org.junit.Test;
import java.util.Locale;
import static org.junit.Assert.*;

public class SettingsSearchTest {
    @Test
    public void wordsCanMatchTitleDescriptionAndCategoryInAnyOrder() {
        assertTrue(SettingsSearch.matches("  decode   VIDEO ", "Low latency", "Faster decode", "Video"));
        assertFalse(SettingsSearch.matches("video bitrate", "Low latency", "Faster decode", "Video"));
        assertTrue(SettingsSearch.matches("", "Low latency", null, null));
    }

    private static int rank(String typed, String title, String text) {
        return SettingsSearch.rank(new SettingsSearch.Query(typed), title, text, PACING);
    }

    private static String also(String typed, String title, String text) {
        return SettingsSearch.also(new SettingsSearch.Query(typed), title, text, PACING);
    }

    private static final java.util.List<String> PACING = java.util.Arrays.asList("vsync", "input lag", "stutter");

    /** The same cases as nightjar_policy::settings_search's tests. */
    @Test
    public void namesComeBeforeWhatPeopleSayAndThenTheText() {
        String text = "Target frames per second. Video";
        assertEquals(0, rank("  Frame   RATE ", "Frame rate", text));
        assertEquals(1, rank("rate", "Frame rate", text));
        assertEquals(2, rank("rate lag", "Frame rate", text));
        assertEquals(3, rank("video frames", "Frame rate", text));
        assertEquals(SettingsSearch.NOT_FOUND, rank("frame audio", "Frame rate", text));
        assertEquals("a phrase answers from the start of a word", SettingsSearch.NOT_FOUND, rank("ag", "Frame rate", text));
        assertEquals(2, rank("how to turn off V-Sync", "Frame pacing", ""));
        assertEquals(SettingsSearch.NOT_FOUND, rank("off", "Frame pacing", ""));
        assertEquals(1, rank("off", "Switch off", ""));
    }

    @Test
    public void aPhraseIsNamedOnlyWhereOurOwnTextsLackTheWord() {
        assertEquals("input lag", also("input lag", "Frame pacing", ""));
        assertEquals("input lag", also("pacing lag", "Frame pacing", ""));
        assertNull(also("stutter", "Frame pacing", "Less stutter."));
    }

    @Test
    public void marksAndAPluralMakeNoDifference() {
        assertTrue(rank("wifi", "Keep Wi\u2011Fi awake", "") >= 0);
        assertTrue(rank("444", "4:4:4 full color", "") >= 0);
        assertTrue(rank("controllers", "Controller test", "") >= 0);
        assertEquals(SettingsSearch.NOT_FOUND, rank("--", "V-Sync", ""));
    }

    @Test
    public void localizedTextIsAccentInsensitiveAndDoesNotInterpretRegex() {
        Locale old = Locale.getDefault();
        try {
            Locale.setDefault(new Locale("tr"));
            assertTrue(SettingsSearch.matches("input", "INPUT", null, null));
            assertTrue(SettingsSearch.matches("ecran", "Écran", null, null));
            assertFalse(SettingsSearch.matches(".*", "Everything", null, null));
            assertTrue(SettingsSearch.matches("4:4:4", "YUV 4:4:4", null, null));
        } finally {
            Locale.setDefault(old);
        }
    }
}
