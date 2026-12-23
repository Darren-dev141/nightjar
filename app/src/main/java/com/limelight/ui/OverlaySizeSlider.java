package com.limelight.ui;

import android.content.Context;

import com.limelight.R;
import com.limelight.preferences.OverlaySizeChoice;

/** The Control Center's performance overlay size slider: Automatic, then the sizes the settings offer. */
final class OverlaySizeSlider {
    private OverlaySizeSlider() { }

    static StepSlider inline(Context context, int percent) {
        StepSlider bar = new StepSlider(context);
        bar.setMax(sizes(context).length - 1);
        bar.setPosition(position(context, percent));
        bar.setKeyStep(1);
        bar.setPositionText(position -> text(context, position));
        return bar;
    }

    static int percent(Context context, int position) {
        return OverlaySizeChoice.percent(sizes(context)[position]);
    }

    /** The step of a stored size, or the nearest one. */
    static int position(Context context, int percent) {
        if (percent == 0) return 0;
        String[] sizes = sizes(context);
        int nearest = 1;
        for (int i = 2; i < sizes.length; i++) {
            if (Math.abs(OverlaySizeChoice.percent(sizes[i]) - percent) < Math.abs(OverlaySizeChoice.percent(sizes[nearest]) - percent)) {
                nearest = i;
            }
        }
        return nearest;
    }

    static String text(Context context, int position) {
        return context.getResources().getStringArray(R.array.overlay_size_names)[position];
    }

    private static String[] sizes(Context context) {
        return context.getResources().getStringArray(R.array.overlay_size_values);
    }
}
