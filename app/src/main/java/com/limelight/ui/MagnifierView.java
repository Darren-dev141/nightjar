package com.limelight.ui;

import android.annotation.SuppressLint;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.os.Build;
import android.os.Bundle;
import android.view.Gravity;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.PointerIcon;
import android.view.View;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.FrameLayout;

import com.limelight.R;
import com.limelight.binding.input.touch.Magnifier;

/**
 * The magnifier's frame over the stream, with its close button and corner handle: the video inside it is the
 * presenter's ({@link com.limelight.binding.video.StreamMagnifier}). The view is only as large as the lens, so
 * Android itself gives the fingers beside it to the stream and those on it to the lens, each until it lifts.
 * What they do is {@link Magnifier}'s.
 */
@SuppressLint("ViewConstructor") // Created by GameMagnifier for the stream.
public final class MagnifierView extends View {
    /** What the lens tells the stream. */
    public interface Host {
        /** The lens moved, or its size or zoom changed. */
        void changed();

        /** A gesture or a turn of the wheel ended: what the lens is now is worth keeping. */
        void settled();

        /** The close button was pressed. */
        void closed();
    }

    private final Magnifier model;
    private final Host host;
    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG), ink = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final float density;
    private Magnifier.Placement placement;
    private final MagnifierButtons buttons = new MagnifierButtons();

    public MagnifierView(Context context, Magnifier model, Host host) {
        super(context);
        this.model = model;
        this.host = host;
        density = context.getResources().getDisplayMetrics().density;
        fill.setColor(context.getColor(R.color.nj_color_scrim));
        ink.setStyle(Paint.Style.STROKE);
        ink.setStrokeCap(Paint.Cap.ROUND);
        setFocusable(false);
        setContentDescription(context.getString(R.string.stream_tile_magnifier));
        // The stream may hide the system's pointer. Over the lens it is the one that works.
        setPointerIcon(PointerIcon.getSystemIcon(context, PointerIcon.TYPE_ARROW));
        setVisibility(GONE);
    }

    /** At the frame's top left, in every reading direction, and without a size: {@link #place} gives it both. */
    @SuppressLint("RtlHardcoded")
    public FrameLayout.LayoutParams layoutParams() {
        return new FrameLayout.LayoutParams(0, 0, Gravity.TOP | Gravity.LEFT);
    }

    /**
     * Puts the frame around the lens, or takes it away with null. A finger still down on it keeps the view
     * alive and unseen until it lifts, or the rest of its gesture would go to the stream.
     */
    public void place(Magnifier.Placement next) {
        placement = next;
        if (next == null) {
            buttons.hidden();
            setVisibility(model.holdsPointers() ? INVISIBLE : GONE);
            return;
        }
        View parent = (View) getParent();
        int width = Math.round(next.lens[2]), height = Math.round(next.lens[3]);
        FrameLayout.LayoutParams params = (FrameLayout.LayoutParams) getLayoutParams();
        if (params.width != width || params.height != height) {
            params.width = width;
            params.height = height;
            setLayoutParams(params);
        }
        setTranslationX(next.lens[0] - parent.getPaddingLeft());
        setTranslationY(next.lens[1] - parent.getPaddingTop());
        setVisibility(VISIBLE);
        invalidate();
    }

    /**
     * Whether an event on its way to the stream is the lens's: a button that was pressed on it, or a press or a
     * turn of the wheel over it that Android did not bring here. Android 14 looks for the view under those two
     * with the horizontal position twice (ViewGroup.dispatchGenericPointerEvent) and mostly finds another.
     */
    public boolean takes(MotionEvent event) {
        int action = event.getActionMasked();
        if ((action == MotionEvent.ACTION_BUTTON_PRESS || action == MotionEvent.ACTION_SCROLL) && placement != null &&
                event.isFromSource(InputDevice.SOURCE_CLASS_POINTER)) {
            // Whose coordinates the event has depends on where it was handled, its place on the screen does not.
            int[] parent = new int[2];
            ((View) getParent()).getLocationOnScreen(parent);
            float x = event.getRawX() - parent[0], y = event.getRawY() - parent[1];
            if (x >= getX() && y >= getY() && x < getX() + getWidth() && y < getY() + getHeight() &&
                    pointerOverLens(event, x, y)) return true;
        }
        return buttons.overStream(event);
    }

    /** The same for a pen's or a mouse's button that comes as a key. */
    public boolean takes(KeyEvent event) {
        return buttons.takesKey(event);
    }

    /** Lets go of every pointer: the lens is hidden, or its stream is. */
    public void cancel() {
        buttons.up();
        model.cancel();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (placement == null) return;
        float stroke = 1.5f * density, half = stroke / 2;
        // A dark line around the light one, so the edge shows on every picture.
        ink.setStrokeWidth(stroke * 2);
        ink.setColor(0x80000000);
        canvas.drawRect(stroke, stroke, getWidth() - stroke, getHeight() - stroke, ink);
        ink.setStrokeWidth(stroke);
        ink.setColor(0xF2FFFFFF);
        canvas.drawRect(half, half, getWidth() - half, getHeight() - half, ink);

        float left = placement.close[0] - placement.lens[0], top = placement.close[1] - placement.lens[1];
        float centerX = left + placement.close[2] / 2, centerY = top + placement.close[3] / 2;
        canvas.drawCircle(centerX, centerY, 14 * density, fill);
        ink.setStrokeWidth(2 * density);
        float arm = 5 * density;
        canvas.drawLine(centerX - arm, centerY - arm, centerX + arm, centerY + arm, ink);
        canvas.drawLine(centerX - arm, centerY + arm, centerX + arm, centerY - arm, ink);

        // The handle is the corner itself, a little inside the frame.
        float right = getWidth() - 6 * density, bottom = getHeight() - 6 * density, leg = 14 * density;
        for (int pass = 0; pass < 2; pass++) {
            ink.setStrokeWidth((pass == 0 ? 5 : 3) * density);
            ink.setColor(pass == 0 ? 0x80000000 : 0xF2FFFFFF);
            canvas.drawLine(right - leg, bottom, right, bottom, ink);
            canvas.drawLine(right, bottom - leg, right, bottom, ink);
        }
    }

    @SuppressLint("ClickableViewAccessibility") // The close button is an accessibility action of its own.
    @Override
    public boolean onTouchEvent(MotionEvent event) {
        int action = event.getActionMasked(), index = event.getActionIndex();
        // The view moves with the lens, so positions are read in the parent, which stands still.
        float x = event.getX(index) + getX(), y = event.getY(index) + getY();
        int id = event.getPointerId(index);
        switch (action) {
            case MotionEvent.ACTION_DOWN:
                // A gesture that never ended would keep its fingers here for good.
                cancel();
                if (!model.down(id, x, y)) return false;
                buttons.down(event);
                return true;
            case MotionEvent.ACTION_POINTER_DOWN:
                model.down(id, x, y);
                return true;
            case MotionEvent.ACTION_MOVE: {
                float viewX = getX(), viewY = getY();
                for (int i = 0; i < event.getPointerCount(); i++) {
                    model.moved(event.getPointerId(i), event.getX(i) + viewX, event.getY(i) + viewY);
                }
                host.changed();
                return true;
            }
            case MotionEvent.ACTION_POINTER_UP:
            case MotionEvent.ACTION_UP: {
                // A palm taken back by the system is no press.
                boolean taken = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                        (event.getFlags() & MotionEvent.FLAG_CANCELED) != 0;
                int lift = model.up(id, taken ? Float.NaN : x, taken ? Float.NaN : y);
                if (action == MotionEvent.ACTION_UP) buttons.up();
                if (lift == Magnifier.CLOSED) host.closed();
                else host.changed();
                if (action == MotionEvent.ACTION_UP) settle();
                return true;
            }
            case MotionEvent.ACTION_CANCEL:
                cancel();
                host.changed();
                settle();
                return true;
            default:
                return true;
        }
    }

    private void settle() {
        host.settled();
        // Over the stream's SurfaceView a moved view was left undrawn until the next layout (MenuButton).
        View parent = (View) getParent();
        if (parent != null) parent.invalidate();
        requestLayout();
    }

    /** The mouse passing over the lens is not passing over the game. */
    @Override
    public boolean onHoverEvent(MotionEvent event) {
        // TalkBack finds the lens under a finger through this.
        super.onHoverEvent(event);
        if (placement == null) return false;
        buttons.hover(event);
        return true;
    }

    @Override
    public boolean onGenericMotionEvent(MotionEvent event) {
        if (placement == null || (event.getSource() & InputDevice.SOURCE_CLASS_POINTER) == 0) return false;
        return pointerOverLens(event, event.getX() + getX(), event.getY() + getY());
    }

    /** A wheel or a button over the lens, with its position in the parent. */
    private boolean pointerOverLens(MotionEvent event, float x, float y) {
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_SCROLL:
                if (!model.wheel(x, y, event.getAxisValue(MotionEvent.AXIS_VSCROLL))) return false;
                host.changed();
                host.settled();
                return true;
            case MotionEvent.ACTION_BUTTON_PRESS:
            case MotionEvent.ACTION_BUTTON_RELEASE:
                return buttons.overLens(event);
            default:
                return false;
        }
    }

    @Override
    public void onInitializeAccessibilityNodeInfo(AccessibilityNodeInfo info) {
        super.onInitializeAccessibilityNodeInfo(info);
        info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_DISMISS);
        info.setDismissable(true);
    }

    @Override
    public boolean performAccessibilityAction(int action, Bundle arguments) {
        if (action == AccessibilityNodeInfo.ACTION_DISMISS) {
            host.closed();
            return true;
        }
        return super.performAccessibilityAction(action, arguments);
    }
}
