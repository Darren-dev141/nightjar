package com.limelight.tips;

import android.content.Context;
import android.net.ConnectivityManager;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.RouteInfo;
import android.os.Build;

import androidx.annotation.VisibleForTesting;

import com.limelight.computers.InternetPlay;

import org.json.JSONException;
import org.json.JSONObject;

import java.net.Inet4Address;
import java.net.InetAddress;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * Where a stream ran, as the stream tips compare it: which PC, over which network, on which screen and with which
 * decoder. The network, screen, system and decoder are kept only as marks ({@link TipCalls#mark}), so the file names no address
 * and no display.
 */
final class TipPlace {
    static final String WIRED = "wired", WIFI = "wifi", METERED = "metered", UNKNOWN = "unknown";

    /** The way to the PC: its kind, and a mark that stays the same on the same network. */
    static final class Way {
        final String link;
        final String mark;

        Way(String link, String... identity) {
            this.link = link;
            List<String> parts = new ArrayList<>();
            parts.add(link);
            Collections.addAll(parts, identity);
            mark = TipCalls.mark(parts.toArray(new String[0]));
        }

        @Override
        public boolean equals(Object other) {
            return other instanceof Way && link.equals(((Way) other).link) && mark.equals(((Way) other).mark);
        }

        @Override
        public int hashCode() {
            return mark.hashCode();
        }
    }

    /** One of the device's networks. */
    static final class Candidate {
        final boolean active, vpn, wifi, cellular, ethernet, metered;
        final Iterable<RouteInfo> routes;

        Candidate(boolean active, NetworkCapabilities has, LinkProperties link) {
            this(active, has.hasTransport(NetworkCapabilities.TRANSPORT_VPN)
                            || !has.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN),
                    has.hasTransport(NetworkCapabilities.TRANSPORT_WIFI),
                    has.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR),
                    has.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET),
                    !has.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED), link.getRoutes());
        }

        @VisibleForTesting
        Candidate(boolean active, boolean vpn, boolean wifi, boolean cellular, boolean ethernet, boolean metered,
                  Iterable<RouteInfo> routes) {
            this.active = active;
            this.vpn = vpn;
            this.wifi = wifi;
            this.cellular = cellular;
            this.ethernet = ethernet;
            this.metered = metered;
            this.routes = routes;
        }

        private String link() {
            return cellular || metered ? METERED : ethernet ? WIRED : wifi ? WIFI : UNKNOWN;
        }

        /** How specific this network's way to the PC is; -1 for none. */
        private int prefixToward(InetAddress host) {
            int best = -1;
            for (RouteInfo route : routes) {
                if (route.matches(host)) best = Math.max(best, route.getDestination().getPrefixLength());
            }
            return best;
        }

        /** The router and the local range, which stay the same whenever the device joins this network. */
        private String identity() {
            String router = "", range = "";
            for (RouteInfo route : routes) {
                InetAddress gateway = route.getGateway();
                boolean through = gateway != null && !gateway.isAnyLocalAddress();
                if (route.isDefaultRoute()) {
                    // IPv4 where there is one: an IPv6 range changes with the provider.
                    if (through && (router.isEmpty() || gateway instanceof Inet4Address)) router = text(gateway);
                } else if (!through && route.getDestination().getAddress() instanceof Inet4Address) {
                    String local = route.getDestination().toString();
                    if (range.isEmpty() || local.compareTo(range) < 0) range = local;
                }
            }
            return router + " " + range;
        }
    }

    private TipPlace() { }

    private static String text(InetAddress address) {
        String text = address.getHostAddress();
        int zone = text == null ? -1 : text.indexOf('%');
        return zone < 0 ? String.valueOf(text) : text.substring(0, zone);
    }

    /** The way to {@code host}, the address the stream really uses; null when it is not known. */
    @SuppressWarnings("deprecation")
    static Way way(Context context, InetAddress host) {
        ConnectivityManager connectivity = (ConnectivityManager) context.getSystemService(Context.CONNECTIVITY_SERVICE);
        if (connectivity == null || host == null) return null;
        List<Candidate> networks = new ArrayList<>();
        try {
            Network active = connectivity.getActiveNetwork();
            for (Network network : connectivity.getAllNetworks()) {
                NetworkCapabilities capabilities = connectivity.getNetworkCapabilities(network);
                LinkProperties link = connectivity.getLinkProperties(network);
                if (capabilities != null && link != null) {
                    networks.add(new Candidate(network.equals(active), capabilities, link));
                }
            }
        } catch (RuntimeException e) {
            return null;
        }
        return way(networks, host);
    }

    static Way way(List<Candidate> networks, InetAddress host) {
        // A path punched over the internet runs through an address of the app's own.
        boolean internet = InternetPlay.isTunnelAddress(host.getHostAddress());
        Candidate best = null, under = null;
        int bestPrefix = -1;
        for (Candidate network : networks) {
            int prefix = internet ? (network.active ? 0 : -1) : network.prefixToward(host);
            if (prefix >= 0 && (best == null || prefix > bestPrefix || prefix == bestPrefix && network.active)) {
                best = network;
                bestPrefix = prefix;
            }
            // What a VPN runs over: a network that is not metered goes first, as it does in Android.
            if (!network.vpn && !network.identity().startsWith(" ") && (under == null || under.link().equals(METERED))) {
                under = network;
            }
        }
        if (best == null) return null;
        String kind = internet ? "internet" : best.vpn ? "vpn" : "local";
        Candidate real = best.vpn && under != null ? under : best;
        return new Way(best.vpn && UNKNOWN.equals(best.link()) ? real.link() : best.link(), kind, real.identity());
    }

    /** The place of a record. {@code screen} is the display's identity, or null for one without a name. */
    static JSONObject json(String pcUuid, Way way, String screen, String decoder) throws JSONException {
        return new JSONObject().put("peer", pcUuid).put("network", way.mark).put("link", way.link)
                .put("screen", TipCalls.mark("screen", screen == null ? "" : screen))
                // An update of the system may bring other decoders under the same names, so it starts over.
                .put("system", TipCalls.mark("system", Build.FINGERPRINT))
                // Each codec has its own: only the streams with one codec have to share it.
                .put("decoder", TipCalls.mark("decoder", decoder == null ? "" : decoder));
    }
}
