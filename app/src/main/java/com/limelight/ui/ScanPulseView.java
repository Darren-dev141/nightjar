package com.limelight.ui;

import android.animation.ValueAnimator;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.drawable.Drawable;
import android.util.AttributeSet;
import android.view.View;
import android.view.animation.LinearInterpolator;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * The scan behind the first run's page: still rings around the nightjar, a ruby one that runs outwards while the network is
 * searched, and a green dot on them for each PC found. {@link #place} says where the bird stands. Only the ruby ring moves, and
 * only while the view is shown and the search runs; under reduced motion and in high contrast it stands.
 */
public class ScanPulseView extends View {
    static final int RINGS = 10;
    /** The ruby ring's way from the bird's own ring to the last one. */
    static final long LOOP_MS = 4200;
    /** Where the ruby ring stands without motion. */
    static final float REST = .5f;
    static final float SWEEP_STRENGTH = .75f;
    private static final float RING_DP = 1.25f, SWEEP_DP = 1.75f, HIGH_CONTRAST_DP = 2f, DOT_DP = 6f, DOT_GAP_DP = 4f;
    /** The bird's width in steps between two rings. */
    private static final float BIRD = 1.68f;
    /** Thirty pictures a second carry a ring this slow and leave a battery alone. */
    private static final long FRAME_MS = 33;
    /** Where the found PCs' dots stand: which ring, and the turn clockwise from the right. */
    private static final float[][] DOTS = {{1f, .528f}, {2f, .902f}, {2f, .36f}};

    private final Paint ring = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint dot = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Drawable bird;
    private final boolean highContrast;
    private final int line, ruby, green, canvasColor;
    private final float density;
    private ValueAnimator loop;
    private boolean scanning;
    private boolean windowVisible = true;
    private float along = REST;
    private int found;
    private float centerX, centerY, step;

    public ScanPulseView(Context context) {
        this(context, null);
    }

    public ScanPulseView(Context context, AttributeSet attrs) {
        super(context, attrs);
        density = getResources().getDisplayMetrics().density;
        highContrast = AppTheme.look(context) == AppTheme.Look.HIGH_CONTRAST;
        bird = context.getDrawable(R.drawable.ic_home_nightjar).mutate();
        line = MaterialColors.getColor(context, com.google.android.material.R.attr.colorOutlineVariant, Color.GRAY);
        ruby = MaterialColors.getColor(context, androidx.appcompat.R.attr.colorPrimary, Color.RED);
        green = MaterialColors.getColor(context, R.attr.glassOk, Color.GREEN);
        canvasColor = MaterialColors.getColor(context, R.attr.glassCanvas, Color.BLACK);
        ring.setStyle(Paint.Style.STROKE);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
    }

    /** How much of a ring shows, {@code along} its way out: 0 at the bird, 1 at the last ring. */
    static float strength(float along) {
        return (float) Math.pow(1f - Math.max(0f, Math.min(1f, along)), .8f);
    }

    /** The ruby ring's radius. It leaves the bird's own ring, so nothing ruby crosses the bird. */
    static float sweep(float along, float step) {
        return step * (1f + along * (RINGS - 1));
    }

    /** Puts the bird at a point of this view, in pixels, with the rings {@code step} apart. A step of 0 leaves the page empty. */
    public void place(float x, float y, float step) {
        if (centerX == x && centerY == y && this.step == step) return;
        centerX = x;
        centerY = y;
        this.step = step;
        float half = step * BIRD / 2f;
        bird.setBounds(Math.round(x - half), Math.round(y - half), Math.round(x + half), Math.round(y + half));
        invalidate();
    }

    /** Starts the ruby ring, or takes it away: discovery stopped, or a PC was found. */
    public void setScanning(boolean scanning) {
        if (this.scanning == scanning) return;
        this.scanning = scanning;
        invalidate();
        updateMotion();
    }

    /** How many PCs the search has found: each of the first few is a dot. */
    public void setFound(int found) {
        if (this.found == found) return;
        this.found = found;
        invalidate();
    }

    /** For tests: the bird's foot and its middle across, in this view's pixels. */
    public float birdFoot() {
        return centerY + step * BIRD / 2f;
    }

    public float birdMiddle() {
        return centerX;
    }

    /** Whether the ruby ring moves now. */
    public boolean isPulsing() {
        return shouldRun();
    }

    private boolean shouldRun() {
        return scanning && !highContrast && windowVisible && isAttachedToWindow() && isShown() && !Motion.reduced(getContext());
    }

    @Override
    protected void onWindowVisibilityChanged(int visibility) {
        super.onWindowVisibilityChanged(visibility);
        windowVisible = visibility == VISIBLE;
        updateMotion();
    }

    @Override
    protected void onVisibilityChanged(View changedView, int visibility) {
        super.onVisibilityChanged(changedView, visibility);
        // The constructor's super call can land here before the fields are set.
        if (ring != null) updateMotion();
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        updateMotion();
    }

    @Override
    protected void onDetachedFromWindow() {
        stop();
        super.onDetachedFromWindow();
    }

    private void updateMotion() {
        if (!shouldRun()) {
            stop();
        } else if (loop == null && !"robolectric".equals(android.os.Build.FINGERPRINT)) {
            // An animator that never ends would keep a test's looper from ever idling.
            loop = ValueAnimator.ofFloat(0f, 1f);
            loop.setDuration(LOOP_MS);
            loop.setInterpolator(new LinearInterpolator());
            loop.setRepeatCount(ValueAnimator.INFINITE);
            loop.addUpdateListener(animation -> {
                float now = animation.getAnimatedFraction();
                if (Math.abs(now - along) * LOOP_MS < FRAME_MS) return;
                along = now;
                invalidate();
            });
            loop.start();
        }
    }

    private void stop() {
        if (loop == null) return;
        loop.cancel();
        loop = null;
        along = REST;
        invalidate();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (step <= 0f) return;
        ring.setStrokeWidth(density * (highContrast ? HIGH_CONTRAST_DP : RING_DP));
        // High contrast has no faint lines: one plain ring says where the search is.
        for (int i = 0; i < (highContrast ? 1 : RINGS); i++) {
            circle(canvas, (i + 1) * step, line, strength(i / (float) RINGS));
        }
        if (scanning && !highContrast) {
            float cameIn = loop == null ? 1f : Math.min(1f, along / .08f);
            ring.setStrokeWidth(density * SWEEP_DP);
            circle(canvas, sweep(along, step), ruby, SWEEP_STRENGTH * cameIn * strength(along));
        }
        for (int i = 0; i < Math.min(found, DOTS.length); i++) {
            // High contrast draws only the first ring.
            float reach = step * (highContrast ? 1f : DOTS[i][0]);
            double turn = DOTS[i][1] * 2 * Math.PI;
            float x = centerX + reach * (float) Math.cos(turn), y = centerY + reach * (float) Math.sin(turn);
            dot.setColor(canvasColor);
            canvas.drawCircle(x, y, density * (DOT_DP + DOT_GAP_DP), dot);
            dot.setColor(green);
            canvas.drawCircle(x, y, density * DOT_DP, dot);
        }
        bird.draw(canvas);
    }

    private void circle(Canvas canvas, float radius, int color, float strength) {
        ring.setColor(color);
        ring.setAlpha(Math.round(Color.alpha(color) * strength));
        canvas.drawCircle(centerX, centerY, radius, ring);
    }
}
