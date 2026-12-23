package com.limelight;

import android.app.Application;
import android.app.Dialog;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.Message;
import android.os.Messenger;
import android.view.InputDevice;
import android.view.KeyEvent;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowLooper;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.TimeUnit;

import static com.limelight.GameRecoveryTestSupport.cleanupRecovery;
import static com.limelight.SplitHeldPictureTest.*;
import static org.junit.Assert.*;

/**
 * Tests whose a press is on a split screen side ({@link SplitSide}) while its connecting screen is
 * open: Android gives every controller's buttons to the window that has the focus.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class)
public class SplitSideInputTest {
    /** What the side handed on to the other one. */
    private final List<KeyEvent> toOther = new ArrayList<>();

    /** Has {@code side} play beside another one; what comes from there is sent to the messenger returned. */
    private Messenger besideAnother(GameSplitFirst side) throws Exception {
        Messenger other = new Messenger(new Handler(Looper.getMainLooper(), message -> {
            if (message.what == SplitScreenService.MSG_INPUT) {
                toOther.add((KeyEvent) message.getData().getParcelable(SplitScreenService.KEY_EVENT));
            }
            return true;
        }));
        Messenger[] mine = new Messenger[1];
        side.split.onServiceConnected(null, new Messenger(new Handler(Looper.getMainLooper(), message -> {
            if (message.what == SplitScreenService.MSG_HELLO) mine[0] = message.replyTo;
            return true;
        })).getBinder());
        ShadowLooper.idleMainLooper();
        Bundle state = new Bundle();
        state.putParcelable(SplitScreenService.KEY_PEER, other);
        state.putString(SplitScreenService.KEY_PLACED, side.getIntent().getStringExtra(SplitScreen.EXTRA_PLACED));
        send(mine[0], SplitScreenService.MSG_STATE, state);
        return mine[0];
    }

    private static void send(Messenger to, int what, Bundle data) throws Exception {
        Message message = Message.obtain(null, what);
        message.setData(data);
        to.send(message);
        ShadowLooper.idleMainLooper();
    }

    /** A press the other side's window received for this one. */
    private static void handOver(Messenger to, InputDevice pad, int key) throws Exception {
        for (KeyEvent event : press(pad, key)) {
            Bundle data = new Bundle();
            data.putParcelable(SplitScreenService.KEY_EVENT, event);
            send(to, SplitScreenService.MSG_INPUT, data);
        }
    }

    private static Dialog connecting(GameSplitFirst side) {
        side.connected = false;
        side.connecting = true;
        side.spinner = side.streamConnection.showConnecting("Connecting");
        ShadowLooper.idleMainLooper();
        assertTrue(side.spinner.dialog().isShowing());
        return side.spinner.dialog();
    }

    @Test public void theOtherPlayersPadPlaysOnAndCancelsNothing() throws Exception {
        InputDevice own = pad(OWN_PAD), other = pad(OTHER_PAD);
        GameSplitFirst side = streamingSide();
        try {
            besideAnother(side);
            Dialog screen = connecting(side);
            for (KeyEvent event : press(other, KeyEvent.KEYCODE_BUTTON_B)) screen.getWindow().getCallback().dispatchKeyEvent(event);
            ShadowLooper.idleMainLooper();
            assertEquals("both events reach the other game", 2, toOther.size());
            assertFalse(side.isFinishing());
            assertTrue(screen.isShowing());
            for (KeyEvent event : press(own, KeyEvent.KEYCODE_BUTTON_B)) screen.getWindow().getCallback().dispatchKeyEvent(event);
            assertTrue("this side's own B cancels its start", side.isFinishing());
            assertEquals(2, toOther.size());
        } finally {
            cleanupRecovery(side);
        }
    }

    @Test public void aPadWhoseSideHasNoFocusCancelsItsOwnStart() throws Exception {
        InputDevice own = pad(OWN_PAD);
        GameSplitFirst side = streamingSide();
        try {
            Messenger mine = besideAnother(side);
            connecting(side);
            handOver(mine, own, KeyEvent.KEYCODE_BUTTON_B);
            assertTrue(side.isFinishing());
        } finally {
            cleanupRecovery(side);
        }
    }

    /** As in a stream alone: whoever is still pressing the game's buttons does not end the reconnect with them. */
    @Test public void pressesMeantForTheLostGameDoNotEndTheReconnect() throws Exception {
        InputDevice own = pad(OWN_PAD);
        GameSplitFirst side = streamingSide();
        side.getIntent().putExtra("Reconnect", true);
        try {
            Messenger mine = besideAnother(side);
            connecting(side);
            for (int press = 0; press < 6; press++) {
                handOver(mine, own, KeyEvent.KEYCODE_BUTTON_A);
                ShadowLooper.idleMainLooper(500, TimeUnit.MILLISECONDS);
            }
            assertFalse(side.isFinishing());
            assertTrue(side.spinner.dialog().isShowing());
        } finally {
            cleanupRecovery(side);
        }
    }
}
