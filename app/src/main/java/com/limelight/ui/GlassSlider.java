package com.limelight.ui;

import android.content.Context;
import android.graphics.Canvas;
import android.util.AttributeSet;
import android.view.View;

import com.google.android.material.slider.Slider;

/** A slider in the theme's look (Widget.Nightjar.Slider), with the app's focus ring around its knob. */
public class GlassSlider extends Slider {
    private final FocusRing ring;
    private boolean ringOnRow;

    public GlassSlider(Context context) {
        this(context, null);
    }

    public GlassSlider(Context context, AttributeSet attrs) {
        super(context, attrs);
        ring = new FocusRing(StreamGlass.themed(context));
    }

    /** The row around the slider shows the focus: the knob then has no ring of its own. */
    void setRingOnRow() {
        ringOnRow = true;
    }

    @Override
    public void draw(Canvas canvas) {
        super.draw(canvas);
        if (!isFocused() || ringOnRow) return;
        float part = (getValue() - getValueFrom()) / (getValueTo() - getValueFrom());
        if (getLayoutDirection() == View.LAYOUT_DIRECTION_RTL) part = 1f - part;
        float x = getTrackSidePadding() + part * getTrackWidth(), y = getHeight() / 2f, r = getThumbWidth() / 2f;
        ring.drawRing(canvas, x - r, y - r, x + r, y + r, r);
    }
}
