/**
 * A scoped stream setting: its value stands on the row's control. Each row keeps its full source for accessibility. On screen, only
 * exceptions to main settings need a label, on the muted line: an intervening profile or PC, or a local choice.
 */
package com.limelight.preferences;

import android.graphics.Typeface;
import android.preference.Preference;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.TextUtils;
import android.text.style.StyleSpan;
import android.view.View;
import android.widget.TextView;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

final class HostStreamRow extends Preference {
    private final HostStreamSettings screen;
    private final CharSequence section;
    private CharSequence note;
    private String value;
    private String origin;
    private boolean custom;
    private boolean fromMain;

    HostStreamRow(HostStreamSettings screen, CharSequence section) {
        super(screen);
        this.screen = screen;
        this.section = section;
        setLayoutResource(R.layout.settings_preference);
        setPersistent(false);
    }

    void setValue(HostStreamProfile.Field field, String value, CharSequence note) {
        setValue(screen.overrides.has(field), screen.below.source(field), value, note);
    }

    void setValue(boolean own, StreamLayers.Source source, String value, CharSequence note) {
        setLayoutResource(R.layout.settings_preference_value);
        this.value = value;
        this.note = note;
        custom = own;
        fromMain = !own && source == StreamLayers.Source.MAIN;
        origin = fromMain ? screen.getString(R.string.settings_from_main)
                : StreamLayersText.source(screen, screen.below, source);
        String full = own ? value : screen.getString(R.string.layers_value_from, value, origin);
        setSummary(note == null ? full : full + "\n" + note);
    }

    /** A row that is not one of the layers' values: a choice and what it means. */
    void setChoice(String value, CharSequence note) {
        setLayoutResource(R.layout.settings_preference_value);
        this.value = value;
        this.note = note;
        custom = false;
        fromMain = true;
        setSummary(note == null ? value : value + "\n" + note);
    }

    boolean followsMain() {
        return fromMain;
    }

    /** What the row says under its name: whose value it is when it is not the main settings', then the note. */
    private CharSequence line() {
        SpannableStringBuilder line = new SpannableStringBuilder();
        if (custom) {
            // An explicit choice is still custom when it happens to equal the inherited value.
            line.append(screen.getString(R.string.settings_custom), new StyleSpan(Typeface.BOLD), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        } else if (!fromMain) {
            line.append(origin);
        }
        if (!TextUtils.isEmpty(note)) {
            if (line.length() > 0) line.append('\n');
            line.append(note);
        }
        return line;
    }

    @Override
    protected void onBindView(View view) {
        super.onBindView(view);
        CharSequence spoken = getSummary();
        // A row that cannot be changed often says how to change that. It fades its value, and its words stay legible.
        int secondary = MaterialColors.getColor(view, com.google.android.material.R.attr.colorOnSurfaceVariant);
        TextView title = view.findViewById(android.R.id.title);
        title.setTextColor(isEnabled() ? MaterialColors.getColor(view, com.google.android.material.R.attr.colorOnSurface) : secondary);
        TextView under = view.findViewById(R.id.settings_note);
        if (under == null) {
            ((TextView) view.findViewById(android.R.id.summary)).setTextColor(secondary);
        } else {
            CharSequence line = line();
            ((TextView) view.findViewById(android.R.id.summary)).setText(value);
            under.setText(line);
            under.setTextColor(secondary);
            under.setVisibility(line.length() == 0 ? View.GONE : View.VISIBLE);
            if (custom) spoken = value + ", " + line;
        }
        view.setContentDescription(section + ", " + getTitle() + (spoken == null ? "" : ", " + spoken));
    }
}
