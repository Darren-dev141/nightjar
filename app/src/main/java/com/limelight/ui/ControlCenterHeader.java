/**
 * The head of the Control Center ({@link ControlCenterDock}): the game's name over one quiet line of facts, the way back on a page a
 * level down, and the two triggers that step through the modules while a controller is there.
 */
package com.limelight.ui;

import android.content.Context;
import android.content.res.Resources;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.core.content.ContextCompat;
import androidx.core.view.ViewCompat;

import com.google.android.material.button.MaterialButton;
import com.limelight.R;

final class ControlCenterHeader {
    final LinearLayout view;
    final TextView heading, subtitle;
    final MaterialButton back;
    private final TextView hintBack, hintForward;
    private boolean onPage;

    ControlCenterHeader(Context context, CharSequence title, Runnable onBack) {
        Resources res = context.getResources();
        float density = res.getDisplayMetrics().density;
        int touch = res.getDimensionPixelSize(R.dimen.nj_size_touch_min);
        view = new LinearLayout(context);
        view.setGravity(Gravity.CENTER_VERTICAL);
        view.setClipChildren(false);
        view.setClipToPadding(false);
        int side = Math.round(4 * density);
        view.setPaddingRelative(side, 0, side, 0);

        back = (MaterialButton) android.view.LayoutInflater.from(context).inflate(R.layout.control_center_back, view, false);
        back.setOnClickListener(pressed -> onBack.run());
        back.setVisibility(View.GONE);
        LinearLayout.LayoutParams backParams = new LinearLayout.LayoutParams(touch, touch);
        backParams.setMarginStart(-side);
        backParams.setMarginEnd(Math.round(12 * density));
        view.addView(back, backParams);

        heading = new TextView(context);
        heading.setTextAppearance(context, R.style.TextAppearance_Nightjar_ScreenTitle);
        heading.setText(title);
        heading.setTextColor(ContextCompat.getColor(context, R.color.nj_surface_control_center_label));
        heading.setMaxLines(1);
        heading.setEllipsize(TextUtils.TruncateAt.END);
        ViewCompat.setAccessibilityHeading(heading, true);
        subtitle = new TextView(context);
        subtitle.setTextAppearance(context, R.style.TextAppearance_Nightjar_Supporting);
        subtitle.setTextColor(ContextCompat.getColor(context, R.color.nj_surface_control_center_label_secondary));
        subtitle.setFontFeatureSettings("tnum");
        subtitle.setMaxLines(1);
        subtitle.setEllipsize(TextUtils.TruncateAt.END);
        subtitle.setVisibility(View.GONE);
        LinearLayout words = new LinearLayout(context);
        words.setOrientation(LinearLayout.VERTICAL);
        words.addView(heading);
        words.addView(subtitle);
        view.addView(words, new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1));

        String[] caps = ControlCenterCards.triggerCaps(0);
        hintBack = KeyCap.view(context, caps[0]);
        hintForward = KeyCap.view(context, caps[1]);
        for (TextView hint : new TextView[] {hintBack, hintForward}) {
            LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT);
            params.setMarginStart(Math.round(8 * density));
            hint.setVisibility(View.GONE);
            view.addView(hint, params);
        }
    }

    /** A page a level down has the way back in front of its name, and nothing to step through. */
    void setOnPage(boolean onPage) {
        this.onPage = onPage;
        back.setVisibility(onPage ? View.VISIBLE : View.GONE);
    }

    /** The triggers' names while they step through more than one module; the one at an end of the way is faint. */
    void showTriggers(boolean shown, boolean canGoBack, boolean canGoForward) {
        boolean hints = shown && !onPage;
        hintBack.setVisibility(hints ? View.VISIBLE : View.GONE);
        hintForward.setVisibility(hints ? View.VISIBLE : View.GONE);
        hintBack.setAlpha(canGoBack ? 1f : .45f);
        hintForward.setAlpha(canGoForward ? 1f : .45f);
    }

    void setPadVendor(int vendor) {
        String[] caps = ControlCenterCards.triggerCaps(vendor);
        hintBack.setText(caps[0]);
        hintForward.setText(caps[1]);
    }

    /** The key of a trigger: the forward one or the one back. */
    TextView hint(boolean forward) {
        return forward ? hintForward : hintBack;
    }
}
