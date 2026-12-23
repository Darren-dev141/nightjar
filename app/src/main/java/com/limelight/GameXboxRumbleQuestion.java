package com.limelight;

import android.content.Context;
import android.content.DialogInterface;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbManager;
import android.widget.Button;

import androidx.appcompat.app.AlertDialog;

import com.limelight.binding.input.driver.WiredXboxRumble;
import com.limelight.ui.NavigationDialogBuilder;

import java.util.ArrayDeque;
import java.util.HashSet;
import java.util.Set;

/**
 * The stream's question, once for each model, whether Nightjar should run a wired Xbox controller that Android can't make
 * vibrate ({@link WiredXboxRumble}). It waits until the stream is in front with nothing over it. Main thread.
 */
final class GameXboxRumbleQuestion implements WiredXboxRumble.Asker {
    /** A stream that has just started gets a moment first. */
    private static final long FIRST_MS = 3000, AGAIN_MS = 2000;
    /** A button pressed for the game is no answer: the choices wait until the question can have been read. */
    private static final long READ_MS = 1500;

    private final Game game;
    private final ArrayDeque<UsbDevice> waiting = new ArrayDeque<>();
    /** Closed without a choice: that is no answer, but it is enough for this stream. */
    private final Set<Long> closed = new HashSet<>();
    private final Runnable next = this::askNext;

    GameXboxRumbleQuestion(Game game) {
        this.game = game;
    }

    /** Whether this stream vibrates controllers at all. */
    boolean allowed() {
        return !game.prefConfig.disableRumble && game.prefConfig.sendControllers;
    }

    @Override public void ask(UsbDevice device) {
        if (closed.contains(model(device))) return;
        for (UsbDevice other : waiting) if (model(other) == model(device)) return;
        waiting.add(device);
        askIn(FIRST_MS);
    }

    void stop() {
        game.bitrateHandler.removeCallbacks(next);
        waiting.clear();
        closed.clear();
    }

    private static long model(UsbDevice device) {
        return (long) device.getVendorId() << 16 | device.getProductId();
    }

    private void askIn(long ms) {
        game.bitrateHandler.removeCallbacks(next);
        if (!waiting.isEmpty()) game.bitrateHandler.postDelayed(next, ms);
    }

    private void askNext() {
        if (waiting.isEmpty() || game.usbDriverBinder == null || game.isFinishing()) return;
        if (!game.connected || !game.foreground || game.streamMenu != null || game.isInPictureInPictureMode()
                || game.streamConnection.launchCurtain.isDown() || !game.conn.canSendControllerInput()) {
            askIn(AGAIN_MS);
            return;
        }
        UsbDevice device = waiting.poll();
        if (WiredXboxRumble.answer(game, device) != WiredXboxRumble.Answer.UNASKED || !attached(device)
                || !WiredXboxRumble.applies(game, device, game.prefConfig)) {
            askIn(0);
            return;
        }
        closed.add(model(device));
        AlertDialog question = new NavigationDialogBuilder(game)
                .setTitle(R.string.wired_xbox_rumble_title)
                .setMessage(R.string.wired_xbox_rumble_question)
                .setNegativeButton(R.string.wired_xbox_rumble_no,
                        (dialog, which) -> WiredXboxRumble.remember(game, device, false))
                .setPositiveButton(R.string.wired_xbox_rumble_yes, (dialog, which) -> {
                    WiredXboxRumble.remember(game, device, true);
                    // Once the stream is in front again: Android's own question about USB access may follow.
                    game.streamMenuAction = () -> {
                        if (game.usbDriverBinder != null) game.usbDriverBinder.rumbleAnswered(device);
                    };
                }).create();
        Button yes = question.getButton(DialogInterface.BUTTON_POSITIVE), no = question.getButton(DialogInterface.BUTTON_NEGATIVE);
        yes.setEnabled(false);
        no.setEnabled(false);
        game.menuActions.showStreamDialog(question, () -> askIn(AGAIN_MS));
        game.bitrateHandler.postDelayed(() -> {
            no.setEnabled(true);
            yes.setEnabled(true);
            yes.requestFocus();
        }, READ_MS);
    }

    private boolean attached(UsbDevice device) {
        UsbManager usb = (UsbManager) game.getSystemService(Context.USB_SERVICE);
        return usb != null && usb.getDeviceList().containsKey(device.getDeviceName());
    }
}
