/**
 * Draws the edge and center snap guides while dragging the Performance HUD.
 */
package com.limelight.ui;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Rect;
import android.util.AttributeSet;
import android.view.View;

import androidx.core.content.ContextCompat;

import com.limelight.R;

/** Passive visual guide overlay shown only during active Performance HUD drag gestures. */
public final class OverlaySnapGuideView extends View {
    private final Paint guidePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint safeBorderPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Rect safeArea = new Rect();
    private float guideX = Float.NaN;
    private float guideY = Float.NaN;

    public OverlaySnapGuideView(Context context) {
        this(context, null);
    }

    public OverlaySnapGuideView(Context context, AttributeSet attrs) {
        this(context, attrs, 0);
    }

    public OverlaySnapGuideView(Context context, AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
        float density = context.getResources().getDisplayMetrics().density;
        guidePaint.setColor(ContextCompat.getColor(context,
                AppTheme.isHighContrast(context) ? R.color.nj_hc_color_moon : R.color.nj_color_moon_ink));
        guidePaint.setStyle(Paint.Style.STROKE);
        guidePaint.setStrokeWidth(Math.max(1.5f, 1.5f * density));
        guidePaint.setPathEffect(new DashPathEffect(new float[] { 8f * density, 5f * density }, 0f));

        safeBorderPaint.setColor(ContextCompat.getColor(context, R.color.nj_surface_hud_rim));
        safeBorderPaint.setStyle(Paint.Style.STROKE);
        safeBorderPaint.setStrokeWidth(Math.max(1f, density));
        setClickable(false);
        setFocusable(false);
    }

    /** Shows active snap guides inside {@code area}; pass {@link Float#NaN} for unsnapped axes. */
    public void showGuides(Rect area, float snapGuideX, float snapGuideY) {
        safeArea.set(area);
        this.guideX = snapGuideX;
        this.guideY = snapGuideY;
        if (getVisibility() != VISIBLE) {
            setVisibility(VISIBLE);
        }
        invalidate();
    }

    /** Hides all snap guides when dragging finishes or cancels. */
    public void hideGuides() {
        guideX = Float.NaN;
        guideY = Float.NaN;
        if (getVisibility() != GONE) {
            setVisibility(GONE);
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        if (safeArea.isEmpty()) {
            return;
        }
        canvas.drawRect(safeArea, safeBorderPaint);
        if (Float.isFinite(guideX)) {
            canvas.drawLine(guideX, safeArea.top, guideX, safeArea.bottom, guidePaint);
        }
        if (Float.isFinite(guideY)) {
            canvas.drawLine(safeArea.left, guideY, safeArea.right, guideY, guidePaint);
        }
    }
}
