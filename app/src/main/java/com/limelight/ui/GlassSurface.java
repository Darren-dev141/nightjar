package com.limelight.ui;

import android.content.Context;
import android.content.res.TypedArray;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.util.AttributeSet;
import android.view.ViewParent;
import android.widget.FrameLayout;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * A flat, opaque surface. {@code panel} and {@code menu} hold rows or a dialog and take the group's fill; anything else is a control,
 * such as a search field, and takes the control's. Only black needs an edge: a hairline on OLED, the rim in high contrast. A focus
 * ring stands outside its bounds.
 */
public class GlassSurface extends FrameLayout {
    private final boolean panel;
    private float radius;
    private GlassHost host;
    private GlassTier tier;
    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint rim = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final int rest;
    private final int hover;
    private final int press;
    private final float rimWidth;
    private final FocusRing ring;
    private boolean plain;
    private boolean focusShown;

    public GlassSurface(Context context) {
        this(context, null);
    }

    public GlassSurface(Context context, AttributeSet attrs) {
        super(context, attrs);
        TypedArray a = context.obtainStyledAttributes(attrs, R.styleable.GlassSurface);
        String material = a.getString(R.styleable.GlassSurface_glassMaterial);
        panel = "panel".equals(material) || "menu".equals(material);
        radius = a.getDimension(R.styleable.GlassSurface_glassRadius,
                getResources().getDimension(panel ? R.dimen.nj_radius_panel : R.dimen.nj_radius_control));
        a.recycle();
        setWillNotDraw(false);
        setClipChildren(false);
        setClipToPadding(false);
        rest = MaterialColors.getColor(context, panel ? R.attr.glassGroupFill : R.attr.glassControlFill, 0);
        hover = MaterialColors.getColor(context, R.attr.glassHover, 0);
        press = MaterialColors.getColor(context, R.attr.glassPress, 0);
        boolean highContrast = AppTheme.isHighContrast(context);
        rimWidth = highContrast ? getResources().getDimension(R.dimen.nj_glass_chrome_solid_rim_width)
                : panel && AppTheme.look(context) == AppTheme.Look.OLED ? Math.max(1f, getResources().getDisplayMetrics().density) : 0f;
        rim.setStyle(Paint.Style.STROKE);
        rim.setStrokeWidth(rimWidth);
        rim.setColor(MaterialColors.getColor(context, highContrast ? R.attr.glassControlRim : R.attr.glassSeparator, 0));
        ring = new FocusRing(context);
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) setDefaultFocusHighlightEnabled(false);
    }

    /** A toolbar supplies its own surface. Keep the hit area, press feedback and focus ring. */
    public void setPlain(boolean plain) {
        this.plain = plain;
        invalidate();
    }

    /** A negative radius makes a capsule. */
    public void setCornerRadius(float radius) {
        if (this.radius == radius) return;
        this.radius = radius;
        invalidate();
    }

    /** The current tier as this surface draws it. */
    public GlassTier tier() {
        return tier;
    }

    private GlassHost findHost() {
        ViewParent parent = getParent();
        while (parent != null) {
            if (parent instanceof GlassHost) return (GlassHost) parent;
            parent = parent.getParent();
        }
        return null;
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        host = findHost();
        if (host != null) host.register(this);
        onTierChanged();
    }

    @Override
    protected void onDetachedFromWindow() {
        super.onDetachedFromWindow();
        if (host != null) host.unregister(this);
        host = null;
    }

    void onTierChanged() {
        tier = host != null ? host.tier() : AppTheme.isHighContrast(getContext()) ? GlassTier.SOLID : GlassTier.BAKED;
    }

    private float cornerRadius() {
        float half = Math.min(getWidth(), getHeight()) / 2f;
        return radius < 0f ? half : Math.min(radius, half);
    }

    @Override
    protected void drawableStateChanged() {
        super.drawableStateChanged();
        invalidate();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        if (getWidth() == 0) return;
        float r = cornerRadius();
        int lift = !isClickable() ? 0 : isPressed() ? press : isHovered() ? hover : 0;
        if (!plain) {
            fill.setColor(rest);
            canvas.drawRoundRect(0, 0, getWidth(), getHeight(), r, r, fill);
        }
        if (lift != 0) {
            fill.setColor(lift);
            canvas.drawRoundRect(0, 0, getWidth(), getHeight(), r, r, fill);
        }
        if (!plain && rimWidth > 0f) {
            float half = rimWidth / 2f;
            canvas.drawRoundRect(half, half, getWidth() - half, getHeight() - half, r - half, r - half, rim);
        }
    }

    @Override
    public void onDrawForeground(Canvas canvas) {
        super.onDrawForeground(canvas);
        if (isFocused() || focusShown) ring.drawRing(canvas, 0, 0, getWidth(), getHeight(), cornerRadius());
    }

    /** The ring for a surface whose focus is on what it holds, such as a text field, which has no ring of its own. */
    public void setFocusShown(boolean shown) {
        if (focusShown == shown) return;
        focusShown = shown;
        invalidate();
    }

    @Override
    protected void onFocusChanged(boolean gainFocus, int direction, android.graphics.Rect previously) {
        super.onFocusChanged(gainFocus, direction, previously);
        invalidate();
    }

    @Override
    public void setPressed(boolean pressed) {
        boolean changed = pressed != isPressed();
        super.setPressed(pressed);
        if (changed && isClickable()) Springs.scale(this, pressed ? Motion.pressScale(getContext()) : 1f, Springs.Kind.PRESS);
    }
}
