package com.limelight.utils;

import android.content.Context;
import android.content.SharedPreferences;
import android.net.wifi.p2p.WifiP2pManager;
import android.os.Build;
import android.os.Looper;

import androidx.annotation.RequiresApi;

import com.limelight.LimeLog;

import java.util.function.BooleanSupplier;
import java.util.function.Consumer;

/**
 * Some TVs listen for Wi-Fi Direct devices (screen sharing, wireless speakers) around the clock, and each time their
 * Wi-Fi leaves the stream for about a tenth of a second: 55 pauses a minute on a TCL TV, 1.5 without the listening.
 *
 * <p>The stream decides, not the model: when most seconds bring a pause for longer than a game's launch does, Android is
 * asked once to stop listening. Only when it did and the pauses then end is that kept for this device, told once, and
 * asked for at the start of each stream. Otherwise it is forgotten and nothing more happens in this stream. Starting the
 * listening again would need a permission with a question, so it stays off until the TV starts it by itself.
 */
public final class WifiDirectListening {
    /** A picture this late came after a pause of more than 60 ms at 60 pictures a second. */
    static final int PAUSE_MS = 45;
    /** The seconds looked at, how many with a pause are the pattern, and how many may stay when it is gone. */
    static final int SECONDS = 20, PATTERN = 14, LEFT = 4;
    /** A second with fewer pictures than this shows a picture that stands still and says nothing. */
    static final float MOVING_FPS = 20;
    private static final String STORE = "wifi_direct", HELPS = "stopping_helps", TOLD = "told";

    private final BooleanSupplier onWifi;
    private final Consumer<Runnable> stop;
    private final Runnable told;
    private final SharedPreferences store;
    private boolean started, asked, settling, gaveUp;
    private int seconds, counted;
    /** Android's answer to the last call. */
    private volatile boolean stopped;

    /**
     * @param stop asks Android, and runs what it is given once Android has stopped listening
     * @param told runs once per device, on the caller's thread, when stopping has helped for the first time
     */
    private WifiDirectListening(BooleanSupplier onWifi, Consumer<Runnable> stop, SharedPreferences store, Runnable told) {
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
        return new WifiDirectListening(onWifi, done -> stopListening(app, wifiDirect, done),
                app.getSharedPreferences(STORE, Context.MODE_PRIVATE), told);
    }

    /** Once a second while the stream is in front, on one worker thread: {@link #stopListening} waits for Android. */
    public void second(float receivedFps, long worstMs) {
        if (gaveUp || !onWifi.getAsBoolean()) return;
        if (!started) {
            started = true;
            if (store.getBoolean(HELPS, false)) {
                LimeLog.info("Wi-Fi Direct: stopping this TV's listening, it helped here before");
                stop();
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
            stop();
            asked = true;
            seconds = counted = 0;
        }
    }

    private void stop() {
        stopped = false;
        settling = true;
        stop.accept(() -> stopped = true);
    }

    private void judge(int paused) {
        asked = false;
        seconds = counted = 0;
        gaveUp = !stopped || paused > LEFT;
        LimeLog.info("Wi-Fi Direct: pauses in " + paused + " of the " + SECONDS + " seconds after it, " +
                (gaveUp ? "no help, so it is left alone in this stream" : "so it helped"));
        if (gaveUp) {
            store.edit().remove(HELPS).apply();
            return;
        }
        boolean first = !store.getBoolean(TOLD, false);
        store.edit().putBoolean(HELPS, true).putBoolean(TOLD, true).apply();
        if (first) told.run();
    }

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private static void stopListening(Context app, WifiP2pManager wifiDirect, Runnable done) {
        try {
            WifiP2pManager.Channel channel = wifiDirect.initialize(app, Looper.getMainLooper(), null);
            if (channel == null) {
                LimeLog.warning("Wi-Fi Direct: Android gave no channel");
                return;
            }
            wifiDirect.stopListening(channel, new WifiP2pManager.ActionListener() {
                @Override public void onSuccess() {
                    done.run();
                    answered("stopped");
                }
                @Override public void onFailure(int reason) { answered("refused, reason " + reason); }
                private void answered(String answer) {
                    LimeLog.info("Wi-Fi Direct: listening " + answer);
                    // Closing waits for Android's Wi-Fi service, and this is the main thread.
                    new Thread(() -> close(channel), "wifi-direct-close").start();
                }
            });
        } catch (RuntimeException e) {
            LimeLog.warning("Wi-Fi Direct: stopping the listening failed: " + e);
        }
    }

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private static void close(WifiP2pManager.Channel channel) {
        try {
            channel.close();
        } catch (RuntimeException e) {
            LimeLog.warning("Wi-Fi Direct: the channel did not close: " + e);
        }
    }
}
