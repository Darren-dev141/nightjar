package com.limelight;

import android.widget.LinearLayout;

import com.limelight.ui.ActionSheet;
import com.limelight.ui.MenuRow;

/**
 * Split screen's selector (see {@link SplitScreen}): where each controller and the keyboard and mouse are moved to
 * a side. There is one, over the whole screen; the first side shows it, whichever side asked for it. The Control
 * Center's split screen page opens it. Main thread only.
 */
final class SplitSelector {
    private final GameSplitSide game;
    private ActionSheet selector;
    /** It waits for the screen it stands on. */
    private boolean asked;
    /** The input last moved here. */
    private String moved;

    SplitSelector(GameSplitSide game) {
        this.game = game;
    }

    private String sideName(int side) {
        boolean across = SplitScreen.layout(game.getIntent()) == SplitScreen.Layout.TOP_BOTTOM;
        return game.getString(side == 0 ? (across ? R.string.split_screen_top : R.string.split_screen_left)
                : (across ? R.string.split_screen_bottom : R.string.split_screen_right));
    }

    /** A side's name in the Control Center, with what it plays: {@code Left · Hades}. */
    String sideTitle(int side) {
        String playing = game.split.gameOf(side);
        return playing.isEmpty() ? sideName(side) : sideName(side) + " · " + playing;
    }

    /** Opens, fills or closes the selector as the coordinator says. A side's question comes first. */
    void refresh() {
        boolean open = game.split.selectorOpen() && !game.split.aSideAsks() && game.split.side() == 0 && game.split.hasPeer();
        if (!open) {
            if (selector != null) {
                ActionSheet closing = selector;
                selector = null;
                closing.dismiss();
                game.splitStage.leaveIfUnused();
            }
            return;
        }
        if (game.isFinishing() || game.isDestroyed()) return;
        if (selector == null && !game.splitStage.ready()) {
            if (!asked) game.splitStage.with(() -> {
                asked = false;
                refresh();
            });
            asked = true;
            return;
        }
        if (selector == null) {
            selector = new ActionSheet(game, game.getString(R.string.split_screen_who_plays_where));
            selector.subtitle().setSingleLine(false);
            selector.setOnClosed(() -> {
                // Closed here (Back, a tap outside), not by the coordinator.
                if (selector != null) {
                    selector = null;
                    game.split.setSelector(false);
                    game.splitStage.leaveIfUnused();
                }
            });
            fillSelector();
            selector.show();
        } else {
            fillSelector();
        }
    }

    private void fillSelector() {
        selector.clearActions();
        selector.setSubtitle(game.getString(R.string.split_screen_selector_help));
        LinearLayout inputs = selector.addRowGroup();
        MenuRow first = addInput(inputs, game.getString(R.string.split_screen_keyboard_mouse), "keyboard_mouse");
        for (Object[] pad : game.split.pads()) {
            MenuRow row = addInput(inputs, (String) pad[1], "pad:" + pad[0]);
            // The one just moved keeps the focus as the list is made again.
            if (("pad:" + pad[0]).equals(moved)) first = row;
        }
        selector.setFirstAction(first);
        selector.addPrimary(game.getString(R.string.pad_edit_done))
                .setOnClickListener(v -> game.split.setSelector(false));
        if (selector.isShowing()) selector.focusFirstAction();
    }

    private MenuRow addInput(LinearLayout group, String name, String input) {
        int at = game.split.sideOf(input);
        int side = at == SplitSide.ANY ? 0 : at;
        MenuRow row = selector.addStatusRow(group, name, sideName(side));
        row.setOnClickListener(v -> {
            moved = input;
            game.split.place(input, 1 - side);
        });
        return row;
    }

    boolean showing() {
        return selector != null;
    }

    String shareText(int share) {
        return game.getString(R.string.split_screen_share_value, sideName(0), share, sideName(1), 100 - share);
    }

    void dismiss() {
        if (selector != null) {
            ActionSheet closing = selector;
            selector = null;
            closing.dismiss();
        }
    }
}
