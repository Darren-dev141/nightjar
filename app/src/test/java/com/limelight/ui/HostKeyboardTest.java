package com.limelight.ui;

import org.junit.Test;

import static org.junit.Assert.*;

public class HostKeyboardTest {
    private final HostKeyboard keyboard = new HostKeyboard();

    @Test
    public void aRaiseOpensTheKeyboardOnlyRightAfterTheUsersOwnInput() {
        keyboard.onFocus(0);
        assertFalse("a game field that takes the focus by itself", keyboard.mayOpen(10_000));

        keyboard.onPress(0.5f, 10_000);
        assertTrue(keyboard.mayOpen(10_000 + HostKeyboard.INPUT_WINDOW_MS));
        assertFalse("too long after the tap", keyboard.mayOpen(10_001 + HostKeyboard.INPUT_WINDOW_MS));
        assertFalse("a clock that went back is no proof", keyboard.mayOpen(9_999));

        keyboard.onInput(20_000);
        assertTrue("a key counts like a tap", keyboard.mayOpen(20_500));
    }

    @Test
    public void noFieldNoKeyboard() {
        keyboard.onPress(0.5f, 1_000);
        assertFalse(keyboard.mayOpen(1_000));
        keyboard.onFocus(0);
        keyboard.onLower();
        assertFalse("the field lost the focus", keyboard.mayOpen(1_000));
    }

    // The PC tells of the field again and again while its window is dragged or its page scrolls.
    @Test
    public void aFieldThatOnlyMovedNeedsATapOnIt() {
        keyboard.onFocus(7);
        keyboard.onFieldRect(6554, 13107, 32768, 19661); // 0.1 to 0.5 across, 0.2 to 0.3 down
        assertFalse("it just got the focus", keyboard.onlyMoved(1_000));
        keyboard.onFocus(7);
        assertTrue("nobody tapped", keyboard.onlyMoved(1_000));

        keyboard.tapped(0.3f, 0.25f, 1_000);
        assertFalse(keyboard.onlyMoved(1_000 + HostKeyboard.INPUT_WINDOW_MS));
        assertTrue("long ago", keyboard.onlyMoved(1_001 + HostKeyboard.INPUT_WINDOW_MS));
        keyboard.tapped(0.3f, 0.35f, 1_000);
        assertTrue("beside it", keyboard.onlyMoved(1_000));
        keyboard.tapped(Float.NaN, Float.NaN, 1_000);
        assertFalse("the PC's pointer can be on it", keyboard.onlyMoved(1_000));
        keyboard.forgetTap();
        assertTrue(keyboard.onlyMoved(1_000));

        keyboard.onFieldRect(-1, -1, -1, -1);
        assertFalse("a host that sends no place", keyboard.onlyMoved(1_000));
        keyboard.onFieldRect(6554, 13107, 32768, 19661);
        keyboard.onLower();
        keyboard.onFocus(7);
        keyboard.onFieldRect(6554, 13107, 32768, 19661);
        assertFalse("it was gone meanwhile", keyboard.onlyMoved(1_000));
        keyboard.onFocus(8);
        assertFalse("another field", keyboard.onlyMoved(1_000));
        keyboard.onFocus(0);
        keyboard.onFocus(0);
        assertFalse("a host that names no field", keyboard.onlyMoved(1_000));
    }

    // A window behind, taken by its title bar: its field is heard of only in mid-drag.
    @Test
    public void aFieldHeardOfAfterADragStaysClosedUnlessTheDragStayedOnIt() {
        keyboard.onPress(0.15f, 1_000);
        keyboard.onDrag(0.3f, 0.15f, 0.3f, 0.5f);
        heardOf(7);
        assertTrue("dragged down from above it", keyboard.onlyMoved(1_100));
        keyboard.onDrag(0.3f, 0.25f, 0.3f, 0.1f);
        heardOf(8);
        assertTrue("dragged up: the field came to where the finger pressed", keyboard.onlyMoved(1_100));
        keyboard.onDrag(0.2f, 0.25f, 0.4f, 0.25f);
        heardOf(9);
        assertFalse("text selected in it", keyboard.onlyMoved(1_100));
        keyboard.onDrag(Float.NaN, Float.NaN, Float.NaN, Float.NaN);
        heardOf(10);
        assertTrue("on the trackpad", keyboard.onlyMoved(1_100));
        keyboard.onFieldRect(-1, -1, -1, -1);
        assertFalse("a host that sends no place", keyboard.onlyMoved(1_100));
        keyboard.onPress(0.5f, 2_000);
        heardOf(11);
        assertFalse("a new press that is no drag", keyboard.onlyMoved(2_100));
        keyboard.onDrag(0.3f, 0.15f, 0.3f, 0.5f);
        keyboard.onInput(3_000);
        heardOf(12);
        assertFalse("a key since the drag", keyboard.onlyMoved(3_100));
    }

    @Test
    public void onlyANewFieldBesideTheFingerWaitsForItToLift() {
        heardOf(7);
        assertTrue("on the title bar", keyboard.waitsForLift(0.3f, 0.15f, false));
        assertFalse("on the field", keyboard.waitsForLift(0.3f, 0.25f, false));
        assertTrue("on the trackpad", keyboard.waitsForLift(Float.NaN, Float.NaN, false));
        heardOf(7);
        assertFalse("it had the focus before", keyboard.waitsForLift(0.3f, 0.15f, false));
        assertTrue("told of twice under one finger", keyboard.waitsForLift(0.3f, 0.15f, true));
        heardOf(8);
        assertFalse("another field, under the finger", keyboard.waitsForLift(0.3f, 0.25f, true));
        keyboard.onFieldRect(-1, -1, -1, -1);
        assertFalse("a host that sends no place", keyboard.waitsForLift(0.3f, 0.15f, false));
    }

    private void heardOf(int element) {
        keyboard.onFocus(element);
        keyboard.onFieldRect(6554, 13107, 32768, 19661); // 0.1 to 0.5 across, 0.2 to 0.3 down
    }

    @Test
    public void aTapFindsTheFocusedFieldOnlyInsideItAndNotOnceTheUserClosedIt() {
        assertEquals("no field", 0, keyboard.tapped(0.5f, 0.5f, 1_000));
        keyboard.onFocus(7);
        assertEquals("a host that sends no place", 0, keyboard.tapped(0.5f, 0.5f, 1_000));
        keyboard.onFieldRect(-1, -1, -1, -1);
        assertEquals(0, keyboard.tapped(0f, 0f, 1_000));
        keyboard.onFieldRect(6554, 13107, 32768, 19661); // 0.1 to 0.5 across, 0.2 to 0.3 down
        assertEquals(7, keyboard.tapped(0.3f, 0.25f, 1_000));
        assertTrue(keyboard.isFocused(7));
        for (float[] beside : new float[][] {{0.05f, 0.25f}, {0.55f, 0.25f}, {0.3f, 0.15f}, {0.3f, 0.35f}}) {
            assertEquals(0, keyboard.tapped(beside[0], beside[1], 1_000));
        }

        keyboard.onVisibility(true, 1_000);
        assertEquals("its keyboard is open", 0, keyboard.tapped(0.3f, 0.25f, 1_000));
        keyboard.onVisibility(false, 2_000);
        assertEquals("the user closed it here", 0, keyboard.tapped(0.3f, 0.25f, 1_000));

        keyboard.onFocus(8);
        keyboard.onFieldRect(6554, 13107, 32768, 19661);
        assertEquals(8, keyboard.tapped(0.3f, 0.25f, 1_000));
        assertFalse(keyboard.isFocused(7));
        keyboard.onLower();
        assertFalse(keyboard.isFocused(8));
        assertEquals(0, keyboard.tapped(0.3f, 0.25f, 1_000));
        keyboard.onFocus(9);
        assertEquals("the place went with the field", 0, keyboard.tapped(0.3f, 0.25f, 1_000));
    }

    @Test
    public void aKeyboardTheUserClosedStaysClosedForThatFieldOnly() {
        keyboard.onPress(0.5f, 1_000);
        keyboard.onFocus(0);
        assertTrue(keyboard.mayOpen(1_100));
        keyboard.onOpened();
        keyboard.onVisibility(true, 1_200);

        // The user closes it, then taps on the stream again: the same field does not reopen it.
        assertTrue(keyboard.onVisibility(false, 2_000));
        keyboard.onPress(0.5f, 2_500);
        assertTrue(keyboard.dismissedHere());
        assertFalse(keyboard.mayOpen(2_600));

        // The focus moves to another field (an update) right after a tap: it opens again.
        keyboard.onFocus(0);
        assertFalse(keyboard.dismissedHere());
        assertTrue(keyboard.mayOpen(2_600));
    }

    @Test
    public void withElementIdsAClosedKeyboardStaysClosedForThatFieldEvenWhenTheFocusComesBack() {
        int x = 0x1234_5678, y = 0x8000_0001;
        keyboard.onPress(0.5f, 1_000);
        keyboard.onFocus(x);
        assertTrue(keyboard.mayOpen(1_100));
        keyboard.onOpened();
        keyboard.onVisibility(true, 1_200);
        assertTrue(keyboard.onVisibility(false, 2_000));

        // The host repeats the field (an update for the same element): still closed.
        keyboard.onFocus(x);
        keyboard.onPress(0.5f, 2_500);
        assertTrue(keyboard.dismissedHere());
        assertFalse(keyboard.mayOpen(2_600));

        // Another field, an id with the top bit set: it opens.
        keyboard.onFocus(y);
        assertFalse(keyboard.dismissedHere());
        assertTrue(keyboard.mayOpen(2_600));

        // Back to the first, by an update or after a lower: closed for it still.
        keyboard.onFocus(x);
        assertTrue(keyboard.dismissedHere());
        assertFalse(keyboard.mayOpen(2_600));
        keyboard.onLower();
        keyboard.onPress(0.5f, 3_000);
        keyboard.onFocus(x);
        assertFalse(keyboard.mayOpen(3_100));

        // A new connection forgets it.
        keyboard.reset();
        keyboard.onPress(0.5f, 4_000);
        keyboard.onFocus(x);
        assertTrue(keyboard.mayOpen(4_100));
    }

    @Test
    public void withoutElementIdsEveryRaiseIsAnotherField() {
        keyboard.onPress(0.5f, 1_000);
        keyboard.onFocus(0);
        keyboard.onVisibility(true, 1_100);
        keyboard.onVisibility(false, 1_200);
        assertTrue(keyboard.dismissedHere());
        // An older host's raise for the same field cannot be told from another one.
        keyboard.onLower();
        keyboard.onPress(0.5f, 2_000);
        keyboard.onFocus(0);
        assertTrue(keyboard.mayOpen(2_100));
    }

    @Test
    public void closingTheKeyboardTheHostOpenedMakesTheNextOneTheUsers() {
        keyboard.onPress(0.5f, 1_000);
        keyboard.onFocus(0);
        keyboard.onOpened();
        keyboard.onVisibility(true, 1_100);
        assertTrue(keyboard.hostOpened());

        keyboard.onVisibility(false, 2_000);
        assertFalse(keyboard.hostOpened());
        // Opened again by hand: the field's lower leaves it open.
        keyboard.onVisibility(true, 3_000);
        assertFalse(keyboard.onLower());
    }

    @Test
    public void theLowerClosesTheKeyboardTheHostOpenedAndIsNoDismissal() {
        keyboard.onPress(0.5f, 1_000);
        keyboard.onFocus(0);
        keyboard.onOpened();
        keyboard.onVisibility(true, 1_100);
        assertTrue(keyboard.onLower());
        keyboard.onVisibility(false, 1_200);

        keyboard.onPress(0.5f, 5_000);
        keyboard.onFocus(0);
        assertTrue(keyboard.mayOpen(5_100));
        assertFalse("the lower already gave up ownership", keyboard.onLower());
    }

    @Test
    public void theStreamMovesUpSoThePressStaysAboveTheKeyboardAndBackWhenItCloses() {
        keyboard.onPress(0.75f, 1_000);
        keyboard.onFocus(0);
        assertEquals("closed: no move", 0, keyboard.pan(2400, 1000, 0, 2400, 24), 0);
        keyboard.onVisibility(true, 1_300);
        // The press at 1800 of 2400, the keyboard's top edge at 1400, 24 px of room.
        assertEquals(-424, keyboard.pan(2400, 1000, 0, 2400, 24), 0);
        // The stream laid out lower (letterboxed) moves by as much more.
        assertEquals(-524, keyboard.pan(2400, 1000, 100, 2400, 24), 0);

        keyboard.onVisibility(false, 2_000);
        assertEquals(0, keyboard.pan(2400, 1000, 0, 2400, 24), 0);
    }

    @Test
    public void aPressAboveTheKeyboardOrAFloatingKeyboardMovesNothing() {
        keyboard.onPress(0.25f, 1_000);
        keyboard.onFocus(0);
        keyboard.onVisibility(true, 1_100);
        assertEquals(0, keyboard.pan(2400, 1000, 0, 2400, 24), 0);
        assertEquals("a floating keyboard covers no bottom", 0, keyboard.pan(2400, 0, 0, 2400, 24), 0);
    }

    @Test
    public void theTargetIsLockedForOneKeyboardAndNeedsAFreshPressIntoAHostField() {
        keyboard.onPress(0.75f, 1_000);
        keyboard.onFocus(0);
        keyboard.onVisibility(true, 1_000 + HostKeyboard.PRESS_MAX_AGE_MS + 1);
        assertEquals("the press is stale when the keyboard opens", 0, keyboard.pan(2400, 1000, 0, 2400, 24), 0);
        keyboard.onVisibility(false, 7_000);

        keyboard.onPress(0.75f, 8_000);
        keyboard.onVisibility(true, 8_100);
        float pan = keyboard.pan(2400, 1000, 0, 2400, 24);
        assertEquals(-424, pan, 0);
        // A press while it is open does not move the stream again.
        keyboard.onPress(0.95f, 8_500);
        assertEquals(pan, keyboard.pan(2400, 1000, 0, 2400, 24), 0);

        // No host field: a keyboard opened by hand covers the stream as before.
        keyboard.onLower();
        keyboard.onVisibility(false, 9_000);
        keyboard.onPress(0.75f, 9_500);
        keyboard.onVisibility(true, 9_600);
        assertEquals(0, keyboard.pan(2400, 1000, 0, 2400, 24), 0);
    }

    @Test
    public void aPressWithoutAPointStillCountsAsInputButMovesNothing() {
        keyboard.onPress(Float.NaN, 1_000);
        keyboard.onFocus(0);
        assertTrue(keyboard.mayOpen(1_100));
        keyboard.onVisibility(true, 1_200);
        assertEquals(0, keyboard.pan(2400, 1000, 0, 2400, 24), 0);
    }

    @Test
    public void aNewConnectionForgetsTheFieldTheInputAndTheTarget() {
        keyboard.onPress(0.75f, 1_000);
        keyboard.onFocus(0);
        keyboard.onOpened();
        keyboard.onVisibility(true, 1_100);
        keyboard.reset();
        assertFalse(keyboard.hostOpened());
        assertEquals(0, keyboard.pan(2400, 1000, 0, 2400, 24), 0);
        keyboard.onFocus(0);
        assertFalse("input before the reset does not count", keyboard.mayOpen(1_200));
        assertTrue(keyboard.visible());
    }

    @Test
    public void theOffsetIsVPlusViewportOffset() {
        assertEquals(-50, HostKeyboard.offset(1000, 974, 24), 0);
        assertEquals(0, HostKeyboard.offset(100, 974, 24), 0);
    }

    @Test
    public void aTapIntoZoomedOrPannedBottomBorderStillPansAboveKeyboard() {
        // Vertically letterboxed stream (streamHeight=1200 at top=400 in parent=2000) panned down into bottom border.
        keyboard.onPress(1.25f, 1_000);
        keyboard.onFocus(0);
        keyboard.onVisibility(true, 1_100);
        // focus = 400 + 1.25 * 1200 = 1900, visibleBottom = 2000 - 900 = 1100, margin = 24 -> pan = -824.
        assertEquals(-824, keyboard.pan(2000, 900, 400, 1200, 24), 0);

        keyboard.onVisibility(false, 2_000);
        keyboard.onPress(Float.POSITIVE_INFINITY, 3_000);
        keyboard.onFocus(0);
        keyboard.onVisibility(true, 3_100);
        assertEquals(0, keyboard.pan(2000, 900, 400, 1200, 24), 0);
    }

    @Test
    public void hostFieldRectTakesPrecedenceOverPressAndUpdatesWhileKeyboardIsOpen() {
        assertTrue(Float.isNaN(HostKeyboard.fieldTopFraction(-1, -1, -1, -1)));
        assertTrue(Float.isNaN(HostKeyboard.fieldBottomFraction(-1, -1, -1, -1)));
        assertTrue(Float.isNaN(HostKeyboard.fieldBottomFraction(100, 100, 100, 200)));
        assertTrue(Float.isNaN(HostKeyboard.fieldBottomFraction(100, 200, 200, 200)));
        assertTrue(Float.isNaN(HostKeyboard.fieldBottomFraction(0, 0, 65536, 1000)));
        assertEquals(0.61f, HostKeyboard.fieldTopFraction(1000, 40000, 30000, 52428), 0.002f);
        assertEquals(0.8f, HostKeyboard.fieldBottomFraction(1000, 40000, 30000, 52428), 0.001f);

        // User tapped near the top (0.10) to open a dialog whose compact input sits near the bottom (0.80..0.85).
        keyboard.onPress(0.10f, 1_000);
        keyboard.onFocus(42, 0.80f, 0.85f);
        keyboard.onVisibility(true, 1_100);
        // focus = 0.85 * 2400 = 2040, visibleBottom = 1400, margin = 24 -> pan = -664.
        assertEquals(-664, keyboard.pan(2400, 1000, 0, 2400, 24), 0.1f);

        // Moving focus to another compact field higher up while the keyboard stays open updates the pan.
        keyboard.onFocus(43, 0.60f, 0.65f);
        // focus = 0.65 * 2400 = 1560, visibleBottom = 1400, margin = 24 -> pan = -184.
        assertEquals(-184, keyboard.pan(2400, 1000, 0, 2400, 24), 0.1f);

        // An update without a rect keeps the current pan instead of snapping mid-typing.
        keyboard.onFocus(43, Float.NaN, Float.NaN);
        assertEquals(-184, keyboard.pan(2400, 1000, 0, 2400, 24), 0.1f);

        // After closing and lowering, a manually opened keyboard on an auto-focused compact field (no tap)
        // still pans using the host field's bottom edge.
        keyboard.onVisibility(false, 2_000);
        keyboard.onLower();
        keyboard.onFocus(99, 0.70f, 0.75f);
        keyboard.onVisibility(true, 20_000);
        assertEquals(-424, keyboard.pan(2400, 1000, 0, 2400, 24), 0.1f);

        // Lowering clears fieldTop/fieldBottom so a later focus without a rect falls back to pressY.
        keyboard.onVisibility(false, 21_000);
        keyboard.onLower();
        keyboard.onPress(0.70f, 22_000);
        keyboard.onFocus(100, Float.NaN, Float.NaN);
        keyboard.onVisibility(true, 22_100);
        // focus = 0.70 * 2400 = 1680 -> pan = 1400 - 24 - 1680 = -304.
        assertEquals(-304, keyboard.pan(2400, 1000, 0, 2400, 24), 0.1f);
    }

    @Test
    public void tallEditableDocumentPrefersRecentTapSoCaretIsNotPannedOffscreen() {
        // Full-height editor spanning 0.05..0.95 (2160 px tall, taller than 1400 px above keyboard).
        // Tapping near the top (0.15 -> 360 px) must NOT pan by -904 px and push the tap offscreen.
        keyboard.onPress(0.15f, 1_000);
        keyboard.onFocus(50, 0.05f, 0.95f);
        keyboard.onVisibility(true, 1_100);
        assertEquals(0, keyboard.pan(2400, 1000, 0, 2400, 24), 0.1f);

        // Tapping near the bottom of the same tall editor (0.75 -> 1800 px) pans to keep the tap visible.
        keyboard.onVisibility(false, 2_000);
        keyboard.onPress(0.75f, 3_000);
        keyboard.onFocus(50, 0.05f, 0.95f);
        keyboard.onVisibility(true, 3_100);
        assertEquals(-424, keyboard.pan(2400, 1000, 0, 2400, 24), 0.1f);

        // Without a recent tap inside the tall editor, clamp so the top edge stays onscreen (-120 px).
        keyboard.onVisibility(false, 4_000);
        keyboard.onLower();
        keyboard.onFocus(51, 0.05f, 0.95f, 20_000);
        keyboard.onVisibility(true, 20_000);
        assertEquals(-120, keyboard.pan(2400, 1000, 0, 2400, 24), 0.1f);

        // Switching while the keyboard remains open from a compact bottom field to a newly tapped
        // line inside a tall editor captures the fresh press and keeps that caret above the IME.
        keyboard.onVisibility(false, 21_000);
        keyboard.onLower();
        keyboard.onPress(0.82f, 22_000);
        keyboard.onFocus(60, 0.80f, 0.85f, 22_050);
        keyboard.onVisibility(true, 22_100);
        assertEquals(-664, keyboard.pan(2400, 1000, 0, 2400, 24), 0.1f);
        // Now tap at 0.75 (1800 px) inside a tall editor (0.05..0.95) without closing the IME.
        keyboard.onPress(0.75f, 23_000);
        keyboard.onFocus(61, 0.05f, 0.95f, 23_050);
        assertEquals(-424, keyboard.pan(2400, 1000, 0, 2400, 24), 0.1f);
        // Switching to a tall editor via Tab much later (stale press) clamps to the field top.
        keyboard.onFocus(62, 0.05f, 0.95f, 40_000);
        assertEquals(-120, keyboard.pan(2400, 1000, 0, 2400, 24), 0.1f);
    }
}
