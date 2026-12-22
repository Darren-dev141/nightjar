package com.limelight;

import android.content.Context;
import android.content.pm.PackageManager;
import android.os.Build;
import android.view.View;
import android.view.accessibility.AccessibilityManager;
import android.widget.TextView;

import com.limelight.ui.StreamMenuHint;

/**
 * Says over the picture that a call on this device paused the game's sound and the microphone, with the button that
 * turns both on again for this call. It never takes the focus: a button pressed for the game must not send a private
 * call to the PC. With a controller or a remote the same button is on the Control Center's first page.
 */
final class GameCallNotice {
    private final Game game;
    private final Runnable expire = this::markRead;
    private boolean paused, canKeep, read;

    GameCallNotice(Game game) {
        this.game = game;
    }

    /** Whether the Control Center says that a call paused the stream. */
    boolean paused() {
        return paused;
    }

    /** Whether Keep playing is offered: never for a phone call. */
    boolean canKeep() {
        return canKeep;
    }

    boolean showing() {
        View notice = game.findViewById(R.id.callNotice);
        return notice != null && notice.getVisibility() == View.VISIBLE;
    }

    /** What a call does to the stream now. A change is said again, the same state is not. */
    void update(boolean paused, boolean canKeep) {
        canKeep &= paused;
        if (paused == this.paused && canKeep == this.canKeep) return;
        this.paused = paused;
        this.canKeep = canKeep;
        read = false;
        hide();
        String text = paused ? game.getString(R.string.call_paused_stream) : null;
        if (game.messages.status("call", text) && game.performanceOverlayView != null) {
            game.overlays.updatePerformanceOverlay();
        }
        refresh();
        game.menuActions.refreshStreamMenu();
    }

    /** Shows it as soon as the stream is in front, for as long as it takes to read; hidden meanwhile it starts over. */
    void refresh() {
        if (!paused || read || !game.connected || !game.foreground || game.isHidingOverlays || game.isFinishing()) {
            hide();
            return;
        }
        View notice = game.findViewById(R.id.callNotice);
        if (notice == null || showing()) return;
        game.overlays.dismissStreamMenuHint(false);
        View keep = notice.findViewById(R.id.callNoticeKeep);
        keep.setVisibility(canKeep ? View.VISIBLE : View.GONE);
        keep.setOnClickListener(view -> game.lifecycle.keepPlayingDuringCall());
        // The game's own touch buttons cover the whole stream and would send a tap on Keep playing to the PC.
        notice.bringToFront();
        notice.setVisibility(View.VISIBLE);
        // TalkBack reads a text that changes on the screen, not one that was set before it was shown.
        ((TextView) notice.findViewById(R.id.callNoticeText)).setText(text());
        game.overlays.placeStreamMenuHint();
        game.bitrateHandler.postDelayed(expire, showMs());
    }

    private void markRead() {
        read = true;
        hide();
    }

    private void hide() {
        game.bitrateHandler.removeCallbacks(expire);
        View notice = game.findViewById(R.id.callNotice);
        if (notice != null) notice.setVisibility(View.GONE);
    }

    // Who cannot tap the button reads how to open the Control Center, which has it too.
    private String text() {
        String text = game.getString(R.string.call_paused_stream);
        boolean controller = game.overlays.hasController();
        boolean touch = game.getPackageManager().hasSystemFeature(PackageManager.FEATURE_TOUCHSCREEN);
        if (!canKeep || (touch && !controller)) return text;
        return text + "\n" + StreamMenuHint.text(game, controller,
                game.prefConfig.gamepadMenuCombo, game.prefConfig.gamepadQuitCombo);
    }

    // Longer for someone who asked Android for more time to read and to act.
    private long showMs() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return StreamMenuHint.SHOW_MS;
        AccessibilityManager accessibility = (AccessibilityManager) game.getSystemService(Context.ACCESSIBILITY_SERVICE);
        return accessibility == null ? StreamMenuHint.SHOW_MS : accessibility.getRecommendedTimeoutMillis(
                (int) StreamMenuHint.SHOW_MS, AccessibilityManager.FLAG_CONTENT_TEXT | AccessibilityManager.FLAG_CONTENT_CONTROLS);
    }
}
