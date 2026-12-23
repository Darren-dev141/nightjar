package com.limelight.ui;

import android.app.Activity;
import android.content.Context;
import android.widget.LinearLayout;

import com.limelight.R;
import com.limelight.nativeapi.HubSyncController;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.NvApp;
import com.limelight.nvstream.jni.Json;
import com.limelight.utils.Dialog;

import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * What a PC has set itself for this device and for its games, and the choice when a profile was edited on two devices, in
 * Nightjar's zero-blur Material {@link ActionSheet} with full D-pad/TV and TalkBack support.
 */
public final class HubProfileSheet {
    /** Where the PC keeps what it sets for this device in every game. */
    private static final int ALL_GAMES = 0;

    private HubProfileSheet() {}

    /** Whether there is something to open the sheet for: a PC that has set nothing gets no row leading to an empty sheet. */
    public static boolean hasContent(Context context, String hostUuid) {
        HubSyncController.HostState state = HubSyncController.lastState(context, hostUuid);
        return state.pendingConflict != null || !state.outbox.isEmpty() || !setOnPc(state.snapshot).isEmpty();
    }

    /** Opens the sheet of what {@code computer} has set for this device and its games. */
    public static void show(Activity activity, ComputerDetails computer) {
        ActionSheet sheet = buildSheet(activity, computer);
        if (sheet != null) {
            sheet.show();
        }
    }

    static ActionSheet buildSheet(Activity activity, ComputerDetails computer) {
        if (activity == null || computer == null || computer.uuid == null) return null;
        HubSyncController.HostState state = HubSyncController.stateFor(activity, computer.uuid);
        ActionSheet sheet = new ActionSheet(activity, activity.getString(R.string.hub_sync_sheet_title));
        sheet.setSubtitle(state.pendingConflict != null ? activity.getString(R.string.hub_sync_conflict_title) : computer.displayName());
        LinearLayout group = sheet.addGroup();

        // Both speak of changes on this device that the PC does not have yet.
        if (!state.outbox.isEmpty()) {
            if (state.status == HubSyncController.SyncStatus.PERMISSION_DENIED) {
                sheet.addNote(group, activity.getString(R.string.hub_sync_permission_denied), true);
            } else if (state.status == HubSyncController.SyncStatus.OFFLINE_DEGRADED) {
                sheet.addNote(group, activity.getString(R.string.hub_sync_offline_saved), false);
            }
        }

        if (state.pendingConflict != null) {
            addConflictSection(activity, sheet, group, computer.uuid, HubSyncController.backendFor(activity, computer));
        }

        addSetOnPc(activity, sheet, group, computer, setOnPc(state.snapshot));
        for (int i = 0; i < group.getChildCount(); i++) {
            android.view.View child = group.getChildAt(i);
            if (child instanceof com.google.android.material.button.MaterialButton
                    && child.isFocusable() && child.isEnabled()) {
                sheet.setFirstAction(child);
                break;
            }
        }
        return sheet;
    }

    private static void addConflictSection(Activity activity, ActionSheet sheet, LinearLayout group,
                                           String hostUuid, HubSyncController.HubBackend backend) {
        sheet.addSection(group, R.string.hub_sync_conflict_title);
        sheet.addNote(group, activity.getString(R.string.hub_sync_conflict_body), true);
        sheet.addAction(group, R.drawable.ic_arrow_back, activity.getString(R.string.hub_sync_keep_mine))
                .setOnClickListener(v -> {
                    HubSyncController.resolveConflictAsync(activity, hostUuid, "keep_mine", backend);
                    sheet.dismiss();
                });
        sheet.addAction(group, R.drawable.ic_monitor, activity.getString(R.string.hub_sync_use_pc))
                .setOnClickListener(v -> {
                    HubSyncController.resolveConflictAsync(activity, hostUuid, "use_host", backend);
                    sheet.dismiss();
                });
        sheet.addAction(group, R.drawable.ic_copy, activity.getString(R.string.hub_sync_save_copy))
                .setOnClickListener(v -> {
                    HubSyncController.resolveConflictAsync(activity, hostUuid, "save_copy", backend);
                    sheet.dismiss();
                });
    }

    /** The settings the PC has set, by the id of the game they count for, or {@link #ALL_GAMES}. */
    private static Map<Integer, Set<String>> setOnPc(Json.Obj snapshot) {
        Map<Integer, Set<String>> set = new LinkedHashMap<>();
        Json.Arr overrides = snapshot == null ? null : snapshot.optArray("host_overrides_summary");
        for (int i = 0; overrides != null && i < overrides.length(); i++) {
            Json.Obj entry = overrides.optObject(i);
            Json.Arr settings = entry == null ? null : entry.optArray("locked_keys");
            for (int j = 0; settings != null && j < settings.length(); j++) {
                String setting = settings.optString(j, "");
                // A game can come twice: with what is set for it, and with what is set for it on this device.
                if (!setting.isEmpty()) {
                    set.computeIfAbsent((int) entry.optLong("app_id", ALL_GAMES), id -> new LinkedHashSet<>()).add(setting);
                }
            }
        }
        return set;
    }

    /** What counts in every game comes first, then the games by name. A row's press says what goes before what. */
    private static void addSetOnPc(Activity activity, ActionSheet sheet, LinearLayout group, ComputerDetails computer,
                                   Map<Integer, Set<String>> set) {
        List<Integer> games = new ArrayList<>(set.keySet());
        games.remove((Integer) ALL_GAMES);
        Map<Integer, NvApp> known = games.isEmpty() ? Collections.emptyMap() : HubSyncController.loadKnownApps(activity, computer);
        Map<Integer, String> names = new LinkedHashMap<>();
        for (int id : games) {
            NvApp game = known.get(id);
            names.put(id, game != null ? game.getAppName() : activity.getString(R.string.host_details_running_app, id));
        }
        games.sort((a, b) -> names.get(a).compareToIgnoreCase(names.get(b)));
        if (set.containsKey(ALL_GAMES)) {
            addSetRow(activity, sheet, group, R.drawable.ic_monitor, activity.getString(R.string.console_all_games_title), set.get(ALL_GAMES));
        }
        for (int id : games) addSetRow(activity, sheet, group, R.drawable.ic_gamepad, names.get(id), set.get(id));
    }

    private static void addSetRow(Activity activity, ActionSheet sheet, LinearLayout group, int icon, String game, Set<String> set) {
        String settings = String.join(", ", set);
        sheet.addAction(group, icon, ActionSheetRows.withNote(sheet.getContext(), game, settings)).setOnClickListener(v ->
                Dialog.displayDialog(activity, game, activity.getString(R.string.hub_override_explain, settings), false));
    }
}
