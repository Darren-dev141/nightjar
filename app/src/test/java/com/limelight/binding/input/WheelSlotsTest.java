package com.limelight.binding.input;

import android.app.Application;
import android.preference.PreferenceManager;

import com.limelight.ui.StreamMenu;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

import static org.junit.Assert.*;

/** The Hold Start wheel's places through the shared model: what Java shows is what nightjar-policy says. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class WheelSlotsTest {
    private static final int TOP = 0, RIGHT = 2;

    private final Application app = RuntimeEnvironment.getApplication();

    @Before public void start() {
        PreferenceManager.getDefaultSharedPreferences(app).edit().clear().commit();
    }

    private static KeyboardShortcuts.Shortcut shortcut(String id, String name, String chord) {
        return new KeyboardShortcuts.Shortcut(id, name, KeyboardShortcuts.parseChord(chord));
    }

    private boolean put(int place, String text) {
        for (WheelSlots.Choice choice : WheelSlots.choices(app)) {
            if (choice.seat.text.equals(text)) return WheelSlots.set(app, place, choice);
        }
        throw new AssertionError("no choice " + text);
    }

    private WheelSlots.Seat seat(int place) {
        return WheelSlots.load(app, null)[place];
    }

    private static List<String> texts(WheelSlots.Seat[] seats) {
        List<String> texts = new ArrayList<>();
        for (WheelSlots.Seat seat : seats) texts.add(seat.text);
        return texts;
    }

    /** The usual eight Java shows without asking are the ones the model has, in each place. */
    @Test public void theUsualEightAreTheSharedModels() {
        WheelSlots.Seat[] usual = WheelSlots.load(app, null);
        for (StartRadialWheelState.Sector sector : StartRadialWheelState.Sector.values()) {
            assertEquals(sector, usual[sector.index].action);
            assertEquals(sector == StartRadialWheelState.Sector.DISCONNECT, usual[sector.index].countdown);
        }
        // A text the model cannot read is its usual wheel, so the answer crosses JNI and back.
        WheelSlots.Seat[] read = WheelSlots.read("?", Collections.emptyList(), null);
        assertEquals(texts(usual), texts(read));
        for (int i = 0; i < read.length; i++) assertEquals(usual[i].countdown, read[i].countdown);
    }

    @Test public void aChoiceIsKeptAndResetForgetsIt() {
        assertTrue(put(TOP, "keys:switch_window"));
        assertEquals(WheelSlots.Kind.KEYS, seat(TOP).kind);
        assertArrayEquals(KeyboardShortcuts.parseChord("ALT+TAB"), seat(TOP).keys());
        assertEquals(StartRadialWheelState.Sector.KEYBOARD, seat(RIGHT).action);
        WheelSlots.reset(app);
        assertEquals("", WheelSlots.saved(app));
        assertEquals(StartRadialWheelState.Sector.CONTROL_CENTER, seat(TOP).action);
    }

    /** Back to the usual eight by hand is no changed wheel: nothing is stored. */
    @Test public void theUsualWheelIsStoredAsNothing() {
        assertTrue(put(TOP, "none"));
        assertTrue(put(TOP, "action:control_center"));
        assertFalse(PreferenceManager.getDefaultSharedPreferences(app).contains(WheelSlots.PREF));
    }

    @Test public void theLastWayOutStays() {
        assertTrue(put(StartRadialWheelState.Sector.DISCONNECT.index, "none"));
        assertTrue(seat(TOP).lastWayOut);
        String before = WheelSlots.saved(app);
        assertFalse(put(TOP, "none"));
        assertEquals(before, WheelSlots.saved(app));
        assertTrue(put(TOP, "action:disconnect"));
        assertTrue(seat(TOP).countdown);
    }

    @Test public void quitGameCountsDownWhereverItSits() {
        for (int place = 0; place < WheelSlots.COUNT; place++) {
            WheelSlots.reset(app);
            assertTrue(put(place, "tile:quit_game"));
            assertTrue(seat(place).countdown);
        }
    }

    @Test public void aSavedShortcutFollowsItsEditsAndLeavesAnEmptyPlace() {
        KeyboardShortcuts.save(app, Arrays.asList(shortcut("a", "Start", "WIN"), shortcut("b", "Switch", "WIN+TAB")));
        String text = null;
        for (WheelSlots.Choice choice : WheelSlots.choices(app)) {
            if ("Start".equals(choice.seat.name) && choice.seat.kind == WheelSlots.Kind.SHORTCUT) text = choice.seat.text;
        }
        assertTrue(put(TOP, text));
        KeyboardShortcuts.save(app, Arrays.asList(shortcut("b", "Switch", "WIN+TAB"), shortcut("a", "Run", "WIN+R")));
        assertEquals("Run", seat(TOP).name);
        assertArrayEquals(KeyboardShortcuts.parseChord("WIN+R"), seat(TOP).keys());
        KeyboardShortcuts.save(app, Collections.singletonList(shortcut("b", "Switch", "WIN+TAB")));
        assertEquals(WheelSlots.Kind.NONE, seat(TOP).kind);
    }

    /** An imported list may use the same IDs for other shortcuts. */
    @Test public void anImportKeepsOnlyTheSameShortcutOnTheWheel() {
        List<KeyboardShortcuts.Shortcut> mine = Arrays.asList(shortcut("1", "Start", "WIN"), shortcut("2", "Switch", "WIN+TAB"));
        KeyboardShortcuts.save(app, mine);
        for (WheelSlots.Choice choice : WheelSlots.choices(app)) {
            if (choice.seat.kind != WheelSlots.Kind.SHORTCUT) continue;
            assertTrue(WheelSlots.set(app, "Start".equals(choice.seat.name) ? TOP : RIGHT, choice));
        }
        List<KeyboardShortcuts.Shortcut> theirs = Arrays.asList(shortcut("1", "Close", "ALT+F4"), shortcut("2", "Task view", "WIN+TAB"));
        WheelSlots.retain(app, theirs);
        KeyboardShortcuts.save(app, theirs);
        assertEquals(WheelSlots.Kind.NONE, seat(TOP).kind);
        assertEquals("Task view", seat(RIGHT).name);
    }

    @Test public void theWindowsSuggestionKeepsAWayOutAndEveryPlaceReads() {
        WheelSlots.useWindowsSuggestion(app);
        boolean wayOut = false, altTab = false;
        for (WheelSlots.Seat seat : WheelSlots.load(app, "windows")) {
            wayOut |= seat.action == StartRadialWheelState.Sector.CONTROL_CENTER
                    || seat.action == StartRadialWheelState.Sector.DISCONNECT;
            altTab |= "switch_window".equals(seat.id) && seat.keys() != null;
        }
        assertTrue(wayOut);
        assertTrue(altTab);
    }

    /** Every tile, chord and action in the list has words in this app. */
    @Test public void everyChoiceHasALabel() {
        int tiles = 0;
        for (WheelSlots.Choice choice : WheelSlots.choices(app)) {
            if (choice.seat.kind == WheelSlots.Kind.NONE) continue;
            assertFalse(choice.seat.text, com.limelight.ui.RadialQuickWheelView.label(app, choice.seat, false).isEmpty());
            if (choice.seat.kind != WheelSlots.Kind.TILE) continue;
            tiles++;
            assertNotEquals(choice.seat.text, 0, StreamMenu.tileLabel(choice.seat.name));
        }
        assertTrue(tiles > 0);
    }
}
