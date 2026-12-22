package com.limelight.ui;

import android.content.Context;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.LinearLayout;

import com.google.android.material.textfield.TextInputLayout;
import com.limelight.R;

/**
 * The design's text field: the control fill, its name inside it and the app's ring while it is typed in. Material's own box has an
 * outline or an underline and no other, so its layout keeps the name, the error and the padding, and the field brings the fill.
 */
public final class FieldLook {
    private FieldLook() {
    }

    /** The place of a field or what belongs to it in a dialog's column: its whole width, with the design's gap over it. */
    public static LinearLayout.LayoutParams row(Context context) {
        LinearLayout.LayoutParams row = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        row.topMargin = context.getResources().getDimensionPixelSize(R.dimen.nj_space_s);
        return row;
    }

    /** Adds a plain field to a dialog's column: with the app's face, which a password's type takes from it, and room for its ring. */
    public static void add(LinearLayout column, EditText field) {
        field.setTypeface(AppTheme.face(field.getContext()));
        column.setClipChildren(false);
        column.setClipToPadding(false);
        column.addView(field, row(field.getContext()));
    }

    /**
     * Give the layout {@code @style/Widget.Nightjar.Field}, which leaves the box out, and its field {@code @drawable/field_control} as
     * the background, and call this once it is inflated. The fill has to be there from the start: Material puts its own box behind a
     * field that comes without one, and again whenever the field's state changes, over whatever was set since.
     */
    public static void apply(TextInputLayout layout) {
        EditText field = layout.getEditText();
        if (field == null) return;
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) field.setDefaultFocusHighlightEnabled(false);
        // The ring stands outside the field, and the layout's own padding is too small for it.
        for (android.view.ViewParent at = field.getParent(); at instanceof ViewGroup; at = at.getParent()) {
            ((ViewGroup) at).setClipChildren(false);
            ((ViewGroup) at).setClipToPadding(false);
            if (at == layout) break;
        }
        if (layout.getParent() instanceof ViewGroup) ((ViewGroup) layout.getParent()).setClipChildren(false);
    }
}
