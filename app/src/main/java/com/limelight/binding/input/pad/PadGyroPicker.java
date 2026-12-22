/** Selects a single Look owner and commits a button selection as one undoable change. */
package com.limelight.binding.input.pad;

import android.content.Context;
import android.widget.Toast;

import com.limelight.R;
import com.limelight.ui.NavigationDialogBuilder;

import java.util.ArrayList;
import java.util.List;
import java.util.Objects;

final class PadGyroPicker {
    private static final int[] MODES = {R.string.touch_gyro_off, R.string.touch_gyro_always, R.string.touch_gyro_hold};

    private static int mode(PadGyroConfig config) {
        return config == null ? 0 : config.buttons.isEmpty() ? 1 : 2;
    }

    static String label(Context context, PadGyroConfig config) {
        return context.getString(R.string.touch_gyro) + " · " + context.getString(MODES[mode(config)]);
    }

    static void show(Context context, PadEditor editor) {
        PadTouchZone zone = editor.selectedZone();
        if (zone == null || !zone.kind.isLook()) return;
        PadGyroConfig current = zone.gyro;
        String[] labels = new String[MODES.length];
        for (int i = 0; i < labels.length; i++) labels[i] = context.getString(MODES[i]);
        PadTouchZone owner = PadGyroConfig.owner(editor.draft());
        editor.showSubDialog(new NavigationDialogBuilder(context)
                .setTitle(owner != null && owner != zone ? R.string.touch_gyro_move : R.string.touch_gyro)
                .setSingleChoiceItems(labels, mode(current), (dialog, choice) -> {
                    dialog.dismiss();
                    if (choice == 2) {
                        chooseButtons(context, editor, zone);
                    } else if (choice == 0) {
                        commit(editor, zone, null);
                    } else {
                        PadGyroConfig always = PadGyroConfig.always();
                        commit(editor, zone, current == null ? always : always.tune(current.sensitivity, current.accelerate));
                    }
                })
                .setNegativeButton(android.R.string.cancel, null).create());
    }

    private static void chooseButtons(Context context, PadEditor editor, PadTouchZone zone) {
        PadGyroConfig config = zone.gyro == null ? PadGyroConfig.always() : zone.gyro;
        List<PadCustomButton> buttons = new ArrayList<>(editor.draft().customButtons());
        List<String> offered = new ArrayList<>(), labels = new ArrayList<>();
        for (PadCustomButton button : buttons) {
            offered.add(button.id);
            labels.add(button.effectiveLabel() + " · " + button.id);
        }
        // The controller's own buttons on the screen, and one chosen before it was hidden.
        for (PadLayout.Control control : PadLayout.Control.values()) {
            String id = PadGyroConfig.id(control);
            if (!PadGyroConfig.choosable(control) || !editor.onSurface(control) && !config.buttons.contains(id)) continue;
            offered.add(id);
            labels.add(PadEditorPanel.name(context, control, editor.draft().glyph()));
        }
        if (offered.isEmpty()) {
            Toast.makeText(context, R.string.touch_gyro_add, Toast.LENGTH_LONG).show();
            return;
        }
        String[] names = labels.toArray(new String[0]);
        boolean[] selected = new boolean[names.length];
        for (int i = 0; i < names.length; i++) selected[i] = config.buttons.contains(offered.get(i));
        editor.showSubDialog(new NavigationDialogBuilder(context).setTitle(R.string.touch_gyro_hold)
                .setMultiChoiceItems(names, selected, (dialog, i, checked) -> selected[i] = checked)
                .setNegativeButton(android.R.string.cancel, null)
                .setPositiveButton(android.R.string.ok, (dialog, which) -> {
                    if (!buttons.equals(editor.draft().customButtons())) return;
                    List<String> ids = new ArrayList<>();
                    for (int i = 0; i < selected.length; i++) if (selected[i]) ids.add(offered.get(i));
                    commit(editor, zone, config.hold(ids));
                }).create());
    }

    private static void commit(PadEditor editor, PadTouchZone zone, PadGyroConfig config) {
        if (editor.selectedZone() != zone || !zone.kind.isLook() || Objects.equals(zone.gyro, config)) return;
        editor.recordCheckpoint();
        PadGyroConfig.select(editor.draft(), zone, config);
        editor.notifyEdited();
    }
}
