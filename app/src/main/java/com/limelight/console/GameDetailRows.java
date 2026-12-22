package com.limelight.console;

import android.text.TextUtils;
import android.view.View;
import android.widget.CompoundButton;
import android.widget.LinearLayout;
import android.widget.TextView;

import com.limelight.R;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.preferences.AppQuitOnLeave;
import com.limelight.preferences.RowPage;
import com.limelight.preferences.StreamProfilePicker;
import com.limelight.preferences.StreamSettings;
import com.limelight.ui.GlassForm;
import com.limelight.ui.RowGroup;
import com.limelight.utils.PlayLinks;

/**
 * How a game streams, as rows of one surface on its page: its stream settings, the controller, the active profile, whether leaving
 * quits it, a link to it, and hiding it. A row shows only where it can do something.
 */
final class GameDetailRows {
    private final GameDetailActivity activity;
    private final RowGroup group;
    private final View settings, controller, profile, quitOnLeave, link, hide;
    private final Runnable openSettings;
    /** The game the switches are for; null while they are not offered. */
    private GameDetailModel game;
    private ComputerDetails pc;

    GameDetailRows(GameDetailActivity activity, LinearLayout column, Runnable openSettings, Runnable chooseProfile) {
        this.activity = activity;
        this.openSettings = openSettings;
        RowPage page = new RowPage(column);
        group = page.surface();
        settings = name(page.action(group, text(R.string.console_detail_profile), "", page.open(group), openSettings), R.id.detail_profile);
        // The controller's settings hold for every game, so its row opens Settings.
        controller = name(page.action(group, text(R.string.settings_section_controller), text(R.string.detail_every_game), page.open(group),
                () -> StreamSettings.open(activity, StreamSettings.CONTROLLER_SECTION, null)), R.id.detail_controller);
        controller.setContentDescription(join(text(R.string.settings_section_controller),
                join(text(R.string.detail_every_game), text(R.string.controller_editor_summary))));
        profile = name(page.action(group, text(R.string.detail_active_profile), "", page.open(group), chooseProfile), R.id.detail_profile_choose);
        quitOnLeave = name(page.toggle(group, text(R.string.detail_quit_on_leave), "", false, this::setQuitOnLeave), R.id.detail_quit_on_leave);
        link = name(page.action(group, text(R.string.play_link_copy), text(R.string.play_link_copy_note), null, this::copyLink), R.id.detail_copy_link);
        hide = name(page.toggle(group, text(R.string.applist_menu_hide_app), null, false, this::setHidden), R.id.detail_hide);
        clear();
    }

    private static View name(View row, int id) {
        row.setId(id);
        return row;
    }

    private String text(int id) {
        return activity.getString(id);
    }

    private String join(CharSequence first, CharSequence second) {
        return activity.getString(R.string.settings_joined, first, second);
    }

    /** The game or its PC is not known: nothing here has a target, except the controller. */
    void clear() {
        game = null;
        show(settings, false);
        // A press that was already on its way finds no game to set up.
        settings.setOnClickListener(null);
        show(profile, false);
        show(quitOnLeave, false);
        show(link, false);
        show(hide, false);
    }

    private static void show(View row, boolean shown) {
        row.setVisibility(shown ? View.VISIBLE : View.GONE);
        row.setEnabled(shown);
    }

    void render(GameDetailModel m, ComputerDetails computer, boolean configurable, boolean hidden) {
        game = m;
        show(settings, configurable);
        settings.setOnClickListener(view -> openSettings.run());
        StreamProfileSummary summary = StreamProfileSummary.of(activity, computer, m.source != null ? m.source.appUuid : null,
                m.source != null ? m.source.stableId() : null, m.appId);
        String values = join(summary.layersOrMain(activity), summary.values);
        line(settings, values);
        settings.setContentDescription(join(text(R.string.game_settings_action), values));
        String inUse = StreamProfilePicker.inUse(activity);
        show(profile, inUse != null);
        if (inUse != null) {
            line(profile, inUse);
            profile.setContentDescription(join(text(R.string.detail_active_profile), inUse));
        }
        boolean quits = offersQuitOnLeave(m, computer);
        show(quitOnLeave, quits);
        if (quits) drawQuitOnLeave();
        pc = computer;
        show(link, offersLink(m, computer));
        // A TV hides games from Options: its page is low.
        show(hide, offersHide(m) && GlassForm.of(activity) != GlassForm.TELEVISION);
        drawHidden(hidden);
    }

    void drawHidden(boolean hidden) {
        control(hide).setChecked(hidden);
    }

    static boolean offersHide(GameDetailModel m) {
        return m.source != null && m.source.added;
    }

    /**
     * Only for a game the host has added and this device may start: without the launch permission every Disconnect would
     * ask the PC to quit and fail. It also needs the game's entry in the library, whose UUID is the key the library,
     * AppQuitOnLeave and the stream check on a host that reports one; a page without it would write the id-only key.
     */
    static boolean offersQuitOnLeave(GameDetailModel m, ComputerDetails computer) {
        return computer != null && computer.hasPermission(ComputerDetails.PERMISSION_LAUNCH)
                && m.appId > 0 && m.source != null && m.source.added;
    }

    /** A TV has no other app to paste a link in. */
    private boolean offersLink(GameDetailModel m, ComputerDetails computer) {
        return GlassForm.of(activity) != GlassForm.TELEVISION && (m.source != null || activity.classicListCache)
                && PlayLinks.offered(activity, computer);
    }

    private void copyLink() {
        if (game == null || !link.isEnabled()) return;
        if (game.source == null && !activity.stableId.isEmpty()) PlayLinks.copy(activity, pc, activity.stableId, game.title);
        else PlayLinks.copy(activity, pc, game.source, game.appId, game.title);
    }

    private void drawQuitOnLeave() {
        boolean on = AppQuitOnLeave.isEnabled(activity, activity.hostUuid, game.source.appUuid, activity.listedUuid, game.appId);
        control(quitOnLeave).setChecked(on);
        String line = text(on ? R.string.library_quit_on_leave_on : R.string.library_quit_on_leave_off);
        line(quitOnLeave, line);
        quitOnLeave.setContentDescription(join(text(R.string.detail_quit_on_leave), line));
    }

    /** Flips it in place, as the library's menu does; the line and a spoken one say what leaving now does. */
    private void setQuitOnLeave(boolean on) {
        if (game == null || !quitOnLeave.isEnabled()) return;
        // Under the UUID too, which a start from the PC's own list looks at.
        AppQuitOnLeave.setEnabled(activity, activity.hostUuid,
                TextUtils.isEmpty(game.source.appUuid) ? activity.listedUuid : game.source.appUuid, game.appId, on);
        drawQuitOnLeave();
        quitOnLeave.announceForAccessibility(lineOf(quitOnLeave).getText());
    }

    private void setHidden(boolean hidden) {
        if (game != null && hide.isEnabled()) activity.setHidden(hidden);
    }

    private static CompoundButton control(View row) {
        return row.findViewById(R.id.preference_switch);
    }

    private static TextView lineOf(View row) {
        return row.findViewById(android.R.id.summary);
    }

    private static void line(View row, CharSequence words) {
        TextView line = lineOf(row);
        if (!TextUtils.equals(line.getText(), words)) line.setText(words);
        line.setVisibility(TextUtils.isEmpty(words) ? View.GONE : View.VISIBLE);
    }

    /** The row a remote reaches first from the stage. */
    View first() {
        return settings.getVisibility() == View.VISIBLE ? settings : controller;
    }

    /** Whether a press on {@code view} leads further, which a hint can name; a switch says itself what it does. */
    boolean opens(View view) {
        return view == settings || view == controller || view == profile;
    }
}
