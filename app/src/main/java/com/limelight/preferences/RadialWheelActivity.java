package com.limelight.preferences;

import android.os.Bundle;
import android.view.Gravity;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.appcompat.app.AlertDialog;

import com.google.android.material.button.MaterialButton;
import com.limelight.R;
import com.limelight.binding.input.WheelSlots;
import com.limelight.ui.NavigationDialogBuilder;
import com.limelight.ui.NightjarActivity;
import com.limelight.ui.RadialQuickWheelView;
import com.limelight.ui.StreamMenu;
import com.limelight.ui.SubPageFocus;
import com.limelight.ui.TopAppBar;
import com.limelight.utils.UiHelper;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * Settings → Controls → Places on the wheel: the Hold Start wheel itself, and a row for each of its places. A tap on
 * the wheel or a press on the row opens the list of what the place can run; nothing here sends any input.
 */
public final class RadialWheelActivity extends NightjarActivity {
    /** The places' names, clockwise from the top like the wheel's. */
    private static final int[] PLACES = {R.string.wheel_place_top, R.string.overlay_position_top_right,
            R.string.touch_layout_side_right, R.string.overlay_position_bottom_right, R.string.wheel_place_bottom,
            R.string.overlay_position_bottom_left, R.string.touch_layout_side_left, R.string.overlay_position_top_left};
    /** Two columns from this width: the wheel stays in view beside its rows. */
    private static final int WIDE_DP = 600;
    private static final int WHEEL_DP = 300;

    private final MaterialButton[] rows = new MaterialButton[WheelSlots.COUNT];
    private WheelSlots.Seat[] seats;
    private RadialQuickWheelView wheel;
    private TextView lastWayOut;
    private MaterialButton reset;
    private AlertDialog dialog;

    @Override
    protected boolean compactOnTelevision() {
        return true;
    }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        UiHelper.setLocale(this);
        android.widget.FrameLayout page = TopAppBar.setUpPage(this, R.string.wheel_places_title, this::finish);
        LinearLayout content = new LinearLayout(this);
        content.setOrientation(LinearLayout.VERTICAL);
        TopAppBar.addScrollingBody(page, content);
        content.addView(text(R.string.wheel_places_help, R.style.TextAppearance_Nightjar_Body));

        boolean wide = getResources().getConfiguration().screenWidthDp >= WIDE_DP;
        LinearLayout columns = new LinearLayout(this);
        columns.setOrientation(wide ? LinearLayout.HORIZONTAL : LinearLayout.VERTICAL);
        content.addView(columns);
        wheel = new RadialQuickWheelView(this);
        wheel.setEditing(true);
        // The rows say and do the same, one by one.
        wheel.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        wheel.setListener(new RadialQuickWheelView.Listener() {
            @Override public void onTouchSelectSector(int place) { choose(place); }
            @Override public void onTouchCancel() { }
        });
        LinearLayout list = new LinearLayout(this);
        list.setOrientation(LinearLayout.VERTICAL);
        columns.addView(wheel, wide ? new LinearLayout.LayoutParams(0, dp(WHEEL_DP), 1)
                : new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(WHEEL_DP)));
        columns.addView(list, wide ? new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1)
                : new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));
        for (int i = 0; i < rows.length; i++) {
            int place = i;
            rows[i] = button(list, () -> choose(place));
            rows[i].setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
            rows[i].setOnFocusChangeListener((view, focused) -> { if (focused) wheel.setSelectedSector(place); });
        }
        lastWayOut = text(R.string.wheel_places_last_way_out, R.style.TextAppearance_Nightjar_Supporting);
        list.addView(lastWayOut);
        button(list, () -> {
            WheelSlots.useWindowsSuggestion(this);
            show();
        }).setText(R.string.wheel_places_windows);
        reset = button(list, () -> {
            WheelSlots.reset(this);
            show();
            // The button is off now, and focus would leave the page with it.
            if (!rows[0].isInTouchMode()) rows[0].requestFocus();
        });
        reset.setText(R.string.stream_hotkey_reset);
        show();
        SubPageFocus.apply(this, findViewById(R.id.page_content));
        UiHelper.notifyNewRootView(this);
    }

    @Override protected void onDestroy() {
        if (dialog != null) dialog.dismiss();
        super.onDestroy();
    }

    /** Fills the wheel and the rows from the setting; they stay the same views, so focus stays where it was. */
    private void show() {
        seats = WheelSlots.load(this, null);
        boolean[] available = new boolean[seats.length];
        Arrays.fill(available, true);
        wheel.showPlaces(seats, available, false);
        boolean last = false;
        for (int i = 0; i < seats.length; i++) {
            last |= seats[i].lastWayOut;
            rows[i].setText(getString(PLACES[i]) + " · " + name(seats[i]));
        }
        lastWayOut.setVisibility(last ? View.VISIBLE : View.GONE);
        reset.setEnabled(!WheelSlots.saved(this).isEmpty());
    }

    /** What a place holds, on one line: the wheel's own labels bring line breaks, with a hyphen inside a word. */
    private String name(WheelSlots.Seat seat) {
        if (seat.kind == WheelSlots.Kind.NONE) return getString(R.string.controller_mapping_disabled);
        return RadialQuickWheelView.label(this, seat, false).replace("-\n", "").replace('\n', ' ');
    }

    /** The kinds of thing a place can hold; the last way out goes straight to those that keep it one. */
    void choose(int place) {
        wheel.setSelectedSector(place);
        List<WheelSlots.Choice> all = WheelSlots.choices(this);
        if (seats[place].lastWayOut) {
            all.removeIf(choice -> !choice.wayOut);
            pick(place, PLACES[place], all);
            return;
        }
        List<Integer> titles = new ArrayList<>();
        List<List<WheelSlots.Choice>> groups = new ArrayList<>();
        group(titles, groups, R.string.controller_mapping_disabled, all, WheelSlots.Kind.NONE);
        group(titles, groups, R.string.wheel_places_actions, all, WheelSlots.Kind.ACTION);
        group(titles, groups, R.string.wheel_places_built_in, all, WheelSlots.Kind.KEYS);
        group(titles, groups, R.string.stream_menu_settings, all, WheelSlots.Kind.TILE);
        group(titles, groups, R.string.keyboard_shortcuts_title, all, WheelSlots.Kind.SHORTCUT);
        String[] names = new String[titles.size()];
        for (int i = 0; i < names.length; i++) names[i] = getString(titles.get(i));
        open(new NavigationDialogBuilder(this).setTitle(PLACES[place]).setItems(names, (shown, which) -> {
            List<WheelSlots.Choice> group = groups.get(which);
            if (group.get(0).seat.kind == WheelSlots.Kind.NONE) put(place, group.get(0));
            else pick(place, titles.get(which), group);
        }).setNegativeButton(android.R.string.cancel, null).create());
    }

    private void group(List<Integer> titles, List<List<WheelSlots.Choice>> groups, int title, List<WheelSlots.Choice> all,
                       WheelSlots.Kind kind) {
        List<WheelSlots.Choice> group = new ArrayList<>();
        for (WheelSlots.Choice choice : all) {
            if (choice.seat.kind != kind) continue;
            if (kind == WheelSlots.Kind.TILE && !StreamMenu.deviceHasTile(this, choice.seat.id)) continue;
            group.add(choice);
        }
        if (group.isEmpty()) return;
        titles.add(title);
        groups.add(group);
    }

    private void pick(int place, int title, List<WheelSlots.Choice> choices) {
        String[] names = new String[choices.size()];
        int current = -1;
        for (int i = 0; i < names.length; i++) {
            names[i] = name(choices.get(i).seat);
            if (choices.get(i).seat.text.equals(seats[place].text)) current = i;
        }
        open(new NavigationDialogBuilder(this).setTitle(title).setSingleChoiceItems(names, current, (shown, which) -> {
            put(place, choices.get(which));
            shown.dismiss();
        }).setNegativeButton(android.R.string.cancel, null).create());
    }

    private void put(int place, WheelSlots.Choice choice) {
        WheelSlots.set(this, place, choice);
        show();
        wheel.setSelectedSector(place);
    }

    private void open(AlertDialog next) {
        if (dialog != null) dialog.dismiss();
        dialog = next;
        next.show();
    }

    /** The open list, for tests. */
    AlertDialog dialog() {
        return dialog;
    }

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    private TextView text(int value, int appearance) {
        TextView view = new TextView(this);
        view.setTextAppearance(this, appearance);
        view.setText(value);
        return view;
    }

    private MaterialButton button(LinearLayout list, Runnable action) {
        MaterialButton button = new MaterialButton(this, null, R.attr.nightjarButtonTonalStyle);
        button.setAllCaps(false);
        button.setOnClickListener(view -> action.run());
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        params.topMargin = dp(4);
        list.addView(button, params);
        return button;
    }
}
