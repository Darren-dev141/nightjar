package com.limelight.preferences;

import android.content.Context;
import android.util.AttributeSet;
import android.view.View;
import android.view.ViewParent;
import android.widget.TextView;

import com.limelight.R;

/** The value on a row's control. It is given the row's whole summary and passes what follows the value on to the row's muted line. */
public class SettingValueView extends ExpandingSummaryView {
    public SettingValueView(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    @Override
    public void setText(CharSequence text, BufferType type) {
        super.setText(SettingNote.value(text), type);
        TextView note = note();
        if (note == null) return;
        CharSequence rest = SettingNote.after(text);
        note.setText(rest);
        note.setVisibility(rest == null ? GONE : VISIBLE);
    }

    private TextView note() {
        for (ViewParent at = getParent(); at instanceof View; at = at.getParent()) {
            if (at instanceof SettingRowLayout) return ((View) at).findViewById(R.id.settings_note);
        }
        return null;
    }
}
