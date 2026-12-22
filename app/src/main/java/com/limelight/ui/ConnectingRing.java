package com.limelight.ui;

import android.animation.ObjectAnimator;
import android.animation.ValueAnimator;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.util.AttributeSet;
import android.view.View;
import android.view.animation.LinearInterpolator;

import androidx.core.content.res.ResourcesCompat;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * The small ring before the PC's name while a connection is under way: a faint track and a short ruby arc, the only thing that moves.
 * The view is drawn once and turned about its middle, so a frame touches a transform and nothing else; it stops when the window is
 * away, and with reduced motion it rests.
 */
public final class ConnectingRing extends View {
    private static final long TURN_MS = 900;
    /** The arc's length, and where its middle rests when it does not move: at the top. */
    static final float ARC_DEGREES = 100f;
    static final float STROKE_DP = 2.5f;

    private final Paint track = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint arc = new Paint(Paint.ANTI_ALIAS_FLAG);
    private ObjectAnimator turning;
    private boolean moving;
    private boolean windowVisible = true;

    public ConnectingRing(Context context) {
        this(context, null);
    }

    public ConnectingRing(Context context, AttributeSet attrs) {
        super(context, attrs);
        AppTheme.Look look = AppTheme.look(context);
        boolean highContrast = look == AppTheme.Look.HIGH_CONTRAST;
        float stroke = getResources().getDisplayMetrics().density * STROKE_DP;
        track.setStyle(Paint.Style.STROKE);
        track.setStrokeWidth(stroke);
        track.setColor(MaterialColors.getColor(context, highContrast ? R.attr.glassControlRim : R.attr.glassTrack, 0));
        arc.setStyle(Paint.Style.STROKE);
        arc.setStrokeWidth(stroke);
        arc.setColor(ResourcesCompat.getColor(getResources(), highContrast ? R.color.nj_hc_color_moon
                : look == AppTheme.Look.DAY ? R.color.nj_day_color_moon_ink : R.color.nj_color_moon_ink, null));
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
    }

    /** Starts the arc, or stops it where it is. With reduced motion it rests. */
    public void setMoving(boolean moving) {
        this.moving = moving;
        updateMotion();
    }

    public boolean isTurning() {
        return moving && shouldRun();
    }

    private boolean shouldRun() {
        return moving && windowVisible && isAttachedToWindow() && isShown() && !Motion.reduced(getContext());
    }

    /** A stopped activity's window goes away with its views still "shown": nothing else would stop the turn. */
    @Override
    protected void onWindowVisibilityChanged(int visibility) {
        super.onWindowVisibilityChanged(visibility);
        windowVisible = visibility == VISIBLE;
        updateMotion();
    }

    @Override
    public boolean hasOverlappingRendering() {
        return false;
    }

    /** The ring's radius in a view of this size: its stroke stays inside the view. */
    static float radius(int width, int height, float stroke) {
        return Math.max(0f, (Math.min(width, height) - stroke) / 2f);
    }

    @Override
    protected void onDraw(Canvas canvas) {
        float radius = radius(getWidth(), getHeight(), arc.getStrokeWidth());
        if (radius <= 0f) return;
        float cx = getWidth() / 2f, cy = getHeight() / 2f;
        canvas.drawCircle(cx, cy, radius, track);
        canvas.drawArc(cx - radius, cy - radius, cx + radius, cy + radius, -90f - ARC_DEGREES / 2f, ARC_DEGREES, false, arc);
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        updateMotion();
    }

    @Override
    protected void onDetachedFromWindow() {
        stopTurning();
        super.onDetachedFromWindow();
    }

    @Override
    protected void onVisibilityChanged(View changedView, int visibility) {
        super.onVisibilityChanged(changedView, visibility);
        updateMotion();
    }

    private void updateMotion() {
        if (!shouldRun()) {
            stopTurning();
        } else if (turning == null && !"robolectric".equals(android.os.Build.FINGERPRINT)) {
            // An animator that never ends would keep a test's looper from ever idling.
            float from = getRotation() % 360f;
            turning = ObjectAnimator.ofFloat(this, View.ROTATION, from, from + 360f);
            turning.setDuration(TURN_MS);
            turning.setInterpolator(new LinearInterpolator());
            turning.setRepeatCount(ValueAnimator.INFINITE);
            turning.start();
        }
    }

    private void stopTurning() {
        if (turning != null) {
            turning.cancel();
            turning = null;
        }
    }
}
