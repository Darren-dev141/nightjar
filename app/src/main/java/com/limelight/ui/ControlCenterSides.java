/**
 * The side switch of a split screen's one Control Center ({@link ControlCenterDock}), over its modules and drawn as they are: a name
 * for each side with its game, the one the Control Center acts on marked. The left stick's click (or F6) switches from anywhere.
 */
package com.limelight.ui;

import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Resources;
import android.graphics.drawable.GradientDrawable;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.core.content.ContextCompat;

import com.google.android.material.button.MaterialButton;
import com.limelight.R;

final class ControlCenterSides {
    private final LinearLayout surface;
    private final MaterialButton[] names = new MaterialButton[2];
    private final TextView hint;
    private boolean capsShown, offered, hidden;
    private int shown;
    private Runnable showOther;

    ControlCenterSides(Context context) {
        Resources res = context.getResources();
        float density = res.getDisplayMetrics().density;
        int pad = res.getDimensionPixelSize(R.dimen.control_center_module_pad);
        surface = new LinearLayout(context);
        surface.setGravity(Gravity.CENTER_VERTICAL);
        surface.setClipChildren(false);
        surface.setClipToPadding(false);
        surface.setPadding(pad, pad, pad, pad);
        surface.setBackground(rail(context));
        ColorStateList ink = new ColorStateList(new int[][] {new int[] {android.R.attr.state_selected}, new int[] {}},
                new int[] {ContextCompat.getColor(context, R.color.nj_color_on_selected),
                        ContextCompat.getColor(context, R.color.nj_surface_control_center_label_secondary)});
        int high = res.getDimensionPixelSize(R.dimen.control_center_module), side = Math.round(8 * density);
        for (int i = 0; i < 2; i++) {
            int which = i;
            MaterialButton name = new MaterialButton(context, null, androidx.appcompat.R.attr.borderlessButtonStyle);
            name.setAllCaps(false);
            name.setTextAppearance(context, R.style.TextAppearance_Nightjar_Name);
            name.setTextColor(ink);
            name.setMaxLines(1);
            name.setEllipsize(TextUtils.TruncateAt.END);
            name.setGravity(Gravity.CENTER);
            name.setMinHeight(high);
            name.setMinimumHeight(high);
            name.setMinWidth(0);
            name.setMinimumWidth(0);
            name.setInsetTop(0);
            name.setInsetBottom(0);
            name.setPadding(side, 0, side, 0);
            name.setBackground(new ControlCenterCards.Tint(context, ControlCenterCards.Tint.Kind.MODULE,
                    res.getDimension(R.dimen.nj_radius_tab_inset)));
            name.setStateListAnimator(null);
            name.setOnClickListener(pressed -> {
                if (which != shown && showOther != null) showOther.run();
            });
            LinearLayout.LayoutParams at = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1);
            if (i > 0) at.setMarginStart(res.getDimensionPixelSize(R.dimen.control_center_module_gap));
            surface.addView(name, at);
            names[i] = name;
        }
        hint = KeyCap.view(context, cap(0));
        LinearLayout.LayoutParams hintAt = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        hintAt.setMarginStart(side);
        hintAt.setMarginEnd(side - pad);
        surface.addView(hint, hintAt);
        place();
    }

    /** The surface the modules and this switch stand on. */
    static GradientDrawable rail(Context context) {
        Resources res = context.getResources();
        GradientDrawable fill = new GradientDrawable();
        fill.setCornerRadius(res.getDimension(R.dimen.nj_radius_control));
        if (AppTheme.isHighContrast(context)) {
            fill.setColor(ContextCompat.getColor(context, R.color.nj_hc_color_night));
            fill.setStroke(Math.round(2 * res.getDisplayMetrics().density), ContextCompat.getColor(context, R.color.nj_hc_color_rim));
        } else {
            fill.setColor(ContextCompat.getColor(context, R.color.nj_surface_control_center_rail_fill));
        }
        return fill;
    }

    private static String cap(int padVendor) {
        return padVendor == InputSource.SONY ? "L3" : "LS";
    }

    View view() {
        return surface;
    }

    MaterialButton entry(int side) {
        return offered ? names[side] : null;
    }

    /** The switch stands over the modules of a split screen's Control Center. */
    boolean showing() {
        return offered && !hidden;
    }

    void set(String[] titles, int shown, Runnable showOther) {
        offered = titles != null;
        this.shown = shown;
        this.showOther = showOther;
        for (int i = 0; offered && i < 2; i++) {
            names[i].setText(titles[i]);
            names[i].setContentDescription(titles[i]);
            names[i].setSelected(i == shown);
        }
        place();
    }

    /** A page a level down has the top to itself. */
    void setHidden(boolean hidden) {
        this.hidden = hidden;
        place();
    }

    void setCapsShown(boolean capsShown) {
        this.capsShown = capsShown;
        place();
    }

    void setPadVendor(int vendor) {
        hint.setText(cap(vendor));
    }

    private void place() {
        surface.setVisibility(showing() ? View.VISIBLE : View.GONE);
        hint.setVisibility(capsShown ? View.VISIBLE : View.GONE);
    }
}
