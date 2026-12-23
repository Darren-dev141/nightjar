package com.limelight;

import android.app.Dialog;
import android.os.Handler;
import android.os.Looper;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.KeyEvent;
import android.view.MotionEvent;

import com.limelight.ui.ConnectingScreen;

/**
 * Drives a split screen side's open menu or dialog with keys and sticks that another window received (see
 * {@link SplitSide}): Android moves the focus only for events of the focused window's own, so the D-pad, the stick and
 * the confirm button go through {@link GameMenuActions#steerStreamMenu}, and every other key goes to the dialog as it is.
 */
final class SplitDialogInput {
    private static final long REPEAT_DELAY_MS = 400, REPEAT_MS = 110;
    private static final float PUSHED = 0.5f;

    private final GameSplitSide game;
    private final Handler handler = new Handler(Looper.getMainLooper());
    /** The direction a stick or hat is held in, and the dialog it steers. */
    private int direction;
    private Dialog steered;
    private final Runnable repeat = this::repeat;

    SplitDialogInput(GameSplitSide game) {
        this.game = game;
    }

    /** The dialogs closed: a direction still held steers nothing more. */
    void reset() {
        direction = 0;
        steered = null;
        handler.removeCallbacks(repeat);
    }

    void send(InputEvent event) {
        Dialog dialog = game.menuActions.openDialog();
        if (dialog == null || !dialog.isShowing()) return;
        if (event instanceof KeyEvent) key(dialog, (KeyEvent) event);
        else if (event instanceof MotionEvent) motion(dialog, (MotionEvent) event);
    }

    private void key(Dialog dialog, KeyEvent event) {
        ConnectingScreen connecting = ConnectingScreen.of(dialog);
        if (connecting != null && connecting.dropForTheGame(event)) return;
        int key = event.getKeyCode();
        boolean down = event.getAction() == KeyEvent.ACTION_DOWN;
        switch (key) {
            case KeyEvent.KEYCODE_DPAD_UP:
            case KeyEvent.KEYCODE_DPAD_DOWN:
            case KeyEvent.KEYCODE_DPAD_LEFT:
            case KeyEvent.KEYCODE_DPAD_RIGHT:
                if (down) game.steerStreamMenu(key);
                return;
            case KeyEvent.KEYCODE_BUTTON_A:
            case KeyEvent.KEYCODE_DPAD_CENTER:
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER:
                if (down && event.getRepeatCount() == 0) game.steerStreamMenu(KeyEvent.KEYCODE_DPAD_CENTER);
                return;
            default:
                break;
        }
        boolean taken = dialog.dispatchKeyEvent(event);
        // What Android falls back to for a window of its own.
        boolean back = key == KeyEvent.KEYCODE_BUTTON_B || key == KeyEvent.KEYCODE_ESCAPE;
        if (!taken && back && event.getAction() == KeyEvent.ACTION_UP && !event.isCanceled()) dialog.onBackPressed();
    }

    private void motion(Dialog dialog, MotionEvent event) {
        dialog.dispatchGenericMotionEvent(event);
        if (!event.isFromSource(InputDevice.SOURCE_JOYSTICK) || event.getActionMasked() != MotionEvent.ACTION_MOVE) return;
        int next = direction(event.getAxisValue(MotionEvent.AXIS_HAT_X), event.getAxisValue(MotionEvent.AXIS_HAT_Y));
        if (next == 0) next = direction(event.getAxisValue(MotionEvent.AXIS_X), event.getAxisValue(MotionEvent.AXIS_Y));
        if (next == direction && (next == 0 || dialog == steered)) return;
        reset();
        if (next == 0) return;
        direction = next;
        steered = dialog;
        handler.postDelayed(repeat, REPEAT_DELAY_MS);
        game.steerStreamMenu(next);
    }

    private void repeat() {
        // Once that dialog went, the stick is the game's: its release never comes here.
        if (direction == 0 || !steered.isShowing() || steered != game.menuActions.openDialog()) {
            reset();
            return;
        }
        handler.postDelayed(repeat, REPEAT_MS);
        game.steerStreamMenu(direction);
    }

    /** The D-pad key a stick or hat pushed this far stands for, the longer axis first; 0 near its middle. */
    static int direction(float x, float y) {
        if (Math.max(Math.abs(x), Math.abs(y)) < PUSHED) return 0;
        if (Math.abs(x) > Math.abs(y)) return x < 0 ? KeyEvent.KEYCODE_DPAD_LEFT : KeyEvent.KEYCODE_DPAD_RIGHT;
        return y < 0 ? KeyEvent.KEYCODE_DPAD_UP : KeyEvent.KEYCODE_DPAD_DOWN;
    }
}
