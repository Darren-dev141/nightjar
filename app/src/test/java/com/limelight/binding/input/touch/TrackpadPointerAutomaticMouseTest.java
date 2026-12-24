/**
 * Automatic mouse mode on {@link TrackpadPointer} against the real shared policy through JNI
 * ({@code nightjar_policy::cursor_mode}, docs/designs/30-automatic-mouse-mode.md §5.2): the first
 * motion after a hide goes out as relative, the pointer follows the PC's own moves and jumps to its
 * cursor when absolute input returns without sending anything, a held button delays that return,
 * the clip confines the pointer, echoes do not pull it back, and the hotkeys lock and unlock.
 */
package com.limelight.binding.input.touch;

import android.app.Application;
import android.content.Context;
import android.view.View;

import com.limelight.binding.input.AutomaticMouse;
import com.limelight.nvstream.NvConnection;
import com.limelight.nvstream.StreamConfiguration;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.ui.LocalCursorView;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowSystemClock;

import java.time.Duration;
import java.util.ArrayList;
import java.util.List;

import static org.junit.Assert.*;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 30, application = Application.class)
public class TrackpadPointerAutomaticMouseTest {
    private static final int W = 1920, H = 1080;
    private static final int VISIBLE = AutomaticMouse.VISIBLE;

    private static final class RecordingConnection extends NvConnection {
        final List<int[]> positions = new ArrayList<>();
        final List<int[]> moves = new ArrayList<>();

        RecordingConnection() {
            super(null, new ComputerDetails.AddressTuple("127.0.0.1", 47989), 47984, "test",
                    new StreamConfiguration.Builder().build(), null, null);
        }

        @Override public boolean canSendInput() { return true; }
        @Override public void sendMousePosition(short x, short y, short rw, short rh) {
            positions.add(new int[] {x, y, rw, rh});
        }
        @Override public void sendMouseMove(short dx, short dy) {
            moves.add(new int[] {dx, dy});
        }
    }

    private RecordingConnection conn;
    private LocalCursorView cursorView;
    private TrackpadPointer pointer;
    private AutomaticMouse mouse;
    private int decisions;

    @Before
    public void pointer() {
        Context context = RuntimeEnvironment.getApplication();
        conn = new RecordingConnection();
        View streamView = new View(context);
        streamView.layout(0, 0, W, H);
        cursorView = new LocalCursorView(context);
        pointer = new TrackpadPointer(conn, streamView, cursorView, false, null, null);
        pointer.setReferenceSize(W, H);
        mouse = new AutomaticMouse(W, H);
        pointer.setAutomaticMouse(mouse, () -> decisions++);
    }

    @After
    public void close() {
        pointer.setAutomaticMouse(null, null);
        mouse.close();
    }

    private int mode() {
        return AutomaticMouse.mode(pointer.mouseDecision());
    }

    private void state(int flags, int x, int y) {
        pointer.onCursorState(flags, x, y, 0, 0, 0, 0);
    }

    private static float px(int norm, int extent) {
        return TrackpadPointer.toPixels(norm, extent);
    }

    /** Pushes the stick to the right for 0.4 s; the PC's cursor is at {@code x + step * n} after each of its moves. */
    private void push(int x, int step) {
        for (int n = 1; n <= 40; n++) {
            pointer.noteStickMove(8, 0);
            ShadowSystemClock.advanceBy(Duration.ofMillis(10));
            state(VISIBLE, x + step * n, 16384);
        }
    }

    /**
     * What the controller mouse's speed goes by: only a cursor that was seen to go along with the stick is a
     * desktop's, not one that a game hides or keeps putting back while it turns its view.
     */
    @Test
    public void aStickMovesADesktopOnlyOnceTheCursorGoesAlong() {
        assertFalse("nothing known yet", pointer.stickMovesDesktop());
        state(VISIBLE, 10000, 16384);
        assertFalse("nor by a visible cursor alone", pointer.stickMovesDesktop());
        push(10000, 0);
        assertFalse("a game puts it back", pointer.stickMovesDesktop());
        push(10000, 273);
        assertTrue(pointer.stickMovesDesktop());
        state(0, 30000, 16384);
        assertFalse("hidden", pointer.stickMovesDesktop());
        state(VISIBLE, 30000, 16384);
        assertFalse("shown again: it has to be seen again", pointer.stickMovesDesktop());
        push(30000, 273);
        assertTrue(pointer.stickMovesDesktop());
        pointer.setAutomaticMouse(null, null);
        assertFalse("nothing is reported any more", pointer.stickMovesDesktop());
    }

    @Test
    public void capturedUntilTheFirstStateThenADesktopPointerWhereThePcHasItsCursor() {
        assertTrue(pointer.isMouseLocalCursor());
        assertEquals(AutomaticMouse.MODE_FALLBACK, mode());
        assertEquals(View.GONE, cursorView.getVisibility());
        // Fallback is Captured: relative motion.
        pointer.moveMouseBy(3, 4);
        assertEquals(1, conn.moves.size());

        state(VISIBLE, 32768, 16384);
        assertEquals(AutomaticMouse.MODE_ABSOLUTE, mode());
        assertEquals(AutomaticMouse.SOURCE_AUTOMATIC, AutomaticMouse.source(pointer.mouseDecision()));
        assertTrue(AutomaticMouse.drawsLocalCursor(pointer.mouseDecision()));
        assertEquals(View.VISIBLE, cursorView.getVisibility());
        assertEquals(px(32768, W), pointer.cursorX(), 1e-3f);
        assertEquals(px(16384, H), pointer.cursorY(), 1e-3f);
        assertTrue("the warp sends nothing", conn.positions.isEmpty());
        assertTrue(decisions > 0);

        pointer.moveMouseBy(10, 5);
        assertEquals(1, conn.moves.size());
        assertEquals(1, conn.positions.size());
        assertEquals((int) (px(32768, W) + 10), conn.positions.get(0)[0]);
        assertEquals((int) (px(16384, H) + 5), conn.positions.get(0)[1]);
        assertEquals(W, conn.positions.get(0)[2]);
        assertEquals(H, conn.positions.get(0)[3]);
    }

    @Test
    public void theFirstMotionAfterAHideIsAlreadyRelativeAndTheReturnWarpsWithoutSending() {
        state(VISIBLE, 32768, 32768);
        state(0, 32768, 32768);
        // Still absolute until the mouse moves, with nothing drawn.
        assertEquals(AutomaticMouse.MODE_ABSOLUTE, mode());
        assertEquals(View.GONE, cursorView.getVisibility());

        pointer.moveMouseBy(7, -3);
        assertEquals(AutomaticMouse.MODE_RELATIVE, mode());
        assertEquals(1, conn.moves.size());
        assertArrayEquals(new int[] {7, -3}, conn.moves.get(0));
        assertTrue(conn.positions.isEmpty());
        pointer.moveMouseBy(2, 2);
        assertEquals(2, conn.moves.size());
        assertTrue(conn.positions.isEmpty());

        state(VISIBLE, 6553, 6553);
        assertEquals(AutomaticMouse.MODE_ABSOLUTE, mode());
        assertEquals(px(6553, W), pointer.cursorX(), 1e-3f);
        assertEquals(px(6553, H), pointer.cursorY(), 1e-3f);
        assertEquals(View.VISIBLE, cursorView.getVisibility());
        assertTrue("the return sends nothing", conn.positions.isEmpty());
        assertEquals(2, conn.moves.size());
    }

    @Test
    public void aHeldButtonKeepsRelativeInputWithTheSpriteUntilItIsReleased() {
        state(VISIBLE, 32768, 32768);
        state(0, 32768, 32768);
        pointer.moveMouseBy(5, 0);
        assertEquals(AutomaticMouse.MODE_RELATIVE, mode());

        pointer.mouseButtonsHeld(true);
        state(VISIBLE, 20000, 30000);
        assertEquals("a camera drag does not end in a jump", AutomaticMouse.MODE_RELATIVE, mode());
        assertTrue(AutomaticMouse.drawsSprite(pointer.mouseDecision()));
        assertEquals(View.VISIBLE, cursorView.getVisibility());
        assertEquals("the sprite is where the PC reports its cursor", px(20000, W), pointer.cursorX(), 1e-3f);

        pointer.mouseButtonsHeld(false);
        assertEquals(AutomaticMouse.MODE_ABSOLUTE, mode());
        assertEquals(px(20000, W), pointer.cursorX(), 1e-3f);
        assertEquals(px(30000, H), pointer.cursorY(), 1e-3f);
        assertTrue(conn.positions.isEmpty());
    }

    @Test
    public void thePointerFollowsThePcsOwnMovesButNotTheEchoesOfItsOwn() {
        state(VISIBLE, 32768, 32768);
        // The PC moved its cursor itself (a game placing it, the controller mouse): follow, send nothing.
        state(VISIBLE, 10000, 50000);
        assertEquals(px(10000, W), pointer.cursorX(), 1e-3f);
        assertEquals(px(50000, H), pointer.cursorY(), 1e-3f);
        assertTrue(conn.positions.isEmpty());

        pointer.moveMouseBy(100, 0);
        int[] first = conn.positions.get(0);
        pointer.moveMouseBy(100, 0);
        float x = pointer.cursorX();
        // The first position coming back is still in flight: the pointer stays where the mouse put it.
        state(VISIBLE, TrackpadPointer.normalized(first[0], W), TrackpadPointer.normalized(first[1], H));
        assertEquals(x, pointer.cursorX(), 1e-3f);
        assertEquals(AutomaticMouse.MODE_ABSOLUTE, mode());
    }

    /** nightjar#262, nightjar#278: slow finger and controller moves left the drawn pointer behind the PC's cursor. */
    @Test
    public void slowFingerAndControllerStepsAreFollowedPixelByPixel() {
        state(VISIBLE, TrackpadPointer.normalized(960, W), TrackpadPointer.normalized(540, H));
        for (int x = 961; x <= 972; x++) {
            if (x <= 966) pointer.moveBy(1, 0);
            else pointer.noteOtherPointer();
            state(VISIBLE, TrackpadPointer.normalized(x, W), TrackpadPointer.normalized(540, H));
            assertEquals(x, pointer.cursorX(), 0.1f);
        }
        assertEquals(AutomaticMouse.MODE_ABSOLUTE, mode());
        assertTrue("following sends nothing", conn.positions.isEmpty());
        // No game took the cursor: the mouse still moves the desktop pointer.
        pointer.moveMouseBy(10, 0);
        assertEquals(AutomaticMouse.MODE_ABSOLUTE, mode());
        assertEquals(1, conn.positions.size());
    }

    @Test
    public void theShapesHideDoesNotDecideWhatIsDrawn() {
        state(VISIBLE, 32768, 32768);
        assertEquals(View.VISIBLE, cursorView.getVisibility());
        // HostCursorShapes reports a hide after its delay; in automatic mouse mode only the PC's state counts.
        pointer.setHostCursorHidden(true);
        assertEquals(View.VISIBLE, cursorView.getVisibility());
        state(VISIBLE | AutomaticMouse.COMPOSITED, 32768, 32768);
        assertEquals("the video shows the PC's cursor", View.GONE, cursorView.getVisibility());
        assertEquals(AutomaticMouse.MODE_ABSOLUTE, mode());
        pointer.setHostCursorHidden(false);
        state(VISIBLE, 32768, 32768);
        assertEquals(View.VISIBLE, cursorView.getVisibility());
    }

    @Test
    public void aClipConfinesAVisibleCursor() {
        int left = 16384, top = 16384, right = 49151, bottom = 49151;
        pointer.onCursorState(VISIBLE | AutomaticMouse.CLIPPED, 32768, 32768, left, top, right, bottom);
        assertEquals(AutomaticMouse.MODE_ABSOLUTE, mode());
        pointer.moveMouseBy(5000, 5000);
        assertEquals(px(right, W), pointer.cursorX(), 1e-3f);
        assertEquals(px(bottom, H), pointer.cursorY(), 1e-3f);
        pointer.moveMouseBy(-5000, -5000);
        assertEquals(px(left, W), pointer.cursorX(), 1e-3f);
        assertEquals(px(top, H), pointer.cursorY(), 1e-3f);
    }

    @Test
    public void theHotkeysLockTheOtherModeAndReturnToAutomatic() {
        assertFalse("nothing to lock before the PC's first state", pointer.flipAndLockMouseMode());
        assertFalse(pointer.toggleMouseModeLock());

        state(VISIBLE, 32768, 32768);
        assertTrue(pointer.flipAndLockMouseMode());
        assertEquals(AutomaticMouse.MODE_RELATIVE, mode());
        assertEquals(AutomaticMouse.SOURCE_LOCKED, AutomaticMouse.source(pointer.mouseDecision()));
        assertEquals(AutomaticMouse.MODE_RELATIVE, mouse.locked());
        pointer.moveMouseBy(4, 4);
        assertEquals(1, conn.moves.size());
        // A visible cursor over locked Captured is the sprite.
        assertTrue(AutomaticMouse.drawsSprite(pointer.mouseDecision()));

        assertTrue(pointer.toggleMouseModeLock());
        assertEquals(AutomaticMouse.SOURCE_AUTOMATIC, AutomaticMouse.source(pointer.mouseDecision()));
        assertEquals(AutomaticMouse.MODE_ABSOLUTE, mode());
        assertEquals(0, mouse.locked());

        assertTrue(pointer.toggleMouseModeLock());
        assertEquals(AutomaticMouse.SOURCE_LOCKED, AutomaticMouse.source(pointer.mouseDecision()));
        assertEquals(AutomaticMouse.MODE_ABSOLUTE, mouse.locked());
    }

    @Test
    public void aLockCarriesIntoTheNextSession() {
        AutomaticMouse next = new AutomaticMouse(W, H);
        try {
            next.restoreLock(AutomaticMouse.MODE_RELATIVE);
            assertEquals(AutomaticMouse.MODE_RELATIVE, next.locked());
            pointer.setAutomaticMouse(next, null);
            state(VISIBLE, 32768, 32768);
            assertEquals(AutomaticMouse.MODE_RELATIVE, mode());
            assertEquals(AutomaticMouse.SOURCE_LOCKED, AutomaticMouse.source(pointer.mouseDecision()));
        } finally {
            pointer.setAutomaticMouse(null, null);
            next.close();
        }
    }

    @Test
    public void handingTheMouseBackRestoresCapturedMotion() {
        state(VISIBLE, 32768, 32768);
        pointer.setAutomaticMouse(null, null);
        assertFalse(pointer.isMouseLocalCursor());
        assertEquals(0, pointer.mouseDecision());
        assertEquals(View.GONE, cursorView.getVisibility());
        pointer.moveMouseBy(1, 1);
        assertEquals(1, conn.moves.size());
        assertTrue(conn.positions.isEmpty());
        // A closed handle answers nothing.
        mouse.close();
        assertEquals(0, mouse.decision());
        assertFalse(mouse.localMotion(0));
        assertEquals(AutomaticMouse.NONE, mouse.warpTarget());
    }
}
