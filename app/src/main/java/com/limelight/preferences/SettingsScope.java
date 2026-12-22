package com.limelight.preferences;

import android.content.Context;
import android.view.View;
import android.widget.Toast;

import com.google.android.material.button.MaterialButton;
import com.limelight.LimeLog;
import com.limelight.R;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.NvApp;
import com.limelight.ui.ActionSheet;
import com.limelight.ui.GlassForm;
import com.limelight.ui.NavigationDialogBuilder;
import com.limelight.utils.UiHelper;

import java.util.ArrayList;
import java.util.List;

/**
 * Who the settings are for: all PCs and games, which is Settings itself, or one PC or one game, whose own values open on a page of
 * their own ({@link HostStreamSettings}). The list names the paired PCs and the games that have values already; any other game is one
 * step further. It reads what is saved on this device and never starts a network scan.
 */
final class SettingsScope {
    /** A game with values of its own. */
    private static final class Game {
        final ComputerDetails pc;
        final NvApp app;

        Game(ComputerDetails pc, NvApp app) {
            this.pc = pc;
            this.app = app;
        }
    }

    private SettingsScope() { }

    /** Opens the choice under {@code anchor}, the button that names the current one. */
    static void choose(StreamSettings activity, View anchor) {
        Context context = activity.getApplicationContext();
        activity.savedPcReader.execute(() -> {
            List<ComputerDetails> pcs = new ArrayList<>();
            List<Game> games = new ArrayList<>();
            try {
                for (ComputerDetails pc : StreamSettingsRowBindings.savedPcs(context)) {
                    if (pc.serverCert == null) continue;
                    pcs.add(pc);
                    for (NvApp app : games(context, pc)) {
                        if (AppStreamSettings.raw(context, pc.uuid, AppStreamSettings.profileUuid(app), app.getAppId()) != null) games.add(new Game(pc, app));
                    }
                }
            } catch (RuntimeException e) {
                LimeLog.warning("Settings could not read the saved PCs: " + e);
            }
            activity.runOnUiThread(() -> {
                if (!activity.isFinishing() && !activity.isDestroyed()) show(activity, anchor, pcs, games);
            });
        });
    }

    private static void show(StreamSettings activity, View anchor, List<ComputerDetails> pcs, List<Game> games) {
        CharSequence title = activity.getText(R.string.settings_scope_title);
        ActionSheet sheet = GlassForm.of(activity) == GlassForm.PHONE ? new ActionSheet(activity, title) : ActionSheet.under(activity, title, anchor);
        MaterialButton all = sheet.addAction(0, activity.getText(R.string.settings_scope_all));
        all.setIconResource(R.drawable.ic_check);
        all.setIconGravity(MaterialButton.ICON_GRAVITY_END);
        androidx.core.view.ViewCompat.setStateDescription(all, activity.getString(R.string.shell_current_page));
        all.setOnClickListener(v -> sheet.dismiss());
        for (ComputerDetails pc : pcs) {
            sheet.addAction(0, pc.displayName()).setOnClickListener(v -> {
                sheet.dismiss();
                HostStreamSettings.show(activity, pc.uuid, pc.name);
            });
        }
        for (Game game : games) {
            sheet.addAction(0, game.app.getAppName(), activity.getString(R.string.console_card_on_host, game.pc.displayName())).setOnClickListener(v -> {
                sheet.dismiss();
                openGame(activity, game.pc, game.app);
            });
        }
        if (!pcs.isEmpty()) {
            sheet.addPageAction(0, activity.getText(R.string.game_settings_title)).setOnClickListener(v -> {
                sheet.dismiss();
                if (pcs.size() == 1) chooseGame(activity, pcs.get(0));
                else choosePc(activity, pcs);
            });
        }
        sheet.show();
    }

    private static void choosePc(StreamSettings activity, List<ComputerDetails> pcs) {
        String[] names = new String[pcs.size()];
        for (int i = 0; i < names.length; i++) names[i] = pcs.get(i).displayName();
        UiHelper.showDialog(activity, new NavigationDialogBuilder(activity).setTitle(R.string.game_settings_title)
                .setItems(names, (dialog, which) -> chooseGame(activity, pcs.get(which)))
                .setNegativeButton(android.R.string.cancel, null).create());
    }

    /** The PC's saved library; opening Settings never starts a network scan. */
    private static void chooseGame(StreamSettings activity, ComputerDetails pc) {
        Context context = activity.getApplicationContext();
        activity.savedPcReader.execute(() -> {
            List<NvApp> games = games(context, pc);
            activity.runOnUiThread(() -> {
                if (activity.isFinishing() || activity.isDestroyed()) return;
                if (games.isEmpty()) {
                    Toast.makeText(activity, R.string.frontend_export_no_apps, Toast.LENGTH_LONG).show();
                    return;
                }
                String[] names = new String[games.size()];
                for (int i = 0; i < names.length; i++) names[i] = games.get(i).getAppName();
                UiHelper.showDialog(activity, new NavigationDialogBuilder(activity).setTitle(pc.displayName())
                        .setItems(names, (dialog, which) -> openGame(activity, pc, games.get(which)))
                        .setNegativeButton(android.R.string.cancel, null).create());
            });
        });
    }

    private static List<NvApp> games(Context context, ComputerDetails pc) {
        List<NvApp> games = new com.limelight.utils.FrontendExporter(context, pc).loadApps();
        games.removeIf(NvApp::isControlAction);
        games.sort((a, b) -> String.CASE_INSENSITIVE_ORDER.compare(a.getAppName(), b.getAppName()));
        return games;
    }

    private static void openGame(StreamSettings activity, ComputerDetails pc, NvApp game) {
        HostStreamSettings.showGame(activity, pc.uuid, pc.name, game.getAppUuid(), game.getAppId(), game.getAppName());
    }
}
