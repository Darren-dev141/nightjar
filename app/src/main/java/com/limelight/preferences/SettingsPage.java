package com.limelight.preferences;

import android.content.Context;
import android.content.res.TypedArray;
import android.util.AttributeSet;
import android.widget.LinearLayout;

/** A section's page beside the list of sections: a column no wider than its {@code android:maxWidth}, on the start side of its place. */
public class SettingsPage extends LinearLayout {
    private final int most;

    public SettingsPage(Context context, AttributeSet attrs) {
        super(context, attrs);
        TypedArray a = context.obtainStyledAttributes(attrs, new int[] {android.R.attr.maxWidth});
        most = a.getDimensionPixelSize(0, Integer.MAX_VALUE);
        a.recycle();
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        super.onMeasure(MeasureSpec.getSize(widthSpec) <= most ? widthSpec : MeasureSpec.makeMeasureSpec(most, MeasureSpec.EXACTLY), heightSpec);
    }
}
