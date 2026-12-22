package com.limelight.ui;

import android.content.Context;
import android.util.AttributeSet;
import android.view.accessibility.AccessibilityNodeInfo;

import com.google.android.material.button.MaterialButton;

import java.util.function.BooleanSupplier;

/**
 * A button that can tell a screen reader whether it is on. A Material button on a background of the app's own says it cannot be
 * checked, and says so after any accessibility delegate had its turn.
 */
public final class ChoiceButton extends MaterialButton {
    private BooleanSupplier on;

    public ChoiceButton(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    ChoiceButton(Context context, AttributeSet attrs, int style) {
        super(context, attrs, style);
    }

    /** From now on it says whether it is on, as {@code on} answers at that moment. */
    public void announceChecked(BooleanSupplier on) {
        this.on = on;
    }

    @Override
    public void onInitializeAccessibilityNodeInfo(AccessibilityNodeInfo info) {
        super.onInitializeAccessibilityNodeInfo(info);
        if (on == null) return;
        info.setCheckable(true);
        info.setChecked(on.getAsBoolean());
        info.setSelected(on.getAsBoolean());
    }
}
