package com.limelight.ui;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.util.AttributeSet;

import androidx.appcompat.widget.AppCompatImageButton;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/** A quiet icon button: no fill until a pointer or a finger is on it, and the same ring as every other control. */
public class GlassIconButton extends AppCompatImageButton {
    private final FocusRing focusRing;
    private final Paint lift = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final int hover;
    private final int press;
    private final float radius;

    private boolean ringInside;

    /** The ring stands inside the button's bounds, for one with neighbours as close as its ring would reach. */
    public void setRingInside() {
        ringInside = true;
    }

    public GlassIconButton(Context context, AttributeSet attrs) {
        super(context, attrs);
        // Its own fill and ring are all it draws behind its icon, whatever the theme gives an image button.
        setBackground(null);
        focusRing = new FocusRing(context);
        hover = MaterialColors.getColor(context, R.attr.glassHover, 0);
        press = MaterialColors.getColor(context, R.attr.glassPress, 0);
        radius = getResources().getDimension(R.dimen.nj_radius_control);
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) setDefaultFocusHighlightEnabled(false);
    }

    @Override
    protected void drawableStateChanged() {
        super.drawableStateChanged();
        invalidate();
    }

    @Override
    public void draw(Canvas canvas) {
        float w = getWidth();
        float h = getHeight();
        if (isEnabled() && (isPressed() || isHovered())) {
            lift.setColor(isPressed() ? press : hover);
            canvas.drawRoundRect(0, 0, w, h, radius, radius, lift);
        }
        super.draw(canvas);
        if (!isFocused()) return;
        float in = ringInside ? focusRing.outset() : 0f;
        focusRing.drawRing(canvas, in, in, w - in, h - in, Math.max(0f, radius - in));
    }
}
