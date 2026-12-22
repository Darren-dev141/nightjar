package com.limelight.ui;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * The one focus look of the app: a ring around the control with a gap between them, drawn outside its bounds so nothing moves or
 * shrinks when focus arrives. It shows on the next frame and is what a person sees from across a room. The containers around the
 * control must let it out ({@link #letOut}). focus_ring_control.xml draws the same ring for the controls that only take a drawable.
 */
final class FocusRing {
    private final Paint ring = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint gap = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final float ringWidth;
    private final float gapWidth;
    private final RectF rect = new RectF();

    FocusRing(Context context) {
        ringWidth = context.getResources().getDimension(AppTheme.isHighContrast(context) ? R.dimen.nj_hc_focus_ring_width : R.dimen.glass_ring_width);
        gapWidth = context.getResources().getDimension(R.dimen.glass_ring_gap);
        ring.setStyle(Paint.Style.STROKE);
        ring.setStrokeWidth(ringWidth);
        ring.setColor(MaterialColors.getColor(context, R.attr.glassRing, 0));
        gap.setStyle(Paint.Style.STROKE);
        gap.setStrokeWidth(gapWidth);
        gap.setColor(MaterialColors.getColor(context, R.attr.glassGap, 0));
    }

    /** How far the ring's outer side lies outside the shape it is drawn around. */
    float outset() {
        return gapWidth + ringWidth;
    }

    float ringWidth() {
        return ringWidth;
    }

    /** Over the view's content, around the shape. */
    void drawRing(Canvas canvas, float left, float top, float right, float bottom, float radius) {
        float g = gapWidth / 2f;
        rect.set(left - g, top - g, right + g, bottom + g);
        canvas.drawRoundRect(rect, radius + g, radius + g, gap);
        float r = gapWidth + ringWidth / 2f;
        rect.set(left - r, top - r, right + r, bottom + r);
        canvas.drawRoundRect(rect, radius + r, radius + r, ring);
    }

    /** Lets a ring out of every container between {@code view} and {@code top}, which keeps its own clip. */
    static void letOut(View view, View top) {
        ViewParent parent = view.getParent();
        while (parent instanceof ViewGroup && parent != top) {
            ((ViewGroup) parent).setClipChildren(false);
            ((ViewGroup) parent).setClipToPadding(false);
            parent = parent.getParent();
        }
    }
}
