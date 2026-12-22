/** One row of a group on the Work page: words at the start, controls at the end, or under the words where both don't fit. */
package com.limelight.workstation;

import android.annotation.SuppressLint;
import android.content.Context;
import android.view.View;
import android.view.ViewGroup;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.google.android.material.R.attr;
import com.google.android.material.color.MaterialColors;
import com.limelight.R;
import com.limelight.ui.WrapRow;

/** Its words are its name and, quieter, one line of what it is; its controls keep their width and their 48 dp. */
@SuppressLint("ViewConstructor")
final class WorkRow extends ViewGroup {
    private final LinearLayout words;
    private final WrapRow controls;
    private final TextView name;
    private final TextView detail;
    private final int gap;
    private final int least;
    private boolean stacked;
    /** How far a heading's word buttons reach past the row, so their words end where the rows below end. */
    private int bleed;

    /** A section's name with its quiet actions at the end of the same line. */
    static WorkRow heading(@NonNull Context context, @NonNull TextView title, View... actions) {
        WorkRow row = new WorkRow(context, "", null);
        row.words.removeAllViews();
        row.words.addView(title);
        row.setPadding(0, 0, 0, 0);
        row.bleed = actions.length == 0 ? 0 : row.gap;
        for (View action : actions) row.add(action);
        return row;
    }

    WorkRow(@NonNull Context context, @NonNull CharSequence title, @Nullable CharSequence fact) {
        super(context);
        setClipChildren(false);
        setClipToPadding(false);
        setSaveEnabled(false);
        setSaveFromParentEnabled(false);
        gap = getResources().getDimensionPixelSize(R.dimen.nj_space_m);
        least = Math.round(getResources().getDimension(R.dimen.work_row_words)
                * Math.max(1f, getResources().getConfiguration().fontScale));
        int side = getResources().getDimensionPixelSize(R.dimen.row_padding);
        setPaddingRelative(side, gap, side, gap);

        words = new LinearLayout(context);
        words.setOrientation(LinearLayout.VERTICAL);
        words.setSaveEnabled(false);
        words.setSaveFromParentEnabled(false);
        name = line(context, R.style.TextAppearance_Nightjar_RowName, attr.colorOnSurface);
        name.setText(title);
        name.setVisibility(title.length() == 0 ? GONE : VISIBLE);
        detail = line(context, R.style.TextAppearance_Nightjar_Supporting, attr.colorOnSurfaceVariant);
        // Figures in it change while it is read.
        detail.setFontFeatureSettings("tnum");
        setDetail(fact);
        addView(words);

        controls = new WrapRow(context);
        controls.setClipChildren(false);
        controls.setClipToPadding(false);
        controls.setSaveEnabled(false);
        controls.setSaveFromParentEnabled(false);
        addView(controls);
    }

    private TextView line(Context context, int appearance, int ink) {
        TextView view = new TextView(context);
        view.setTextAppearance(context, appearance);
        view.setTextColor(MaterialColors.getColor(this, ink));
        view.setFocusable(false);
        view.setSaveEnabled(false);
        words.addView(view, new LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT));
        return view;
    }

    TextView name() {
        return name;
    }

    TextView detail() {
        return detail;
    }

    void setDetail(@Nullable CharSequence fact) {
        detail.setText(fact);
        detail.setVisibility(fact == null || fact.length() == 0 ? GONE : VISIBLE);
    }

    /** One more quiet line under the row's words, such as why it can't be used now. */
    TextView addNote(@NonNull CharSequence note) {
        TextView view = line(getContext(), R.style.TextAppearance_Nightjar_Supporting, attr.colorOnSurfaceVariant);
        view.setText(note);
        return view;
    }

    /** Puts a control after the ones the row already has. */
    WorkRow add(@NonNull View control) {
        LayoutParams given = control.getLayoutParams();
        MarginLayoutParams params = given == null
                ? new MarginLayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT)
                : new MarginLayoutParams(given.width, given.height);
        params.setMarginStart(getResources().getDimensionPixelSize(R.dimen.nj_space_s));
        controls.addView(control, params);
        return this;
    }

    /** One more quiet action of a heading. */
    void addAction(@NonNull View action) {
        bleed = gap;
        add(action);
    }

    /** Whether any control is there and shown. */
    private boolean hasControls() {
        for (int i = 0; i < controls.getChildCount(); i++) {
            if (controls.getChildAt(i).getVisibility() != GONE) return true;
        }
        return false;
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        int sides = getPaddingLeft() + getPaddingRight();
        boolean open = MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.UNSPECIFIED;
        int room = open ? Integer.MAX_VALUE / 4 : Math.max(0, MeasureSpec.getSize(widthMeasureSpec) - sides);
        int any = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
        int most = open ? any : MeasureSpec.makeMeasureSpec(room, MeasureSpec.AT_MOST);
        words.measure(most, any);
        controls.measure(most, any);
        boolean controlled = hasControls();
        int beside = room - controls.getMeasuredWidth() - gap;
        stacked = controlled && !open && words.getMeasuredWidth() > beside && beside < least;
        if (controlled && !stacked && !open && words.getMeasuredWidth() > beside) {
            words.measure(MeasureSpec.makeMeasureSpec(beside, MeasureSpec.AT_MOST), any);
        }
        int height = !controlled ? words.getMeasuredHeight()
                : stacked ? words.getMeasuredHeight() + gap + controls.getMeasuredHeight()
                : Math.max(words.getMeasuredHeight(), controls.getMeasuredHeight());
        int touch = getResources().getDimensionPixelSize(R.dimen.touch_target);
        int width = words.getMeasuredWidth() + (controlled ? gap + controls.getMeasuredWidth() : 0) + sides;
        setMeasuredDimension(open ? width : MeasureSpec.getSize(widthMeasureSpec),
                resolveSize(Math.max(height + getPaddingTop() + getPaddingBottom(), touch), heightMeasureSpec));
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        boolean rtl = getLayoutDirection() == LAYOUT_DIRECTION_RTL;
        int width = r - l;
        int height = b - t;
        int wordsTop = stacked ? getPaddingTop() : (height - words.getMeasuredHeight()) / 2;
        place(words, rtl ? width - getPaddingRight() - words.getMeasuredWidth() : getPaddingLeft(), wordsTop);
        boolean atStart = stacked != rtl;
        place(controls, atStart ? getPaddingLeft() - bleed : width - getPaddingRight() - controls.getMeasuredWidth() + bleed,
                stacked ? wordsTop + words.getMeasuredHeight() + gap : (height - controls.getMeasuredHeight()) / 2);
    }

    private static void place(View view, int left, int top) {
        view.layout(left, top, left + view.getMeasuredWidth(), top + view.getMeasuredHeight());
    }
}
