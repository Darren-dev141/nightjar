/**
 * The side switch of a split screen's one Control Center ({@link ControlCenterDock}), over its tabs: a pill for each side,
 * named with its game, the one the Control Center acts on marked. The left stick's click (or F6) switches from anywhere.
 */
package com.limelight.ui;

import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Resources;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.core.content.ContextCompat;

import com.google.android.material.button.MaterialButton;
import com.limelight.R;

final class ControlCenterSides {
    private final Context context;
    private final LinearLayout container;
    private final MaterialButton[] pills = new MaterialButton[2];
    private final TextView hint;
    private boolean capsShown, offered, hidden;
    private int shown;
    private Runnable showOther;

    ControlCenterSides(Context context, int spacing, int edge, int padVendor) {
        this.context = context;
        Resources res = context.getResources();
        float density = res.getDisplayMetrics().density;
        boolean television = ControlCenterCards.television(context);
        boolean highContrast = AppTheme.isHighContrast(context);
        container = new LinearLayout(context);
        container.setOrientation(LinearLayout.HORIZONTAL);
        container.setGravity(Gravity.CENTER_VERTICAL);
        container.setLayoutParams(new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT));
        int touch = res.getDimensionPixelSize(R.dimen.nj_size_touch_min);
        int activeInk = ContextCompat.getColor(context, highContrast ? R.color.nj_hc_color_moon : R.color.nj_color_on_selected);
        int restInk = ContextCompat.getColor(context, R.color.nj_surface_control_center_label_secondary);
        ColorStateList ink = new ColorStateList(new int[][] {new int[] {android.R.attr.state_selected}, new int[] {}},
                new int[] {activeInk, restInk});
        for (int i = 0; i < 2; i++) {
            int side = i;
            MaterialButton pill = new MaterialButton(context, null, androidx.appcompat.R.attr.borderlessButtonStyle);
            pill.setAllCaps(false);
            pill.setTextAppearance(context, television ? R.style.TextAppearance_Nightjar_Label : R.style.TextAppearance_Nightjar_Tile);
            pill.setTextSize(TypedValue.COMPLEX_UNIT_SP, television ? 14f : 12.5f);
            pill.setTextColor(ink);
            pill.setSingleLine(true);
            pill.setEllipsize(TextUtils.TruncateAt.END);
            pill.setGravity(Gravity.CENTER);
            pill.setMinHeight(touch);
            pill.setMinimumHeight(touch);
            pill.setMinWidth(0);
            pill.setMinimumWidth(0);
            pill.setInsetTop(0);
            pill.setInsetBottom(0);
            pill.setPaddingRelative(spacing, 0, spacing, 0);
            pill.setBackground(new ControlCenterCards.Tint(context, ControlCenterCards.Tint.Kind.RAIL,
                    res.getDimension(R.dimen.nj_radius_tile)));
            pill.setOnClickListener(v -> {
                if (side != shown && showOther != null) showOther.run();
            });
            LinearLayout.LayoutParams at = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1);
            if (i > 0) at.setMarginStart(Math.round(4 * density));
            container.addView(pill, at);
            pills[i] = pill;
        }
        hint = ControlCenterCards.triggerHint(context, cap(padVendor));
        LinearLayout.LayoutParams hintAt = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        hintAt.setMarginStart(spacing);
        container.addView(hint, hintAt);
        setCompactChrome(false, edge, spacing, 0);
        place();
    }

    private static String cap(int padVendor) {
        return padVendor == InputSource.SONY ? "L3" : "LS";
    }

    View view() {
        return container;
    }

    MaterialButton entry(int side) {
        return offered ? pills[side] : null;
    }

    /** The switch stands over the tabs of a split screen's first page. */
    boolean showing() {
        return offered && !hidden;
    }

    void setCompactChrome(boolean low, int edge, int spacing, int above) {
        LinearLayout.LayoutParams outer = (LinearLayout.LayoutParams) container.getLayoutParams();
        outer.setMargins(edge, above, edge, low ? spacing / 2 : spacing);
        container.setLayoutParams(outer);
    }

    void set(String[] names, int shown, Runnable showOther) {
        offered = names != null;
        this.shown = shown;
        this.showOther = showOther;
        for (int i = 0; offered && i < 2; i++) {
            pills[i].setText(names[i]);
            pills[i].setContentDescription(names[i]);
            pills[i].setSelected(i == shown);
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
        container.setVisibility(showing() ? View.VISIBLE : View.GONE);
        hint.setVisibility(capsShown ? View.VISIBLE : View.GONE);
    }
}
