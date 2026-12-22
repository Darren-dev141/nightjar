package com.limelight.utils;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.robolectric.Shadows.shadowOf;

import android.app.Application;
import android.content.Context;
import android.content.SharedPreferences;
import android.net.wifi.p2p.WifiP2pManager;
import android.os.Looper;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.shadows.ShadowWifiP2pManager;

/** The stream decides whether a TV's listening for Wi-Fi Direct is stopped, and only a stop that helped is kept. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class, shadows = {
        WifiDirectListeningTest.WifiDirect.class, WifiDirectListeningTest.Channel.class})
public class WifiDirectListeningTest {
    /** Counts the calls that reach Android, and refuses them when told to. */
    @Implements(WifiP2pManager.class)
    public static class WifiDirect extends ShadowWifiP2pManager {
        static int stops;
        static boolean refuses;

        @Implementation(minSdk = 33)
        protected void stopListening(WifiP2pManager.Channel channel, WifiP2pManager.ActionListener listener) {
            if (refuses) throw new SecurityException("not here");
            stops++;
            listener.onSuccess();
        }

    }

    /** A channel is given back once Android has answered. */
    @Implements(WifiP2pManager.Channel.class)
    public static class Channel {
        static int closed;

        @Implementation(minSdk = 27)
        protected void close() {
            closed++;
        }
    }

    @Before public void forgetEarlierCalls() {
        WifiDirect.stops = Channel.closed = 0;
        WifiDirect.refuses = false;
    }

    private final Context context = RuntimeEnvironment.getApplication();
    private boolean onWifi = true;
    private int told;

    private WifiDirectListening stream() {
        return WifiDirectListening.create(context, true, () -> onWifi, () -> told++);
    }

    private static void seconds(WifiDirectListening stream, int count, float fps, long worstMs) {
        for (int i = 0; i < count; i++) stream.second(fps, worstMs);
        shadowOf(Looper.getMainLooper()).idle();
    }

    private boolean kept() {
        SharedPreferences store = context.getSharedPreferences("wifi_direct", Context.MODE_PRIVATE);
        return store.getBoolean("stopping_helps", false);
    }

    @Test public void aStreamWithoutPausesIsLeftAlone() {
        WifiDirectListening stream = stream();
        seconds(stream, 300, 60, 20);
        assertEquals(0, WifiDirect.stops);
    }

    @Test public void aFewPausesAreNoPattern() {
        WifiDirectListening stream = stream();
        for (int i = 0; i < 20; i++) {
            seconds(stream, 4, 60, 90);
            seconds(stream, 6, 60, 0);
        }
        assertEquals(0, WifiDirect.stops);
    }

    @Test public void aStopThatEndsThePausesIsKeptAndToldOnce() {
        WifiDirectListening first = stream();
        seconds(first, 4, 60, 90);
        assertEquals(0, WifiDirect.stops);
        seconds(first, 1, 60, 90);
        assertEquals(1, WifiDirect.stops);
        // The second in which it was asked may still bring a pause, and two of ten are any Wi-Fi's own.
        seconds(first, 3, 60, 90);
        seconds(first, 7, 60, 0);
        assertFalse(kept());
        seconds(first, 1, 60, 0);
        assertEquals(1, told);

        // The next stream asks at once, and again when the pauses are back.
        WifiDirectListening second = stream();
        seconds(second, 1, 60, 0);
        assertEquals(2, WifiDirect.stops);
        seconds(second, 60, 60, 0);
        assertEquals(2, WifiDirect.stops);
        seconds(second, 5, 60, 90);
        assertEquals(3, WifiDirect.stops);
        seconds(second, 11, 60, 0);
        assertEquals(1, told);
        assertEquals(3, Channel.closed);
    }

    @Test public void aStopThatChangesNothingIsNotRepeatedOrKept() {
        WifiDirectListening stream = stream();
        seconds(stream, 300, 60, 90);
        assertEquals(1, WifiDirect.stops);
        assertFalse(kept());
        assertEquals(0, told);
        seconds(stream(), 1, 60, 0);
        assertEquals(1, WifiDirect.stops);
    }

    @Test public void aPictureThatStandsStillSaysNothing() {
        WifiDirectListening stream = stream();
        seconds(stream, 5, 60, 90);
        seconds(stream, 60, 2, 0);
        assertFalse(kept());
        seconds(stream, 11, 60, 90);
        assertFalse(kept());
        assertEquals(1, WifiDirect.stops);
    }

    @Test public void aCableIsLeftAlone() {
        context.getSharedPreferences("wifi_direct", Context.MODE_PRIVATE).edit().putBoolean("stopping_helps", true).commit();
        onWifi = false;
        WifiDirectListening stream = stream();
        seconds(stream, 60, 60, 90);
        assertEquals(0, WifiDirect.stops);
        // The cable is pulled: the same stream goes on over Wi-Fi.
        onWifi = true;
        seconds(stream, 1, 60, 0);
        assertEquals(1, WifiDirect.stops);
    }

    @Test public void aRefusalDoesNotStopTheStream() {
        WifiDirect.refuses = true;
        WifiDirectListening stream = stream();
        seconds(stream, 60, 60, 90);
        assertFalse(kept());
        assertEquals(0, told);
    }

    @Test public void onlyATvWithWifiDirectIsAsked() {
        assertNotNull(stream());
        assertNull(WifiDirectListening.create(context, false, () -> true, () -> { }));
        shadowOf((Application) context).setSystemService(Context.WIFI_P2P_SERVICE, null);
        assertNull(stream());
    }

    @Test @Config(sdk = 32) public void beforeAndroid13ThereIsNoWay() {
        assertNull(stream());
    }
}
