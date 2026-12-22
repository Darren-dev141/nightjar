package com.limelight.console;

import android.content.Context;
import android.util.AttributeSet;
import android.view.View;
import android.widget.LinearLayout;

/**
 * The stage's actions: one row, or two where the main one needs the width for its words ("Wake up the PC and play" on a phone, large
 * type). Then the quiet ones share the row under it. {@link GameStage} decides which.
 */
public final class StageActions extends LinearLayout {
    private boolean under, fill;
    private int gap;

    public StageActions(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    /** {@code fill}: both rows are as wide as the room, a phone's. */
    void setUnder(boolean under, boolean fill, int gap) {
        if (this.under == under && this.fill == fill && this.gap == gap) return;
        this.under = under;
        this.fill = fill;
        this.gap = gap;
        forceLayout();
    }

    boolean isUnder() {
        return under;
    }

    private int quiet() {
        int count = 0;
        for (int i = 1; i < getChildCount(); i++) if (getChildAt(i).getVisibility() != GONE) count++;
        return count;
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        if (!under) {
            super.onMeasure(widthSpec, heightSpec);
            return;
        }
        int room = MeasureSpec.getSize(widthSpec), free = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
        View main = getChildAt(0);
        main.measure(MeasureSpec.makeMeasureSpec(room, fill ? MeasureSpec.EXACTLY : MeasureSpec.AT_MOST), free);
        int count = Math.max(1, quiet()), cell = (room - gap * (count - 1)) / count, wide = -gap, high = 0;
        for (int i = 1; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) continue;
            child.measure(MeasureSpec.makeMeasureSpec(cell, fill ? MeasureSpec.EXACTLY : MeasureSpec.AT_MOST), free);
            wide += child.getMeasuredWidth() + gap;
            high = Math.max(high, child.getMeasuredHeight());
        }
        setMeasuredDimension(fill ? room : Math.max(main.getMeasuredWidth(), wide), main.getMeasuredHeight() + gap + high);
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        if (!under) {
            super.onLayout(changed, l, t, r, b);
            return;
        }
        View main = getChildAt(0);
        put(main, 0, 0, r - l);
        int x = 0;
        for (int i = 1; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) continue;
            put(child, x, main.getMeasuredHeight() + gap, r - l);
            x += child.getMeasuredWidth() + gap;
        }
    }

    private void put(View view, int start, int top, int width) {
        int left = getLayoutDirection() == LAYOUT_DIRECTION_RTL ? width - start - view.getMeasuredWidth() : start;
        view.layout(left, top, left + view.getMeasuredWidth(), top + view.getMeasuredHeight());
    }
}
