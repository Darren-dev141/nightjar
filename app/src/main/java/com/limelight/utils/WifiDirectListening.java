package com.limelight.utils;

import android.content.Context;
import android.content.SharedPreferences;
import android.net.wifi.p2p.WifiP2pManager;
import android.os.Build;
import android.os.Looper;

import androidx.annotation.RequiresApi;

import com.limelight.LimeLog;

import java.util.function.BooleanSupplier;

/**
 * Some TVs listen for Wi-Fi Direct devices (screen sharing, wireless speakers) around the clock, and each time their
 * Wi-Fi leaves the stream for about a tenth of a second: 55 pauses a minute on a TCL TV, 1.5 without the listening.
 *
 * <p>The stream decides, not the model: when half the seconds bring a pause, Android is asked once to stop listening.
 * Only when the pauses then end is that kept for this device, told once, and asked for at the start of each stream.
 * Otherwise nothing more happens in this stream. Starting the listening again would need a permission with a question,
 * so it stays off until the TV starts it by itself.
 */
public final class WifiDirectListening {
    /** A picture this late came after a pause of more than 60 ms at 60 pictures a second. */
    static final int PAUSE_MS = 45;
    /** The seconds looked at, how many with a pause are the pattern, and how many may stay when it is gone. */
    static final int SECONDS = 10, PATTERN = 5, LEFT = 2;
    /** A second with fewer pictures than this shows a picture that stands still and says nothing. */
    static final float MOVING_FPS = 20;
    private static final String STORE = "wifi_direct", HELPS = "stopping_helps";

    private final BooleanSupplier onWifi;
    private final Runnable stop, told;
    private final SharedPreferences store;
    private boolean started, asked, settling, gaveUp;
    private int seconds, counted;

    /** @param told runs once per device, on the caller's thread, when stopping has helped for the first time */
    WifiDirectListening(BooleanSupplier onWifi, Runnable stop, SharedPreferences store, Runnable told) {
        this.onWifi = onWifi;
        this.stop = stop;
        this.store = store;
        this.told = told;
    }

    /** For one stream; null where it never applies: not a TV, before Android 13, or without Wi-Fi Direct. */
    public static WifiDirectListening create(Context context, boolean tv, BooleanSupplier onWifi, Runnable told) {
        if (!tv || Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return null;
        Context app = context.getApplicationContext();
        WifiP2pManager wifiDirect = (WifiP2pManager) app.getSystemService(Context.WIFI_P2P_SERVICE);
        if (wifiDirect == null) return null;
        return new WifiDirectListening(onWifi, () -> stopListening(app, wifiDirect),
                app.getSharedPreferences(STORE, Context.MODE_PRIVATE), told);
    }

    /** Once a second while the stream is in front, on one worker thread: {@link #stopListening} waits for Android. */
    public void second(float receivedFps, long worstMs) {
        if (gaveUp || !onWifi.getAsBoolean()) return;
        if (!started) {
            started = true;
            if (store.getBoolean(HELPS, false)) {
                LimeLog.info("Wi-Fi Direct: stopping this TV's listening, it helped here before");
                stop.run();
                settling = true;
            }
        }
        if (receivedFps < MOVING_FPS) return;
        // The listening that is under way still ends in the first second after the call.
        if (settling) {
            settling = false;
            return;
        }
        seconds = (seconds << 1 | (worstMs >= PAUSE_MS ? 1 : 0)) & (1 << SECONDS) - 1;
        counted++;
        int paused = Integer.bitCount(seconds);
        if (asked) {
            if (counted == SECONDS) judge(paused);
        } else if (paused >= PATTERN) {
            LimeLog.info("Wi-Fi Direct: pauses in " + paused + " of the last seconds, asking Android to stop listening");
            stop.run();
            asked = settling = true;
            seconds = counted = 0;
        }
    }

    private void judge(int paused) {
        asked = false;
        seconds = counted = 0;
        gaveUp = paused > LEFT;
        LimeLog.info("Wi-Fi Direct: pauses in " + paused + " of the " + SECONDS + " seconds after it, " +
                (gaveUp ? "so it is left alone in this stream" : "so it helped"));
        if (gaveUp || store.getBoolean(HELPS, false)) return;
        store.edit().putBoolean(HELPS, true).apply();
        told.run();
    }

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private static void stopListening(Context app, WifiP2pManager wifiDirect) {
        try {
            WifiP2pManager.Channel channel = wifiDirect.initialize(app, Looper.getMainLooper(), null);
            if (channel == null) {
                LimeLog.warning("Wi-Fi Direct: Android gave no channel");
                return;
            }
            wifiDirect.stopListening(channel, new WifiP2pManager.ActionListener() {
                @Override public void onSuccess() { answered("stopped"); }
                @Override public void onFailure(int reason) { answered("refused, reason " + reason); }
                private void answered(String answer) {
                    LimeLog.info("Wi-Fi Direct: listening " + answer);
                    channel.close();
                }
            });
        } catch (RuntimeException e) {
            LimeLog.warning("Wi-Fi Direct: stopping the listening failed: " + e);
        }
    }
}
