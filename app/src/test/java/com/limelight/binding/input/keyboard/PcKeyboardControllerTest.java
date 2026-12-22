package com.limelight.binding.input.keyboard;

import static com.limelight.binding.input.keyboard.PcKeyboardController.NAVIGATE_DELAY_MS;
import static com.limelight.binding.input.keyboard.PcKeyboardController.NAVIGATE_REPEAT_MS;
import static com.limelight.binding.input.keyboard.PcKeyboardController.Pad;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

import java.util.ArrayList;
import java.util.List;

public class PcKeyboardControllerTest {
    private final List<String> events = new ArrayList<>();
    private final List<PcKeyGroups> chosen = new ArrayList<>();
    private int closed, changed;
    private final PcKeyboardController controller = new PcKeyboardController(
            PcKeyboardLayout.byId(PcKeyboardLayout.US),
            (vk, down, modifiers) -> events.add(Integer.toHexString(vk).toUpperCase() + (down ? "+" : "-")),
            new PcKeyboardController.Host() {
                @Override public void close() { closed++; }
                @Override public void changed() { changed++; }
                @Override public void groupsChosen(PcKeyGroups groups) { chosen.add(groups); }
            });

    private String focused() {
        return controller.focus().focused().id;
    }

    @Test
    public void dpadMovesTheSelectionOneKeyPerPress() {
        assertEquals("G", focused());
        controller.pad(Pad.RIGHT, true, 0);
        controller.pad(Pad.RIGHT, false, 10);
        assertEquals("H", focused());
        controller.pad(Pad.LEFT, true, 20);
        controller.pad(Pad.LEFT, false, 30);
        controller.pad(Pad.LEFT, true, 40);
        controller.pad(Pad.LEFT, false, 50);
        assertEquals("F", focused());
    }

    @Test
    public void aHeldDirectionRepeatsAfterTheDelayAtASteadyPace() {
        controller.pad(Pad.RIGHT, true, 1000);
        assertEquals("H", focused());
        controller.tick(1000 + NAVIGATE_DELAY_MS - 1);
        assertEquals("H", focused());
        controller.tick(1000 + NAVIGATE_DELAY_MS);
        assertEquals("J", focused());
        controller.tick(1000 + NAVIGATE_DELAY_MS + NAVIGATE_REPEAT_MS - 1);
        assertEquals("J", focused());
        controller.tick(1000 + NAVIGATE_DELAY_MS + NAVIGATE_REPEAT_MS);
        assertEquals("K", focused());
        controller.pad(Pad.RIGHT, false, 5000);
        assertFalse(controller.needsTick());
        controller.tick(9000);
        assertEquals("K", focused());
    }

    @Test
    public void theLeftStickNavigatesWithHysteresisAndTheDpadWins() {
        controller.stick(0.3f, 0, 0);
        assertEquals("G", focused());
        controller.stick(0.8f, 0.1f, 0);
        assertEquals("H", focused());
        // Easing a little does not release or re-trigger the direction.
        controller.stick(0.5f, 0, 100);
        controller.stick(0.8f, 0, 200);
        assertEquals("H", focused());
        controller.stick(0.1f, 0, 300);
        controller.stick(0, -0.9f, 400);
        assertEquals("Y", focused());
        controller.pad(Pad.DOWN, true, 500);
        assertEquals("H", focused());
        controller.stick(0, 0, 600);
        controller.pad(Pad.DOWN, false, 700);
        assertFalse(controller.needsTick());
    }

    @Test
    public void aPressesTheSelectedKeyAndHoldingItRepeats() {
        controller.pad(Pad.A, true, 0);
        assertEquals(List.of("47+"), events);
        controller.tick(PcKeyboardEngine.REPEAT_DELAY_MS);
        assertEquals(List.of("47+", "47+"), events);
        controller.pad(Pad.A, false, 500);
        assertEquals("47-", events.get(events.size() - 1));
    }

    @Test
    public void faceButtonsAreBackspaceSpaceAndEnterAndBCloses() {
        controller.pad(Pad.X, true, 0);
        controller.pad(Pad.X, false, 1);
        controller.pad(Pad.Y, true, 2);
        controller.pad(Pad.Y, false, 3);
        controller.pad(Pad.START, true, 4);
        controller.pad(Pad.START, false, 5);
        assertEquals(List.of("8+", "8-", "20+", "20-", "D+", "D-"), events);
        assertEquals(0, closed);
        controller.pad(Pad.B, true, 6);
        assertEquals(1, closed);
        controller.pad(Pad.B, false, 7);
        assertEquals(1, closed);
    }

    @Test
    public void bumpersCycleShiftAndCtrlLikeTheKeys() {
        controller.pad(Pad.LB, true, 0);
        controller.pad(Pad.LB, false, 1);
        assertEquals(StickyModifiers.State.ONCE, controller.engine().modifiers().state(PcModifier.SHIFT));
        controller.pad(Pad.LB, true, 2);
        controller.pad(Pad.LB, false, 3);
        assertEquals(StickyModifiers.State.LOCKED, controller.engine().modifiers().state(PcModifier.SHIFT));
        controller.pad(Pad.RB, true, 4);
        controller.pad(Pad.RB, false, 5);
        assertEquals(StickyModifiers.State.ONCE, controller.engine().modifiers().state(PcModifier.CTRL));
        controller.pad(Pad.LB, true, 6);
        controller.pad(Pad.LB, false, 7);
        assertEquals(StickyModifiers.State.OFF, controller.engine().modifiers().state(PcModifier.SHIFT));
    }

    @Test
    public void aTouchHidesTheSelectionAndTheNextPadInputShowsItAndActs() {
        assertTrue(controller.isFocusVisible());
        controller.touchDown(controller.layout().key("Q"), 7, 0);
        controller.touchUp(7);
        assertFalse(controller.isFocusVisible());
        assertEquals("the selection follows the finger", "Q", focused());
        events.clear();
        controller.pad(Pad.RIGHT, true, 10);
        controller.pad(Pad.RIGHT, false, 11);
        assertTrue(controller.isFocusVisible());
        assertEquals("the first press already moved from the touched key", "W", focused());
    }

    @Test
    public void theFirstAPressAfterTouchTypesTheTouchedKey() {
        controller.touchDown(controller.layout().key("Q"), 7, 0);
        controller.touchUp(7);
        events.clear();
        controller.pad(Pad.A, true, 20);
        controller.pad(Pad.A, false, 21);
        assertTrue(controller.isFocusVisible());
        assertEquals(2, events.size());
        assertEquals("the touched Q goes down", "51+", events.get(0));
        assertEquals("the touched Q comes up", "51-", events.get(1));
    }

    @Test
    public void closingWithControllerAndTouchKeysDownReleasesAll() {
        controller.pad(Pad.LB, true, 0);
        controller.pad(Pad.LB, false, 1);
        controller.pad(Pad.LB, true, 2);
        controller.pad(Pad.LB, false, 3);
        controller.pad(Pad.A, true, 4);
        controller.pad(Pad.X, true, 5);
        controller.touchDown(controller.layout().key("W"), 3, 6);
        controller.pad(Pad.RIGHT, true, 7);
        controller.release();
        assertFalse(controller.needsTick());
        assertFalse(controller.engine().hasHeldKeys());
        assertFalse(controller.engine().modifiers().any());
        int downs = 0, ups = 0;
        for (String event : events) {
            if (event.endsWith("+")) downs++; else ups++;
        }
        assertEquals(events.toString(), downs, ups);
    }

    @Test
    public void switchingLayoutReleasesWhatWasHeld() {
        controller.touchDown(controller.layout().key("W"), 1, 0);
        controller.setLayout(PcKeyboardLayout.byId(PcKeyboardLayout.DE));
        assertEquals(List.of("57+", "57-"), events);
        assertEquals("DE", controller.layout().id.toUpperCase());
        assertEquals("G", focused());
    }

    @Test
    public void releasingThePadsAlsoLetsGoOfAHeldStickOrHat() {
        controller.stick(1, 0, 0);
        assertTrue(controller.stickActive());
        assertTrue(controller.needsTick());
        controller.releasePads(100);
        assertFalse(controller.stickActive());
        assertFalse("The release never comes once the pad is gone", controller.needsTick());
        String before = focused();
        controller.tick(10_000);
        assertEquals(before, focused());
    }

    private void press(Pad button, long now) {
        controller.pad(button, true, now);
        controller.pad(button, false, now + 10);
    }

    /** A remote has no B: Up from the top row selects the close button, and OK there closes the keyboard. */
    @Test
    public void upFromTheTopRowSelectsTheCloseButtonAndOkClosesTheKeyboard() {
        controller.focus().focus("F5");
        press(Pad.UP, 0);
        assertTrue(controller.isCloseSelected());
        assertEquals("The key stays behind it", "F5", focused());
        // Left, right and more Up stay on it, also held past the repeat delay.
        press(Pad.LEFT, 100);
        press(Pad.RIGHT, 200);
        controller.pad(Pad.UP, true, 300);
        controller.tick(300 + NAVIGATE_DELAY_MS + NAVIGATE_REPEAT_MS);
        controller.pad(Pad.UP, false, 1000);
        assertTrue(controller.isCloseSelected());
        assertEquals("F5", focused());
        // Down goes back to the key it came from.
        press(Pad.DOWN, 1100);
        assertFalse(controller.isCloseSelected());
        assertEquals("F5", focused());
        press(Pad.UP, 1200);
        assertEquals(0, closed);
        controller.pad(Pad.A, true, 1300);
        assertEquals(1, closed);
        assertTrue("OK on the close button types nothing", events.isEmpty());
        controller.pad(Pad.A, false, 1310);
        assertTrue(events.isEmpty());
    }

    @Test
    public void closingOrTouchingLeavesTheCloseButton() {
        controller.focus().focus("Esc");
        press(Pad.UP, 0);
        assertTrue(controller.isCloseSelected());
        controller.release();
        assertFalse("The keyboard opens on a key again", controller.isCloseSelected());
        press(Pad.UP, 100);
        assertTrue(controller.isCloseSelected());
        controller.touchDown(controller.layout().key("Q"), 1, 200);
        controller.touchUp(1);
        assertFalse(controller.isCloseSelected());
        assertEquals(java.util.Arrays.asList("51+", "51-"), events);
        // A then presses the touched key, not the close button.
        controller.pad(Pad.A, true, 300);
        assertEquals(0, closed);
        assertEquals("51+", events.get(events.size() - 1));
        controller.pad(Pad.A, false, 310);
    }

    /** Hiding keys from the header with a pad: everything held goes up, and the switch stays selected. */
    @Test
    public void aPadHidesAGroupFromTheHeaderAndNothingStaysPressed() {
        controller.engine().tapModifier(PcModifier.CTRL);
        controller.engine().tapModifier(PcModifier.CTRL);
        controller.touchDown(controller.layout().key("F5"), 1, 0);
        press(Pad.UP, 10);
        assertEquals(PcKeyboardController.HeaderItem.CLOSE, controller.headerSelection());
        press(Pad.LEFT, 20);
        press(Pad.LEFT, 30);
        assertEquals("the switches are closed", PcKeyboardController.HeaderItem.KEYS, controller.headerSelection());
        press(Pad.A, 40);
        assertTrue(controller.isChoosing());
        for (int i = 0; i < 4; i++) press(Pad.LEFT, 50 + 20 * i);
        assertEquals(PcKeyboardController.HeaderItem.FUNCTION, controller.headerSelection());
        press(Pad.A, 200);
        assertEquals(List.of(new PcKeyGroups(false, true, true)), chosen);
        assertFalse(controller.layout().groups.function);
        assertFalse(controller.engine().hasHeldKeys());
        assertFalse(controller.engine().modifiers().any());
        int downs = 0, ups = 0;
        for (String event : events) {
            if (event.endsWith("+")) downs++; else ups++;
        }
        assertEquals(events.toString(), downs, ups);
        // The finger that held F5 lifts, and types nothing.
        int sent = events.size();
        controller.touchUp(1);
        assertEquals(sent, events.size());

        assertEquals("ready for the next one", PcKeyboardController.HeaderItem.FUNCTION, controller.headerSelection());
        assertTrue(controller.isChoosing());
        press(Pad.A, 300);
        assertEquals("and back", PcKeyGroups.ALL, controller.layout().groups);
        press(Pad.DOWN, 400);
        assertEquals(null, controller.headerSelection());
        assertTrue("on a key again", controller.layout().key(focused()) != null);
        assertEquals(0, closed);
    }

    @Test
    public void closingTheSwitchesOrTheKeyboardLeavesNoSelectionBehind() {
        controller.toggleChoosing();
        controller.focus().focus("Esc");
        press(Pad.UP, 0);
        press(Pad.LEFT, 20);
        press(Pad.LEFT, 40);
        assertEquals(PcKeyboardController.HeaderItem.NAVIGATION, controller.headerSelection());
        controller.toggleChoosing();
        assertEquals(PcKeyboardController.HeaderItem.KEYS, controller.headerSelection());
        controller.toggleChoosing();
        controller.release();
        assertFalse(controller.isChoosing());
        assertEquals(null, controller.headerSelection());
        assertTrue(chosen.isEmpty());
    }

    @Test
    public void anotherLanguageKeepsTheChosenGroups() {
        controller.toggleGroup(PcKeyGroups.Group.NUMBERS);
        PcKeyGroups groups = controller.layout().groups;
        controller.setLayout(PcKeyboardLayout.byId(PcKeyboardLayout.DE).with(groups));
        assertEquals(new PcKeyGroups(true, false, true), controller.layout().groups);
        assertEquals("G", focused());
    }
}
