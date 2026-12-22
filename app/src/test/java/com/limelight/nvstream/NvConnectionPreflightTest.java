/**
 * Unit tests for server address resolution in {@link NvConnectionPreflight}.
 */
package com.limelight.nvstream;

import com.limelight.R;
import com.limelight.nvstream.http.ComputerDetails;

import org.junit.Test;

import java.net.InetAddress;
import java.util.concurrent.atomic.AtomicInteger;

import static org.junit.Assert.assertEquals;

public class NvConnectionPreflightTest {
    @Test
    public void onlyAPersonBringsARemovedGuestBack() {
        StreamConfiguration byItself = new StreamConfiguration.Builder().setAutomaticReconnect(true).build();
        StreamConfiguration pressed = new StreamConfiguration.Builder().setResumeOnly(true).build();
        String removed = "The player removed you from the game";

        assertEquals(R.string.guest_removed, NvConnectionPreflight.guestStaysOut(byItself, removed));
        assertEquals(0, NvConnectionPreflight.guestStaysOut(pressed, removed));
        for (String other : new String[] {"", "the client's control stream timed out", "Encoder failed"}) {
            assertEquals(other, 0, NvConnectionPreflight.guestStaysOut(byItself, other));
        }
    }

    @Test
    public void singleResolvedAddressSkipsTcpProbe() throws Exception {
        ConnectionContext ctx = new ConnectionContext();
        ctx.serverAddress = new ComputerDetails.AddressTuple("host.test", 47989);
        InetAddress only = InetAddress.getByAddress("host.test", new byte[] {127, 0, 0, 1});
        AtomicInteger probes = new AtomicInteger();

        InetAddress picked = NvConnectionPreflight.resolveServerAddress(ctx, new NvConnectionPreflight.AddressLookup() {
            @Override
            public InetAddress[] resolveAll(String host) {
                return new InetAddress[] {only};
            }

            @Override
            public boolean probeReachable(InetAddress addr, int port, int timeoutMs) {
                probes.incrementAndGet();
                return true;
            }
        });

        assertEquals(only, picked);
        assertEquals("Single resolved address must not run a blocking TCP probe", 0, probes.get());
    }

    @Test
    public void multipleResolvedAddressesPickFirstReachableOrFallbackToFirst() throws Exception {
        ConnectionContext ctx = new ConnectionContext();
        ctx.serverAddress = new ComputerDetails.AddressTuple("multi.test", 47989);
        InetAddress unreachable = InetAddress.getByAddress("multi.test", new byte[] {10, 0, 0, 1});
        InetAddress reachable = InetAddress.getByAddress("multi.test", new byte[] {10, 0, 0, 2});
        AtomicInteger probes = new AtomicInteger();

        InetAddress picked = NvConnectionPreflight.resolveServerAddress(ctx, new NvConnectionPreflight.AddressLookup() {
            @Override
            public InetAddress[] resolveAll(String host) {
                return new InetAddress[] {unreachable, reachable};
            }

            @Override
            public boolean probeReachable(InetAddress addr, int port, int timeoutMs) {
                probes.incrementAndGet();
                return addr.equals(reachable);
            }
        });
        assertEquals(reachable, picked);
        assertEquals(2, probes.get());

        InetAddress fallback = NvConnectionPreflight.resolveServerAddress(ctx, new NvConnectionPreflight.AddressLookup() {
            @Override
            public InetAddress[] resolveAll(String host) {
                return new InetAddress[] {unreachable, reachable};
            }

            @Override
            public boolean probeReachable(InetAddress addr, int port, int timeoutMs) {
                return false;
            }
        });
        assertEquals(unreachable, fallback);
    }
}
