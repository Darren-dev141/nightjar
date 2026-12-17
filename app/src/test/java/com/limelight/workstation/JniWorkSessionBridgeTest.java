/** Offline tests for the JNI Work session bridge JSON, workspace handle and teardown paths. */
package com.limelight.workstation;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import com.limelight.nativeapi.HostEndpoint;
import com.limelight.nativeapi.NativeWorkstation;
import com.limelight.nvstream.jni.Json;

import org.junit.Test;

import java.lang.reflect.Constructor;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** Exercises the bridge without loading {@code nightjar_core} through a recording native fake. */
public class JniWorkSessionBridgeTest {
    private static final String TOKEN = "secret-attachment-token-do-not-leak";
    private static final String HOST_PEM =
            "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
    private static final byte[] CLIENT_CERT = {1, 2, 3};
    private static final byte[] CLIENT_KEY = {9, 8, 7, 6};
    private static final String SNAPSHOT_WITH_SURFACES = "{"
            + "\"phase\":\"attached\",\"role\":\"control\",\"generation\":5,\"revision\":3,"
            + "\"workspace_handle\":22,\"focused\":{\"window\":7,\"incarnation\":9},"
            + "\"held_input_count\":0,\"channels_live\":true,\"active_transfers\":0,"
            + "\"surfaces\":["
            + "{\"window\":7,\"incarnation\":9,\"kind\":\"application\",\"parent\":null,"
            + "\"modal\":false,\"x\":0,\"y\":0,\"width\":1280,\"height\":720,"
            + "\"scale_pct\":100,\"focused\":true},"
            + "{\"window\":8,\"incarnation\":10,\"kind\":\"monitor\",\"parent\":null,"
            + "\"modal\":false,\"x\":0,\"y\":0,\"width\":1920,\"height\":1080,"
            + "\"scale_pct\":100,\"focused\":false}]}";

    private static final class RecordingNative implements JniWorkSessionBridge.NativeBridge {
        final List<String> calls = new ArrayList<>();
        String openReply = "{\"ok\":{\"handle\":11,\"workspace_handle\":22,\"generation\":5,"
                + "\"role\":\"control\",\"phase\":\"attached\"}}";
        String closeReply = "{\"ok\":{\"closed\":true,\"released_count\":1,\"phase\":\"detached\"}}";
        String surfacesReply = "{\"ok\":{\"phase\":\"attached\",\"role\":\"control\","
                + "\"generation\":5,\"revision\":0,\"workspace_handle\":22,\"focused\":null,"
                + "\"held_input_count\":0,\"channels_live\":true,\"active_transfers\":0,"
                + "\"surfaces\":[]}}";
        String pollReply = "{\"ok\":{\"event\":\"none\",\"service\":null,"
                + "\"phase\":\"attached\",\"workspace_handle\":22}}";
        String keyReply = "{\"ok\":true}";
        String pointerReply = "{\"ok\":true}";
        String releaseReply = "{\"ok\":{\"released_count\":2,\"held_input_count\":0}}";
        String applyReply;
        String focusReply;
        String controlReply;
        String peekVideoReply = "{\"ok\":null}";
        String drainVideoReply = "{\"ok\":null}";
        String drainAudioReply = "{\"ok\":0}";
        String pollClipboardReply = "{\"ok\":null}";
        String copyClipboardReply = "{\"ok\":{\"phase\":\"attached\",\"surfaces\":[]}}";
        String pollWebAuthnReply = "{\"ok\":null}";
        String respondWebAuthnReply = "{\"ok\":true}";
        String cancelWebAuthnReply = "{\"ok\":true}";
        long pollWebAuthnHandle;
        int pollWebAuthnCount;
        long respondWebAuthnHandle;
        int respondWebAuthnCount;
        byte[] respondedCeremonyId;
        byte[] respondedCbor;
        long cancelWebAuthnHandle;
        int cancelWebAuthnCount;
        byte[] cancelledCeremonyId;
        byte[] drainVideoPayload = "frame".getBytes(java.nio.charset.StandardCharsets.UTF_8);
        short[] drainAudioPayload = {1, 2, 3, 4};
        byte[] drainedVideo;
        short[] drainedAudio;
        String copiedText;
        int peekVideoCount;
        int drainVideoCount;
        int drainAudioCount;
        int pollClipboardCount;
        int copyClipboardCount;

        Object[] open;
        long closeHandle;
        String closeReason;
        int closeCount;
        long surfacesHandle;
        long pollHandle;
        long keyHandle;
        int keyCode;
        boolean keyDown;
        long pointerHandle;
        long pointerWindow;
        long pointerIncarnation;
        int pointerViewWidth;
        int pointerViewHeight;
        float pointerX;
        float pointerY;
        int pointerAction;
        int pointerButton;
        int pointerCount;
        long releaseHandle;
        String controlJson;

        @Override
        public String open(String address, int httpPort, int httpsPort, int workPort,
                           String serverCertificatePem, String uniqueId,
                           byte[] clientCertificateDer, byte[] clientPrivateKeyPkcs8,
                           String attachmentToken, long generation, String role, String scope,
                           boolean workspacesOffered) {
            calls.add("open");
            open = new Object[]{address, httpPort, httpsPort, workPort, serverCertificatePem,
                    uniqueId, clientCertificateDer, clientPrivateKeyPkcs8, attachmentToken,
                    generation, role, scope, workspacesOffered};
            return openReply;
        }

        @Override
        public String close(long handle, String reason) {
            calls.add("close");
            closeCount++;
            closeHandle = handle;
            closeReason = reason;
            return closeReply;
        }

        @Override
        public String surfaces(long handle) {
            calls.add("surfaces");
            surfacesHandle = handle;
            return surfacesReply;
        }

        @Override
        public String applySnapshot(long handle, String snapshotJson) {
            calls.add("applySnapshot");
            return applyReply;
        }

        @Override
        public String focusSurface(long handle, long windowId, long incarnation) {
            calls.add("focusSurface");
            return focusReply;
        }

        @Override
        public String sendKey(long handle, int hidCode, boolean down) {
            calls.add("sendKey");
            keyHandle = handle;
            keyCode = hidCode;
            keyDown = down;
            return keyReply;
        }

        @Override
        public String sendPointer(long handle, long windowId, long incarnation, int viewWidth,
                                  int viewHeight, float x, float y, int actionCode, int button) {
            calls.add("sendPointer");
            pointerCount++;
            pointerHandle = handle;
            pointerWindow = windowId;
            pointerIncarnation = incarnation;
            pointerViewWidth = viewWidth;
            pointerViewHeight = viewHeight;
            pointerX = x;
            pointerY = y;
            pointerAction = actionCode;
            pointerButton = button;
            return pointerReply;
        }

        @Override
        public String releaseInput(long handle) {
            calls.add("releaseInput");
            releaseHandle = handle;
            return releaseReply;
        }

        @Override
        public String poll(long handle) {
            calls.add("poll");
            pollHandle = handle;
            return pollReply;
        }

        @Override
        public String controlChannel(long handle, String opJson) {
            calls.add("controlChannel");
            controlJson = opJson;
            return controlReply;
        }

        @Override
        public String peekVideoFrame(long handle) {
            calls.add("peekVideoFrame");
            peekVideoCount++;
            return peekVideoReply;
        }

        @Override
        public String drainVideoFrame(long handle, byte[] out) {
            calls.add("drainVideoFrame");
            drainVideoCount++;
            drainedVideo = out;
            if (drainVideoReply != null && drainedVideo != null
                    && drainVideoPayload != null && drainedVideo.length >= drainVideoPayload.length) {
                System.arraycopy(drainVideoPayload, 0, drainedVideo, 0,
                        drainVideoPayload.length);
            }
            return drainVideoReply;
        }

        @Override
        public String drainAudioBlock(long handle, short[] out) {
            calls.add("drainAudioBlock");
            drainAudioCount++;
            drainedAudio = out;
            if (drainAudioReply != null && drainedAudio != null
                    && drainAudioPayload != null && drainedAudio.length >= drainAudioPayload.length) {
                System.arraycopy(drainAudioPayload, 0, drainedAudio, 0,
                        drainAudioPayload.length);
            }
            return drainAudioReply;
        }

        @Override
        public String pollClipboard(long handle) {
            calls.add("pollClipboard");
            pollClipboardCount++;
            return pollClipboardReply;
        }

        @Override
        public String copyClipboardText(long handle, String text) {
            calls.add("copyClipboardText");
            copyClipboardCount++;
            copiedText = text;
            return copyClipboardReply;
        }

        @Override
        public String pollWebAuthn(long handle) {
            calls.add("pollWebAuthn");
            pollWebAuthnCount++;
            pollWebAuthnHandle = handle;
            return pollWebAuthnReply;
        }

        @Override
        public String respondWebAuthn(long handle, byte[] ceremonyId, byte[] cborResponse) {
            calls.add("respondWebAuthn");
            respondWebAuthnCount++;
            respondWebAuthnHandle = handle;
            respondedCeremonyId = ceremonyId == null ? null : ceremonyId.clone();
            respondedCbor = cborResponse == null ? null : cborResponse.clone();
            return respondWebAuthnReply;
        }

        @Override
        public String cancelWebAuthn(long handle, byte[] ceremonyId) {
            calls.add("cancelWebAuthn");
            cancelWebAuthnCount++;
            cancelWebAuthnHandle = handle;
            cancelledCeremonyId = ceremonyId == null ? null : ceremonyId.clone();
            return cancelWebAuthnReply;
        }
    }

    private static HostEndpoint endpoint() {
        return new HostEndpoint("host-uuid", "192.168.1.2", 47989, 47984, HOST_PEM,
                "unique-id", CLIENT_CERT, CLIENT_KEY);
    }

    private static NativeWorkstation.AttachmentTicket ticket(String token, String alpn, int port)
            throws Exception {
        Constructor<NativeWorkstation.AttachmentTicket> ctor =
                NativeWorkstation.AttachmentTicket.class.getDeclaredConstructor(Json.Obj.class);
        ctor.setAccessible(true);
        Json.Obj json = Json.obj()
                .put("attachment_token", token)
                .put("generation", 5L)
                .put("role", "control")
                .put("scope", "42")
                .put("work_alpn", alpn)
                .put("work_port", port);
        return ctor.newInstance(json);
    }

    private static NativeWorkstation.AttachmentTicket ticket() throws Exception {
        return ticket(TOKEN, NativeWorkstation.WORK_ALPN, 47999);
    }

    @Test public void webAuthnPollParsesRequestAndCancelAndForwardsResponseAndCancel()
            throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);
        assertTrue(bridge.attach(ticket(), new byte[0]));
        byte[] ceremony = new byte[16];
        for (int i = 0; i < ceremony.length; i++) ceremony[i] = (byte) (0x60 + i);
        byte[] cbor = new byte[]{0x02, (byte) 0xa1, 0x01, 0x02};
        String idB64 = java.util.Base64.getEncoder().encodeToString(ceremony);
        String cborB64 = java.util.Base64.getEncoder().encodeToString(cbor);

        assertNull(bridge.pollWebAuthn());
        nativeBridge.pollWebAuthnReply = "{\"ok\":{\"event\":\"request\","
                + "\"ceremony_id\":\"" + idB64 + "\",\"rp_id\":\"github.com\","
                + "\"timeout_ms\":30000,\"cbor_b64\":\"" + cborB64 + "\"}}";
        WorkSessionBridge.WebAuthnMessage request = bridge.pollWebAuthn();
        assertNotNull(request);
        assertEquals(WorkSessionBridge.WebAuthnMessage.Kind.REQUEST, request.kind);
        assertEquals("github.com", request.rpId);
        assertEquals(30000, request.timeoutMs);
        assertTrue(Arrays.equals(ceremony, request.ceremonyId()));
        assertTrue(Arrays.equals(cbor, request.cbor()));
        assertEquals(11L, nativeBridge.pollWebAuthnHandle);
        assertFalse(request.toString().contains(cborB64));

        nativeBridge.pollWebAuthnReply = "{\"ok\":{\"event\":\"cancel\","
                + "\"ceremony_id\":\"" + idB64 + "\",\"reason\":\"timeout\"}}";
        WorkSessionBridge.WebAuthnMessage cancel = bridge.pollWebAuthn();
        assertNotNull(cancel);
        assertEquals(WorkSessionBridge.WebAuthnMessage.Kind.CANCEL, cancel.kind);
        assertEquals("timeout", cancel.reason);
        assertEquals(idB64, java.util.Base64.getEncoder().encodeToString(cancel.ceremonyId()));

        byte[] response = new byte[]{0x00, (byte) 0xa1, 0x02, 0x03};
        assertTrue(bridge.respondWebAuthn(ceremony, response));
        assertEquals(11L, nativeBridge.respondWebAuthnHandle);
        assertTrue(Arrays.equals(ceremony, nativeBridge.respondedCeremonyId));
        assertTrue(Arrays.equals(response, nativeBridge.respondedCbor));
        assertTrue(bridge.cancelWebAuthn(ceremony));
        assertEquals(11L, nativeBridge.cancelWebAuthnHandle);
        assertTrue(Arrays.equals(ceremony, nativeBridge.cancelledCeremonyId));

        nativeBridge.respondWebAuthnReply = "{\"error\":\"WebAuthn ceremony id mismatch\"}";
        assertFalse(bridge.respondWebAuthn(ceremony, response));
        nativeBridge.cancelWebAuthnReply = "{\"error\":\"stale\"}";
        assertFalse(bridge.cancelWebAuthn(ceremony));
        nativeBridge.pollWebAuthnReply = "not json";
        assertNull(bridge.pollWebAuthn());
        nativeBridge.pollWebAuthnReply = "{\"ok\":{\"event\":\"request\","
                + "\"ceremony_id\":\"bad\",\"rp_id\":\"github.com\",\"timeout_ms\":1,"
                + "\"cbor_b64\":\"" + cborB64 + "\"}}";
        assertNull(bridge.pollWebAuthn());
        bridge.detach();
        assertNull(bridge.pollWebAuthn());
    }

    @Test public void attachOpensWithEndpointAndTicketAndExposesWorkspaceHandle() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);
        List<Long> workspaceEvents = new ArrayList<>();
        bridge.setWorkspaceListener(workspaceEvents::add);

        assertTrue(bridge.attach(ticket(), new byte[]{1}));
        assertTrue(bridge.isConnected());
        assertEquals(11L, bridge.sessionHandle());
        assertEquals(22L, bridge.workspaceHandle());
        assertEquals(Arrays.asList(22L), workspaceEvents);

        assertNotNull(nativeBridge.open);
        assertEquals("192.168.1.2", nativeBridge.open[0]);
        assertEquals(47989, nativeBridge.open[1]);
        assertEquals(47984, nativeBridge.open[2]);
        assertEquals(47999, nativeBridge.open[3]);
        assertEquals(HOST_PEM, nativeBridge.open[4]);
        assertEquals("unique-id", nativeBridge.open[5]);
        assertEquals(CLIENT_CERT, nativeBridge.open[6]);
        assertEquals(CLIENT_KEY, nativeBridge.open[7]);
        assertEquals(TOKEN, nativeBridge.open[8]);
        assertEquals(5L, nativeBridge.open[9]);
        assertEquals("control", nativeBridge.open[10]);
        assertEquals("42", nativeBridge.open[11]);
        assertEquals(true, nativeBridge.open[12]);
    }

    @Test public void detachClosesOnceAndDropsWorkspaceHandle() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);
        List<Long> workspaceEvents = new ArrayList<>();
        bridge.setWorkspaceListener(workspaceEvents::add);
        assertTrue(bridge.attach(ticket(), new byte[0]));

        bridge.detach();
        assertFalse(bridge.isConnected());
        assertEquals(1, nativeBridge.closeCount);
        assertEquals(11L, nativeBridge.closeHandle);
        assertEquals("disconnect", nativeBridge.closeReason);
        assertEquals(0L, bridge.workspaceHandle());
        assertEquals(Arrays.asList(22L, 0L), workspaceEvents);

        bridge.detach();
        assertEquals(1, nativeBridge.closeCount);
    }

    @Test public void bareTokenAndWrongAlpnOrPortFailWithoutNativeOpen() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), false, nativeBridge);
        assertFalse(bridge.attach(TOKEN, new byte[0]));
        assertFalse(bridge.attach(ticket(TOKEN, "rubylight-work/2", 47999), new byte[0]));
        assertFalse(bridge.attach(ticket(TOKEN, NativeWorkstation.WORK_ALPN, 0), new byte[0]));
        assertFalse(bridge.isConnected());
        assertTrue(nativeBridge.calls.isEmpty());
    }

    @Test public void errorAndMalformedOpenRepliesFailClosed() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);

        nativeBridge.openReply = "{\"error\":\"Work TLS 1.3 connection failed: refused\"}";
        assertFalse(bridge.attach(ticket(), new byte[0]));
        assertFalse(bridge.isConnected());
        assertEquals(0L, bridge.workspaceHandle());

        nativeBridge.openReply = "not json";
        assertFalse(bridge.attach(ticket(), new byte[0]));
        assertFalse(bridge.isConnected());

        nativeBridge.openReply = null;
        assertFalse(bridge.attach(ticket(), new byte[0]));
        assertFalse(bridge.isConnected());

        nativeBridge.openReply = "{\"ok\":{\"workspace_handle\":22}}";
        assertFalse(bridge.attach(ticket(), new byte[0]));
        assertFalse(bridge.isConnected());
    }

    @Test public void pollSurfacesParsesKindsSizesAndFocus() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        nativeBridge.surfacesReply = "{\"ok\":" + SNAPSHOT_WITH_SURFACES + "}";
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);
        assertTrue(bridge.attach(ticket(), new byte[0]));

        List<WorkSessionBridge.Surface> surfaces = bridge.pollSurfaces();
        assertEquals(11L, nativeBridge.pollHandle);
        assertEquals(11L, nativeBridge.surfacesHandle);
        assertEquals(2, surfaces.size());

        WorkSessionBridge.Surface app = surfaces.get(0);
        assertEquals(7L, app.surfaceId);
        assertEquals(WorkSessionBridge.SurfaceKind.APPLICATION, app.kind);
        assertEquals(7L, app.appId);
        assertEquals(WorkSessionBridge.Surface.NO_DISPLAY, app.displayId);
        assertEquals(1280, app.width);
        assertEquals(720, app.height);
        assertTrue(app.focused);

        WorkSessionBridge.Surface monitor = surfaces.get(1);
        assertEquals(8L, monitor.surfaceId);
        assertEquals(WorkSessionBridge.SurfaceKind.DISPLAY, monitor.kind);
        assertEquals(WorkSessionBridge.Surface.NO_APP, monitor.appId);
        assertEquals(8L, monitor.displayId);
        assertEquals(1920, monitor.width);
        assertEquals(1080, monitor.height);
        assertFalse(monitor.focused);
    }

    @Test public void pollConnectionLostTearsDownAndClosesHandle() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        nativeBridge.pollReply = "{\"ok\":{\"event\":\"connection_lost\",\"service\":null,"
                + "\"phase\":\"ended\",\"workspace_handle\":0}}";
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);
        List<Long> workspaceEvents = new ArrayList<>();
        bridge.setWorkspaceListener(workspaceEvents::add);
        assertTrue(bridge.attach(ticket(), new byte[0]));

        assertTrue(bridge.pollSurfaces().isEmpty());
        assertFalse(bridge.isConnected());
        assertEquals(0L, bridge.workspaceHandle());
        assertEquals(1, nativeBridge.closeCount);
        assertEquals("connection_lost", nativeBridge.closeReason);
        assertEquals(Arrays.asList(22L, 0L), workspaceEvents);
        assertFalse(nativeBridge.calls.contains("surfaces"));
    }

    @Test public void surfacesErrorDisconnectsAndInvalidSurfacesAreSkipped() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        nativeBridge.surfacesReply = "{\"error\":\"unknown or closed Work session handle\"}";
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);
        assertTrue(bridge.attach(ticket(), new byte[0]));
        assertTrue(bridge.pollSurfaces().isEmpty());
        assertFalse(bridge.isConnected());
        assertEquals(0L, bridge.workspaceHandle());

        RecordingNative lenient = new RecordingNative();
        lenient.surfacesReply = "{\"ok\":{\"workspace_handle\":22,\"surfaces\":["
                + "{\"window\":\"bad\",\"incarnation\":1},"
                + "{\"window\":5,\"incarnation\":6,\"kind\":\"dialog\",\"width\":800,"
                + "\"height\":600,\"focused\":true}]}}";
        JniWorkSessionBridge tolerant = new JniWorkSessionBridge(endpoint(), true, lenient);
        assertTrue(tolerant.attach(ticket(), new byte[0]));
        List<WorkSessionBridge.Surface> surfaces = tolerant.pollSurfaces();
        assertEquals(1, surfaces.size());
        assertEquals(5L, surfaces.get(0).surfaceId);
        assertEquals(WorkSessionBridge.SurfaceKind.APPLICATION, surfaces.get(0).kind);
        assertEquals(800, surfaces.get(0).width);
    }

    @Test public void pollWorkspaceHandleUpdateNotifiesListener() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        nativeBridge.pollReply = "{\"ok\":{\"event\":\"none\",\"service\":null,"
                + "\"phase\":\"attached\",\"workspace_handle\":33}}";
        nativeBridge.surfacesReply = "{\"ok\":{\"workspace_handle\":33,\"surfaces\":[]}}";
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);
        List<Long> workspaceEvents = new ArrayList<>();
        bridge.setWorkspaceListener(workspaceEvents::add);
        assertTrue(bridge.attach(ticket(), new byte[0]));
        bridge.pollSurfaces();
        assertEquals(33L, bridge.workspaceHandle());
        assertEquals(Arrays.asList(22L, 33L), workspaceEvents);
    }

    @Test public void sendKeyForwardsOnlyHidUsageOnDownAndUp() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);
        assertTrue(bridge.attach(ticket(), new byte[0]));

        int hidCode = (0x07 << 16) | 0x04;
        bridge.sendKey(WorkSessionBridge.INPUT_DOWN, 29, hidCode, 0, 10L);
        assertEquals(11L, nativeBridge.keyHandle);
        assertEquals(0x04, nativeBridge.keyCode);
        assertTrue(nativeBridge.keyDown);

        bridge.sendKey(WorkSessionBridge.INPUT_UP, 29, hidCode, 0, 20L);
        assertEquals(0x04, nativeBridge.keyCode);
        assertFalse(nativeBridge.keyDown);

        int before = nativeBridge.calls.size();
        bridge.sendKey(WorkSessionBridge.INPUT_MOVE, 29, hidCode, 0, 30L);
        bridge.sendKey(WorkSessionBridge.INPUT_DOWN, 29, 0, 0, 40L);
        assertEquals(before, nativeBridge.calls.size());
    }

    @Test public void pointerAndStylusMapActionIncarnationAndSurfaceSize() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        nativeBridge.surfacesReply = "{\"ok\":" + SNAPSHOT_WITH_SURFACES + "}";
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);
        assertTrue(bridge.attach(ticket(), new byte[0]));
        bridge.pollSurfaces();

        bridge.sendPointer(WorkSessionBridge.INPUT_DOWN, 7, 40f, 60f, 1, 1f);
        assertEquals(11L, nativeBridge.pointerHandle);
        assertEquals(7L, nativeBridge.pointerWindow);
        assertEquals(9L, nativeBridge.pointerIncarnation);
        assertEquals(1280, nativeBridge.pointerViewWidth);
        assertEquals(720, nativeBridge.pointerViewHeight);
        assertEquals(40f, nativeBridge.pointerX, 0.001f);
        assertEquals(60f, nativeBridge.pointerY, 0.001f);
        assertEquals(1, nativeBridge.pointerAction);
        assertEquals(1, nativeBridge.pointerButton);

        bridge.sendPointer(WorkSessionBridge.INPUT_MOVE, 7, 50f, 70f, 1, 1f);
        assertEquals(0, nativeBridge.pointerAction);
        assertEquals(0, nativeBridge.pointerButton);

        bridge.sendPointer(WorkSessionBridge.INPUT_UP, 7, 50f, 70f, 0, 0f);
        assertEquals(2, nativeBridge.pointerAction);
        assertEquals(1, nativeBridge.pointerButton);

        bridge.sendStylus(WorkSessionBridge.INPUT_DOWN, 8, 10f, 20f, 0.5f, 0f, 0f,
                0x40, true);
        assertEquals(8L, nativeBridge.pointerWindow);
        assertEquals(10L, nativeBridge.pointerIncarnation);
        assertEquals(1920, nativeBridge.pointerViewWidth);
        assertEquals(1080, nativeBridge.pointerViewHeight);
        assertEquals(1, nativeBridge.pointerAction);
        assertEquals(2, nativeBridge.pointerButton);

        int before = nativeBridge.pointerCount;
        bridge.sendPointer(WorkSessionBridge.INPUT_DOWN, 99, 1f, 1f, 1, 1f);
        assertEquals(before, nativeBridge.pointerCount);
    }

    @Test public void releaseInputAndSnapshotCommandsForwardToNative() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        nativeBridge.surfacesReply = "{\"ok\":" + SNAPSHOT_WITH_SURFACES + "}";
        nativeBridge.applyReply = "{\"ok\":" + SNAPSHOT_WITH_SURFACES + "}";
        nativeBridge.focusReply = "{\"ok\":{\"workspace_handle\":0,\"surfaces\":[]}}";
        nativeBridge.controlReply = "{\"ok\":" + SNAPSHOT_WITH_SURFACES + "}";
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);
        assertTrue(bridge.attach(ticket(), new byte[0]));

        bridge.releaseInput();
        assertEquals(11L, nativeBridge.releaseHandle);

        assertTrue(bridge.applySnapshotJson("{\"revision\":2,\"surfaces\":[]}"));
        assertEquals(2, bridge.pollSurfaces().size());

        assertTrue(bridge.focusSurface(7, 9));
        assertEquals(0L, bridge.workspaceHandle());

        assertTrue(bridge.controlChannel("{\"op\":\"begin_input\",\"window\":7,"
                + "\"incarnation\":9}"));
        assertEquals("{\"op\":\"begin_input\",\"window\":7,\"incarnation\":9}",
                nativeBridge.controlJson);
        assertEquals(22L, bridge.workspaceHandle());
    }

    @Test public void mediaDrainParsesVideoAudioAndClipboardWithoutLeakingContent() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        String meta = "\"window\":7,\"incarnation\":9,\"codec\":\"h264\",\"width\":1280,"
                + "\"height\":720,\"timestamp_us\":1234,\"idr\":true,\"revision\":55,"
                + "\"frame_number\":3,\"length\":5";
        nativeBridge.peekVideoReply = "{\"ok\":{" + meta + "}}";
        nativeBridge.drainVideoReply = "{\"ok\":{" + meta + "}}";
        nativeBridge.drainAudioReply = "{\"ok\":4}";
        nativeBridge.pollClipboardReply =
                "{\"ok\":{\"revision\":9,\"text\":\"secret remote clip\"}}";
        nativeBridge.copyClipboardReply = "{\"ok\":{\"phase\":\"attached\",\"surfaces\":[]}}";
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);
        assertTrue(bridge.attach(ticket(), new byte[0]));

        WorkVideoDecoder.Frame frame = bridge.pollVideoFrame();
        assertNotNull(frame);
        assertEquals(7L, frame.window);
        assertEquals(9L, frame.incarnation);
        assertEquals("h264", frame.codec);
        assertEquals(1280, frame.width);
        assertEquals(720, frame.height);
        assertEquals(1234L, frame.timestampUs);
        assertTrue(frame.idr);
        assertEquals(55L, frame.revision);
        assertEquals(3, frame.frameNumber);
        assertEquals("frame", new String(frame.copyBytes(), java.nio.charset.StandardCharsets.UTF_8));
        assertEquals(1, nativeBridge.peekVideoCount);
        assertEquals(1, nativeBridge.drainVideoCount);
        byte[] firstBuffer = nativeBridge.drainedVideo;
        assertTrue(firstBuffer.length >= 5);
        frame.wipe();
        assertTrue(Arrays.equals(new byte[5], Arrays.copyOf(firstBuffer, 5)));

        // Reuses the same drain buffer for a second frame of equal size.
        WorkVideoDecoder.Frame again = bridge.pollVideoFrame();
        assertNotNull(again);
        assertEquals(firstBuffer, nativeBridge.drainedVideo);
        again.wipe();
        nativeBridge.peekVideoReply = "{\"ok\":null}";
        assertNull(bridge.pollVideoFrame());

        short[] audio = bridge.pollAudioBlock();
        assertNotNull(audio);
        assertEquals(4, audio.length);
        assertEquals(1, audio[0]);
        assertEquals(4, audio[3]);
        assertEquals(1, nativeBridge.drainAudioCount);
        for (short sample : nativeBridge.drainedAudio) {
            assertEquals("Reusable audio drain buffer is wiped", 0, sample);
        }
        nativeBridge.drainAudioReply = "{\"ok\":0}";
        assertNull(bridge.pollAudioBlock());
        nativeBridge.drainAudioReply = "not json";
        assertNull(bridge.pollAudioBlock());
        nativeBridge.drainAudioReply = "{\"ok\":4}";

        WorkSessionBridge.ClipboardText clipboard = bridge.pollClipboard();
        assertNotNull(clipboard);
        assertEquals(9L, clipboard.revision);
        assertEquals("secret remote clip", clipboard.text);
        assertEquals(1, nativeBridge.pollClipboardCount);
        assertFalse(clipboard.toString().contains("secret"));
        assertFalse(bridge.toString().contains("secret"));

        assertTrue(bridge.copyClipboardText("local secret"));
        assertEquals("local secret", nativeBridge.copiedText);
        assertFalse(nativeBridge.calls.contains("local secret"));
        assertFalse(bridge.toString().contains("local secret"));
        nativeBridge.copyClipboardReply = "{\"error\":\"clipboard write access is not granted\"}";
        assertFalse(bridge.copyClipboardText("denied"));
        assertFalse(bridge.copyClipboardText(""));
    }

    @Test public void pollEventFieldsExposeChannelStopForControllerGrants() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        nativeBridge.pollReply = "{\"ok\":{\"event\":\"stopped\",\"service\":\"playback\","
                + "\"phase\":\"attached\",\"workspace_handle\":22}}";
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), true, nativeBridge);
        assertTrue(bridge.attach(ticket(), new byte[0]));
        bridge.pollSurfaces();
        assertEquals("stopped", bridge.lastPollEvent());
        assertEquals("playback", bridge.lastPollService());
        bridge.detach();
        assertNull(bridge.lastPollEvent());
        assertNull(bridge.lastPollService());
    }

    @Test public void closedBridgeIgnoresInputAndNeverLeaksToken() throws Exception {
        RecordingNative nativeBridge = new RecordingNative();
        nativeBridge.openReply = "{\"error\":\"invalid client identity\"}";
        JniWorkSessionBridge bridge = new JniWorkSessionBridge(endpoint(), false, nativeBridge);
        assertFalse(bridge.attach(ticket(), new byte[0]));
        assertFalse(bridge.toString().contains(TOKEN));

        RecordingNative live = new RecordingNative();
        JniWorkSessionBridge connected = new JniWorkSessionBridge(endpoint(), false, live);
        assertTrue(connected.attach(ticket(), new byte[0]));
        connected.sendKey(WorkSessionBridge.INPUT_DOWN, 29, (0x07 << 16) | 0x04, 0, 1L);
        connected.sendPointer(WorkSessionBridge.INPUT_DOWN, 7, 1f, 1f, 1, 1f);
        connected.releaseInput();
        assertFalse(connected.toString().contains(TOKEN));
        assertFalse(connected.toString().contains("secret"));

        live.surfacesReply = "{\"ok\":" + SNAPSHOT_WITH_SURFACES + "}";
        connected.pollSurfaces();
        connected.sendKey(WorkSessionBridge.INPUT_DOWN, 29, (0x07 << 16) | 0x04, 0, 1L);
        connected.sendPointer(WorkSessionBridge.INPUT_UP, 7, 1f, 1f, 1, 1f);
        connected.detach();
        // Only the open call ever carried the token.
        assertEquals(1, countToken(live));
    }

    private static int countToken(RecordingNative nativeBridge) {
        int count = 0;
        for (Object value : nativeBridge.open) {
            if (TOKEN.equals(value)) count++;
        }
        assertFalse(nativeBridge.closeReason != null && nativeBridge.closeReason.contains(TOKEN));
        assertFalse(nativeBridge.calls.contains(TOKEN));
        return count;
    }
}
