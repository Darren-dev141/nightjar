/**
 * Dual-stick live visualization for the Hardware Stick Calibration Wizard: draws left and right
 * circular reticles, measured outer range envelope, calibrated rest center, raw dot, and
 * calibrated output dot, in the page's own colours.
 */
package com.limelight.ui;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.util.AttributeSet;
import android.view.View;

import androidx.core.graphics.ColorUtils;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/** Renders side-by-side live analog stick calibration reticles. */
public final class StickCalibrationView extends View {
    private final Paint surfacePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint ringPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint guidePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint envelopeFillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint envelopeStrokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint centerMarkPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint rawDotPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint calibratedDotPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint pinpointPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint labelPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF envelopeRect = new RectF();

    private float rawLx, rawLy, rawRx, rawRy;
    private float calLx, calLy, calRx, calRy;
    private float centerLx, centerLy, centerRx, centerRy;
    private float minLx = -1f, maxLx = 1f, minLy = -1f, maxLy = 1f;
    private float minRx = -1f, maxRx = 1f, minRy = -1f, maxRy = 1f;
    private boolean showEnvelope;

    public StickCalibrationView(Context context) {
        this(context, null);
    }

    public StickCalibrationView(Context context, AttributeSet attrs) {
        this(context, attrs, 0);
    }

    public StickCalibrationView(Context context, AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
        float density = context.getResources().getDisplayMetrics().density;

        int ink = MaterialColors.getColor(context, com.google.android.material.R.attr.colorOnSurface, 0xFFFFFFFF);
        int muted = MaterialColors.getColor(context, com.google.android.material.R.attr.colorOnSurfaceVariant, 0xFFB4B4BE);
        int moon = MaterialColors.getColor(context, androidx.appcompat.R.attr.colorPrimary, 0xFFCE1E49);

        surfacePaint.setColor(MaterialColors.getColor(context, R.attr.glassGroupFill, 0xFF141318));
        surfacePaint.setStyle(Paint.Style.FILL);

        ringPaint.setColor(muted);
        ringPaint.setStyle(Paint.Style.STROKE);
        ringPaint.setStrokeWidth(1.5f * density);

        guidePaint.setColor(ColorUtils.setAlphaComponent(muted, 0x55));
        guidePaint.setStyle(Paint.Style.STROKE);
        guidePaint.setStrokeWidth(density);

        envelopeFillPaint.setColor(ColorUtils.setAlphaComponent(moon, 0x33));
        envelopeFillPaint.setStyle(Paint.Style.FILL);

        envelopeStrokePaint.setColor(moon);
        envelopeStrokePaint.setStyle(Paint.Style.STROKE);
        envelopeStrokePaint.setStrokeWidth(1.5f * density);

        centerMarkPaint.setColor(ink);
        centerMarkPaint.setStyle(Paint.Style.STROKE);
        centerMarkPaint.setStrokeWidth(1.5f * density);

        rawDotPaint.setColor(muted);
        rawDotPaint.setStyle(Paint.Style.FILL);

        calibratedDotPaint.setColor(moon);
        calibratedDotPaint.setStyle(Paint.Style.FILL);

        pinpointPaint.setColor(MaterialColors.getColor(context, com.google.android.material.R.attr.colorOnPrimary, 0xFFFFFFFF));
        pinpointPaint.setStyle(Paint.Style.FILL);

        labelPaint.setColor(ink);
        labelPaint.setTextAlign(Paint.Align.CENTER);
        labelPaint.setTextSize(13f * density);
        labelPaint.setTypeface(AppTheme.boldFace(context));
    }

    public void updateState(float rawLx, float rawLy, float rawRx, float rawRy,
                            float calLx, float calLy, float calRx, float calRy,
                            float centerLx, float centerLy, float centerRx, float centerRy,
                            float minLx, float maxLx, float minLy, float maxLy,
                            float minRx, float maxRx, float minRy, float maxRy,
                            boolean showEnvelope) {
        this.rawLx = rawLx;
        this.rawLy = rawLy;
        this.rawRx = rawRx;
        this.rawRy = rawRy;
        this.calLx = calLx;
        this.calLy = calLy;
        this.calRx = calRx;
        this.calRy = calRy;
        this.centerLx = centerLx;
        this.centerLy = centerLy;
        this.centerRx = centerRx;
        this.centerRy = centerRy;
        this.minLx = minLx;
        this.maxLx = maxLx;
        this.minLy = minLy;
        this.maxLy = maxLy;
        this.minRx = minRx;
        this.maxRx = maxRx;
        this.minRy = minRy;
        this.maxRy = maxRy;
        this.showEnvelope = showEnvelope;
        invalidate();
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        float density = getResources().getDisplayMetrics().density;
        int desiredHeight = Math.round(196f * density);
        int width = MeasureSpec.getSize(widthMeasureSpec);
        int height = resolveSize(desiredHeight, heightMeasureSpec);
        setMeasuredDimension(width, height);
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        int w = getWidth();
        int h = getHeight();
        if (w <= 0 || h <= 0) {
            return;
        }
        float density = getResources().getDisplayMetrics().density;
        float labelSpace = 24f * density;
        float availH = Math.max(48f * density, h - labelSpace);
        float radius = Math.min((w * 0.25f) - (16f * density), (availH * 0.5f) - (8f * density));
        if (radius <= 8f) {
            return;
        }
        float cy = (availH * 0.5f) + (4f * density);
        float leftCx = w * 0.27f;
        float rightCx = w * 0.73f;

        drawStick(canvas, leftCx, cy, radius, density,
                getContext().getString(R.string.stick_calibration_left_stick),
                rawLx, rawLy, calLx, calLy, centerLx, centerLy, minLx, maxLx, minLy, maxLy);
        drawStick(canvas, rightCx, cy, radius, density,
                getContext().getString(R.string.stick_calibration_right_stick),
                rawRx, rawRy, calRx, calRy, centerRx, centerRy, minRx, maxRx, minRy, maxRy);
    }

    private void drawStick(Canvas canvas, float cx, float cy, float radius, float density,
                           String title, float rx, float ry, float nx, float ny,
                           float centerX, float centerY, float minX, float maxX, float minY, float maxY) {
        canvas.drawCircle(cx, cy, radius, surfacePaint);
        canvas.drawCircle(cx, cy, radius, ringPaint);
        canvas.drawCircle(cx, cy, radius * 0.5f, guidePaint);
        canvas.drawLine(cx - radius, cy, cx + radius, cy, guidePaint);
        canvas.drawLine(cx, cy - radius, cx, cy + radius, guidePaint);

        if (showEnvelope) {
            float l = cx + clamp(minX) * radius;
            float r = cx + clamp(maxX) * radius;
            float t = cy + clamp(minY) * radius;
            float b = cy + clamp(maxY) * radius;
            if (r > l + 2f && b > t + 2f) {
                envelopeRect.set(l, t, r, b);
                canvas.drawOval(envelopeRect, envelopeFillPaint);
                canvas.drawOval(envelopeRect, envelopeStrokePaint);
            }
        }

        // Rest center cross
        float ccx = cx + clamp(centerX) * radius;
        float ccy = cy + clamp(centerY) * radius;
        float cross = 5f * density;
        canvas.drawLine(ccx - cross, ccy, ccx + cross, ccy, centerMarkPaint);
        canvas.drawLine(ccx, ccy - cross, ccx, ccy + cross, centerMarkPaint);

        // Raw dot (muted)
        float rawPx = cx + clamp(rx) * radius;
        float rawPy = cy + clamp(ry) * radius;
        canvas.drawCircle(rawPx, rawPy, 5f * density, rawDotPaint);

        // Calibrated dot (Obsidian Ruby highlight)
        float calPx = cx + clamp(nx) * radius;
        float calPy = cy + clamp(ny) * radius;
        canvas.drawCircle(calPx, calPy, 7f * density, calibratedDotPaint);
        canvas.drawCircle(calPx, calPy, 2.2f * density, pinpointPaint);

        canvas.drawText(title, cx, cy + radius + 18f * density, labelPaint);
    }

    private static float clamp(float v) {
        if (!Float.isFinite(v)) {
            return 0f;
        }
        return Math.max(-1f, Math.min(1f, v));
    }
}
