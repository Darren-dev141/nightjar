package com.limelight.ui;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Paint;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.InsetDrawable;
import android.graphics.drawable.StateListDrawable;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.widget.CheckedTextView;
import android.widget.ImageButton;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.core.widget.TextViewCompat;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;
import com.limelight.binding.input.keyboard.PcKeyGroups;
import com.limelight.binding.input.keyboard.PcKeyboardController;
import com.limelight.binding.input.keyboard.PcKeyboardEngine;
import com.limelight.binding.input.keyboard.PcKeyboardLayout;

import java.util.Locale;
import java.util.function.Consumer;

/**
 * The full PC keyboard over the bottom of the stream: a thin header with the layout name, a button for
 * the switches that show and hide groups of keys, and a close button, then the keys. Touch, controller
 * and remote all drive the same {@link PcKeyboardController}. A controller or remote reaches the
 * header's buttons through that selection (Up from the top row), not
 * through Android's view focus, which stays on the stream so that their keys keep coming here.
 */
public final class PcKeyboardOverlay extends LinearLayout {
    private final PcKeyboardController controller;
    private final PcKeyboardView keys;
    private final GlassPanelDrawable background;
    private final TextView title, layoutName;
    private final LinearLayout names, choices;
    /** The switches, in the order of {@link PcKeyGroups.Group}. */
    private final CheckedTextView[] groupSwitches = new CheckedTextView[PcKeyGroups.Group.values().length];
    private final ImageButton keysButton, closeButton;
    private final GradientDrawable closeRing, keysRing, switchRing;
    private final int sizePercent;

    public PcKeyboardOverlay(Context context, String layoutPreference, PcKeyGroups groups, int sizePercent, int opacityPercent,
                             PcKeyboardEngine.Output output, Consumer<PcKeyGroups> saveGroups, Runnable close) {
        super(context);
        this.sizePercent = sizePercent;
        float density = context.getResources().getDisplayMetrics().density;
        setOrientation(VERTICAL);
        // The stream's see-through glass, round at the top like a sheet; no blur under it while the game plays.
        float corner = 18 * density;
        // Scale the tray backdrop softer than the keys below 100% so the two dark layers do not
        // double-composite into a near-opaque background at low opacity settings (Rubylight #145).
        background = GlassPanelDrawable.hud(context, new float[] {corner, corner, corner, corner, 0, 0, 0, 0});
        background.setFillOpacity(panelOpacity(opacityPercent));
        setBackground(background);
        // Keys must not take focus from the stream or draw the system focus ring around the panel.
        setFocusable(false);
        setClickable(true);

        PcKeyboardView[] view = new PcKeyboardView[1];
        controller = new PcKeyboardController(PcKeyboardLayout.resolve(layoutPreference, Locale.getDefault()).with(groups), output,
                new PcKeyboardController.Host() {
                    @Override public void close() { close.run(); }
                    @Override public void changed() {
                        if (view[0] != null) view[0].changed();
                        showHeader();
                    }
                    @Override public void groupsChosen(PcKeyGroups chosen) {
                        view[0].requestLayout();
                        saveGroups.accept(chosen);
                    }
                });
        keys = new PcKeyboardView(context, controller, opacityPercent);
        view[0] = keys;

        LinearLayout header = new LinearLayout(context);
        header.setOrientation(HORIZONTAL);
        header.setGravity(Gravity.CENTER_VERTICAL);
        int pad = Math.round(8 * density);
        header.setPadding(pad, 0, 0, 0);

        // The names, or in their place the switches.
        names = new LinearLayout(context);
        names.setGravity(Gravity.CENTER_VERTICAL);
        header.addView(names, new LayoutParams(0, LayoutParams.MATCH_PARENT, 1f));

        title = new TextView(context);
        title.setSingleLine();
        title.setText(R.string.pc_keyboard_title);
        title.setTextColor(androidx.core.content.ContextCompat.getColor(context, R.color.nj_color_label));
        title.setTypeface(AppTheme.boldFace(context));
        title.setTextSize(13);
        names.addView(title, new LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT));

        // Touch users switch layouts here for this stream; the setting picks the starting one.
        layoutName = new TextView(context);
        layoutName.setTextColor(androidx.core.content.ContextCompat.getColor(context, R.color.nj_color_label_secondary));
        layoutName.setTextSize(13);
        layoutName.setSingleLine();
        layoutName.setEllipsize(TextUtils.TruncateAt.END);
        layoutName.setPadding(pad * 2, pad, pad * 2, pad);
        layoutName.setGravity(Gravity.CENTER_VERTICAL);
        layoutName.setMinHeight(context.getResources().getDimensionPixelSize(R.dimen.touch_target));
        layoutName.setMinWidth(context.getResources().getDimensionPixelSize(R.dimen.touch_target));
        layoutName.setOnClickListener(v -> cycleLayout());
        layoutName.setContentDescription(context.getString(R.string.pc_keyboard_layout_title));
        names.addView(layoutName, new LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT));
        showLayoutName();

        choices = new LinearLayout(context);
        choices.setGravity(Gravity.CENTER_VERTICAL);
        choices.setVisibility(GONE);
        header.addView(choices, new LayoutParams(0, LayoutParams.MATCH_PARENT, 1f));
        // Key legends, the same in every language; a screen reader hears the setting's name.
        addSwitch(PcKeyGroups.Group.FUNCTION, "F1–F12", R.string.pc_keyboard_function_title);
        addSwitch(PcKeyGroups.Group.NUMBERS, "123", R.string.pc_keyboard_numbers_title);
        addSwitch(PcKeyGroups.Group.NAVIGATION, "←↑↓→", R.string.pc_keyboard_navigation_title);

        keysButton = headerButton(R.drawable.ic_tune, R.string.pc_keyboard_keys, controller::toggleChoosing);
        closeButton = headerButton(R.drawable.ic_close, R.string.pc_keyboard_close, close);
        int button = context.getResources().getDimensionPixelSize(R.dimen.touch_target);
        header.addView(keysButton, new LayoutParams(button, button));
        header.addView(closeButton, new LayoutParams(button, button));
        // The keys' focus ring, round around the button a controller or remote has selected.
        closeRing = ring(GradientDrawable.OVAL, density);
        keysRing = ring(GradientDrawable.OVAL, density);
        switchRing = ring(GradientDrawable.RECTANGLE, density);
        switchRing.setCornerRadius(context.getResources().getDimension(R.dimen.nj_radius_control));

        addView(header, new LayoutParams(LayoutParams.MATCH_PARENT,
                context.getResources().getDimensionPixelSize(R.dimen.touch_target)));
        addView(keys, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));
        showHeader();
    }

    /** A switch's look: 40 dp high in its 48 dp touch area, as the settings' chips are. */
    private static InsetDrawable fill(Context glass, int color, int fallback, float density) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(MaterialColors.getColor(glass, color, fallback));
        shape.setCornerRadius(glass.getResources().getDimension(R.dimen.nj_radius_control));
        int inset = Math.round(4 * density);
        return new InsetDrawable(shape, 0, inset, 0, inset);
    }

    private GradientDrawable ring(int shape, float density) {
        GradientDrawable ring = new GradientDrawable();
        ring.setShape(shape);
        // As thick as every other focus ring of the app.
        ring.setStroke(getResources().getDimensionPixelSize(AppTheme.isHighContrast(getContext())
                ? R.dimen.nj_hc_focus_ring_width : R.dimen.glass_ring_width), keys.focusRing(false));
        return ring;
    }

    private ImageButton headerButton(int icon, int name, Runnable click) {
        ImageButton button = new ImageButton(getContext());
        button.setImageResource(icon);
        button.setColorFilter(androidx.core.content.ContextCompat.getColor(getContext(), R.color.nj_color_label));
        button.setBackground(null);
        button.setContentDescription(getContext().getString(name));
        button.setFocusable(false);
        button.setOnClickListener(v -> click.run());
        return button;
    }

    private void addSwitch(PcKeyGroups.Group group, String legend, int name) {
        float density = getResources().getDisplayMetrics().density;
        CheckedTextView view = new CheckedTextView(getContext());
        view.setText(legend);
        view.setTypeface(AppTheme.boldFace(getContext()));
        view.setGravity(Gravity.CENTER);
        // Not setSingleLine(): that scrolls sideways, and text that can scroll never shrinks to its room.
        view.setMaxLines(1);
        int side = Math.round(4 * density);
        view.setPadding(side, 0, side, 0);
        // Large system text shrinks to the switch instead of losing its end.
        view.setTextSize(13);
        int smallest = Math.round(9 * density);
        TextViewCompat.setAutoSizeTextTypeUniformWithConfiguration(view, smallest,
                Math.max(smallest + 1, Math.round(view.getTextSize())), 1, TypedValue.COMPLEX_UNIT_PX);
        Context glass = StreamGlass.themed(getContext());
        int[] checked = {android.R.attr.state_checked};
        StateListDrawable look = new StateListDrawable();
        look.addState(checked, fill(glass, R.attr.glassSelectedFill, 0x47F5B041, density));
        look.addState(new int[0], fill(glass, R.attr.glassControlFill, 0x1FFFFFFF, density));
        view.setBackground(look);
        view.setTextColor(new ColorStateList(new int[][] {checked, new int[0]},
                new int[] {MaterialColors.getColor(glass, R.attr.glassOnSelected, 0xFFFFD79A), keys.secondaryLabel()}));
        // Struck through while hidden, so the state does not rest on color alone.
        view.setPaintFlags(view.getPaintFlags() | Paint.STRIKE_THRU_TEXT_FLAG);
        view.setContentDescription(getContext().getString(name));
        view.setOnClickListener(v -> controller.toggleGroup(group));
        view.setFocusable(false);
        LayoutParams params = new LayoutParams(0, LayoutParams.MATCH_PARENT, 1f);
        params.setMarginEnd(side);
        choices.addView(view, params);
        groupSwitches[group.ordinal()] = view;
    }

    static float panelOpacity(int opacityPercent) {
        float opacity = Math.max(0f, Math.min(1f, opacityPercent / 100f));
        return opacity >= 0.99f ? 1f : opacity * 0.5f;
    }

    /** Updates the tray and key transparency when the cached overlay is re-shown. */
    public void setOpacityPercent(int opacityPercent) {
        background.setFillOpacity(panelOpacity(opacityPercent));
        keys.setOpacityPercent(opacityPercent);
        invalidate();
    }

    public PcKeyboardController controller() {
        return controller;
    }

    /** Whether keys vibrate as they go down: the stream's Vibrate on press. */
    public void setHaptics(boolean haptics) {
        keys.setHaptics(haptics);
    }

    /** Everything this panel pressed on the host is let go; call when it closes or the stream loses input. */
    public void releaseInputs() {
        controller.release();
        keys.changed();
    }

    private void showHeader() {
        // The controller is built before the header exists.
        if (switchRing == null) return;
        PcKeyboardController.HeaderItem selected = controller.isFocusVisible() ? controller.headerSelection() : null;
        closeButton.setBackground(selected == PcKeyboardController.HeaderItem.CLOSE ? closeRing : null);
        keysButton.setBackground(selected == PcKeyboardController.HeaderItem.KEYS ? keysRing : null);
        boolean choosing = controller.isChoosing();
        keysButton.setSelected(choosing);
        names.setVisibility(choosing ? GONE : VISIBLE);
        choices.setVisibility(choosing ? VISIBLE : GONE);
        for (PcKeyGroups.Group group : PcKeyGroups.Group.values()) {
            CheckedTextView view = groupSwitches[group.ordinal()];
            boolean on = controller.layout().groups.shows(group);
            if (view.isChecked() != on) {
                view.setChecked(on);
                view.setPaintFlags(view.getPaintFlags() ^ Paint.STRIKE_THRU_TEXT_FLAG);
            }
            view.setForeground(selected != null && selected.group == group ? switchRing : null);
        }
    }

    /** Shows the given groups of keys, as when the setting changed since the cached overlay was last open. */
    public void setGroups(PcKeyGroups groups) {
        controller.setLayout(controller.layout().with(groups));
        keys.requestLayout();
    }

    /** Whether the close button shows the controller's or remote's selection. */
    boolean closeShownSelected() {
        return closeButton.getBackground() == closeRing;
    }

    private void cycleLayout() {
        String[] ids = PcKeyboardLayout.IDS;
        int next = 0;
        for (int i = 0; i < ids.length; i++) {
            if (ids[i].equals(controller.layout().id)) next = (i + 1) % ids.length;
        }
        controller.setLayout(PcKeyboardLayout.byId(ids[next]).with(controller.layout().groups));
        showLayoutName();
        keys.requestLayout();
        keys.changed();
    }

    private void showLayoutName() {
        String id = controller.layout().id;
        layoutName.setText(PcKeyboardLayout.FR.equals(id) ? R.string.pc_keyboard_layout_fr
                : PcKeyboardLayout.DE.equals(id) ? R.string.pc_keyboard_layout_de
                : R.string.pc_keyboard_layout_us);
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        int available = MeasureSpec.getSize(heightSpec);
        if (available > 0 && MeasureSpec.getMode(heightSpec) != MeasureSpec.UNSPECIFIED) {
            int header = getResources().getDimensionPixelSize(R.dimen.touch_target);
            keys.setHeightLimit(Math.max(1, Math.round(available * sizePercent / 100f) - header
                    - getPaddingTop() - getPaddingBottom()));
        }
        // On a narrow phone or with large text the layout's name, which switches it, has the room before the title.
        int room = MeasureSpec.getSize(widthSpec) - getPaddingLeft() - getPaddingRight() - Math.round(8 * getResources()
                .getDisplayMetrics().density) - 2 * getResources().getDimensionPixelSize(R.dimen.touch_target);
        float wanted = title.getPaint().measureText(title.getText().toString()) + layoutName.getPaddingLeft()
                + layoutName.getPaint().measureText(layoutName.getText().toString()) + layoutName.getPaddingRight();
        int titleVisibility = wanted <= room ? VISIBLE : GONE;
        if (title.getVisibility() != titleVisibility) title.setVisibility(titleVisibility);
        super.onMeasure(widthSpec, heightSpec);
    }
}
