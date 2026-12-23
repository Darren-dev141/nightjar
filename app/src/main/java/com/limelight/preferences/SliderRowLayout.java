package com.limelight.preferences;

import android.content.Context;
import android.content.res.Resources;
import android.util.AttributeSet;
import android.view.View;
import android.view.ViewGroup;

import com.limelight.R;
import com.limelight.ui.StepSlider;

/**
 * A settings row with a slider: name, value, then the slider at the end of a wide row, or the slider across the row under both where
 * the row is narrow or the text large. The slider keeps a margin of its own for its knob, which the row takes back, so the track
 * starts and ends with the row's words. Its children are the name, the value and the slider, in that order.
 */
public class SliderRowLayout extends ViewGroup {
    /** From this many slider widths on, all three share one line. */
    private static final float WIDE = 2.1f;
    private final int gap;
    private final int sliderWidth;
    private boolean wide;

    public SliderRowLayout(Context context, AttributeSet attrs) {
        super(context, attrs);
        Resources res = getResources();
        gap = res.getDimensionPixelSize(R.dimen.space_l);
        sliderWidth = res.getDimensionPixelSize(R.dimen.settings_slider_width);
    }

    private int knobRoom() {
        View slider = getChildAt(2);
        return slider instanceof StepSlider ? ((StepSlider) slider).getTrackSidePadding() : 0;
    }

    /** Whether the slider stands beside the words. */
    boolean wide() {
        return wide;
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        int width = MeasureSpec.getSize(widthSpec);
        int room = Math.max(0, width - getPaddingLeft() - getPaddingRight());
        View name = getChildAt(0), value = getChildAt(1), slider = getChildAt(2);
        int free = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
        value.measure(MeasureSpec.makeMeasureSpec(room, MeasureSpec.AT_MOST), free);
        int words = room - value.getMeasuredWidth() - gap;
        float font = Math.max(1f, getResources().getConfiguration().fontScale);
        wide = room >= sliderWidth * WIDE * font;
        int track = wide ? sliderWidth : room;
        slider.measure(MeasureSpec.makeMeasureSpec(track + 2 * knobRoom(), MeasureSpec.EXACTLY), free);
        if (wide) words -= sliderWidth + gap;
        name.measure(MeasureSpec.makeMeasureSpec(Math.max(0, words), MeasureSpec.EXACTLY), free);
        int line = Math.max(name.getMeasuredHeight(), value.getMeasuredHeight());
        // The slider is a whole touch target; its track, not that target's edge, sets the row's rhythm.
        int height = wide ? Math.max(line, slider.getMeasuredHeight() - getPaddingTop() - getPaddingBottom()) : line + slider.getMeasuredHeight() - getPaddingBottom();
        height = Math.max(getSuggestedMinimumHeight(), height + getPaddingTop() + getPaddingBottom());
        setMeasuredDimension(width, resolveSize(height, heightSpec));
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        View name = getChildAt(0), value = getChildAt(1), slider = getChildAt(2);
        int width = r - l, height = b - t, knob = knobRoom();
        boolean rtl = getLayoutDirection() == LAYOUT_DIRECTION_RTL;
        int start = getPaddingStart(), end = width - getPaddingEnd();
        int line = Math.max(name.getMeasuredHeight(), value.getMeasuredHeight());
        int top = wide ? (height - line) / 2 : getPaddingTop();
        place(name, start, top + (line - name.getMeasuredHeight()) / 2, width, rtl);
        int valueEnd = wide ? end - sliderWidth - gap : end;
        place(value, valueEnd - value.getMeasuredWidth(), top + (line - value.getMeasuredHeight()) / 2, width, rtl);
        place(slider, wide ? end - sliderWidth - knob : start - knob,
                wide ? (height - slider.getMeasuredHeight()) / 2 : top + line, width, rtl);
    }

    private static void place(View view, int start, int y, int width, boolean rtl) {
        int x = rtl ? width - start - view.getMeasuredWidth() : start;
        view.layout(x, y, x + view.getMeasuredWidth(), y + view.getMeasuredHeight());
    }
}
