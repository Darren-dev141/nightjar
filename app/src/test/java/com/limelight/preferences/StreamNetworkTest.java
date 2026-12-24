package com.limelight.preferences;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;

import com.limelight.nvstream.http.HostCapabilities;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowConnectivityManager;
import org.robolectric.shadows.ShadowNetwork;
import org.robolectric.shadows.ShadowNetworkCapabilities;

/** Which network counts as metered while a VPN runs over it. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class)
public class StreamNetworkTest {
    private Application app;
    private ConnectivityManager connectivity;
    private ShadowConnectivityManager shadow;
    private final Network wifi = ShadowNetwork.newInstance(77);

    @Before
    public void setUp() {
        app = RuntimeEnvironment.getApplication();
        connectivity = (ConnectivityManager) app.getSystemService(Context.CONNECTIVITY_SERVICE);
        shadow = Shadows.shadowOf(connectivity);
        // Robolectric's active network is one the system calls metered, as it does a VPN whose app says nothing.
        assertTrue(connectivity.isActiveNetworkMetered());
        for (Network network : connectivity.getAllNetworks()) {
            if (!network.equals(connectivity.getActiveNetwork())) shadow.removeNetwork(network);
        }
    }

    private void active(int... transports) {
        shadow.setNetworkCapabilities(connectivity.getActiveNetwork(), caps(false, transports));
    }

    private void underneath(boolean metered) {
        shadow.addNetwork(wifi, connectivity.getActiveNetworkInfo());
        shadow.setNetworkCapabilities(wifi, caps(!metered, NetworkCapabilities.TRANSPORT_WIFI));
    }

    private static NetworkCapabilities caps(boolean free, int... transports) {
        NetworkCapabilities caps = ShadowNetworkCapabilities.newInstance();
        for (int transport : transports) Shadows.shadowOf(caps).addTransportType(transport);
        Shadows.shadowOf(caps).addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET);
        if (free) Shadows.shadowOf(caps).addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
        return caps;
    }

    @Test
    public void aVpnAtHomeIsNoMeteredNetwork() {
        active(NetworkCapabilities.TRANSPORT_VPN, NetworkCapabilities.TRANSPORT_WIFI);
        underneath(false);
        assertFalse(StreamNetwork.read(app, false).metered);
        PreferenceConfiguration config = PreferenceConfiguration.readPreferences(app, "pc", HostCapabilities.UNKNOWN,
                "game", 3, (StreamLayers.Network) null);
        assertEquals(StreamLayers.Network.WIFI, config.layers.network);
        assertFalse(config.layers.bitrateLowered);
    }

    @Test
    public void aVpnOverAHotspotIsAsMeteredAsTheHotspot() {
        active(NetworkCapabilities.TRANSPORT_VPN, NetworkCapabilities.TRANSPORT_WIFI);
        underneath(true);
        assertTrue(StreamNetwork.read(app, false).metered);
    }

    @Test
    public void aWifiThatCannotBeFoundIsNotMetered() {
        active(NetworkCapabilities.TRANSPORT_VPN, NetworkCapabilities.TRANSPORT_WIFI);
        assertFalse(StreamNetwork.read(app, false).metered);
    }

    /** Without a VPN, and with one over mobile data, the system's word counts. */
    @Test
    public void otherwiseTheSystemDecides() {
        underneath(false);
        active(NetworkCapabilities.TRANSPORT_WIFI);
        assertTrue(StreamNetwork.read(app, false).metered);
        active(NetworkCapabilities.TRANSPORT_VPN, NetworkCapabilities.TRANSPORT_CELLULAR);
        assertTrue(StreamNetwork.read(app, false).metered);
    }

    /** The Wi-Fi underneath is free, and mobile data carries some of it all the same. */
    @Test
    public void aVpnOverWifiAndMobileDataIsMetered() {
        underneath(false);
        active(NetworkCapabilities.TRANSPORT_VPN, NetworkCapabilities.TRANSPORT_WIFI,
                NetworkCapabilities.TRANSPORT_CELLULAR);
        assertTrue(StreamNetwork.read(app, false).metered);
    }
}
