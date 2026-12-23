package com.limelight.ui;

import android.app.Activity;
import android.content.Intent;
import android.content.res.Configuration;
import android.text.TextUtils;
import android.util.DisplayMetrics;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import androidx.annotation.StringRes;
import androidx.appcompat.app.AlertDialog;
import androidx.core.view.ViewCompat;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;
import com.limelight.preferences.AddComputerManually;

/**
 * Pairing: the PIN in large tabular digits, the PC it is for, where to enter it, and the wait beside Cancel. On a phone held
 * upright the panel stands at the foot of the screen, everywhere else in the middle, over the dimmed page.
 */
public final class PairingCinemaSheet {
    /** The panel's width away from an upright phone, and in a window too short for its PIN to stand under the PC's name. */
    private static final int WIDTH_DP = 440;
    private static final int WIDTH_SHORT_DP = 600;

    private PairingCinemaSheet() {
    }

    /** Whether the panel stands at the foot of the window: only on a phone held upright. */
    static boolean atFoot(GlassForm form, boolean upright) {
        return form == GlassForm.PHONE && upright;
    }

    /** A window too short to stack the PC, its PIN and where to enter it: they share a row there. */
    static boolean isShort(Configuration config) {
        return config.screenWidthDp >= 520 && config.screenHeightDp < 420;
    }

    /** The PIN as a screen reader says it: digit by digit, not as one number. */
    static String spoken(CharSequence pin) {
        StringBuilder out = new StringBuilder(pin.length() * 2);
        for (int i = 0; i < pin.length(); i++) {
            if (i > 0) out.append(' ');
            out.append(pin.charAt(i));
        }
        return out.toString();
    }

    /**
     * Only a manually entered PIN reaches this view. A link or one-time PIN needs no action at the PC.
     */
    public static AlertDialog show(Activity activity, CharSequence pcName, String pin, @StringRes int guide,
                                   String deviceName, Runnable onCancel) {
        NavigationDialogBuilder builder = new NavigationDialogBuilder(activity);
        View panel = LayoutInflater.from(builder.getContext()).inflate(R.layout.dialog_pairing_cinema, null);
        ScrollView body = panel.findViewById(R.id.pairing_cinema_body);
        // A ScrollView makes itself focusable, whatever the layout says: Up from Cancel is not to end on the words (nightjar#448).
        body.setFocusable(false);
        TextView name = panel.findViewById(R.id.pairing_cinema_pc);
        PinSlots digits = panel.findViewById(R.id.pairing_cinema_pin);
        name.setText(pcName);
        name.setVisibility(TextUtils.isEmpty(pcName) ? View.GONE : View.VISIBLE);
        if (pin != null) {
            digits.setReading(activity.getResources().getDimension(R.dimen.pair_pin_text));
            digits.setRange(pin.length(), pin.length());
            digits.show(pin);
            digits.setContentDescription(spoken(pin));
            LinearLayout header = panel.findViewById(R.id.pairing_cinema_header);
            fitHeader(activity, header);
            body.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> {
                if (r - l != or - ol || b - t != ob - ot) fitHeader(activity, header);
            });
            ((TextView) panel.findViewById(R.id.pairing_cinema_where)).setText(guide);
            ((TextView) panel.findViewById(R.id.pairing_cinema_enter)).setText(deviceName == null
                    ? activity.getString(R.string.pair_guide_enter)
                    : activity.getString(R.string.pair_guide_enter_named, deviceName));
        } else {
            digits.setVisibility(View.GONE);
            panel.findViewById(R.id.pairing_cinema_steps).setVisibility(View.GONE);
        }
        if (!Motion.canAnimate(activity)) {
            panel.findViewById(R.id.pairing_cinema_spinner).setVisibility(View.GONE);
            body.setSmoothScrollingEnabled(false);
        }
        // A D-pad can read overflowing instructions at large font sizes while Cancel keeps focus.
        builder.setOnKeyListener((dialog, key, event) -> {
            if (event.getAction() != KeyEvent.ACTION_DOWN || !event.hasNoModifiers()) return false;
            if (key == KeyEvent.KEYCODE_DPAD_DOWN) return body.arrowScroll(View.FOCUS_DOWN);
            if (key == KeyEvent.KEYCODE_DPAD_UP) return body.arrowScroll(View.FOCUS_UP);
            return false;
        });
        builder.setView(panel).setOnCancelListener(d -> onCancel.run());
        AlertDialog dialog = placed(activity, builder);
        ViewCompat.setAccessibilityPaneTitle(panel, activity.getString(R.string.pair_pairing_title));
        // Dismiss immediately, before any already queued network callback can overtake this click.
        panel.findViewById(R.id.pairing_cinema_cancel).setOnClickListener(v -> dialog.cancel());
        View scan = panel.findViewById(R.id.pairing_cinema_scan);
        if (pin != null && GlassForm.of(activity) == GlassForm.PHONE
                && com.limelight.preferences.QrScanActivity.hasCamera(activity)) {
            scan.setVisibility(View.VISIBLE);
            scan.setOnClickListener(v -> {
                // The code from the PC's console pairs on its own, so this PIN is given up first.
                dialog.cancel();
                activity.startActivity(new Intent(activity, AddComputerManually.class).putExtra(AddComputerManually.EXTRA_SCAN, true));
            });
        }
        dialog.show();
        // Android 7.1 has no focusedByDefault. A remote still starts on Cancel.
        View cancel = panel.findViewById(R.id.pairing_cinema_cancel);
        if (!cancel.isInTouchMode()) cancel.requestFocus();
        FocusRing.letOut(cancel, dialog.getWindow() == null ? null : dialog.getWindow().getDecorView());
        return dialog;
    }

    /** In a short window, keep both directions above Cancel by putting the PC beside its PIN. */
    private static void fitHeader(Activity activity, LinearLayout header) {
        boolean across = isShort(activity.getResources().getConfiguration());
        int orientation = across ? LinearLayout.HORIZONTAL : LinearLayout.VERTICAL;
        if (header.getOrientation() == orientation) return;
        int gap = header.getResources().getDimensionPixelSize(R.dimen.space_l);
        View host = header.findViewById(R.id.pairing_cinema_host);
        View pin = header.findViewById(R.id.pairing_cinema_pin);
        LinearLayout.LayoutParams name = (LinearLayout.LayoutParams) host.getLayoutParams();
        LinearLayout.LayoutParams cells = (LinearLayout.LayoutParams) pin.getLayoutParams();
        name.width = cells.width = across ? 0 : ViewGroup.LayoutParams.MATCH_PARENT;
        name.weight = across ? 1f : 0f;
        cells.weight = across ? 1.3f : 0f;
        cells.topMargin = across ? 0 : gap;
        cells.setMarginStart(across ? gap : 0);
        header.setOrientation(orientation);
    }

    /**
     * Shows why a pairing failed, where its PIN stood: the reason in the danger colour, and Try again when {@code retry} can
     * be run.
     */
    public static AlertDialog showFailure(Activity activity, CharSequence title, CharSequence message, Runnable retry) {
        NavigationDialogBuilder builder = new NavigationDialogBuilder(activity);
        builder.setTitle(title).setMessage(message);
        if (retry == null) {
            builder.setPositiveButton(android.R.string.ok, null);
        } else {
            builder.setNegativeButton(android.R.string.cancel, null)
                    .setPositiveButton(R.string.pair_try_again, (d, which) -> {
                        d.dismiss();
                        retry.run();
                    });
        }
        AlertDialog dialog = placed(activity, builder);
        dialog.show();
        TextView reason = dialog.findViewById(android.R.id.message);
        if (reason != null) reason.setTextColor(MaterialColors.getColor(reason, androidx.appcompat.R.attr.colorError));
        return dialog;
    }

    private static AlertDialog placed(Activity activity, NavigationDialogBuilder builder) {
        int margin = activity.getResources().getDimensionPixelSize(R.dimen.pair_panel_margin);
        builder.setBackgroundInsetStart(margin).setBackgroundInsetEnd(margin)
                .setBackgroundInsetTop(margin).setBackgroundInsetBottom(margin);
        AlertDialog dialog = builder.create();
        Window window = dialog.getWindow();
        if (window != null) {
            position(activity, window, margin);
            // PcView keeps its current pairing through a rotation or an unfold.
            window.getDecorView().addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> {
                if (r - l != or - ol || b - t != ob - ot) position(activity, window, margin);
            });
        }
        return dialog;
    }

    private static void position(Activity activity, Window window, int margin) {
        Configuration config = activity.getResources().getConfiguration();
        boolean foot = atFoot(GlassForm.of(activity), config.orientation == Configuration.ORIENTATION_PORTRAIT);
        DisplayMetrics metrics = activity.getResources().getDisplayMetrics();
        // The window holds the panel and the margin around it; larger text gets the width it needs up to the screen's.
        float wanted = (isShort(config) ? WIDTH_SHORT_DP : WIDTH_DP * Math.min(1.5f, Math.max(1f, config.fontScale))) * metrics.density;
        int width = foot ? ViewGroup.LayoutParams.MATCH_PARENT : Math.min(metrics.widthPixels, Math.round(wanted) + 2 * margin);
        int gravity = foot ? Gravity.BOTTOM : Gravity.CENTER;
        if (window.getAttributes().gravity != gravity) window.setGravity(gravity);
        if (window.getAttributes().width != width) window.setLayout(width, ViewGroup.LayoutParams.WRAP_CONTENT);
    }
}
