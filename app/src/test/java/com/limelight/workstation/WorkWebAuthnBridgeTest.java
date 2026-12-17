/** Offline tests for the Work WebAuthn prompt/approval/abort state machine. */
package com.limelight.workstation;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import org.junit.Test;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** Covers explicit approval, zero silent signing, and every cancellation path. */
public class WorkWebAuthnBridgeTest {
    private static final byte[] CEREMONY_A = filled(16, (byte) 0x6b);
    private static final byte[] CEREMONY_B = filled(16, (byte) 0x7c);
    private static final byte[] REQUEST_CBOR = new byte[]{0x02, (byte) 0xa2, 0x01, 0x61, 0x78};
    private static final byte[] RESPONSE_CBOR = new byte[]{0x00, (byte) 0xa1, 0x02, 0x41, 0x09};

    private static byte[] filled(int length, byte value) {
        byte[] bytes = new byte[length];
        Arrays.fill(bytes, value);
        return bytes;
    }

    private static final class FakeTransport extends WorkTestBridge {
        final ArrayDeque<WorkSessionBridge.WebAuthnMessage> messages = new ArrayDeque<>();
        final List<byte[]> cancelled = new ArrayList<>();
        boolean respondResult = true;
        byte[] respondedId;
        byte[] respondedCbor;

        FakeTransport() {
            connected = true;
        }

        void enqueueRequest(byte[] ceremonyId, String rpId, int timeoutMs, byte[] cbor) {
            messages.addLast(WorkSessionBridge.WebAuthnMessage.request(
                    ceremonyId, rpId, timeoutMs, cbor));
        }

        void enqueueHostCancel(byte[] ceremonyId, String reason) {
            messages.addLast(WorkSessionBridge.WebAuthnMessage.cancel(ceremonyId, reason));
        }

        @Nullable
        @Override
        public WebAuthnMessage pollWebAuthn() {
            return messages.pollFirst();
        }

        @Override
        public boolean respondWebAuthn(@NonNull byte[] ceremonyId, @NonNull byte[] cborResponse) {
            respondedId = ceremonyId.clone();
            respondedCbor = cborResponse.clone();
            return respondResult;
        }

        @Override
        public boolean cancelWebAuthn(@NonNull byte[] ceremonyId) {
            cancelled.add(ceremonyId.clone());
            return true;
        }
    }

    private static final class FakeAuthenticator implements WorkWebAuthnBridge.Authenticator {
        int performCount;
        int cancelCount;
        @Nullable WorkWebAuthnBridge.Request lastRequest;
        @Nullable Callback lastCallback;

        @Override
        public void perform(@NonNull WorkWebAuthnBridge.Request request,
                            @NonNull Callback callback) {
            performCount++;
            lastRequest = request;
            lastCallback = callback;
        }

        @Override
        public void cancel() {
            cancelCount++;
        }
    }

    private static final class Fixture {
        final FakeTransport transport = new FakeTransport();
        final FakeAuthenticator authenticator = new FakeAuthenticator();
        final List<String> events = new ArrayList<>();
        final WorkWebAuthnBridge bridge = new WorkWebAuthnBridge(
                transport, authenticator, "Studio PC", ignored -> events.add("changed"));

        Fixture() {
            bridge.setEnabled(true);
        }

        void receiveRequest() {
            transport.enqueueRequest(CEREMONY_A, "github.com", 30_000, REQUEST_CBOR);
            bridge.poll();
        }

        void approveInFlight() {
            bridge.approve();
            assertNotNull(authenticator.lastCallback);
        }
    }

    @Test
    public void incomingRequestShowsBannerAndNeverSignsBeforeExplicitApproval() {
        Fixture f = new Fixture();
        f.receiveRequest();

        WorkWebAuthnBridge.Prompt prompt = f.bridge.prompt();
        assertNotNull(prompt);
        assertEquals("Studio PC is asking for a security key for github.com", prompt.message());
        assertEquals("github.com", prompt.rpId);
        assertEquals(30_000, prompt.timeoutMs);
        assertTrue(prompt.awaitingApproval);
        assertTrue(prompt.detail().contains("Confirm to use a security key"));
        assertTrue(f.bridge.isAwaitingApproval());
        assertEquals(0, f.authenticator.performCount);
        assertTrue(f.transport.cancelled.isEmpty());
        assertFalse(f.events.isEmpty());
        assertFalse(f.bridge.toString().contains("6b6b6b"));

        // Duplicate polling of the same pending ceremony is idempotent.
        f.transport.enqueueRequest(CEREMONY_A, "github.com", 30_000, REQUEST_CBOR);
        f.bridge.poll();
        assertTrue(f.bridge.isAwaitingApproval());
        assertEquals(0, f.authenticator.performCount);

        f.bridge.approve();
        assertEquals(1, f.authenticator.performCount);
        assertTrue(f.bridge.isInFlight());
        WorkWebAuthnBridge.Prompt inFlight = f.bridge.prompt();
        assertNotNull(inFlight);
        assertFalse(inFlight.awaitingApproval);
        assertTrue(inFlight.detail().contains("Touch your security key"));
        assertNotNull(f.authenticator.lastRequest);
        assertEquals("github.com", f.authenticator.lastRequest.rpId());
        assertEquals(30_000, f.authenticator.lastRequest.timeoutMs());
        assertArrayEquals(CEREMONY_A, f.authenticator.lastRequest.ceremonyId());
        assertArrayEquals(REQUEST_CBOR, f.authenticator.lastRequest.cbor());
        assertFalse(f.authenticator.lastRequest.toString().contains("a2"));

        assertNotNull(f.authenticator.lastCallback);
        f.authenticator.lastCallback.onResponse(RESPONSE_CBOR.clone());
        assertNull(f.bridge.prompt());
        assertEquals(WorkWebAuthnBridge.State.IDLE, f.bridge.state());
        assertArrayEquals(CEREMONY_A, f.transport.respondedId);
        assertArrayEquals(RESPONSE_CBOR, f.transport.respondedCbor);
        assertTrue(f.transport.cancelled.isEmpty());
    }

    @Test
    public void approveThenAuthenticatorErrorCancelsAndLateCallbacksAreIgnored() {
        Fixture f = new Fixture();
        f.receiveRequest();
        f.approveInFlight();
        f.authenticator.lastCallback.onResponse(new byte[0]);
        assertEquals(WorkWebAuthnBridge.State.IDLE, f.bridge.state());
        assertNull(f.bridge.prompt());
        assertEquals(1, f.transport.cancelled.size());
        assertArrayEquals(CEREMONY_A, f.transport.cancelled.get(0));
        assertNull(f.transport.respondedId);

        // Oversized response is refused as well.
        Fixture large = new Fixture();
        large.receiveRequest();
        large.approveInFlight();
        large.authenticator.lastCallback.onResponse(
                new byte[WorkWebAuthnBridge.MAX_PAYLOAD_BYTES + 1]);
        assertEquals(WorkWebAuthnBridge.State.IDLE, large.bridge.state());
        assertEquals(1, large.transport.cancelled.size());

        // Error callback cancels.
        Fixture error = new Fixture();
        error.receiveRequest();
        error.approveInFlight();
        error.authenticator.lastCallback.onError("no key");
        assertEquals(WorkWebAuthnBridge.State.IDLE, error.bridge.state());
        assertEquals(1, error.transport.cancelled.size());
    }

    @Test
    public void failedResponseSendStillClearsPromptAndRequestsCancel() {
        Fixture f = new Fixture();
        f.receiveRequest();
        f.transport.respondResult = false;
        f.approveInFlight();
        f.authenticator.lastCallback.onResponse(RESPONSE_CBOR.clone());
        assertNull(f.bridge.prompt());
        assertEquals(WorkWebAuthnBridge.State.IDLE, f.bridge.state());
        assertEquals(1, f.transport.cancelled.size());
        assertArrayEquals(CEREMONY_A, f.transport.cancelled.get(0));
    }

    @Test
    public void lateAuthenticatorCallbackAfterUserCancelIsDropped() {
        Fixture f = new Fixture();
        f.receiveRequest();
        f.approveInFlight();
        WorkWebAuthnBridge.Authenticator.Callback stale = f.authenticator.lastCallback;
        f.bridge.cancel();
        assertEquals(WorkWebAuthnBridge.State.IDLE, f.bridge.state());
        assertEquals(1, f.authenticator.cancelCount);
        assertEquals(1, f.transport.cancelled.size());
        stale.onResponse(RESPONSE_CBOR.clone());
        stale.onError("late");
        assertNull(f.transport.respondedId);
        assertEquals(WorkWebAuthnBridge.State.IDLE, f.bridge.state());
        assertEquals(1, f.transport.cancelled.size());
    }

    private interface AbortAction {
        void run(WorkWebAuthnBridge bridge);
    }

    private static void assertAbortsAwaitingAndInFlight(String label, AbortAction action) {
        // Awaiting approval: no authenticator.cancel needed, but banner clears and host cancelled.
        Fixture awaiting = new Fixture();
        awaiting.receiveRequest();
        action.run(awaiting.bridge);
        assertEquals(label, WorkWebAuthnBridge.State.IDLE, awaiting.bridge.state());
        assertNull(label, awaiting.bridge.prompt());
        assertEquals(label, 0, awaiting.authenticator.performCount);
        assertEquals(label, 1, awaiting.transport.cancelled.size());
        assertArrayEquals(label, CEREMONY_A, awaiting.transport.cancelled.get(0));

        // In flight: platform authenticator is cancelled too.
        Fixture inFlight = new Fixture();
        inFlight.receiveRequest();
        inFlight.approveInFlight();
        action.run(inFlight.bridge);
        assertEquals(label, WorkWebAuthnBridge.State.IDLE, inFlight.bridge.state());
        assertNull(label, inFlight.bridge.prompt());
        assertEquals(label, 1, inFlight.authenticator.cancelCount);
        assertEquals(label, 1, inFlight.transport.cancelled.size());
        assertArrayEquals(label, CEREMONY_A, inFlight.transport.cancelled.get(0));
    }

    @Test
    public void cancelBackgroundFocusHandoffConnectionRevocationIsolationAndDetachAbortImmediately() {
        assertAbortsAwaitingAndInFlight("user cancel", WorkWebAuthnBridge::cancel);
        assertAbortsAwaitingAndInFlight("background", WorkWebAuthnBridge::onBackground);
        assertAbortsAwaitingAndInFlight("focus lost", WorkWebAuthnBridge::onFocusLost);
        assertAbortsAwaitingAndInFlight("handoff", WorkWebAuthnBridge::onHandoff);
        assertAbortsAwaitingAndInFlight("connection lost", WorkWebAuthnBridge::onConnectionLost);
        assertAbortsAwaitingAndInFlight("grant revoked", WorkWebAuthnBridge::onGrantRevoked);
        assertAbortsAwaitingAndInFlight("isolation lost", WorkWebAuthnBridge::onIsolationLost);
        assertAbortsAwaitingAndInFlight("detach", WorkWebAuthnBridge::detach);
        assertAbortsAwaitingAndInFlight("disabled", bridge -> bridge.setEnabled(false));

        Fixture detached = new Fixture();
        detached.bridge.detach();
        assertFalse(detached.bridge.isEnabled());
        detached.transport.enqueueRequest(CEREMONY_A, "github.com", 30_000, REQUEST_CBOR);
        detached.bridge.poll();
        assertNull(detached.bridge.prompt());
        assertEquals(0, detached.authenticator.performCount);
    }

    @Test
    public void hostCancelMatchesExactCeremonyDismissesBannerAndDoesNotEchoCancel() {
        Fixture f = new Fixture();
        f.receiveRequest();
        f.transport.enqueueHostCancel(CEREMONY_B, "timeout");
        f.bridge.poll();
        assertTrue(f.bridge.isAwaitingApproval());
        assertTrue(f.transport.cancelled.isEmpty());

        f.transport.enqueueHostCancel(CEREMONY_A, "timeout");
        f.bridge.poll();
        assertNull(f.bridge.prompt());
        assertEquals(WorkWebAuthnBridge.State.IDLE, f.bridge.state());
        assertTrue(f.transport.cancelled.isEmpty());
        assertEquals(0, f.authenticator.cancelCount);

        // Host cancel during an approved in-flight ceremony cancels the authenticator.
        Fixture inFlight = new Fixture();
        inFlight.receiveRequest();
        inFlight.approveInFlight();
        inFlight.transport.enqueueHostCancel(CEREMONY_A, "timeout");
        inFlight.bridge.poll();
        assertNull(inFlight.bridge.prompt());
        assertEquals(1, inFlight.authenticator.cancelCount);
        assertTrue(inFlight.transport.cancelled.isEmpty());
    }

    @Test
    public void invalidAndConcurrentRequestsNeverPromptOrSign() {
        Fixture f = new Fixture();
        f.bridge.setEnabled(false);
        f.transport.enqueueRequest(CEREMONY_A, "github.com", 30_000, REQUEST_CBOR);
        f.bridge.poll();
        assertNull(f.bridge.prompt());
        assertTrue(f.transport.cancelled.isEmpty());

        Fixture invalid = new Fixture();
        invalid.transport.enqueueRequest(new byte[16], "github.com", 30_000, REQUEST_CBOR);
        invalid.transport.enqueueRequest(new byte[]{1, 2}, "github.com", 30_000, REQUEST_CBOR);
        invalid.transport.enqueueRequest(CEREMONY_A, "bad rp", 30_000, REQUEST_CBOR);
        invalid.transport.enqueueRequest(CEREMONY_A, "git/hub.com", 30_000, REQUEST_CBOR);
        invalid.transport.enqueueRequest(CEREMONY_A, "github.com", 0, REQUEST_CBOR);
        invalid.transport.enqueueRequest(CEREMONY_A, "github.com", 120_001, REQUEST_CBOR);
        invalid.transport.enqueueRequest(CEREMONY_A, "github.com", 30_000, new byte[0]);
        invalid.transport.enqueueRequest(CEREMONY_A, "github.com", 30_000,
                new byte[WorkWebAuthnBridge.MAX_PAYLOAD_BYTES + 1]);
        for (int i = 0; i < 8; i++) invalid.bridge.poll();
        assertNull(invalid.bridge.prompt());
        assertEquals(0, invalid.authenticator.performCount);
        assertFalse(invalid.transport.cancelled.isEmpty());
        for (byte[] id : invalid.transport.cancelled) {
            assertArrayEquals(CEREMONY_A, id);
        }

        Fixture concurrent = new Fixture();
        concurrent.receiveRequest();
        concurrent.transport.enqueueRequest(CEREMONY_B, "gitlab.com", 20_000, REQUEST_CBOR);
        concurrent.bridge.poll();
        assertNotNull(concurrent.bridge.prompt());
        assertEquals("github.com", concurrent.bridge.prompt().rpId);
        assertEquals(1, concurrent.transport.cancelled.size());
        assertArrayEquals(CEREMONY_B, concurrent.transport.cancelled.get(0));
        assertEquals(0, concurrent.authenticator.performCount);
    }

    @Test
    public void androidAuthenticatorDegradesGracefullyWithoutPlatformContext() {
        FakeTransport transport = new FakeTransport();
        WorkWebAuthnBridge bridge = new WorkWebAuthnBridge(
                transport, new WorkWebAuthnBridge.AndroidAuthenticator(null), "Studio PC");
        bridge.setEnabled(true);
        transport.enqueueRequest(CEREMONY_A, "github.com", 30_000, REQUEST_CBOR);
        bridge.poll();
        assertTrue(bridge.isAwaitingApproval());
        bridge.approve();
        assertEquals(WorkWebAuthnBridge.State.IDLE, bridge.state());
        assertNull(bridge.prompt());
        assertEquals(1, transport.cancelled.size());
        assertArrayEquals(CEREMONY_A, transport.cancelled.get(0));
    }

    @Test
    public void pcNameIsSanitizedForBannerCopy() {
        FakeTransport fallbackTransport = new FakeTransport();
        WorkWebAuthnBridge fallback = new WorkWebAuthnBridge(
                fallbackTransport, new FakeAuthenticator(), " \n\t ");
        fallback.setEnabled(true);
        fallbackTransport.enqueueRequest(CEREMONY_A, "github.com", 30_000, REQUEST_CBOR);
        fallback.poll();
        assertNotNull(fallback.prompt());
        assertEquals("This PC is asking for a security key for github.com",
                fallback.prompt().message());

        FakeTransport transport = new FakeTransport();
        WorkWebAuthnBridge sanitized = new WorkWebAuthnBridge(
                transport, new FakeAuthenticator(), "\u0001Studio\r\nPC\u0002");
        sanitized.setEnabled(true);
        transport.enqueueRequest(CEREMONY_A, "github.com", 30_000, REQUEST_CBOR);
        sanitized.poll();
        assertNotNull(sanitized.prompt());
        assertEquals("StudioPC is asking for a security key for github.com",
                sanitized.prompt().message());
    }
}
