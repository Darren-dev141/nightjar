/** Offline tests for {@link WorkHostState} and the native Work route wrappers. */
package com.limelight.workstation;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.junit.Assert.fail;

import android.app.Application;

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

/** Covers status projection, strict request shapes, consent, grants and unsigned identifiers. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class WorkHostStateTest {
    private static final String STATUS_JSON = "{"
            + "\"revision\":7,\"generation\":2,\"phase\":\"active\",\"ready\":true,"
            + "\"controller\":{\"role\":\"control\",\"device\":\"Laptop\",\"since_unix_ms\":1792303200000},"
            + "\"viewers\":[{\"role\":\"viewer\",\"device\":\"Tablet\",\"since_unix_ms\":1792303212000}],"
            + "\"caller\":{\"role\":\"control\",\"wan\":false,\"control\":true,\"terminal\":true,"
            + "\"clipboard_read\":true,\"clipboard_write\":false,\"files_read\":true,\"files_write\":false,"
            + "\"notifications\":true,\"approval_required\":false,"
            + "\"peripherals\":[\"playback\",\"microphone\"]},"
            + "\"displays\":2,\"apps\":3,\"peripherals_attached\":2,"
            + "\"telemetry\":{\"video_rate_millihz\":60000,\"bitrate_kbps\":45000,\"sample_age_ms\":120}}";

    private static final String TICKET_JSON = "{"
            + "\"result\":\"ticket\",\"request_id\":3,\"ticket\":{"
            + "\"attachment_token\":\"opaque-attachment\",\"generation\":2,\"role\":\"control\","
            + "\"scope\":\"e3f9c2a1b6d548e0\",\"work_alpn\":\"rubylight-work/1\",\"work_port\":47991}}";

    private static final String REFUSED_JSON = "{"
            + "\"result\":\"refused\",\"request_id\":3,\"reason\":\"confirm_required\","
            + "\"message\":\"Confirm that you want to end the workstation. Unsaved work may be lost.\"}";

    private static final String VIEWERS_JSON = "{"
            + "\"revision\":3,\"generation\":2,\"request_id\":3,\"viewers\":["
            + "{\"visit\":9,\"role\":\"viewer\",\"device\":\"Tablet\",\"since_unix_ms\":1792303212000},"
            + "{\"visit\":12,\"role\":\"viewer\",\"device\":\"Phone\",\"since_unix_ms\":1792303224000}]}";

    private static final String DISPLAYS_JSON = "{"
            + "\"revision\":5,\"generation\":2,\"request_id\":3,\"displays\":["
            + "{\"id\":1,\"x\":0,\"y\":0,\"width\":1920,\"height\":1080,\"scale_pct\":100,"
            + "\"orientation\":\"landscape\",\"primary\":true},"
            + "{\"id\":2,\"x\":1920,\"y\":0,\"width\":1080,\"height\":1920,\"scale_pct\":125,"
            + "\"orientation\":\"portrait\",\"primary\":false}]}";

    private static final String APPS_JSON = "{"
            + "\"revision\":4,\"generation\":2,\"request_id\":3,\"apps\":["
            + "{\"app_id\":101,\"state\":\"running\",\"presentation\":1},"
            + "{\"app_id\":202,\"state\":\"closed\"},"
            + "{\"app_id\":303,\"state\":\"preparing\",\"presentation\":2}]}";

    private static final String MANAGE_JSON = "{"
            + "\"revision\":6,\"generation\":2,\"request_id\":3,"
            + "\"processes\":[{\"pid\":4298,\"created_unix_ms\":1792303200100,\"kind\":\"app\"},"
            + "{\"pid\":1884,\"created_unix_ms\":1792303190000,\"kind\":\"worker\"}],"
            + "\"peripherals\":[{\"id\":11,\"class\":\"playback\",\"attached\":true},"
            + "{\"id\":12,\"class\":\"microphone\",\"attached\":true},"
            + "{\"id\":13,\"class\":\"webcam\",\"attached\":false}],"
            + "\"terminal\":{\"app_id\":404,\"since_unix_ms\":1792303220000}}";

    private static final String BROWSER_JSON = "{"
            + "\"revision\":2,\"generation\":2,\"request_id\":3,"
            + "\"grants\":[{\"expires_unix_ms\":1792389600000,\"last_used_unix_ms\":1792303200000}],"
            + "\"issued\":{\"token\":\"opaque-browser-token\",\"expires_unix_ms\":1792476000000}}";

    private final NativeApiFixtures.FakeTransport transport = new NativeApiFixtures.FakeTransport();

    private NativeApiClient client() {
        ComputerDetails host = NativeApiFixtures.nativeHost("pc", "PC", true);
        HostEndpoint endpoint = HostEndpoint.of(host, "unique", NativeApiFixtures.crypto());
        return new NativeApiClient(transport, endpoint);
    }

    private WorkHostState state() {
        return new WorkHostState(client(), Runnable::run, Runnable::run);
    }

    private Json.Obj body(int index) {
        return Json.parseObject(transport.arguments.get(index));
    }

    private Json.Obj operation(int index) {
        return body(index).getObject("operation");
    }

    @Test
    public void statusProjectionKeepsUnsignedIdsGrantsMembersAndTelemetry() {
        WorkHostState state = state();
        assertTrue(transport.calls.isEmpty());
        state.applyStatusJson(Json.parseObject(STATUS_JSON));

        assertTrue(state.hasStatus());
        assertEquals(7, state.revision());
        assertEquals(2, state.generation());
        assertEquals("active", state.phase());
        assertTrue(state.isReady());
        assertTrue(state.isActive());
        assertFalse(state.isEnded());
        assertNotNull(state.controller());
        assertEquals("Laptop", state.controller().device);
        assertEquals("control", state.controller().role);
        assertEquals(1, state.viewers().size());
        assertEquals("Tablet", state.viewers().get(0).device);
        assertTrue(state.grants().control);
        assertTrue(state.grants().terminal);
        assertTrue(state.grants().clipboardRead);
        assertFalse(state.grants().clipboardWrite);
        assertTrue(state.grants().filesRead);
        assertFalse(state.grants().filesWrite);
        assertTrue(state.grants().notifications);
        assertTrue(state.grants().hasPeripheral("playback"));
        assertTrue(state.grants().hasPeripheral("microphone"));
        assertFalse(state.grants().hasPeripheral("webcam"));
        assertEquals(2, state.displayCount());
        assertEquals(3, state.appCount());
        assertEquals(2, state.peripheralsAttached());
        assertNotNull(state.telemetry());
        assertEquals(60000, state.telemetry().videoRateMillihz);
        assertEquals(45000, state.telemetry().bitrateKbps);
        assertEquals(120, state.telemetry().sampleAgeMs);
        assertTrue(transport.calls.isEmpty());
        assertFalse(state.toString().contains("opaque"));
    }

    @Test
    public void statusAcceptsMaximumUnsignedRevisionAndPartialObjects() {
        WorkHostState state = state();
        String max = "18446744073709551615";
        state.applyStatusJson(Json.parseObjectWithUnsignedLongs(
                "{\"revision\":" + max + ",\"generation\":" + max + ",\"phase\":\"detached\"}"));
        assertEquals(-1L, state.revision());
        assertEquals(-1L, state.generation());
        assertEquals("detached", state.phase());
        assertFalse(state.isReady());
        assertNull(state.controller());
        assertTrue(state.viewers().isEmpty());
        assertFalse(state.grants().control);
        assertNull(state.telemetry());
        assertTrue(state.isDetached());
        assertTrue(transport.calls.isEmpty());
    }

    @Test
    public void refreshStatusIsReadOnlyAndNeverStartsAWorkstation() {
        transport.reply("pc", "workstation.status", NativeApiFixtures.ok(STATUS_JSON));
        WorkHostState state = state();
        state.refreshStatus();
        assertEquals(Arrays.asList("pc|workstation.status"), transport.calls);
        assertEquals("", transport.arguments.get(0));
        assertTrue(state.hasStatus());
        assertFalse(state.hasAttachment());
        assertTrue(transport.calls.size() == 1);
    }

    @Test
    public void sessionStartUsesNestedActionAndNeverLeaksTheAttachment() {
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        WorkHostState state = state();
        state.start();

        assertEquals(Arrays.asList("pc|workstation.session"), transport.calls);
        Json.Obj sent = body(0);
        assertFalse(sent.has("attachment"));
        assertEquals("start", sent.getObject("action").getString("action"));
        assertEquals(1, sent.getUnsignedLong("generation"));
        assertEquals(1, sent.getUnsignedLong("request_id"));
        assertEquals(0, sent.getUnsignedLong("expected_generation"));
        assertEquals(0, sent.getUnsignedLong("expected_revision"));
        assertTrue(sent.toString().getBytes(StandardCharsets.UTF_8).length
                <= NativeWorkstation.MAX_REQUEST_BYTES);

        assertTrue(state.hasAttachment());
        assertEquals("control", state.role());
        assertNotNull(state.lastTicket());
        assertEquals("opaque-attachment", state.lastTicket().token);
        assertEquals(2, state.generation());
        assertEquals("Started the workstation.", state.lastMessage());
        assertFalse(state.toString().contains("opaque-attachment"));
        assertFalse(state.lastTicket().toString().contains("opaque-attachment"));
    }

    @Test
    public void restartAndEndRequireExplicitFlagsAndPreserveHostRefusals() {
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        WorkHostState state = state();
        state.start();

        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(REFUSED_JSON));
        state.restart(false);
        assertEquals("restart", body(1).getObject("action").getString("action"));
        assertFalse(body(1).getObject("action").getBoolean("confirm_restart"));
        assertEquals("opaque-attachment", body(1).getString("attachment"));
        assertNotNull(state.lastRefusal());
        assertEquals("confirm_required", state.lastRefusal().reason);
        assertEquals("Confirm that you want to end the workstation. Unsaved work may be lost.",
                state.lastError());

        state.end(true);
        assertEquals("end", body(2).getObject("action").getString("action"));
        assertTrue(body(2).getObject("action").getBoolean("confirm_end"));
        assertEquals("opaque-attachment", body(2).getString("attachment"));
    }

    @Test
    public void actionsNeedingAnAttachmentFailLocallyWithoutContactingTheHost() {
        WorkHostState state = state();
        state.disconnect();
        state.handoff();
        state.restart(true);
        state.end(true);
        state.refreshViewers();
        state.refreshDisplays();
        state.refreshApps();
        state.refreshManage();
        state.refreshPeripherals();
        state.issueBrowserGrant(300);
        assertTrue(transport.calls.isEmpty());
        assertEquals("Connect to the workstation first.", state.lastError());
    }

    @Test
    public void viewersDisplaysAppsManageAndBrowserRequestsMatchTheStrictHostContracts() {
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        WorkHostState state = state();
        state.start();
        transport.calls.clear();
        transport.arguments.clear();

        transport.reply("pc", "workstation.viewers", NativeApiFixtures.ok(VIEWERS_JSON));
        state.refreshViewers();
        assertEquals("list", operation(0).getString("op"));
        assertEquals(2, state.viewers().size());
        assertEquals(9, state.viewers().get(0).visit);
        assertEquals("Tablet", state.viewers().get(0).device);
        state.inviteViewer("device-key");
        assertEquals("invite", operation(1).getString("op"));
        assertEquals("device-key", operation(1).getString("device"));
        state.removeViewer(12);
        assertEquals("remove", operation(2).getString("op"));
        assertEquals(12, operation(2).getUnsignedLong("viewer"));

        transport.reply("pc", "workstation.displays", NativeApiFixtures.ok(DISPLAYS_JSON));
        state.refreshDisplays();
        assertEquals("get", operation(3).getString("op"));
        assertEquals(2, state.displays().size());
        assertEquals(5, state.displaysRevision());
        assertEquals("portrait", state.displays().get(1).orientation);
        assertTrue(state.displays().get(0).primary);
        state.applyDisplays(state.displays());
        assertEquals("apply", operation(4).getString("op"));
        assertEquals(5, operation(4).getUnsignedLong("expected_revision"));
        assertEquals(2, operation(4).getArray("displays").length());
        state.matchClientDisplay(1920, 1080, 60000, true);
        assertEquals("match_client", operation(5).getString("op"));
        assertEquals(1920, operation(5).getObject("preferred").getInt("width"));
        assertEquals(1080, operation(5).getObject("preferred").getInt("height"));
        assertEquals(60000, operation(5).getObject("preferred").getInt("refresh_millihz"));
        assertTrue(operation(5).getObject("preferred").getBoolean("hdr"));

        transport.reply("pc", "workstation.apps", NativeApiFixtures.ok(APPS_JSON));
        state.refreshApps();
        assertEquals("list", operation(6).getString("op"));
        assertEquals(3, state.apps().size());
        assertEquals(101, state.apps().get(0).appId);
        assertEquals(Long.valueOf(1), state.apps().get(0).presentation);
        assertNull(state.apps().get(1).presentation);
        state.launchApp(101);
        assertEquals("launch", operation(7).getString("op"));
        assertEquals(101, operation(7).getUnsignedLong("app_id"));
        state.closeAppWindow(101);
        assertEquals("close_window", operation(8).getString("op"));
        assertEquals(101, operation(8).getUnsignedLong("app_id"));
        state.transferApp(101, 2);
        assertEquals("transfer", operation(9).getString("op"));
        assertEquals(101, operation(9).getUnsignedLong("app_id"));
        assertEquals(2, operation(9).getUnsignedLong("presentation"));

        transport.reply("pc", "workstation.manage", NativeApiFixtures.ok(MANAGE_JSON));
        state.refreshManage();
        assertEquals("list_processes", operation(10).getString("op"));
        assertEquals(2, state.processes().size());
        assertEquals(4298, state.processes().get(0).pid);
        assertEquals(1792303200100L, state.processes().get(0).createdUnixMs);
        assertEquals(3, state.peripherals().size());
        assertTrue(state.peripherals().get(0).attached);
        assertNotNull(state.terminal());
        assertEquals(404, state.terminal().appId);
        assertEquals(2, state.peripheralsAttached());
        state.refreshPeripherals();
        assertEquals("list_peripherals", operation(11).getString("op"));
        state.terminateProcess(4298, 1792303200100L);
        assertEquals("terminate_process", operation(12).getString("op"));
        assertEquals(4298, operation(12).getInt("pid"));
        assertEquals(1792303200100L, operation(12).getUnsignedLong("created_unix_ms"));
        state.attachPeripheral(13);
        assertEquals("attach_peripheral", operation(13).getString("op"));
        assertEquals(13, operation(13).getUnsignedLong("peripheral"));
        state.detachPeripheral(11);
        assertEquals("detach_peripheral", operation(14).getString("op"));
        assertEquals(11, operation(14).getUnsignedLong("peripheral"));

        transport.reply("pc", "workstation.browser", NativeApiFixtures.ok(BROWSER_JSON));
        state.issueBrowserGrant(300);
        assertEquals("issue", operation(15).getString("op"));
        assertEquals(300, operation(15).getInt("seconds"));
        assertEquals(1, state.browserGrants().size());
        assertEquals(1792389600000L, state.browserGrants().get(0).expiresUnixMs);
        assertNotNull(state.issuedBrowserGrant());
        assertEquals("opaque-browser-token", state.issuedBrowserGrant().token);
        assertFalse(state.issuedBrowserGrant().toString().contains("opaque-browser-token"));
        state.revokeBrowserGrant("opaque-browser-token");
        assertEquals("revoke", operation(16).getString("op"));
        assertEquals("opaque-browser-token", operation(16).getString("token"));
        state.clearIssuedBrowserGrant();
        assertNull(state.issuedBrowserGrant());

        for (int i = 0; i < transport.arguments.size(); i++) {
            assertTrue(transport.arguments.get(i).getBytes(StandardCharsets.UTF_8).length
                    <= NativeWorkstation.MAX_REQUEST_BYTES);
            assertEquals("opaque-attachment", body(i).getString("attachment"));
        }
    }

    @Test
    public void terminalRequiresTheTerminalGrantAndPeripheralsRequireTheirClassGrant() {
        WorkHostState state = state();
        state.applyStatusJson(Json.parseObject(STATUS_JSON));
        state.applyManageJson(Json.parseObject(MANAGE_JSON));

        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        state.start();
        transport.calls.clear();
        transport.arguments.clear();

        state.setPeripheralClassEnabled("webcam", true);
        assertTrue(transport.calls.isEmpty());
        assertEquals("The webcam peripheral class is not granted.", state.lastError());

        transport.reply("pc", "workstation.manage", NativeApiFixtures.ok(MANAGE_JSON));
        state.attachPeripheral(13);
        assertEquals("attach_peripheral", operation(0).getString("op"));

        // A status without the terminal grant blocks the integrated terminal locally.
        String noTerminal = STATUS_JSON.replace("\"terminal\":true", "\"terminal\":false");
        state.applyStatusJson(Json.parseObject(noTerminal));
        transport.calls.clear();
        transport.arguments.clear();
        state.openTerminal();
        assertTrue(transport.calls.isEmpty());
        assertEquals("The terminal grant is required for the integrated terminal.", state.lastError());

        state.applyStatusJson(Json.parseObject(STATUS_JSON));
        state.openTerminal();
        assertEquals(Arrays.asList("pc|workstation.manage"), transport.calls);
        assertEquals("open_terminal", operation(0).getString("op"));
    }

    @Test
    public void fileOffersResumeAndCancelAlwaysRequireExplicitConsent() {
        WorkHostState state = state();
        List<String> events = new ArrayList<>();
        state.addListener(new WorkHostState.Listener() {
            @Override public void onWorkStateChanged(WorkHostState source) {
                events.add("changed");
            }
            @Override public void onWorkError(String action, NativeApiException error) {
                events.add("error:" + action);
            }
        });
        state.setFileOffers(Collections.singletonList(
                new WorkHostState.FileOffer("offer-1", "report.pdf", "incoming", 4096, true)));
        state.setMounts(Collections.singletonList(
                new WorkHostState.MountSummary("Shared", "/work/shared", "read/write")));
        state.setTransfers(Collections.singletonList(
                new WorkHostState.FileTransfer("old", "draft.txt", "outgoing", 10, 100, "resumable", true)));

        assertFalse(state.acceptFileOffer("offer-1", false));
        assertEquals("Consent is required before accepting a file offer.", state.lastError());
        assertEquals(1, state.fileOffers().size());
        assertTrue(state.acceptFileOffer("offer-1", true));
        assertTrue(state.fileOffers().isEmpty());
        assertEquals(2, state.transfers().size());
        assertEquals("active", state.transfers().get(1).state);

        assertFalse(state.resumeTransfer("old", false));
        assertEquals("Fresh consent is required before resuming a transfer.", state.lastError());
        assertEquals("resumable", state.transfers().get(0).state);
        assertTrue(state.resumeTransfer("old", true));
        assertEquals("active", state.transfers().get(0).state);
        assertFalse(state.transfers().get(0).isResumable());

        state.cancelTransfer("old");
        assertTrue(state.transfers().get(0).isCancelled());
        assertFalse(events.isEmpty());
        assertTrue(events.contains("error:file offer"));
        assertTrue(events.contains("error:file transfer"));
    }

    @Test
    public void localQualityProfileClipboardNotificationAndInputStateNeverContactTheHost() {
        WorkHostState state = state();
        state.applyStatusJson(Json.parseObject(STATUS_JSON));
        transport.calls.clear();
        transport.arguments.clear();

        assertEquals(WorkHostState.QualityMode.TEXT_FULL_CHROMA, state.qualityMode());
        state.setQualityMode(WorkHostState.QualityMode.LOSSLESS_DESKTOP);
        assertEquals(WorkHostState.QualityMode.LOSSLESS_DESKTOP, state.qualityMode());
        assertEquals(WorkHostState.ResourceProfile.BALANCED, state.resourceProfile());
        state.setResourceProfile(WorkHostState.ResourceProfile.CUSTOM);
        state.setCustomLimits(120, 100, 500, -4);
        assertEquals(100, state.customCpuLimitPercent());
        assertEquals(1000, state.customBandwidthLimitKbps());
        assertEquals(240, state.customFrameRateLimitHz());
        assertEquals(5, state.customGpuLimitPercent());

        assertTrue(state.clipboardReadEnabled());
        state.setClipboardReadEnabled(false);
        assertFalse(state.clipboardReadEnabled());
        assertFalse(state.clipboardWriteEnabled());
        state.setClipboardWriteEnabled(true);
        assertEquals("Clipboard write is not granted on the host.", state.lastError());
        assertFalse(state.clipboardWriteEnabled());
        assertTrue(state.notificationsEnabled());
        state.setNotificationsEnabled(false);
        assertFalse(state.notificationsEnabled());
        assertTrue(state.isPeripheralClassEnabled("playback"));
        assertFalse(state.isPeripheralClassEnabled("webcam"));
        state.releaseLocalInput();
        assertTrue(state.isInputReleased());
        state.takeLocalInput();
        assertFalse(state.isInputReleased());
        state.setRecording(true);
        assertTrue(state.isRecording());
        assertTrue(state.isSharing());
        assertEquals(1, state.audienceCount());
        assertTrue(transport.calls.isEmpty());
    }

    @Test
    public void nativeWrappersEnforceTypedRoutesBoundAndStructuredErrors() throws Exception {
        NativeApiClient client = client();

        transport.reply("pc", "workstation.status", NativeApiFixtures.ok(STATUS_JSON));
        NativeWorkstation.Status status = client.workstationStatus();
        assertEquals(7, status.revision);
        assertEquals("active", status.phase);
        assertEquals("Laptop", status.controller.getString("device"));
        assertEquals(1, status.viewers.size());

        try {
            client.workstationRoute("status", Json.obj());
        } catch (NativeApiException e) {
            fail();
        }
        assertEquals(Arrays.asList("pc|workstation.status", "pc|workstation.status"), transport.calls);
        assertEquals("", transport.arguments.get(1));

        try {
            client.workstationRoute("session", Json.obj());
            fail();
        } catch (NativeApiException e) {
            assertEquals(NativeApiException.Kind.INVALID_ARGUMENT, e.getKind());
        }
        try {
            client.workstationRoute("unknown", Json.obj());
            fail();
        } catch (NativeApiException e) {
            assertEquals(NativeApiException.Kind.INVALID_ARGUMENT, e.getKind());
        }
        try {
            client.workstationRoute("viewers", null);
            fail();
        } catch (NativeApiException e) {
            assertEquals(NativeApiException.Kind.INVALID_ARGUMENT, e.getKind());
        }
        assertEquals(2, transport.calls.size());

        StringBuilder tooLong = new StringBuilder();
        for (int i = 0; i <= NativeWorkstation.MAX_REQUEST_BYTES; i++) tooLong.append('a');
        try {
            client.workstationRoute("viewers", Json.obj().put("pad", tooLong.toString()));
            fail();
        } catch (NativeApiException e) {
            assertEquals(NativeApiException.Kind.INVALID_ARGUMENT, e.getKind());
            assertFalse(e.getMessage().contains("aaaa"));
        }
        assertEquals(2, transport.calls.size());

        transport.reply("pc", "workstation.viewers",
                "{\"error\":{\"kind\":\"api\",\"message\":\"The attachment is stale.\","
                        + "\"http_status\":409,\"code\":\"revision_conflict\",\"retry_after_ms\":250}}");
        try {
            client.workstationViewers(NativeWorkstation.OperationRequest.viewersList("secret", 2, 3));
            fail();
        } catch (NativeApiException e) {
            assertEquals(NativeApiException.Kind.API, e.getKind());
            assertEquals(409, e.getHttpStatus());
            assertEquals("revision_conflict", e.getCode());
            assertEquals("The attachment is stale.", e.getMessage());
            assertEquals(250, e.getRetryAfterMs());
            assertFalse(e.getMessage().contains("secret"));
        }

        transport.reply("pc", "workstation.apps",
                NativeApiFixtures.ok("{\"revision\":4,\"generation\":2,\"request_id\":3,"
                        + "\"apps\":[{\"app_id\":18446744073709551615,\"state\":\"running\"}]}"));
        Json.Obj apps = client.workstationApps(
                NativeWorkstation.OperationRequest.appsList("secret", 2, 3));
        assertEquals(-1L, apps.getArray("apps").getObject(0).getUnsignedLong("app_id"));
    }

    @Test
    public void securityKeyCapabilityAndPeripheralClassDefaultFalseAndProjectAdditively()
            throws Exception {
        WorkHostState state = state();
        // Legacy status without `capabilities` or `security_key` stays denied.
        state.applyStatusJson(Json.parseObject(STATUS_JSON));
        assertFalse(state.supportsSecurityKeys());
        assertFalse(state.grants().hasSecurityKey());
        assertFalse(state.grants().hasPeripheral("security_key"));
        assertFalse(state.securityKeyEnabled());

        String upgraded = STATUS_JSON
                .replace("\"peripherals\":[\"playback\",\"microphone\"]",
                        "\"peripherals\":[\"playback\",\"microphone\",\"security_key\"]")
                .replace("\"telemetry\":{",
                        "\"capabilities\":{\"security_key\":true},\"telemetry\":{");
        state.applyStatusJson(Json.parseObject(upgraded));
        assertTrue(state.supportsSecurityKeys());
        assertTrue(state.grants().hasPeripheral("security_key"));
        assertTrue(state.grants().hasSecurityKey());
        assertTrue(state.securityKeyEnabled());
        assertFalse(state.grants().peripherals.toString().contains("dvc"));

        // A viewer can never enable controller-only security keys even if named in peripherals.
        String viewer = upgraded.replace("\"control\":true", "\"control\":false");
        state.applyStatusJson(Json.parseObject(viewer));
        assertFalse(state.grants().hasSecurityKey());
        assertFalse(state.securityKeyEnabled());

        // A host with the grant but without the verified capability stays disabled.
        state.applyStatusJson(Json.parseObject(STATUS_JSON
                .replace("\"peripherals\":[\"playback\",\"microphone\"]",
                        "\"peripherals\":[\"playback\",\"microphone\",\"security_key\"]")));
        assertFalse(state.supportsSecurityKeys());
        assertFalse(state.securityKeyEnabled());

        // Status wrapper parses additive capabilities and stays backwards-compatible.
        transport.reply("pc", "workstation.status", NativeApiFixtures.ok(upgraded));
        NativeWorkstation.Status parsed = client().workstationStatus();
        assertTrue(parsed.capabilities.securityKey);
        transport.reply("pc", "workstation.status", NativeApiFixtures.ok(STATUS_JSON));
        NativeWorkstation.Status legacy = client().workstationStatus();
        assertFalse(legacy.capabilities.securityKey);

        // Local toggle can turn off use on this device without ever upgrading an absent grant.
        state.applyStatusJson(Json.parseObject(upgraded));
        assertTrue(state.securityKeyEnabled());
        state.setPeripheralClassEnabled(NativeWorkstation.PERIPHERAL_SECURITY_KEY, false);
        assertFalse(state.isPeripheralClassEnabled("security_key"));
        assertFalse(state.securityKeyEnabled());
        state.setPeripheralClassEnabled(NativeWorkstation.PERIPHERAL_SECURITY_KEY, true);
        assertTrue(state.securityKeyEnabled());
    }
}
