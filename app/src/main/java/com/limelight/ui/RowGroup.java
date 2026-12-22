package com.limelight.ui;

import android.content.Context;
import android.content.res.Resources;
import android.content.res.TypedArray;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.util.AttributeSet;
import android.view.View;
import android.widget.LinearLayout;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * The design's surface: the rows of one group on one fill, with a hairline between two rows that starts at their text. A row's
 * focus ring stands outside it, so the group never clips its rows; what holds the group must leave it the same room.
 */
public class RowGroup extends LinearLayout {
    private final Paint separator = new Paint();
    private final int thickness;
    private final float outerCorner, innerCorner;
    private int separatorStart;
    private boolean plain;

    public RowGroup(Context context) {
        this(context, null);
    }

    public RowGroup(Context context, AttributeSet attrs) {
        super(context, attrs);
        Resources res = getResources();
        setOrientation(VERTICAL);
        setClipChildren(false);
        setClipToPadding(false);
        TypedArray a = context.obtainStyledAttributes(attrs, R.styleable.RowGroup);
        separatorStart = a.getDimensionPixelSize(R.styleable.RowGroup_separatorStart, res.getDimensionPixelSize(R.dimen.row_padding));
        a.recycle();
        outerCorner = res.getDimension(R.dimen.nj_radius_group);
        innerCorner = res.getDimension(R.dimen.nj_radius_control);
        thickness = Math.max(1, Math.round(res.getDisplayMetrics().density));
        separator.setColor(MaterialColors.getColor(StreamGlass.themed(context), R.attr.glassSeparator, 0));
        setBackground(new GlassControlDrawable(context, GlassControlDrawable.Kind.GROUP, outerCorner));
        setWillNotDraw(false);
    }

    /** How far from a row's start its text begins: behind an icon when the rows have one. */
    public void setSeparatorStart(int pixels) {
        separatorStart = pixels;
        invalidate();
    }

    /** Rows on a sheet stand straight on it: no second fill and no lines. */
    public void setPlain() {
        plain = true;
        setBackground(null);
        invalidate();
    }

    /** The first and the last row follow the surface's own corners, in their fill and their ring. */
    @Override
    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        super.onLayout(changed, left, top, right, bottom);
        View first = null, last = null;
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) continue;
            if (first == null) first = child;
            last = child;
        }
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getBackground() instanceof GlassControlDrawable) {
                ((GlassControlDrawable) child.getBackground()).setRadius(!plain && (child == first || child == last) ? outerCorner : innerCorner);
            }
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        if (plain) return;
        boolean rtl = getLayoutDirection() == LAYOUT_DIRECTION_RTL;
        boolean before = false;
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) continue;
            if (before) {
                canvas.drawRect(rtl ? 0 : separatorStart, child.getTop(), getWidth() - (rtl ? separatorStart : 0),
                        child.getTop() + thickness, separator);
            }
            before = true;
        }
    }
}
