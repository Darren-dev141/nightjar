/** Offline tests for the Work session controller lifecycle, tickets, refusals and input release. */
package com.limelight.workstation;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.view.KeyEvent;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.limelight.nativeapi.HostEndpoint;
import com.limelight.nativeapi.NativeApiClient;
import com.limelight.nativeapi.NativeApiException;
import com.limelight.nativeapi.NativeApiFixtures;
import com.limelight.nativeapi.NativeWorkstation;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.jni.Json;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

/** Covers capability gating, read-only status, ticket attach, handoff detach and input release. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class WorkSessionControllerTest {
    private static final String STATUS_ACTIVE = "{"
            + "\"revision\":7,\"generation\":2,\"phase\":\"active\",\"ready\":true,"
            + "\"controller\":{\"role\":\"control\",\"device\":\"Laptop\",\"since_unix_ms\":1792303200000},"
            + "\"caller\":{\"role\":\"control\",\"wan\":false,\"control\":true,\"terminal\":true,"
            + "\"clipboard_read\":true,\"clipboard_write\":false,\"files_read\":true,\"files_write\":false,"
            + "\"notifications\":true,\"approval_required\":false,"
            + "\"peripherals\":[\"playback\"]},\"displays\":2,\"apps\":3}";

    private static final String TICKET_JSON = "{"
            + "\"result\":\"ticket\",\"request_id\":1,\"ticket\":{"
            + "\"attachment_token\":\"opaque-attachment\",\"generation\":2,\"role\":\"control\","
            + "\"scope\":\"e3f9c2a1b6d548e0\",\"work_alpn\":\"rubylight-work/1\",\"work_port\":47991}}";

    private static final String HANDOFF_RELEASED_JSON = "{"
            + "\"result\":\"ticket\",\"request_id\":2,\"ticket\":{"
            + "\"attachment_token\":\"retired-ticket\",\"generation\":2,\"role\":\"released\","
            + "\"scope\":\"e3f9c2a1b6d548e0\",\"work_alpn\":\"rubylight-work/1\",\"work_port\":47991}}";

    private static final String REFUSED_JSON = "{"
            + "\"result\":\"refused\",\"request_id\":3,\"reason\":\"confirm_required\","
            + "\"message\":\"Confirm that you want to end the workstation. Unsaved work may be lost.\"}";

    private final NativeApiFixtures.FakeTransport transport = new NativeApiFixtures.FakeTransport();
    private final WorkTestBridge bridge = new WorkTestBridge();
    private final RecordingHost host = new RecordingHost();
    private final byte[] certDer = new byte[]{1, 2, 3, 4};

    private NativeApiClient client() {
        ComputerDetails host = NativeApiFixtures.nativeHost("pc", "PC", true);
        HostEndpoint endpoint = HostEndpoint.of(host, "unique", NativeApiFixtures.crypto());
        return new NativeApiClient(transport, endpoint);
    }

    private WorkSessionController controller() {
        return new WorkSessionController(client(), bridge, certDer, host,
                Runnable::run, Runnable::run);
    }

    private Json.Obj body(int index) {
        return Json.parseObject(transport.arguments.get(index));
    }

    private void attachSession(WorkSessionController controller) {
        transport.reply("pc", "workstation.status", NativeApiFixtures.ok(STATUS_ACTIVE));
        controller.refresh(true);
        assertTrue(controller.isProjected());
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        controller.start();
        assertEquals(1, bridge.attachCount);
        assertEquals("opaque-attachment", controller.attachedTicketToken());
    }

    @Test
    public void capabilityGateNeverBindsOrCallsWithoutWorkstationControl() {
        WorkSessionController controller = controller();
        controller.refresh(false);
        assertFalse(controller.isProjected());
        assertTrue(host.bound.isEmpty());
        assertTrue(transport.calls.isEmpty());
        assertTrue(bridge.calls.isEmpty());

        // An explicit intent while control is unavailable is refused locally and contacts nothing.
        controller.start();
        assertTrue(transport.calls.isEmpty());
        assertEquals(1, host.errors.size());
        assertEquals("start", host.errors.get(0)[0]);
        assertFalse(controller.state().hasAttachment());
    }

    @Test
    public void restoreAndRefreshOnlyReadsStatusAndNeverStartsASession() {
        transport.reply("pc", "workstation.status", NativeApiFixtures.ok(STATUS_ACTIVE));
        WorkSessionController controller = controller();
        controller.refresh(true);
        assertEquals(Arrays.asList("pc|workstation.status"), transport.calls);
        assertEquals("", transport.arguments.get(0));
        assertTrue(controller.isProjected());
        assertEquals(1, host.bound.size());
        assertEquals(controller.state(), host.bound.get(0));
        assertTrue(controller.state().isActive());
        assertTrue(controller.state().grants().terminal);
        assertFalse(controller.state().hasAttachment());
        assertEquals(0, bridge.attachCount);
        assertTrue(bridge.calls.isEmpty());

        controller.refresh(true);
        assertEquals(2, transport.calls.size());
        assertEquals("pc|workstation.status", transport.calls.get(1));
        assertFalse("Refreshing must never start or watch a session",
                transport.calls.contains("pc|workstation.session"));
        assertEquals(0, bridge.attachCount);
    }

    @Test
    public void ticketAttachesBridgeWithPinnedCertAndSurfaces() {
        WorkSessionController controller = controller();
        attachSession(controller);
        assertEquals(2, transport.calls.size());
        Json.Obj start = body(1);
        assertEquals("start", start.getObject("action").getString("action"));
        assertEquals(1, start.getUnsignedLong("request_id"));
        assertEquals("opaque-attachment", bridge.attachedTicket);
        assertTrue(Arrays.equals(certDer, bridge.attachedCert));
        assertTrue(bridge.connected);
        assertEquals(Collections.singletonList(WorkSessionBridge.PresentationMode.WINDOW),
                bridge.presentationModes);
        assertEquals("opaque-attachment", bridge.attachedTicket);
        assertFalse(controller.toString().contains("opaque-attachment"));
        assertFalse(controller.state().toString().contains("opaque-attachment"));

        bridge.surfaces = Arrays.asList(
                new WorkSessionBridge.Surface(1, WorkSessionBridge.SurfaceKind.DISPLAY,
                        WorkSessionBridge.Surface.NO_APP, 10, 1920, 1080, true),
                new WorkSessionBridge.Surface(2, WorkSessionBridge.SurfaceKind.APPLICATION,
                        303, WorkSessionBridge.Surface.NO_DISPLAY, 1280, 720, false));
        List<WorkSessionBridge.Surface> surfaces = controller.pollSurfaces();
        assertEquals(2, surfaces.size());
        assertTrue(surfaces.get(0).isDisplay());
        assertTrue(surfaces.get(1).isApplication());
        assertEquals(303, surfaces.get(1).appId);
        assertTrue(bridge.calls.contains("pollSurfaces"));

        controller.setPresentationMode(WorkSessionBridge.PresentationMode.EXTERNAL);
        assertEquals(WorkSessionBridge.PresentationMode.EXTERNAL,
                bridge.presentationModes.get(bridge.presentationModes.size() - 1));
    }

    @Test
    public void failedAttachIsReportedAndNeverRetriedInALoop() {
        bridge.attachResult = false;
        WorkSessionController controller = controller();
        transport.reply("pc", "workstation.status", NativeApiFixtures.ok(STATUS_ACTIVE));
        controller.refresh(true);
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        controller.start();
        assertEquals(1, bridge.attachCount);
        assertNull(controller.attachedTicketToken());
        assertFalse(bridge.connected);
        assertEquals(1, host.errors.size());
        assertEquals("attach", host.errors.get(0)[0]);
        assertTrue(bridge.releaseInputCount >= 1);

        // A later state refresh does not loop on the same failed ticket.
        controller.applyStatusJson(Json.parseObject(STATUS_ACTIVE));
        assertEquals(1, bridge.attachCount);
    }

    @Test
    public void restartAndEndUseMonotonicRequestIdsAndReportStructuredRefusals() {
        WorkSessionController controller = controller();
        attachSession(controller);
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(REFUSED_JSON));
        controller.restart(false);
        assertEquals(3, transport.calls.size());
        Json.Obj restart = body(2);
        assertEquals("restart", restart.getObject("action").getString("action"));
        assertEquals(2, restart.getUnsignedLong("request_id"));
        assertEquals("opaque-attachment", restart.getString("attachment"));
        assertEquals(1, host.refusals.size());
        assertEquals("restart", host.refusals.get(0));
        assertNotNull(controller.state().lastRefusal());
        assertEquals("confirm_required", controller.state().lastRefusal().reason);
        assertTrue(bridge.releaseInputCount >= 1);

        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(REFUSED_JSON));
        controller.end(false);
        Json.Obj end = body(3);
        assertEquals("end", end.getObject("action").getString("action"));
        assertEquals(3, end.getUnsignedLong("request_id"));
        assertFalse(end.getObject("action").getBoolean("confirm_end"));
        assertEquals(2, host.refusals.size());
        assertEquals("end", host.refusals.get(1));
    }

    @Test
    public void handoffDetachesBridgeReleasesInputAndNeverAttachesReleasedTicket() {
        WorkSessionController controller = controller();
        attachSession(controller);
        assertTrue(controller.inputRouter().handleKeyEvent(
                new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A), true));
        assertEquals(1, controller.inputRouter().heldKeyCount());
        int releaseBefore = bridge.releaseInputCount;

        transport.reply("pc", "workstation.session",
                NativeApiFixtures.ok(HANDOFF_RELEASED_JSON));
        controller.handoff();

        Json.Obj handoff = body(2);
        assertEquals("handoff", handoff.getObject("action").getString("action"));
        assertEquals(2, handoff.getUnsignedLong("request_id"));
        assertEquals("opaque-attachment", handoff.getString("attachment"));
        assertEquals(1, bridge.attachCount);
        assertEquals("The released acknowledgement must never be attached",
                1, bridge.calls.stream().filter("attach"::equals).count());
        assertEquals("retired-ticket", controller.state().lastTicket().token);
        assertEquals("released", controller.state().lastTicket().role);
        assertFalse(controller.state().hasAttachment());
        assertNull(controller.attachedTicketToken());
        assertEquals(1, bridge.detachCount);
        assertFalse(bridge.isConnected());
        assertTrue("Held input must be released locally",
                bridge.releaseInputCount > releaseBefore);
        assertEquals(0, controller.inputRouter().heldKeyCount());
        assertEquals(0, controller.inputRouter().modifiers());
        assertFalse(bridge.calls.contains("retired-ticket"));
    }

    @Test
    public void refusedHandoffKeepsAttachmentAndOnlyReleasesHeldInput() {
        WorkSessionController controller = controller();
        attachSession(controller);
        assertTrue(controller.inputRouter().handleKeyEvent(
                new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_E), true));
        int releasesBefore = bridge.releaseInputCount;

        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(REFUSED_JSON));
        controller.handoff();

        assertEquals(1, host.refusals.size());
        assertEquals("handoff", host.refusals.get(0));
        assertEquals("A refused handoff must not detach the active session", 0, bridge.detachCount);
        assertTrue(bridge.isConnected());
        assertEquals("opaque-attachment", controller.attachedTicketToken());
        assertTrue(controller.state().hasAttachment());
        assertEquals("opaque-attachment", controller.state().lastTicket().token);
        assertTrue("Held input is still released on refusal",
                bridge.releaseInputCount > releasesBefore);
        assertEquals(0, controller.inputRouter().heldKeyCount());
    }

    @Test
    public void disconnectAlsoDetachesAndReleasesHeldInput() {
        WorkSessionController controller = controller();
        attachSession(controller);
        assertTrue(controller.inputRouter().handleKeyEvent(
                new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_B), true));
        transport.reply("pc", "workstation.session",
                NativeApiFixtures.ok(HANDOFF_RELEASED_JSON));
        controller.disconnect();
        assertEquals(1, bridge.attachCount);
        assertEquals(1, bridge.detachCount);
        assertNull(controller.attachedTicketToken());
        assertFalse(controller.state().hasAttachment());
        assertEquals(0, controller.inputRouter().heldKeyCount());
        assertTrue(bridge.releaseInputCount >= 1);
    }

    @Test
    public void status403RemainsOnTheUnboundPlaceholderAndDisablesProjection() {
        transport.reply("pc", "workstation.status", "{\"error\":{\"kind\":\"status\","
                + "\"message\":\"Workstation control is forbidden\",\"http_status\":403,"
                + "\"code\":\"forbidden\"}}");
        WorkSessionController controller = controller();
        controller.refresh(true);
        assertEquals(Collections.singletonList("pc|workstation.status"), transport.calls);
        assertFalse(controller.isProjected());
        assertEquals(2, host.bound.size());
        assertEquals(controller.state(), host.bound.get(0));
        assertNull(host.bound.get(1));
        assertEquals(1, host.errors.size());
        assertEquals("status", host.errors.get(0)[0]);
        assertEquals(403, host.errors.get(0)[2]);
        assertNull(controller.attachedTicketToken());
        assertEquals(0, bridge.attachCount);
        assertFalse(bridge.calls.contains("attach"));
        assertFalse(transport.calls.contains("pc|workstation.session"));
    }

    @Test
    public void transportErrorDetachesAndReleasesInputWithoutReattachingStaleTicket() {
        WorkSessionController controller = controller();
        attachSession(controller);
        assertTrue(controller.inputRouter().handleKeyEvent(
                new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_C), true));
        int releasesBefore = bridge.releaseInputCount;
        transport.reply("pc", "workstation.apps", "{\"error\":{\"kind\":\"status\","
                + "\"message\":\"Attachment revoked\",\"http_status\":403,"
                + "\"code\":\"forbidden\"}}");
        controller.refreshApps();

        assertEquals("apps", host.errors.get(host.errors.size() - 1)[0]);
        assertNull(controller.attachedTicketToken());
        assertEquals(1, bridge.attachCount);
        assertEquals(1, bridge.detachCount);
        assertFalse(bridge.isConnected());
        assertTrue(bridge.releaseInputCount > releasesBefore);
        assertEquals(0, controller.inputRouter().heldKeyCount());
        // The controller stays bound to the live state but never silently reattaches the revoked ticket.
        assertTrue(controller.isProjected());
        assertFalse(bridge.connected);
    }

    @Test
    public void focusLossReleasesInputAndTakeControlRestoresItTruthfully() {
        WorkSessionController controller = controller();
        attachSession(controller);
        assertTrue(controller.inputRouter().handleKeyEvent(
                new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_D), true));
        int releasesBefore = bridge.releaseInputCount;

        controller.onFocusLost();
        assertTrue(bridge.releaseInputCount > releasesBefore);
        assertEquals(0, controller.inputRouter().heldKeyCount());
        assertEquals(0, controller.inputRouter().modifiers());
        assertTrue(controller.inputRouter().isInputReleased());
        assertTrue(controller.state().isInputReleased());

        controller.takeInput();
        assertFalse(controller.inputRouter().isInputReleased());
        assertFalse(controller.state().isInputReleased());
    }

    @Test
    public void terminalIntentIsGatedByTheLiveGrant() {
        transport.reply("pc", "workstation.status", NativeApiFixtures.ok(
                "{\"revision\":1,\"generation\":1,\"phase\":\"active\",\"ready\":true,"
                        + "\"caller\":{\"role\":\"control\",\"control\":true,\"terminal\":false}}"));
        WorkSessionController controller = controller();
        controller.refresh(true);
        int errorsBefore = host.errors.size();
        controller.openTerminal();
        assertEquals(errorsBefore + 1, host.errors.size());
        assertEquals("terminal", host.errors.get(host.errors.size() - 1)[0]);
        assertEquals(1, transport.calls.size());
        assertFalse(transport.calls.contains("pc|workstation.manage"));
    }

    @Test
    public void releasedProviderDoesNotLeakIntoStringsAndControllerReleaseDetaches() {
        WorkSessionController controller = controller();
        attachSession(controller);
        controller.release();
        assertEquals(1, bridge.detachCount);
        assertFalse(bridge.isConnected());
        assertNull(host.bound.get(host.bound.size() - 1));
        assertFalse(controller.toString().contains("opaque"));
        assertEquals(1, bridge.attachCount);
    }

    @Test
    public void securityKeyChannelIsGatedByCapabilityAndGrantAndCancelsOnPauseAndRevocation() {
        final java.util.ArrayDeque<WorkSessionBridge.WebAuthnMessage> messages =
                new java.util.ArrayDeque<>();
        final List<String> ops = new ArrayList<>();
        final List<byte[]> cancels = new ArrayList<>();
        final byte[][] responded = {null};
        WorkTestBridge stub = new WorkTestBridge() {
            @Override
            public boolean controlChannel(@NonNull String opJson) {
                ops.add(opJson);
                return true;
            }

            @Override
            public WorkSessionBridge.WebAuthnMessage pollWebAuthn() {
                return messages.pollFirst();
            }

            @Override
            public boolean respondWebAuthn(@NonNull byte[] ceremonyId,
                                           @NonNull byte[] cborResponse) {
                responded[0] = cborResponse.clone();
                return true;
            }

            @Override
            public boolean cancelWebAuthn(@NonNull byte[] ceremonyId) {
                cancels.add(ceremonyId.clone());
                return true;
            }
        };
        final int[] performed = {0};
        final WorkWebAuthnBridge.Authenticator.Callback[] callback = {null};
        WorkWebAuthnBridge.Authenticator authenticator = new WorkWebAuthnBridge.Authenticator() {
            @Override
            public void perform(@NonNull WorkWebAuthnBridge.Request request,
                                @NonNull Callback cb) {
                performed[0]++;
                callback[0] = cb;
            }

            @Override
            public void cancel() {
            }
        };
        WorkWebAuthnBridge webAuthn = new WorkWebAuthnBridge(stub, authenticator, "Studio PC");
        host.hostName = "Studio PC";
        WorkSessionController controller = new WorkSessionController(
                client(), stub, certDer, host, Runnable::run, Runnable::run,
                null, null, null, webAuthn);
        String upgraded = STATUS_ACTIVE
                .replace("\"peripherals\":[\"playback\"]",
                        "\"peripherals\":[\"playback\",\"security_key\"]")
                .replace("\"displays\":2",
                        "\"capabilities\":{\"security_key\":true},\"displays\":2");
        transport.reply("pc", "workstation.status", NativeApiFixtures.ok(upgraded));
        controller.refresh(true);
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        controller.start();
        assertTrue(controller.isConnected());
        assertTrue(ops.contains("{\"op\":\"begin_webauthn\"}"));
        assertTrue(webAuthn.isEnabled());

        byte[] id = new byte[16];
        Arrays.fill(id, (byte) 0x4a);
        byte[] requestCbor = new byte[]{0x02, (byte) 0xa1, 0x01, 0x02};
        byte[] responseCbor = new byte[]{0x00, (byte) 0xa1, 0x02, 0x03};
        messages.addLast(WorkSessionBridge.WebAuthnMessage.request(
                id, "github.com", 30_000, requestCbor));
        controller.pollSurfaces();
        assertNotNull(webAuthn.prompt());
        assertEquals("Studio PC is asking for a security key for github.com",
                webAuthn.prompt().message());
        assertEquals(0, performed[0]);
        webAuthn.approve();
        assertEquals(1, performed[0]);
        callback[0].onResponse(responseCbor.clone());
        assertTrue(Arrays.equals(responseCbor, responded[0]));
        assertNull(webAuthn.prompt());

        // Backgrounding cancels a visible prompt and notifies the host.
        messages.addLast(WorkSessionBridge.WebAuthnMessage.request(
                id, "github.com", 30_000, requestCbor));
        controller.pollSurfaces();
        assertNotNull(webAuthn.prompt());
        controller.onPause();
        assertNull(webAuthn.prompt());
        assertEquals(1, cancels.size());
        assertTrue(Arrays.equals(id, cancels.get(0)));

        // Revoking grant.security_key closes the channel and dismisses any prompt.
        controller.onResume();
        messages.addLast(WorkSessionBridge.WebAuthnMessage.request(
                id, "github.com", 30_000, requestCbor));
        controller.pollSurfaces();
        assertNotNull(webAuthn.prompt());
        controller.applyStatusJson(Json.parseObject(STATUS_ACTIVE));
        assertNull(webAuthn.prompt());
        assertTrue(ops.contains("{\"op\":\"stop_webauthn\"}"));
        assertFalse(webAuthn.isEnabled());
        controller.release();
        assertEquals(1, stub.detachCount);
    }

    private static final class RecordingHost implements WorkSessionController.Host {
        final List<WorkHostState> bound = new ArrayList<>();
        final List<String> refusals = new ArrayList<>();
        final List<Object[]> errors = new ArrayList<>();
        @Nullable String hostName;

        @Override
        public String hostName() {
            return hostName;
        }

        @Override
        public void bindWorkState(@Nullable WorkHostState state) {
            bound.add(state);
        }

        @Override
        public void onWorkRefusal(@NonNull String action,
                                  @NonNull NativeWorkstation.Refused refusal) {
            refusals.add(action);
        }

        @Override
        public void onWorkError(@NonNull String action, @NonNull NativeApiException error) {
            errors.add(new Object[]{action, error.getMessage(), error.getHttpStatus()});
        }
    }
}
