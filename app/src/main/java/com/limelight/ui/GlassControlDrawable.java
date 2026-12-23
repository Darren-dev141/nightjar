package com.limelight.ui;

import android.content.Context;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Outline;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.drawable.Drawable;

import androidx.core.content.res.ResourcesCompat;
import androidx.core.graphics.ColorUtils;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * The background of a control made in code: a flat fill without an outline, which lifts under a pointer or a finger and takes the
 * selected fill when checked. High contrast gives it a rim, and so does OLED to a group, whose black would have no edge. Focused,
 * the app's one ring stands around it, outside its bounds: the containers around it must let that out (see {@link FocusRing}).
 */
final class GlassControlDrawable extends Drawable {
    enum Kind {
        /** A tile, a button, a round button. */
        CONTROL,
        /** Quit game, Delete, Unpair. */
        DANGER,
        /** A row inside a group: no fill until it is touched. */
        ROW,
        /** A row with a switch at its end, which says itself that it is on: the row stays as it is. */
        SWITCH,
        /** Rows standing together. Never takes state. */
        GROUP,
        /**
         * A key on a keyboard over the stream: its own opaque fill, so its label reads over any game whatever the panel
         * lets through. Selected (a held modifier) it takes the selected tint.
         */
        KEY
    }

    private final Kind kind;
    private float radius;
    private final FocusRing ring;
    private final int fillColor;
    private final int checkedFill;
    private final int hover, press;
    private final int rimColor, checkedRim;
    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint rim = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private boolean focused, checked, hovered, pressed, held;
    private float fillOpacity = 1f;

    /** Scales {@link Kind#KEY} fill opacity (0..1) while keeping rims and labels crisp. */
    void setFillOpacity(float opacity) {
        float clamped = Math.max(0f, Math.min(1f, opacity));
        if (fillOpacity == clamped) return;
        fillOpacity = clamped;
        invalidateSelf();
    }

    /** A button whose menu is open stands on the selected fill until it closes. */
    void setHeld(boolean held) {
        this.held = held;
        invalidateSelf();
    }

    /** A row takes its surface's corners where it lies in one ({@link RowGroup}). */
    void setRadius(float radius) {
        if (this.radius == radius) return;
        this.radius = radius;
        invalidateSelf();
    }

    /** The fill at rest and the rim's colour: for a test. */
    int restFill() {
        return fillColor;
    }

    int restRim() {
        return rimColor;
    }

    GlassControlDrawable(Context context, Kind kind, float radius) {
        this.kind = kind;
        Resources res = context.getResources();
        this.radius = Math.min(radius, res.getDimension(kind == Kind.GROUP ? R.dimen.nj_radius_group : R.dimen.nj_radius_control));
        boolean highContrast = AppTheme.isHighContrast(context);
        // Over a stream the app's overlays are not applied: high contrast's glass colours come from its overlay here.
        Context glass = StreamGlass.themed(context);
        ring = new FocusRing(glass);
        hover = color(glass, R.attr.glassHover);
        press = color(glass, R.attr.glassPress);
        int strokes = 0;
        switch (kind) {
            case DANGER:
                fillColor = color(glass, R.attr.nightjarDangerFill);
                if (highContrast) strokes = color(glass, R.attr.nightjarDangerBorder);
                break;
            case ROW:
            case SWITCH:
                fillColor = 0;
                break;
            case GROUP:
                fillColor = color(glass, R.attr.glassGroupFill);
                strokes = color(glass, R.attr.glassGroupRim);
                break;
            case KEY:
                fillColor = highContrast ? color(glass, R.attr.glassControlFill)
                        : ResourcesCompat.getColor(res, R.color.nj_color_surface_high, null);
                if (highContrast) strokes = color(glass, R.attr.glassControlRim);
                break;
            default:
                fillColor = color(glass, R.attr.glassControlFill);
                if (highContrast) strokes = color(glass, R.attr.glassControlRim);
                break;
        }
        rimColor = strokes;
        int selected = color(glass, R.attr.glassSelectedFill);
        // A key stays opaque when selected: the tint goes over its own fill.
        checkedFill = kind == Kind.KEY ? ColorUtils.compositeColors(selected, fillColor) : selected;
        checkedRim = highContrast ? color(glass, R.attr.glassSelectedRim) : strokes;
        rim.setStyle(Paint.Style.STROKE);
        rim.setStrokeWidth(highContrast ? res.getDimension(R.dimen.nj_glass_chrome_solid_rim_width) : Math.max(1f, res.getDisplayMetrics().density));
    }

    private static int color(Context context, int attr) {
        return MaterialColors.getColor(context, attr, 0);
    }

    private float corner(float width, float height, float inset) {
        return Math.max(0f, Math.min(radius, Math.min(width, height) / 2f) - inset);
    }

    @Override
    public boolean isStateful() {
        return kind != Kind.GROUP;
    }

    /** Says the ring is the focus look: a view lays the system's grey square over a background that has none. */
    @Override
    public boolean hasFocusStateSpecified() {
        return kind != Kind.GROUP;
    }

    @Override
    protected boolean onStateChange(int[] state) {
        boolean nowFocused = false, nowChecked = false, nowHovered = false, nowPressed = false;
        for (int s : state) {
            if (s == android.R.attr.state_focused) nowFocused = true;
            else if (s == android.R.attr.state_checked) nowChecked = kind != Kind.SWITCH;
            // A key's or toggle row's selection is its on state: a button with a custom background is not checkable (T9-18).
            else if (s == android.R.attr.state_selected && (kind == Kind.KEY || kind == Kind.ROW)) nowChecked = true;
            else if (s == android.R.attr.state_pressed) nowPressed = true;
            else if (s == android.R.attr.state_hovered) nowHovered = true;
        }
        if (nowFocused == focused && nowChecked == checked && nowHovered == hovered && nowPressed == pressed) return false;
        focused = nowFocused;
        checked = nowChecked;
        hovered = nowHovered;
        pressed = nowPressed;
        return true;
    }

    float ringWidth() {
        return ring.ringWidth();
    }

    Kind kind() {
        return kind;
    }

    int fillNow() {
        int base = checked || held ? checkedFill : fillColor;
        int lift = pressed ? press : hovered ? hover : 0;
        int color = lift == 0 ? base : base >>> 24 == 0 ? lift : ColorUtils.compositeColors(lift, base);
        if (kind == Kind.KEY && fillOpacity < 1f) {
            return ColorUtils.setAlphaComponent(color, Math.round((color >>> 24) * fillOpacity));
        }
        return color;
    }

    boolean ringShown() {
        return focused;
    }

    @Override
    public void draw(Canvas canvas) {
        Rect b = getBounds();
        if (b.isEmpty()) return;
        float corner = corner(b.width(), b.height(), 0f);
        int color = fillNow();
        if (color >>> 24 != 0) {
            fill.setColor(color);
            rect.set(b);
            canvas.drawRoundRect(rect, corner, corner, fill);
        }
        int stroke = checked || held ? checkedRim : rimColor;
        if (stroke >>> 24 != 0) {
            rim.setColor(stroke);
            float half = rim.getStrokeWidth() / 2f;
            rect.set(b.left + half, b.top + half, b.right - half, b.bottom - half);
            float r = corner(b.width(), b.height(), half);
            canvas.drawRoundRect(rect, r, r, rim);
        }
        if (focused) ring.drawRing(canvas, b.left, b.top, b.right, b.bottom, corner);
    }

    @Override
    public void getOutline(Outline outline) {
        Rect b = getBounds();
        outline.setRoundRect(b, corner(b.width(), b.height(), 0f));
    }

    @Override
    public void setAlpha(int alpha) {
        fill.setAlpha(alpha);
    }

    /** A button style's tint would paint the control over: its colours are the design's. */
    @Override
    public void setColorFilter(ColorFilter filter) {
    }

    @Override
    public int getOpacity() {
        return PixelFormat.TRANSLUCENT;
    }
}
