package com.limelight.preferences;

import android.content.Context;
import android.preference.SwitchPreference;
import android.text.TextUtils;
import android.util.AttributeSet;
import android.view.View;
import android.widget.ImageButton;
import android.widget.TextView;

import com.google.android.material.materialswitch.MaterialSwitch;
import com.limelight.ui.Haptics;
import com.limelight.ui.NavigationDialogBuilder;
import com.limelight.R;
import com.limelight.utils.UiHelper;

import java.lang.ref.WeakReference;

/**
 * A settings switch: its name, one muted line and the switch. The line is android:summary, or else the first sentence of the
 * android:dialogMessage explanation, so a list explains itself without buttons beside every switch. All of the explanation opens
 * from the row: a long press, Right or F1, and a screen reader's action. A button for it stands beside a switch whose explanation
 * says more than the line, and beside one that cannot be used, since the explanation says why and a disabled row takes no long press.
 */
public class MaterialSwitchPreference extends SwitchPreference {
    private static final String ANDROID_SCHEMA_URL = "http://schemas.android.com/apk/res/android";
    // Material's disabled content opacity, as in color/text_on_surface.xml
    private static final float DISABLED_ALPHA = 0.38f;
    private final CharSequence explanation;
    // The row on screen, for a tap's touch feedback; held weakly since the list recycles its rows.
    private WeakReference<View> row = new WeakReference<>(null);

    public MaterialSwitchPreference(Context context, AttributeSet attrs) {
        super(context, attrs);
        int message = attrs == null ? 0 : attrs.getAttributeResourceValue(ANDROID_SCHEMA_URL, "dialogMessage", 0);
        explanation = message == 0 ? null : context.getText(message);
        setWidgetLayoutResource(R.layout.settings_switch);
    }

    /**
     * android:summaryOn and android:summaryOff count as the summary, not only in the bound row: search results and
     * the row's value line both read getSummary(), which the framework leaves at android:summary.
     */
    @Override
    public CharSequence getSummary() {
        CharSequence state = isChecked() ? getSummaryOn() : getSummaryOff();
        return TextUtils.isEmpty(state) ? super.getSummary() : state;
    }

    public CharSequence getExplanation() {
        return explanation;
    }

    /** A tap flips the switch; the row answers with the on or off feedback once the change is accepted. */
    @Override
    protected void onClick() {
        boolean before = isChecked();
        super.onClick();
        View view = row.get();
        if (view != null && isChecked() != before) Haptics.toggle(view, isChecked());
    }

    /** A switch with a preview card shows the picture of its state under its title (SettingsPreviews). */
    @Override
    public View getView(View convertView, android.view.ViewGroup parent) {
        View view = super.getView(convertView, parent);
        SettingsPreviews.bind(this, view, parent);
        return view;
    }

    @Override
    protected void onBindView(View view) {
        super.onBindView(view);
        row = new WeakReference<>(view);
        MaterialSwitch toggle = view.findViewById(R.id.preference_switch);
        toggle.setChecked(isChecked());
        Runnable showExplanation = explanation == null ? null : () -> UiHelper.showDialog(getContext(),
                new NavigationDialogBuilder(getContext()).setTitle(getTitle()).setMessage(explanation)
                        .setPositiveButton(android.R.string.ok, null).create());
        TextView line = view.findViewById(android.R.id.summary);
        if (line != null && explanation != null && TextUtils.isEmpty(getSummary())) {
            line.setText(HelpLine.of(getContext(), explanation));
            line.setVisibility(View.VISIBLE);
        }
        ImageButton info = view.findViewById(R.id.preference_info);
        boolean more = explanation != null && (line == null || HelpLine.leavesOut(line.getText(), explanation));
        info.setVisibility(more || (explanation != null && !isEnabled()) ? View.VISIBLE : View.GONE);
        info.setContentDescription(getContext().getString(R.string.setting_help, getTitle()));
        info.setOnClickListener(showExplanation == null ? null : v -> showExplanation.run());
        // The explanation also says why a switch is unavailable, so it still opens on a disabled row,
        // where the button dims to Material's disabled emphasis like the rest of the row.
        info.setEnabled(showExplanation != null);
        info.setAlpha(isEnabled() ? 1f : DISABLED_ALPHA);
        view.setTag(R.id.preference_help, showExplanation);
        androidx.core.view.ViewCompat.setAccessibilityDelegate(view, new androidx.core.view.AccessibilityDelegateCompat() {
            @Override
            public void onInitializeAccessibilityNodeInfo(View host,
                    androidx.core.view.accessibility.AccessibilityNodeInfoCompat info) {
                super.onInitializeAccessibilityNodeInfo(host, info);
                info.setClassName(android.widget.Switch.class.getName());
                info.setCheckable(true);
                info.setChecked(isChecked());
                if (showExplanation != null) {
                    info.addAction(new androidx.core.view.accessibility.AccessibilityNodeInfoCompat.AccessibilityActionCompat(
                            R.id.preference_help, getContext().getString(R.string.setting_help, getTitle())));
                }
            }

            @Override public boolean performAccessibilityAction(View host, int action, android.os.Bundle args) {
                if (action == R.id.preference_help && showExplanation != null) {
                    showExplanation.run();
                    return true;
                }
                return super.performAccessibilityAction(host, action, args);
            }
        });
    }
}
