package com.limelight.binding.input.keyboard;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

/**
 * Every combination of hidden groups on every layout. The iPhone and desktop keyboard's tests (pc_keyboard.rs)
 * check the same rule for Esc and Backspace.
 */
public class PcKeyGroupsTest {
    private static final Set<String> NUMBER_KEYS = Set.of("Backquote", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0",
            "Minus", "Equal");
    private static final Set<String> NAVIGATION_KEYS = Set.of("Ins", "Home", "PgUp", "Del", "End", "PgDn", "Up", "Left",
            "Down", "Right");
    private static final Set<String> SYSTEM_KEYS = Set.of("PrtSc", "ScrLk", "Pause");

    private static List<PcKeyGroups> everyChoice() {
        List<PcKeyGroups> choices = new ArrayList<>();
        for (int bits = 0; bits < 8; bits++) {
            choices.add(new PcKeyGroups((bits & 1) != 0, (bits & 2) != 0, (bits & 4) != 0));
        }
        return choices;
    }

    private static List<PcKeyboardLayout> everyLayout(PcKeyGroups groups) {
        List<PcKeyboardLayout> layouts = new ArrayList<>();
        for (String id : PcKeyboardLayout.IDS) layouts.add(PcKeyboardLayout.byId(id).with(groups));
        return layouts;
    }

    private static int rowOf(PcKeyboardLayout layout, String id) {
        for (int row = 0; row < layout.rowCount(); row++) {
            for (PcKey key : layout.rows().get(row)) if (key.id.equals(id)) return row;
        }
        return -1;
    }

    @Test
    public void onlyTheHiddenGroupsKeysAreGone() {
        for (PcKeyGroups groups : everyChoice()) {
            for (PcKeyboardLayout layout : everyLayout(groups)) {
                String test = layout.id + " " + groups;
                for (List<PcKey> row : layout.with(PcKeyGroups.ALL).rows()) {
                    for (PcKey key : row) {
                        boolean shown = key.id.matches("F\\d+") ? groups.function
                                : NUMBER_KEYS.contains(key.id) ? groups.numbers
                                : NAVIGATION_KEYS.contains(key.id) ? groups.navigation
                                : !SYSTEM_KEYS.contains(key.id) || groups.function && groups.navigation;
                        PcKey now = layout.key(key.id);
                        assertEquals(test + " " + key.id, shown, now != null);
                        if (now == null) continue;
                        assertEquals(test + " " + key.id, key.vk, now.vk);
                        // A letter never moves sideways or changes its share of the main block.
                        if (key.id.matches("[A-Z]")) {
                            assertEquals(test + " " + key.id, key.x, now.x, 0);
                            assertEquals(test + " " + key.id, key.width, now.width, 0);
                        }
                    }
                }
            }
        }
    }

    @Test
    public void escAndBackspaceAlwaysHaveAPlaceAtAnEnd() {
        for (PcKeyGroups groups : everyChoice()) {
            for (PcKeyboardLayout layout : everyLayout(groups)) {
                String test = layout.id + " " + groups;
                int last = layout.rowCount() - 1;
                assertEquals(test, groups.function || groups.numbers ? 0 : last, rowOf(layout, "Esc"));
                assertEquals(test, 0, layout.key("Esc").x, 0);
                PcKey backspace = layout.key("Backspace");
                assertEquals(test, groups.numbers ? groups.function ? 1 : 0 : last - 1, rowOf(layout, "Backspace"));
                assertEquals(test + ": the right end of the main block", 15, backspace.x + backspace.width, 0.001f);
            }
        }
    }

    @Test
    public void nothingOverlapsOrRepeatsAndTheMainBlockHasNoHole() {
        for (PcKeyGroups groups : everyChoice()) {
            for (PcKeyboardLayout layout : everyLayout(groups)) {
                Set<String> ids = new HashSet<>();
                assertEquals(6 - (groups.function ? 0 : 1) - (groups.numbers ? 0 : 1), layout.rowCount());
                assertEquals(groups.navigation ? 18.5f : 15, layout.widthUnits(), 0);
                for (int r = 0; r < layout.rowCount(); r++) {
                    String test = layout.id + " " + groups + " row " + r;
                    boolean functionRow = groups.function && r == 0;
                    float end = 0;
                    for (PcKey key : layout.rows().get(r)) {
                        assertTrue(test + ": twice " + key.id, ids.add(key.id));
                        assertTrue(test + ": " + key.id + " overlaps", key.x >= end - 0.001f);
                        assertTrue(test + ": " + key.id + " is too small", key.width >= 1);
                        // The F keys stand in fours as on a PC; every other row of the main block is filled.
                        if (key.x < 15 && !functionRow) assertEquals(test + " before " + key.id, end, key.x, 0.001f);
                        end = key.x + key.width;
                    }
                    assertEquals(test + ": reaches the right end", groups.navigation && r != layout.rowCount() - 2
                            && !(groups.numbers && r == layout.rowCount() - 3) ? 18.5f : end, end, 0.001f);
                    assertTrue(test, end >= 15 - 0.001f && end <= layout.widthUnits() + 0.001f);
                }
            }
        }
    }

    @Test
    public void everyKeyIsReachableWithTheDpad() {
        for (PcKeyGroups groups : everyChoice()) {
            for (PcKeyboardLayout layout : everyLayout(groups)) {
                Set<String> seen = new HashSet<>();
                ArrayDeque<String> queue = new ArrayDeque<>();
                queue.add("G");
                seen.add("G");
                while (!queue.isEmpty()) {
                    String id = queue.poll();
                    for (KeyboardFocus.Direction direction : KeyboardFocus.Direction.values()) {
                        KeyboardFocus focus = new KeyboardFocus(layout);
                        focus.focus(id);
                        focus.move(direction);
                        if (seen.add(focus.focused().id)) queue.add(focus.focused().id);
                    }
                }
                int total = 0;
                for (List<PcKey> row : layout.rows()) total += row.size();
                assertEquals(layout.id + " " + groups, total, seen.size());
            }
        }
    }

    private static String carried(String key, PcKeyGroups.Group hidden) {
        PcKeyboardLayout all = PcKeyboardLayout.byId(PcKeyboardLayout.US);
        KeyboardFocus focus = new KeyboardFocus(all);
        assertTrue(focus.focus(key));
        return new KeyboardFocus(all.with(PcKeyGroups.ALL.toggled(hidden)), focus).focused().id;
    }

    @Test
    public void theSelectionKeepsItsKeyOrGoesToANearOne() {
        assertEquals("G", carried("G", PcKeyGroups.Group.FUNCTION));
        assertEquals("Esc", carried("Esc", PcKeyGroups.Group.FUNCTION));
        assertEquals("Backspace", carried("Backspace", PcKeyGroups.Group.NUMBERS));
        assertTrue("a number below F5", NUMBER_KEYS.contains(carried("F5", PcKeyGroups.Group.FUNCTION)));
        assertTrue("an F key above 5", carried("5", PcKeyGroups.Group.NUMBERS).matches("F\\d+"));
        assertEquals("the right end of the same row", "ShiftR", carried("Up", PcKeyGroups.Group.NAVIGATION));
        // Every key lands somewhere on every layout, whichever group goes or comes back.
        for (PcKeyGroups groups : everyChoice()) {
            for (PcKeyboardLayout layout : everyLayout(groups)) {
                for (PcKeyGroups.Group group : PcKeyGroups.Group.values()) {
                    for (List<PcKey> row : layout.rows()) {
                        for (PcKey key : row) {
                            KeyboardFocus focus = new KeyboardFocus(layout);
                            focus.focus(key.id);
                            PcKeyboardLayout next = layout.with(groups.toggled(group));
                            PcKey now = new KeyboardFocus(next, focus).focused();
                            assertSame(now, next.key(now.id));
                            if (next.key(key.id) != null) assertEquals(key.id, now.id);
                        }
                    }
                }
            }
        }
    }

    @Test
    public void aLayoutIsTheSameObjectForTheSameChoice() {
        PcKeyboardLayout us = PcKeyboardLayout.byId(PcKeyboardLayout.US);
        assertSame(us, us.with(new PcKeyGroups(true, true, true)));
        PcKeyboardLayout small = us.with(new PcKeyGroups(false, true, false));
        assertSame(small, PcKeyboardLayout.byId(PcKeyboardLayout.US).with(new PcKeyGroups(false, true, false)));
        assertFalse(PcKeyGroups.ALL.equals(small.groups));
        assertNull(small.key("Up"));
    }
}
