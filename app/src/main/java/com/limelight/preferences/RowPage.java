package com.limelight.preferences;

import android.content.Context;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.CompoundButton;
import android.widget.LinearLayout;
import android.widget.RadioButton;
import android.widget.RadioGroup;
import android.widget.TextView;

import androidx.annotation.StringRes;
import androidx.core.view.ViewCompat;
import androidx.core.widget.CompoundButtonCompat;
import androidx.core.widget.TextViewCompat;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;
import com.limelight.ui.GlassButton;
import com.limelight.ui.RowGroup;
import com.limelight.ui.WrapRow;

/**
 * Fills a page under Settings whose rows are not preferences (hotkeys, GPU driver, clips): titled groups on one surface with the rows
 * of the settings lists, muted paragraphs and buttons between them.
 */
public final class RowPage {
    private final LinearLayout content;
    private final Context context;
    private final LayoutInflater inflater;

    public RowPage(LinearLayout content) {
        this.content = content;
        context = content.getContext();
        inflater = LayoutInflater.from(context);
        // The rows' and buttons' rings stand outside them, in the page's margin.
        content.setClipChildren(false);
        content.setClipToPadding(false);
    }

    private int px(int dimen) {
        return context.getResources().getDimensionPixelSize(dimen);
    }

    private int color(int attr) {
        return MaterialColors.getColor(context, attr, 0);
    }

    /** A group's heading, for a page that shows and hides it with its group. */
    public TextView heading(CharSequence title) {
        TextView heading = (TextView) inflater.inflate(content.getChildCount() == 0 ? R.layout.settings_category_first : R.layout.settings_category, content, false);
        heading.setText(title);
        ViewCompat.setAccessibilityHeading(heading, true);
        content.addView(heading);
        return heading;
    }

    /** A group's surface under its heading; without one it stands closer to what is above it. */
    public RowGroup group(CharSequence title) {
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        if (title != null) heading(title);
        // The page keeps 8 dp over what is first on it (TopAppBar.addScrollingBody): together they are the distance under a title.
        else params.topMargin = px(content.getChildCount() > 0 ? R.dimen.settings_group_gap : R.dimen.space_s);
        return add(params);
    }

    /** The surface right under what was added last: a heading made by {@link #heading} or its note. */
    public RowGroup surface() {
        return add(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    private RowGroup add(LinearLayout.LayoutParams params) {
        RowGroup group = new RowGroup(context);
        group.addOnLayoutChangeListener((view, l, t, r, b, ol, ot, or, ob) -> place(group));
        content.addView(group, params);
        return group;
    }

    /** Tells the rows' lift and ring where in the group they stand: its first and last take the surface's corners. */
    private static void place(ViewGroup group) {
        View first = null, last = null;
        for (int i = 0; i < group.getChildCount(); i++) {
            View row = group.getChildAt(i);
            if (row.getVisibility() == View.GONE) continue;
            if (first == null) first = row;
            last = row;
        }
        for (int i = 0; i < group.getChildCount(); i++) {
            View row = group.getChildAt(i);
            int level = (row == first ? GroupedListView.FIRST : 0) | (row == last ? GroupedListView.LAST : 0);
            if (row.getBackground() != null) row.getBackground().setLevel(level);
            if (row.getForeground() != null) row.getForeground().setLevel(level);
            if (row instanceof RadioGroup) place((RadioGroup) row);
        }
    }

    /** A row: its name, one muted line or null, and its control or null. */
    public View row(ViewGroup group, CharSequence name, CharSequence line, View control) {
        ViewGroup row = (ViewGroup) inflater.inflate(R.layout.settings_preference, group, false);
        row.setDescendantFocusability(ViewGroup.FOCUS_AFTER_DESCENDANTS);
        ((TextView) row.findViewById(android.R.id.title)).setText(name);
        TextView summary = row.findViewById(android.R.id.summary);
        summary.setText(line);
        summary.setVisibility(line == null || line.length() == 0 ? View.GONE : View.VISIBLE);
        ViewGroup frame = row.findViewById(android.R.id.widget_frame);
        if (control == null) frame.setVisibility(View.GONE);
        else frame.addView(control);
        // Buttons in it take the focus themselves, and their ring stands outside them.
        if (control instanceof ViewGroup) {
            for (ViewGroup around : new ViewGroup[] {(ViewGroup) control, frame, row}) {
                around.setClipChildren(false);
                around.setClipToPadding(false);
            }
        }
        group.addView(row);
        return row;
    }

    /** A row that is pressed as a whole. */
    public View action(ViewGroup group, CharSequence name, CharSequence line, View control, Runnable action) {
        View row = row(group, name, line, control);
        ((ViewGroup) row).setDescendantFocusability(ViewGroup.FOCUS_BLOCK_DESCENDANTS);
        press(row, action);
        return row;
    }

    /** A row whose value stands on its control and which opens its choice. */
    public View choice(ViewGroup group, CharSequence name, CharSequence value, Runnable action) {
        View row = inflater.inflate(R.layout.settings_preference_value, group, false);
        ((TextView) row.findViewById(android.R.id.title)).setText(name);
        group.addView(row);
        ((TextView) row.findViewById(android.R.id.summary)).setText(value);
        press(row, action);
        return row;
    }

    private void press(View row, Runnable action) {
        row.setFocusable(true);
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) row.setDefaultFocusHighlightEnabled(false);
        row.setBackground(context.getDrawable(R.drawable.settings_row_touch));
        row.setForeground(context.getDrawable(R.drawable.settings_row_focused));
        row.setOnClickListener(view -> action.run());
        // A screen reader reads the row's words as one button.
        ViewCompat.setAccessibilityDelegate(row, new androidx.core.view.AccessibilityDelegateCompat() {
            @Override
            public void onInitializeAccessibilityNodeInfo(View host, androidx.core.view.accessibility.AccessibilityNodeInfoCompat info) {
                super.onInitializeAccessibilityNodeInfo(host, info);
                info.setClassName(android.widget.Button.class.getName());
            }
        });
    }

    /** A row that cannot be used now fades with everything in it, as a preference's does. */
    public static void enable(View row, boolean enabled) {
        row.setEnabled(enabled);
        if (!(row instanceof ViewGroup)) return;
        for (int i = 0; i < ((ViewGroup) row).getChildCount(); i++) enable(((ViewGroup) row).getChildAt(i), enabled);
    }

    /** A row with a switch, pressed as a whole; a screen reader hears one switch and its state. */
    public View toggle(ViewGroup group, CharSequence name, CharSequence line, boolean on, java.util.function.Consumer<Boolean> changed) {
        View control = inflater.inflate(R.layout.settings_switch, group, false);
        CompoundButton button = control.findViewById(R.id.preference_switch);
        button.setChecked(on);
        View row = action(group, name, line, control, () -> {
            button.toggle();
            changed.accept(button.isChecked());
        });
        ViewCompat.setAccessibilityDelegate(row, new androidx.core.view.AccessibilityDelegateCompat() {
            @Override
            public void onInitializeAccessibilityNodeInfo(View host, androidx.core.view.accessibility.AccessibilityNodeInfoCompat info) {
                super.onInitializeAccessibilityNodeInfo(host, info);
                info.setClassName(android.widget.Switch.class.getName());
                info.setCheckable(true);
                info.setChecked(button.isChecked());
            }
        });
        return row;
    }

    /** The chevron at the end of a row that leads further. */
    public View open(ViewGroup group) {
        return inflater.inflate(R.layout.settings_open, group, false);
    }

    /** A paragraph on the canvas. */
    public TextView text(CharSequence words) {
        TextView view = new TextView(context);
        view.setTextAppearance(context, R.style.TextAppearance_Nightjar_Supporting);
        view.setTextColor(color(com.google.android.material.R.attr.colorOnSurfaceVariant));
        view.setText(words);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        params.topMargin = content.getChildCount() == 0 ? px(R.dimen.space_xs) : px(R.dimen.space_m);
        content.addView(view, params);
        return view;
    }

    /**
     * One choice of several, on one surface: a radio button on every line, so a screen reader counts them and a remote walks them.
     * {@link #radio} fills it.
     */
    public RadioGroup radios(CharSequence title) {
        RowGroup group = group(title);
        RadioGroup radios = new RadioGroup(context);
        radios.setClipChildren(false);
        radios.setShowDividers(LinearLayout.SHOW_DIVIDER_MIDDLE);
        radios.setDividerDrawable(context.getDrawable(R.drawable.settings_row_line));
        group.addView(radios, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return radios;
    }

    public RadioButton radio(RadioGroup radios, CharSequence name, boolean checked) {
        RadioButton radio = (RadioButton) inflater.inflate(R.layout.settings_radio, radios, false);
        radio.setId(View.generateViewId());
        radio.setText(name);
        // A button's own mark stands on the row's edge whatever its padding: as the text's icon it stands on every row's inset.
        android.graphics.drawable.Drawable mark = CompoundButtonCompat.getButtonDrawable(radio);
        if (mark != null) {
            android.content.res.ColorStateList tint = CompoundButtonCompat.getButtonTintList(radio);
            radio.setButtonDrawable(null);
            radio.setCompoundDrawablesRelativeWithIntrinsicBounds(mark, null, null, null);
            if (tint != null) TextViewCompat.setCompoundDrawableTintList(radio, tint);
        }
        radios.addView(radio);
        if (checked) radios.check(radio.getId());
        return radio;
    }

    /**
     * Down from the last row over the buttons goes to the first of them. On its own it went to the one under the row's middle, past
     * the page's main button. A button that cannot be used takes no focus, so it is not named.
     */
    public static void downTo(View row, View button) {
        if (!button.isEnabled()) return;
        if (button.getId() == View.NO_ID) button.setId(View.generateViewId());
        row.setNextFocusDownId(button.getId());
    }

    /** Buttons beside each other, on a new line where they do not fit. */
    public WrapRow buttons() {
        WrapRow row = new WrapRow(context);
        row.setClipChildren(false);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        params.topMargin = px(R.dimen.space_l);
        content.addView(row, params);
        return row;
    }

    /** A button in a row of them; the page's main one is ruby. */
    public GlassButton button(ViewGroup row, @StringRes int label, boolean main, Runnable action) {
        GlassButton button = (GlassButton) inflater.inflate(main ? R.layout.settings_button_main : R.layout.settings_button, row, false);
        button.setText(label);
        button.setOnClickListener(view -> action.run());
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        params.setMarginStart(row.getChildCount() == 0 ? 0 : px(R.dimen.space_s));
        row.addView(button, params);
        return button;
    }
}
