/** The layout editor's bar with Test inputs and Redo: its grip moves it off the buttons under it. */
package com.limelight.binding.input.pad;

import android.annotation.SuppressLint;
import android.view.MotionEvent;
import android.view.View;

import com.limelight.R;

final class PadEditorBar {
    private final View bar;
    private final PadEditor editor;
    private boolean placed;
    private float x, y, fromX, fromY, rawX, rawY;

    @SuppressLint("ClickableViewAccessibility") // The grip only drags, as the dock's does.
    PadEditorBar(View bar, PadEditor editor) {
        this.bar = bar;
        this.editor = editor;
        bar.findViewById(R.id.pad_editor_bar_grip).setOnTouchListener((grip, event) -> drag(event));
        bar.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> show());
        restore();
    }

    /** Puts the bar where it was left in this orientation, or in its own place at the bottom. */
    void restore() {
        int[] saved = editor.barPosition();
        placed = saved != null;
        if (placed) {
            x = saved[0];
            y = saved[1];
        }
        show();
    }

    private boolean drag(MotionEvent event) {
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                // Raw coordinates: the grip moves with the bar, so its own would chase the finger.
                rawX = event.getRawX();
                rawY = event.getRawY();
                fromX = bar.getX();
                fromY = bar.getY();
                return true;
            case MotionEvent.ACTION_MOVE:
                placed = true;
                x = within(fromX + event.getRawX() - rawX, editor.getWidth() - bar.getWidth());
                y = within(fromY + event.getRawY() - rawY, editor.getHeight() - bar.getHeight());
                show();
                return true;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                if (placed) editor.saveBarPosition(Math.round(x), Math.round(y));
                return true;
            default:
                return false;
        }
    }

    /** The layout keeps the bar's own place; the translation carries it from there, whole on the surface. */
    private void show() {
        if (!placed) {
            bar.setTranslationX(0);
            bar.setTranslationY(0);
        } else if (editor.getWidth() > 0 && bar.getWidth() > 0) {
            bar.setTranslationX(within(x, editor.getWidth() - bar.getWidth()) - bar.getLeft());
            bar.setTranslationY(within(y, editor.getHeight() - bar.getHeight()) - bar.getTop());
        }
    }

    private static float within(float value, float most) {
        return Math.max(0, Math.min(Math.max(0, most), value));
    }
}
