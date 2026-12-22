package com.limelight;

import com.limelight.binding.video.StreamResizePolicy;
import com.limelight.nvstream.ScreenFollow;
import com.limelight.nvstream.http.NvApp;
import com.limelight.nvstream.jni.MoonBridge;
import com.limelight.nvstream.jni.NightjarPolicyJni;
import com.limelight.preferences.PreferenceConfiguration;
import com.limelight.ui.StreamOrientation;
import android.content.pm.PackageManager;
import android.graphics.Point;
import android.os.Build;
import android.os.SystemClock;
import android.view.Display;

import java.util.Arrays;

/**
 * A foldable that opens or closes during a stream: once the picture has the other screen's size, the
 * PC's virtual display is asked to take it too (0x555E). Only for a stream at the screen's own
 * resolution, on a PC that offered it; nothing here runs for any other. What to do and when is
 * {@code nightjar_policy::screen_change}, through {@link ScreenFollow}. Main thread.
 */
final class GameScreenChange {
    private final Game game;
    private final Runnable lookAgain = this::look;
    // {width, height} of the screen the stream was asked for on and of the other one; null for no pair.
    private int[] screens;
    // Null while this stream does not tell the PC about its screen.
    private ScreenFollow follow;

    GameScreenChange(Game game) {
        this.game = game;
    }

    /**
     * The other screen's {width, height} to name in the launch, null for a stream that keeps one size
     * on the PC. After startInWindowShape, whose launch size must be the screen's own.
     */
    int[] otherScreenAtLaunch() {
        screens = null;
        PreferenceConfiguration prefs = game.prefConfig;
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R || !prefs.resolutionFollowsScreen
                || game.app.getRole() != NvApp.Role.STREAM || game.externalPresentation != null
                || prefs.dualScreen || DualScreen.isSecond(game.getIntent())
                || game.streamOrientation == StreamOrientation.ROTATE
                // None of these changes its size while it runs, or tells when a picture is drawn.
                || prefs.packed444 || prefs.vulkanRender || prefs.videoFormat == PreferenceConfiguration.FormatOption.FORCE_PYROWAVE
                || !game.getPackageManager().hasSystemFeature(PackageManager.FEATURE_SENSOR_HINGE_ANGLE)) {
            return null;
        }
        Display display = game.videoOutput.getVideoDisplay();
        if (display.getDisplayId() != Display.DEFAULT_DISPLAY) return null;
        int width = game.videoOutput.launchWidth, height = game.videoOutput.launchHeight;
        int[] pair = ScreenFollow.screens(game.videoOutput.foldPanels(display), sample(), width >= height);
        if (pair == null || pair[0] != width || pair[1] != height) {
            LimeLog.info("Screen change: no certain second screen beside " + width + "x" + height);
            return null;
        }
        screens = pair;
        return new int[] {pair[2], pair[3]};
    }

    /** The stream stands and its decoder is set up: follows the screen from here where the PC takes it. */
    void start() {
        stop();
        if (screens == null || game.conn == null || !game.conn.askedForScreenChange()
                || !MoonBridge.hostSupportsControlMessage(MoonBridge.CONTROL_MESSAGE_RECONFIGURE)
                || !MoonBridge.hostSupportsControlMessage(MoonBridge.CONTROL_MESSAGE_SCREEN_CHANGE)) {
            return;
        }
        int[] size = game.decoderRenderer.getStreamSize();
        if (size[0] != screens[0] || size[1] != screens[1] || !decoderKeeps(0) || !decoderKeeps(2)) {
            LimeLog.info("Screen change: off, the stream or its decoder does not take both " + Arrays.toString(screens));
            return;
        }
        LimeLog.info("Screen change: the PC follows between " + screens[0] + "x" + screens[1] + " and "
                + screens[2] + "x" + screens[3]);
        follow = new ScreenFollow(screens);
        look();
    }

    /** The stream ended. */
    void stop() {
        game.bitrateHandler.removeCallbacks(lookAgain);
        if (follow == null) return;
        follow.close();
        follow = null;
        if (game.decoderRenderer != null) game.decoderRenderer.watchShownFrames(null);
    }

    /** The display, the window or what covers the stream may have changed. */
    void look() {
        if (follow != null) run(follow.sample(SystemClock.uptimeMillis(), sample()));
    }

    /** How long a size request that follows the screen must still wait for the fold to end. */
    long heldMs(long now) {
        return follow == null ? 0 : follow.heldMs(now);
    }

    /** The PC's answer. */
    void onResult(int sequence, int reason, int panel) {
        LimeLog.info("Screen change: request " + Integer.toUnsignedString(sequence) + " ended with reason " + reason
                + ", the PC's display has the size of screen " + panel);
        if (follow != null) run(follow.result(sequence, reason, panel));
    }

    private void onShown(int width, int height) {
        if (follow != null) run(follow.shown(SystemClock.uptimeMillis(), sample(), width, height));
    }

    private void run(ScreenFollow.Action[] actions) {
        boolean sent = true;
        for (ScreenFollow.Action action : actions) {
            switch (action.kind) {
                case NightjarPolicyJni.SCREEN_CANCEL:
                case NightjarPolicyJni.SCREEN_SELECT:
                    LimeLog.info("Screen change: request " + Integer.toUnsignedString(action.sequence)
                            + (action.kind == NightjarPolicyJni.SCREEN_CANCEL ? " takes the one before it back" :
                            " for screen " + action.panel + ", shown at " + action.width + "x" + action.height));
                    if (!MoonBridge.sendScreenChange(action.sequence, action.panel, action.width, action.height)) {
                        LimeLog.warning("Screen change: request not sent");
                        sent = false;
                    }
                    break;
                case NightjarPolicyJni.SCREEN_PICTURE:
                    // Reported once for each size, on the renderer's callback thread.
                    game.decoderRenderer.watchShownFrames((width, height) ->
                            game.bitrateHandler.post(() -> onShown(width, height)));
                    game.bitrateHandler.removeCallbacks(game.checkReconfigure);
                    game.bitrateHandler.post(game.checkReconfigure);
                    break;
                case NightjarPolicyJni.SCREEN_NOTICE:
                    game.messages.countedNotice(game.getString(R.string.screen_change_scaled));
                    break;
                default:
                    break;
            }
        }
        if (!sent) {
            run(follow.notSent());
            return;
        }
        long wait = follow.waitMs(SystemClock.uptimeMillis());
        game.bitrateHandler.removeCallbacks(lookAgain);
        if (wait >= 0) game.bitrateHandler.postDelayed(lookAgain, wait);
        else game.decoderRenderer.watchShownFrames(null);
    }

    private ScreenFollow.Sample sample() {
        Display display = game.videoOutput.getVideoDisplay();
        Point bounds = new Point();
        display.getRealSize(bounds);
        Display.Mode mode = display.getMode();
        boolean inFront = game.foreground && !game.inWindow() && game.externalPresentation == null
                && display.getDisplayId() == Display.DEFAULT_DISPLAY && !game.streamConnection.launchCurtain.isDown();
        return new ScreenFollow.Sample(bounds.x, bounds.y, mode.getPhysicalWidth(), mode.getPhysicalHeight(), inFront);
    }

    // The decoder takes the screen's size as it is, neither smaller nor aligned to another one.
    private boolean decoderKeeps(int at) {
        int[] limits = game.decoderRenderer.getReconfigureLimits();
        if (limits == null) return false;
        int width = screens[at], height = screens[at + 1];
        return Arrays.equals(new int[] {width, height}, StreamResizePolicy.nativeSize(width, height, 1,
                width >= height ? StreamResizePolicy.ORIENTATION_LANDSCAPE : StreamResizePolicy.ORIENTATION_PORTRAIT,
                limits[0], limits[1], limits[2], limits[3]));
    }
}
