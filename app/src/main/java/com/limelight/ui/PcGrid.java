package com.limelight.ui;

import android.content.Context;
import android.util.AttributeSet;

import com.limelight.R;

/**
 * The grid of the PCs page: as many equal columns as fit cards of at least {@code pc_card_min}, from the start edge. One PC keeps
 * a card's width and place, so nothing moves when the second one appears.
 */
public final class PcGrid extends AdaptiveGridView {
    /** How much of the font scale a card's width follows; names and states wrap for the rest. */
    private static final float FONT_SHARE = .8f;
    private int columns = 1;
    private boolean measuring;

    public PcGrid(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    /** How many cards of at least {@code least} stand in {@code room} with {@code gap} between them; never none. */
    static int columns(int room, int least, int gap, float fontScale) {
        return Math.max(1, (room + gap) / (Math.round(least * Math.max(1f, fontScale * FONT_SHARE)) + gap));
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        if (MeasureSpec.getMode(widthMeasureSpec) != MeasureSpec.UNSPECIFIED) {
            columns = GlassForm.of(getContext()) == GlassForm.PHONE ? 1
                    : columns(MeasureSpec.getSize(widthMeasureSpec) - getPaddingLeft() - getPaddingRight(),
                            getResources().getDimensionPixelSize(R.dimen.pc_card_min), getHorizontalSpacing(),
                            getResources().getConfiguration().fontScale);
        }
        measuring = true;
        super.onMeasure(widthMeasureSpec, heightMeasureSpec);
        measuring = false;
    }

    /** The shared grid counts columns for covers; while it measures, this page's own count stands. */
    @Override
    public void setNumColumns(int numColumns) {
        super.setNumColumns(measuring ? columns : numColumns);
    }

    /** It also centres a single card on a TV, which here stays at the start. */
    @Override
    public void setPadding(int left, int top, int right, int bottom) {
        if (!measuring) super.setPadding(left, top, right, bottom);
    }
}
