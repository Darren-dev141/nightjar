package com.limelight.ui;

import android.app.Application;
import android.content.Context;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.widget.FrameLayout;

import com.limelight.binding.input.StylusButtonMapper;
import com.limelight.binding.input.touch.Magnifier;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.annotation.RealObject;
import org.robolectric.shadows.ShadowMotionEvent;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

import static org.junit.Assert.*;

/**
 * The lens over a stream of 1600 x 720 pixels: what is done on it stays on it, and everything else reaches the
 * stream. On Android 14, which looks for the view under a wheel or a button in the wrong place, and on 15.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34, 35}, qualifiers = "en-w800dp-h360dp-land-xhdpi", application = Application.class,
        shadows = MagnifierViewTest.CursorEvent.class)
public class MagnifierViewTest implements MagnifierView.Host {
    /**
     * Android finds the view under a mouse by the event's cursor, which is where its pointer is. Robolectric
     * has no cursor: every mouse event would be at 0, 0.
     */
    @Implements(MotionEvent.class)
    public static class CursorEvent extends ShadowMotionEvent {
        @RealObject private MotionEvent event;

        @Implementation protected float getXCursorPosition() { return event.getX(); }

        @Implementation protected float getYCursorPosition() { return event.getY(); }
    }

    private static final float[] SCREEN = {0, 0, 1600, 720};
    /** Beside the lens, which starts at the top right. */
    private static final float GAME_X = 200, GAME_Y = 600;

    private final List<String> stream = new ArrayList<>();
    private FrameLayout frame;
    private Magnifier model;
    private MagnifierView view;
    private int settled, closed;

    @Before
    public void openLens() {
        Context context = RuntimeEnvironment.getApplication();
        frame = new FrameLayout(context);
        View game = new View(context);
        game.setOnTouchListener((v, event) -> view.takes(event) || stream.add(name(event)));
        // As the stream does, which asks before it handles an event (GameTouchInput.routeMotionEvent).
        game.setOnHoverListener((v, event) -> view.takes(event) || stream.add(name(event)));
        game.setOnGenericMotionListener((v, event) -> view.takes(event) || stream.add(name(event)));
        frame.addView(game, new FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));
        model = new Magnifier(new float[] {Float.NaN, Float.NaN, Float.NaN, Float.NaN, Float.NaN});
        model.setView(SCREEN, SCREEN, 2);
        model.setOpen(true);
        view = new MagnifierView(context, model, this);
        frame.addView(view, view.layoutParams());
        changed();
    }

    @Override public void changed() {
        view.place(model.placement(SCREEN));
        frame.measure(View.MeasureSpec.makeMeasureSpec(1600, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(720, View.MeasureSpec.EXACTLY));
        frame.layout(0, 0, 1600, 720);
    }

    @Override public void settled() { settled++; }

    @Override public void closed() {
        closed++;
        model.setOpen(false);
        changed();
    }

    private static String name(MotionEvent event) {
        return MotionEvent.actionToString(event.getActionMasked()) + "/" + event.getPointerCount();
    }

    private float[] lens() {
        return model.placement(SCREEN).lens;
    }

    private void touch(int action, int index, float... points) {
        dispatch(MotionEvent.TOOL_TYPE_FINGER, InputDevice.SOURCE_TOUCHSCREEN, action, index, 0, 0, 0, points);
    }

    private boolean dispatch(int tool, int source, int action, int index, float scroll, int button, int held, float... points) {
        int count = points.length / 2;
        MotionEvent.PointerProperties[] ids = new MotionEvent.PointerProperties[count];
        MotionEvent.PointerCoords[] at = new MotionEvent.PointerCoords[count];
        for (int i = 0; i < count; i++) {
            ids[i] = new MotionEvent.PointerProperties();
            ids[i].id = i;
            ids[i].toolType = tool;
            at[i] = new MotionEvent.PointerCoords();
            at[i].x = points[2 * i];
            at[i].y = points[2 * i + 1];
            at[i].setAxisValue(MotionEvent.AXIS_VSCROLL, scroll);
        }
        MotionEvent event = MotionEvent.obtain(10, 20, action | index << MotionEvent.ACTION_POINTER_INDEX_SHIFT, count, ids, at,
                0, held, 1, 1, 0, 0, source, 0);
        ReflectionHelpers.callInstanceMethod(event, "setActionButton", ReflectionHelpers.ClassParameter.from(int.class, button));
        try {
            boolean pointer = action == MotionEvent.ACTION_SCROLL || action == MotionEvent.ACTION_HOVER_MOVE ||
                    action == MotionEvent.ACTION_BUTTON_PRESS || action == MotionEvent.ACTION_BUTTON_RELEASE;
            if (!pointer) return frame.dispatchTouchEvent(event);
            // What no view takes comes to the activity, which gives it to the stream (Game.onGenericMotionEvent).
            return frame.dispatchGenericMotionEvent(event) || view.takes(event) || stream.add(name(event));
        } finally {
            event.recycle();
        }
    }

    @Test
    public void theViewIsWhereTheLensIs() {
        float[] lens = lens();
        assertEquals(View.VISIBLE, view.getVisibility());
        assertEquals(lens[0], view.getX(), 1);
        assertEquals(lens[1], view.getY(), 1);
        assertEquals(lens[2], view.getWidth(), 1);
        assertEquals(lens[3], view.getHeight(), 1);
    }

    @Test
    public void aFingerThatStartsOnTheLensMovesItAndNeverReachesTheStreamEvenOutsideIt() {
        float[] before = lens();
        float x = before[0] + 40, y = before[1] + 150;
        touch(MotionEvent.ACTION_DOWN, 0, x, y);
        for (int step = 1; step <= 10; step++) touch(MotionEvent.ACTION_MOVE, 0, x - 50 * step, y + 20 * step);
        // Past the bottom left of the screen, where the lens cannot follow.
        touch(MotionEvent.ACTION_MOVE, 0, 5, 715);
        touch(MotionEvent.ACTION_UP, 0, 5, 715);
        assertEquals(Collections.emptyList(), stream);
        assertTrue(lens()[0] < before[0]);
        assertTrue(lens()[1] > before[1]);
        assertEquals("kept once, as the finger lifts", 1, settled);
        assertEquals(before[2], lens()[2], .01f);
    }

    @Test
    public void aFingerInTheGameStaysTheGamesWhileItCrossesTheLensAndASecondOneWorksTheLens() {
        float[] lens = lens();
        float insideX = lens[0] + 60, insideY = lens[1] + 150;
        touch(MotionEvent.ACTION_DOWN, 0, GAME_X, GAME_Y);
        touch(MotionEvent.ACTION_MOVE, 0, insideX, insideY);
        assertEquals("the lens has not moved", lens[0], lens()[0], 0);
        touch(MotionEvent.ACTION_POINTER_DOWN, 1, GAME_X, GAME_Y, insideX, insideY);
        touch(MotionEvent.ACTION_MOVE, 0, GAME_X, GAME_Y, insideX - 100, insideY);
        assertTrue(lens()[0] < lens[0]);
        touch(MotionEvent.ACTION_POINTER_UP, 1, GAME_X, GAME_Y, insideX - 100, insideY);
        touch(MotionEvent.ACTION_UP, 0, GAME_X, GAME_Y);
        assertTrue("only ever one finger for the game: " + stream, stream.stream().allMatch(event -> event.endsWith("/1")));
        assertEquals("ACTION_DOWN/1", stream.get(0));
        assertEquals("ACTION_UP/1", stream.get(stream.size() - 1));
        assertFalse(stream.contains("ACTION_CANCEL/1"));
    }

    @Test
    public void aPinchOnTheLensChangesTheZoomOnly() {
        float[] lens = lens();
        float x = lens[0] + 160, y = lens[1] + 160;
        float zoom = model.saved()[4];
        touch(MotionEvent.ACTION_DOWN, 0, x - 60, y);
        touch(MotionEvent.ACTION_POINTER_DOWN, 1, x - 60, y, x + 60, y);
        touch(MotionEvent.ACTION_MOVE, 0, x - 90, y, x + 90, y);
        touch(MotionEvent.ACTION_POINTER_UP, 1, x - 90, y, x + 90, y);
        touch(MotionEvent.ACTION_UP, 0, x - 90, y);
        assertEquals(zoom * 1.5f, model.saved()[4], .01f);
        assertEquals(lens[2], lens()[2], 0);
        assertEquals(Collections.emptyList(), stream);
    }

    @Test
    public void theCloseButtonEndsItAndTheNextTouchThereIsTheGames() {
        float[] close = model.placement(SCREEN).close;
        float x = close[0] + close[2] / 2, y = close[1] + close[3] / 2;
        touch(MotionEvent.ACTION_DOWN, 0, x, y);
        assertEquals(0, closed);
        touch(MotionEvent.ACTION_UP, 0, x, y);
        assertEquals(1, closed);
        assertEquals(View.GONE, view.getVisibility());
        assertEquals(Collections.emptyList(), stream);
        touch(MotionEvent.ACTION_DOWN, 0, x, y);
        assertEquals(Collections.singletonList("ACTION_DOWN/1"), stream);
    }

    @Test
    public void aFingerStillOnALensThatClosedUnderItStaysAwayFromTheStream() {
        float[] lens = lens();
        touch(MotionEvent.ACTION_DOWN, 0, lens[0] + 40, lens[1] + 150);
        model.setOpen(false);
        changed();
        assertEquals("unseen, and still the finger's", View.INVISIBLE, view.getVisibility());
        touch(MotionEvent.ACTION_MOVE, 0, GAME_X, GAME_Y);
        touch(MotionEvent.ACTION_UP, 0, GAME_X, GAME_Y);
        assertEquals(View.GONE, view.getVisibility());
        assertEquals(Collections.emptyList(), stream);
    }

    @Test
    public void theMouseWheelZoomsOverTheLensAndScrollsBesideIt() {
        float[] lens = lens();
        float zoom = model.saved()[4];
        assertTrue(mouse(MotionEvent.ACTION_SCROLL, 1, lens[0] + 40, lens[1] + 150));
        assertTrue(model.saved()[4] > zoom);
        assertEquals(Collections.emptyList(), stream);
        mouse(MotionEvent.ACTION_SCROLL, 1, GAME_X, GAME_Y);
        assertEquals(Collections.singletonList("ACTION_SCROLL/1"), stream);
    }

    /** The pointers with buttons: a mouse, a touchpad as Android 14 reports it, and a pen. */
    private static final int[][] POINTERS = {
            {MotionEvent.TOOL_TYPE_MOUSE, InputDevice.SOURCE_MOUSE, MotionEvent.BUTTON_PRIMARY},
            {MotionEvent.TOOL_TYPE_FINGER, InputDevice.SOURCE_MOUSE, MotionEvent.BUTTON_PRIMARY},
            {MotionEvent.TOOL_TYPE_STYLUS, InputDevice.SOURCE_STYLUS, MotionEvent.BUTTON_STYLUS_PRIMARY},
    };

    @Test
    public void aButtonPressedOnTheLensStaysTheLensesWhereverItIsReleased() {
        for (int[] pointer : POINTERS) {
            float[] lens = lens();
            float x = lens[0] + 40, y = lens[1] + 150;
            int button = pointer[2];
            pointer(pointer, MotionEvent.ACTION_DOWN, 0, button, x, y);
            pointer(pointer, MotionEvent.ACTION_BUTTON_PRESS, button, button, x, y);
            pointer(pointer, MotionEvent.ACTION_MOVE, 0, button, GAME_X, GAME_Y);
            pointer(pointer, MotionEvent.ACTION_BUTTON_RELEASE, button, 0, 5, 5);
            pointer(pointer, MotionEvent.ACTION_UP, 0, 0, 5, 5);
            assertEquals("tool " + pointer[0], Collections.emptyList(), stream);
            // The next click beside the lens is the game's again.
            pointer(pointer, MotionEvent.ACTION_DOWN, 0, button, 5, 5);
            pointer(pointer, MotionEvent.ACTION_BUTTON_PRESS, button, button, 5, 5);
            pointer(pointer, MotionEvent.ACTION_BUTTON_RELEASE, button, 0, 5, 5);
            pointer(pointer, MotionEvent.ACTION_UP, 0, 0, 5, 5);
            assertEquals("tool " + pointer[0], Arrays.asList("ACTION_DOWN/1", "ACTION_BUTTON_PRESS/1",
                    "ACTION_BUTTON_RELEASE/1", "ACTION_UP/1"), stream);
            stream.clear();
        }
    }

    @Test
    public void aButtonPressedInTheGameStaysTheGamesOverTheLens() {
        float[] lens = lens();
        float x = lens[0] + 40, y = lens[1] + 150;
        int first = MotionEvent.BUTTON_PRIMARY, second = MotionEvent.BUTTON_SECONDARY;
        int[] mouse = POINTERS[0];
        pointer(mouse, MotionEvent.ACTION_DOWN, 0, first, GAME_X, GAME_Y);
        pointer(mouse, MotionEvent.ACTION_BUTTON_PRESS, first, first, GAME_X, GAME_Y);
        pointer(mouse, MotionEvent.ACTION_BUTTON_PRESS, second, first | second, x, y);
        pointer(mouse, MotionEvent.ACTION_BUTTON_RELEASE, second, first, x, y);
        pointer(mouse, MotionEvent.ACTION_BUTTON_RELEASE, first, 0, x, y);
        pointer(mouse, MotionEvent.ACTION_UP, 0, 0, x, y);
        assertEquals(Arrays.asList("ACTION_DOWN/1", "ACTION_BUTTON_PRESS/1", "ACTION_BUTTON_PRESS/1",
                "ACTION_BUTTON_RELEASE/1", "ACTION_BUTTON_RELEASE/1", "ACTION_UP/1"), stream);
    }

    @Test
    public void aPenButtonPressedWhileHoveringOverTheLensDoesNothingInTheGame() {
        float[] lens = lens();
        float x = lens[0] + 40, y = lens[1] + 150;
        int button = MotionEvent.BUTTON_STYLUS_PRIMARY;
        int[] pen = POINTERS[2];
        pointer(pen, MotionEvent.ACTION_HOVER_MOVE, 0, 0, x, y);
        assertTrue("Android 14 sends it as a key first", view.takes(penKey(KeyEvent.ACTION_DOWN)));
        pointer(pen, MotionEvent.ACTION_BUTTON_PRESS, button, button, x, y);
        // Still held as the pen goes on over the game, which would read the button from any event.
        pointer(pen, MotionEvent.ACTION_HOVER_MOVE, 0, button, GAME_X, GAME_Y);
        pointer(pen, MotionEvent.ACTION_BUTTON_RELEASE, button, 0, GAME_X, GAME_Y);
        assertEquals(Collections.emptyList(), stream);
        assertTrue(view.takes(penKey(KeyEvent.ACTION_UP)));
        pointer(pen, MotionEvent.ACTION_HOVER_MOVE, 0, 0, GAME_X, GAME_Y);
        assertTrue(stream.contains("ACTION_HOVER_MOVE/1"));

        // Pressed over the game, it stays the game's until it is let go over the lens.
        assertFalse(view.takes(penKey(KeyEvent.ACTION_DOWN)));
        pointer(pen, MotionEvent.ACTION_BUTTON_PRESS, button, button, GAME_X, GAME_Y);
        pointer(pen, MotionEvent.ACTION_HOVER_MOVE, 0, button, x, y);
        stream.clear();
        pointer(pen, MotionEvent.ACTION_BUTTON_RELEASE, button, 0, x, y);
        assertEquals(Collections.singletonList("ACTION_BUTTON_RELEASE/1"), stream);
        assertFalse(view.takes(penKey(KeyEvent.ACTION_UP)));
    }

    private static KeyEvent penKey(int action) {
        return new KeyEvent(0, 10, action, StylusButtonMapper.KEYCODE_STYLUS_BUTTON_PRIMARY, 0, 0, 0, 0, 0,
                InputDevice.SOURCE_STYLUS);
    }

    private void pointer(int[] pointer, int action, int button, int held, float x, float y) {
        dispatch(pointer[0], pointer[1], action, 0, 0, button, held, x, y);
    }

    private boolean mouse(int action, float scroll, float x, float y) {
        return dispatch(MotionEvent.TOOL_TYPE_MOUSE, InputDevice.SOURCE_MOUSE, action, 0, scroll, 0, 0, x, y);
    }
}
