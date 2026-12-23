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

    public PcGrid(Context context, AttributeSet attrs) {
        super(context, attrs);
        setColumnPolicy(true, com.limelight.console.HomeView.Size.MEDIUM);
    }

    /** How many cards of at least {@code least} stand in {@code room} with {@code gap} between them; never none. */
    static int columns(int room, int least, int gap, float fontScale) {
        return Math.max(1, (room + gap) / (Math.round(least * Math.max(1f, fontScale * FONT_SHARE)) + gap));
    }

    @Override
    int columnsIn(int width) {
        return columns(width, getResources().getDimensionPixelSize(R.dimen.pc_card_min), getHorizontalSpacing(),
                getResources().getConfiguration().fontScale);
    }
}
