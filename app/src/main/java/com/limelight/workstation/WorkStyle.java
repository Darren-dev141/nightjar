/** Shared styling helpers for Nightjar's Work destination views. */
package com.limelight.workstation;

import android.app.Activity;
import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.view.Gravity;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.HorizontalScrollView;
import android.widget.ImageButton;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.core.content.ContextCompat;
import androidx.core.view.ViewCompat;

import com.google.android.material.button.MaterialButton;
import com.google.android.material.color.MaterialColors;
import com.limelight.R;
import com.limelight.ui.ActionSheet;
import com.limelight.ui.AppTheme;
import com.limelight.ui.GlassButton;
import com.limelight.ui.GlassForm;
import com.limelight.ui.RowGroup;
import com.limelight.ui.WrapRow;

import java.util.ArrayList;
import java.util.function.Consumer;

/**
 * What every Work view is made of: the app's own buttons, rows in groups, segments and the More sheet. The page has no boxes in
 * boxes; ruby is only for what continues the work.
 */
final class WorkStyle {
    // Zero-blur opaque autonomous-agent tokens (Obsidian Ruby: teal active, amber paused; never Ruby Play #CE1E49).
    static final int AGENT_ACTIVE_BORDER = 0xFF14B8A6;
    static final int AGENT_ACTIVE_FILL = 0xFF0A2422;
    static final int AGENT_ACTIVE_RIM = 0xFF0F766E;
    static final int AGENT_ACTIVE_INK = 0xFF99F6E4;

    static final int AGENT_PAUSED_BORDER = 0xFFF59E0B;
    static final int AGENT_PAUSED_FILL = 0xFF2D1E06;
    static final int AGENT_PAUSED_RIM = 0xFFB45309;
    static final int AGENT_PAUSED_INK = 0xFFFDE68A;

    private WorkStyle() {
    }

    static int dp(Context context, int value) {
        return Math.round(value * context.getResources().getDisplayMetrics().density);
    }

    static int color(Context context, int attr, int fallback) {
        try {
            return MaterialColors.getColor(context, attr, fallback);
        } catch (RuntimeException ignored) {
            return fallback;
        }
    }

    static int surface(Context context) {
        return color(context, com.google.android.material.R.attr.colorSurface, 0xFF12151C);
    }

    static int onSurface(Context context) {
        return color(context, com.google.android.material.R.attr.colorOnSurface, 0xFFF2F4F8);
    }

    static int onSurfaceVariant(Context context) {
        return color(context, com.google.android.material.R.attr.colorOnSurfaceVariant, 0xFFBEC4CF);
    }

    /** What went wrong is in the error ink, never in ruby: ruby is for what to press. */
    static int error(Context context) {
        return color(context, androidx.appcompat.R.attr.colorError, 0xFFFF8A80);
    }

    static int separator(Context context) {
        if (AppTheme.isHighContrast(context)) {
            return ContextCompat.getColor(context, R.color.nj_hc_color_rim);
        }
        return color(context, R.attr.glassSeparator, 0xFF3A404C);
    }

    /** Text-safe accent ink meeting WCAG 4.5:1 (>= 7:1 in High Contrast) over Work surfaces. */
    static int accentInk(Context context) {
        if (AppTheme.isHighContrast(context)) {
            return ContextCompat.getColor(context, R.color.nj_hc_color_moon);
        }
        return ContextCompat.getColor(context,
                AppTheme.look(context) == AppTheme.Look.DAY
                        ? R.color.nj_day_color_moon_ink : R.color.nj_color_moon_ink);
    }

    static int agentBorder(Context context, boolean paused) {
        if (AppTheme.isHighContrast(context)) {
            return Color.WHITE;
        }
        return paused ? AGENT_PAUSED_BORDER : AGENT_ACTIVE_BORDER;
    }

    static int agentFill(Context context, boolean paused) {
        if (AppTheme.isHighContrast(context)) {
            return Color.BLACK;
        }
        return paused ? AGENT_PAUSED_FILL : AGENT_ACTIVE_FILL;
    }

    static int agentRim(Context context, boolean paused) {
        if (AppTheme.isHighContrast(context)) {
            return ContextCompat.getColor(context, R.color.nj_hc_color_rim);
        }
        return paused ? AGENT_PAUSED_RIM : AGENT_ACTIVE_RIM;
    }

    static int agentInk(Context context, boolean paused) {
        if (AppTheme.isHighContrast(context)) {
            return Color.WHITE;
        }
        return paused ? AGENT_PAUSED_INK : AGENT_ACTIVE_INK;
    }

    static GradientDrawable rounded(Context context, int fill, int stroke, int radiusDp, int strokeDp) {
        GradientDrawable drawable = new GradientDrawable();
        drawable.setShape(GradientDrawable.RECTANGLE);
        drawable.setColor(fill);
        drawable.setCornerRadius(dp(context, radiusDp));
        if (strokeDp > 0) {
            drawable.setStroke(Math.max(1, dp(context, strokeDp)), stroke);
        }
        return drawable;
    }

    /** A surface for rows that belong together: hairlines between them, no box around each. */
    static RowGroup group(Context context) {
        RowGroup group = new RowGroup(context);
        group.setSaveEnabled(false);
        group.setSaveFromParentEnabled(false);
        return group;
    }

    /** A column with no look of its own that lets its controls' focus rings out. */
    static LinearLayout column(Context context) {
        LinearLayout column = new LinearLayout(context);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setClipChildren(false);
        column.setClipToPadding(false);
        column.setSaveEnabled(false);
        column.setSaveFromParentEnabled(false);
        return column;
    }

    /** A column that stands in a group like a row, for what is more than words and controls. */
    static LinearLayout block(Context context) {
        LinearLayout block = column(context);
        int side = context.getResources().getDimensionPixelSize(R.dimen.row_padding);
        int edge = context.getResources().getDimensionPixelSize(R.dimen.nj_space_l);
        block.setPaddingRelative(side, edge, side, edge);
        return block;
    }

    static TextView text(Context context, CharSequence value) {
        return styled(context, value, R.style.TextAppearance_Nightjar_Body, onSurface(context));
    }

    /** A few words on a surface of their own, where the workstation's picture would be. */
    static TextView note(Context context) {
        TextView note = text(context, null);
        note.setGravity(Gravity.CENTER);
        note.setBackground(rounded(context, surface(context), 0, 12, 0));
        int side = context.getResources().getDimensionPixelSize(R.dimen.row_padding);
        int edge = context.getResources().getDimensionPixelSize(R.dimen.nj_space_m);
        note.setPaddingRelative(side, edge, side, edge);
        return note;
    }

    static TextView supporting(Context context, CharSequence value) {
        return styled(context, value, R.style.TextAppearance_Nightjar_Supporting, onSurfaceVariant(context));
    }

    static TextView sectionTitle(Context context, CharSequence value) {
        TextView view = styled(context, value, R.style.TextAppearance_Nightjar_Title, onSurface(context));
        ViewCompat.setAccessibilityHeading(view, true);
        return view;
    }

    private static TextView styled(Context context, CharSequence value, int appearance, int ink) {
        TextView view = new TextView(context);
        view.setTextAppearance(context, appearance);
        view.setText(value);
        view.setTextColor(ink);
        view.setFocusable(false);
        view.setSaveEnabled(false);
        return view;
    }

    /** A button in the design's quiet fill, or in ruby when it is what the view is for. */
    static MaterialButton button(Context context, CharSequence label, boolean primary) {
        return inflate(context, primary ? R.layout.work_button_primary : R.layout.work_button, label);
    }

    /** Words alone: Refresh beside a section's name, and other actions that must not call. */
    static MaterialButton link(Context context, CharSequence label) {
        MaterialButton button = inflate(context, R.layout.work_button_link, label);
        // Its words end where the rows under it do.
        int inset = context.getResources().getDimensionPixelSize(R.dimen.nj_space_m);
        button.setPaddingRelative(inset, button.getPaddingTop(), inset, button.getPaddingBottom());
        return button;
    }

    /** A button that ends or removes something. */
    static MaterialButton danger(Context context, CharSequence label) {
        MaterialButton button = button(context, label, false);
        ((GlassButton) button).setDanger();
        return button;
    }

    /** One of several sections or choices; {@link View#setSelected} marks the one that is on. */
    static MaterialButton segment(Context context, CharSequence label) {
        return inflate(context, R.layout.work_segment, label);
    }

    /** Two choices in one track. */
    static MaterialButton trackSegment(Context context, CharSequence label) {
        return inflate(context, R.layout.work_track_segment, label);
    }

    static LinearLayout track(Context context, View... segments) {
        LinearLayout track = row(context);
        track.setBackgroundResource(R.drawable.work_track);
        for (View segment : segments) track.addView(segment);
        return track;
    }

    private static MaterialButton inflate(Context context, int layout, CharSequence label) {
        MaterialButton button = (MaterialButton) LayoutInflater.from(context).inflate(layout, null);
        button.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        button.setText(label);
        button.setFocusableInTouchMode(false);
        button.setSaveEnabled(false);
        button.setSaveFromParentEnabled(false);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) button.setDefaultFocusHighlightEnabled(false);
        return button;
    }

    /** More at a row's end: {@code fill} puts the row's other actions in the sheet it opens. */
    static ImageButton more(Context context, CharSequence name, Consumer<ActionSheet> fill) {
        ImageButton more = (ImageButton) LayoutInflater.from(context).inflate(R.layout.work_more, null);
        int touch = context.getResources().getDimensionPixelSize(R.dimen.touch_target);
        more.setLayoutParams(new LinearLayout.LayoutParams(touch, touch));
        more.setContentDescription(context.getString(R.string.library_more_for, name));
        more.setFocusableInTouchMode(false);
        more.setSaveEnabled(false);
        more.setOnClickListener(v -> openSheet(context, name, v, fill));
        return more;
    }

    /** The app's sheet for {@code name}: at the foot of a phone, under the button everywhere else. */
    private static void openSheet(Context context, CharSequence name, View anchor, Consumer<ActionSheet> fill) {
        ActionSheet sheet = GlassForm.of(context) == GlassForm.PHONE
                ? new ActionSheet(context, name) : ActionSheet.under(context, name, anchor);
        for (Context at = context; at instanceof ContextWrapper; at = ((ContextWrapper) at).getBaseContext()) {
            if (at instanceof Activity) {
                sheet.setOwnerActivity((Activity) at);
                break;
            }
        }
        // The page it was opened on may go while it is open.
        View.OnAttachStateChangeListener gone = new View.OnAttachStateChangeListener() {
            @Override public void onViewAttachedToWindow(@NonNull View v) { }
            @Override public void onViewDetachedFromWindow(@NonNull View v) {
                sheet.dismiss();
            }
        };
        fill.accept(sheet);
        sheet.setOnClosed(() -> anchor.removeOnAttachStateChangeListener(gone));
        anchor.addOnAttachStateChangeListener(gone);
        sheet.show();
    }

    /** An action of a More sheet, which closes before it runs. */
    static MaterialButton sheetAction(ActionSheet sheet, CharSequence label, boolean removes, Runnable run) {
        MaterialButton action = removes ? sheet.addDestructiveAction(0, label) : sheet.addAction(0, label);
        action.setOnClickListener(v -> {
            sheet.dismiss();
            run.run();
        });
        return action;
    }

    /** The look of a field to type in. */
    static void field(EditText field) {
        Context context = field.getContext();
        field.setTextAppearance(context, R.style.TextAppearance_Nightjar_Body);
        field.setTextColor(onSurface(context));
        field.setHintTextColor(onSurfaceVariant(context));
        field.setBackgroundResource(R.drawable.field_control);
        int side = context.getResources().getDimensionPixelSize(R.dimen.nj_space_l);
        int edge = context.getResources().getDimensionPixelSize(R.dimen.nj_space_s);
        field.setPaddingRelative(side, edge, side, edge);
        int touch = context.getResources().getDimensionPixelSize(R.dimen.touch_target);
        field.setMinHeight(touch);
        field.setMinimumHeight(touch);
        field.setMinimumWidth(touch);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) field.setDefaultFocusHighlightEnabled(false);
    }

    /** Marks a control that acts on one thing for good (ends a program, takes a file): {@link #keepFocus} never puts the focus on another one's. */
    static <V extends View> V actsOn(V control, String thing) {
        control.setTag(R.id.focus_key, thing);
        return control;
    }

    /**
     * Rebuilds {@code list} without taking the focus off it: the control in the place of the focused one gets it, so a remote
     * goes on from where it pressed. One that {@link #actsOn} a thing keeps the focus while that thing is listed; after it, the
     * nearest control that acts on none has it, or else {@code otherwise}: a second press must not reach the next thing.
     */
    static void keepFocus(ViewGroup list, View otherwise, Runnable rebuild) {
        View focused = list.findFocus();
        int place = focused == null || focused == list ? -1 : list.getFocusables(View.FOCUS_FORWARD).indexOf(focused);
        Object thing = focused == null ? null : focused.getTag(R.id.focus_key);
        rebuild.run();
        if (place < 0) return;
        View next = null;
        int away = Integer.MAX_VALUE;
        ArrayList<View> now = list.getFocusables(View.FOCUS_FORWARD);
        for (int i = 0; i < now.size(); i++) {
            Object other = now.get(i).getTag(R.id.focus_key);
            if (other != null && other.equals(thing)) {
                next = now.get(i);
                break;
            }
            if (other == null && Math.abs(i - place) < away) {
                away = Math.abs(i - place);
                next = now.get(i);
            }
        }
        if (next == null) next = otherwise;
        if (next != null) next.requestFocus();
    }

    static void keepFocus(ViewGroup list, Runnable rebuild) {
        keepFocus(list, null, rebuild);
    }

    /** Lets a row of segments scroll sideways, with room around it for the focus ring. */
    static HorizontalScrollView strip(Context context, View row) {
        HorizontalScrollView scroll = new HorizontalScrollView(context);
        int ring = context.getResources().getDimensionPixelSize(R.dimen.work_ring_room);
        scroll.setPadding(ring, ring, ring, ring);
        scroll.setClipToPadding(false);
        scroll.setHorizontalScrollBarEnabled(false);
        scroll.setFocusable(false);
        scroll.setSaveEnabled(false);
        scroll.addView(row, new HorizontalScrollView.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        params.setMargins(-ring, -ring, -ring, -ring);
        scroll.setLayoutParams(params);
        return scroll;
    }

    static LinearLayout row(Context context) {
        LinearLayout row = new LinearLayout(context);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setClipChildren(false);
        row.setClipToPadding(false);
        row.setSaveEnabled(false);
        row.setSaveFromParentEnabled(false);
        return row;
    }

    /** Buttons beside each other that go to a new line where they don't fit. */
    static WrapRow buttons(Context context, View... buttons) {
        WrapRow row = new WrapRow(context);
        row.setClipChildren(false);
        row.setClipToPadding(false);
        row.setSaveEnabled(false);
        row.setSaveFromParentEnabled(false);
        int gap = context.getResources().getDimensionPixelSize(R.dimen.nj_space_s);
        for (View button : buttons) {
            ViewGroup.MarginLayoutParams params = new ViewGroup.MarginLayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            params.setMarginStart(gap);
            row.addView(button, params);
        }
        return row;
    }

    /** A new section: its heading stands well clear of what is above it. */
    static void addSection(LinearLayout page, View heading) {
        add(page, heading, page.getChildCount() == 0 ? 0 : R.dimen.work_section_gap);
    }

    /** Adds {@code child} over the whole width, {@code gap} (a dimension, or 0) below what is above it. */
    static void add(LinearLayout parent, View child, int gap) {
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        params.topMargin = gap == 0 ? 0 : parent.getResources().getDimensionPixelSize(gap);
        parent.addView(child, params);
    }
}
