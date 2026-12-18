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
        // Rubylight 8.0 supports one virtual monitor and refuses >1 with a clear message.
        state.applyDisplays(state.displays());
        assertEquals(4, transport.arguments.size());
        assertTrue(state.lastError().contains("one virtual monitor"));
        state.applyDisplays(Collections.singletonList(state.displays().get(0)));
        assertEquals("apply", operation(4).getString("op"));
        assertEquals(5, operation(4).getUnsignedLong("expected_revision"));
        assertEquals(1, operation(4).getArray("displays").length());
        // Rubylight 8.0 single virtual display rejects HDR locally before hitting the wire.
        state.matchClientDisplay(1920, 1080, 60000, true);
        assertEquals(5, transport.arguments.size());
        assertTrue(state.lastError().contains("HDR"));
        state.matchClientDisplay(1920, 1080, 60000, false);
        assertEquals("match_client", operation(5).getString("op"));
        assertEquals(1920, operation(5).getObject("preferred").getInt("width"));
        assertEquals(1080, operation(5).getObject("preferred").getInt("height"));
        assertEquals(60000, operation(5).getObject("preferred").getInt("refresh_millihz"));
        assertFalse(operation(5).getObject("preferred").getBoolean("hdr"));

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
        // Single-active-transfer exclusivity blocks resuming while offer-1 is active.
        assertFalse(state.resumeTransfer("old", true));
        assertTrue(state.lastError().contains("active file transfer"));
        state.cancelTransfer("offer-1");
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

    private static final String CAPS_STATUS = STATUS_JSON
            .replace("\"files_write\":false", "\"files_write\":true")
            .replace("\"peripherals\":[\"playback\",\"microphone\"]",
                    "\"peripherals\":[\"playback\",\"microphone\",\"tablet\",\"security_key\"]")
            .replace("\"displays\":2", "\"capabilities\":{\"security_key\":true,"
                    + "\"wheel_input\":true,\"pen_input\":true,\"clipboard_image\":true,"
                    + "\"files_download\":true,\"multi_app\":true,\"microphone\":true,"
                    + "\"desktop_presentation\":true},\"displays\":2");

    @Test
    public void capabilitiesExposeAllEightFlagsAndDefaultFalseOnLegacyHosts() {
        WorkHostState legacy = state();
        legacy.applyStatusJson(Json.parseObject(STATUS_JSON));
        assertFalse(legacy.supportsSecurityKeys());
        assertFalse(legacy.supportsWheelInput());
        assertFalse(legacy.supportsPenInput());
        assertFalse(legacy.supportsClipboardImages());
        assertFalse(legacy.supportsFilesDownload());
        assertFalse(legacy.supportsMultiApp());
        assertFalse(legacy.supportsMicrophone());
        assertFalse(legacy.supportsDesktopPresentation());
        assertTrue(legacy.capabilities().isEmpty());

        WorkHostState upgraded = state();
        upgraded.applyStatusJson(Json.parseObject(CAPS_STATUS));
        assertTrue(upgraded.capabilities().securityKey);
        assertTrue(upgraded.supportsSecurityKeys());
        assertTrue(upgraded.supportsWheelInput());
        assertTrue(upgraded.supportsPenInput());
        assertTrue(upgraded.supportsClipboardImages());
        assertTrue(upgraded.supportsFilesDownload());
        assertTrue(upgraded.supportsMultiApp());
        assertTrue(upgraded.supportsMicrophone());
        assertTrue(upgraded.supportsDesktopPresentation());
        assertFalse(upgraded.capabilities().isEmpty());
    }

    @Test
    public void sharedFolderBrowserStatAndPrepareUploadUseOpaqueIds() {
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        WorkHostState state = state();
        state.applyStatusJson(Json.parseObject(CAPS_STATUS));
        state.start();
        transport.calls.clear();
        transport.arguments.clear();

        final List<Object[]> downloads = new ArrayList<>();
        final List<Object[]> uploads = new ArrayList<>();
        state.setFileTransferHandler(new WorkHostState.FileTransferHandler() {
            @Override public void startDownload(long shareId,
                    NativeWorkstation.FileEntrySummary entry, long policyRevision,
                    android.net.Uri targetUri) {
                downloads.add(new Object[]{shareId, entry.entryId, entry.version, entry.sha256,
                        policyRevision, targetUri});
            }

            @Override public void startUpload(NativeWorkstation.PreparedUpload upload,
                    String name, long size, String sha256, String stagingPath) {
                uploads.add(new Object[]{upload.shareId, upload.sourceId, upload.destinationId,
                        upload.version, upload.policyRevision, name, size, sha256, stagingPath});
            }

            @Override public void resumeTransfer(long transferId) { }
            @Override public void cancelTransfer(long transferId) { }
        });
        String sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        transport.reply("pc", "workstation.files", NativeApiFixtures.ok(
                "{\"revision\":4,\"generation\":2,\"request_id\":3,\"policy_revision\":9,"
                        + "\"shares\":[{\"share_id\":7,\"name\":\"Documents\",\"read_only\":false}]}"));
        state.refreshShares();
        assertEquals("list_shares", operation(0).getString("op"));
        assertEquals(1, state.shares().size());
        assertEquals(7, state.shares().get(0).shareId);
        assertEquals("Documents", state.shares().get(0).name);

        transport.reply("pc", "workstation.files", NativeApiFixtures.ok(
                "{\"revision\":5,\"generation\":2,\"request_id\":4,\"policy_revision\":9,"
                        + "\"entries\":[{\"entry_id\":55,\"name\":\"report.txt\","
                        + "\"is_dir\":false,\"size\":3,\"version\":4,\"sha256\":\"" + sha + "\"},"
                        + "{\"entry_id\":56,\"name\":\"Invoices\",\"is_dir\":true}],"
                        + "\"next_cursor\":\"c1\"}"));
        state.openShare(state.shares().get(0));
        assertEquals("list_directory", operation(1).getString("op"));
        assertEquals(7, operation(1).getUnsignedLong("share"));
        assertFalse(operation(1).has("parent_entry"));
        assertEquals(2, state.directoryEntries().size());
        assertEquals("c1", state.nextDirectoryCursor());

        // Load more appends the next bounded page with the cursor.
        transport.reply("pc", "workstation.files", NativeApiFixtures.ok(
                "{\"revision\":5,\"generation\":2,\"request_id\":5,\"policy_revision\":9,"
                        + "\"entries\":[{\"entry_id\":57,\"name\":\"zeta.txt\",\"size\":1,"
                        + "\"version\":1}]}"));
        state.loadMoreDirectoryEntries();
        assertEquals("c1", operation(2).getString("cursor"));
        assertEquals(3, state.directoryEntries().size());
        assertNull(state.nextDirectoryCursor());
        NativeWorkstation.FileEntrySummary report = state.directoryEntries().get(0);

        // Opening a directory sends its opaque parent_entry and Up returns to the parent page.
        transport.reply("pc", "workstation.files", NativeApiFixtures.ok(
                "{\"revision\":6,\"generation\":2,\"request_id\":6,\"policy_revision\":9,"
                        + "\"entries\":[]}"));
        state.openDirectory(state.directoryEntries().get(1));
        assertEquals(56, operation(3).getUnsignedLong("parent_entry"));
        assertEquals(2, state.browseTrail().size());
        transport.reply("pc", "workstation.files", NativeApiFixtures.ok(
                "{\"revision\":7,\"generation\":2,\"request_id\":7,\"policy_revision\":9,"
                        + "\"entries\":[]}"));
        state.navigateUp();
        assertFalse(operation(4).has("parent_entry"));

        // Download uses Stat first and passes the live selection identifiers to the handler.
        transport.reply("pc", "workstation.files", NativeApiFixtures.ok(
                "{\"revision\":7,\"generation\":2,\"request_id\":8,\"policy_revision\":9,"
                        + "\"entry\":{\"entry_id\":55,\"name\":\"report.txt\",\"is_dir\":false,"
                        + "\"size\":3,\"version\":4,\"modified_unix_ms\":1,\"sha256\":\"" + sha + "\"}}"));
        state.downloadEntry(report, null);
        Json.Obj statOp = operation(5);
        assertEquals("stat", statOp.getString("op"));
        assertEquals(7, statOp.getUnsignedLong("share"));
        assertEquals(55, statOp.getUnsignedLong("entry"));
        assertEquals(1, downloads.size());
        assertEquals(7L, downloads.get(0)[0]);
        assertEquals(55L, downloads.get(0)[1]);
        assertEquals(4L, downloads.get(0)[2]);
        assertEquals(sha, downloads.get(0)[3]);
        assertEquals(9L, downloads.get(0)[4]);

        // PrepareUpload hands the host reservation verbatim to the transfer handler.
        transport.reply("pc", "workstation.files", NativeApiFixtures.ok(
                "{\"revision\":8,\"generation\":2,\"request_id\":9,\"policy_revision\":9,"
                        + "\"upload\":{\"share_id\":7,\"source_id\":11,\"destination_id\":12,"
                        + "\"version\":6,\"policy_revision\":9}}"));
        state.prepareUpload(7, 56L, "new.txt", 3, sha, "/tmp/stage.part");
        Json.Obj uploadOp = operation(6);
        assertEquals("prepare_upload", uploadOp.getString("op"));
        assertEquals(7, uploadOp.getUnsignedLong("share"));
        assertEquals(56, uploadOp.getUnsignedLong("parent_entry"));
        assertEquals("new.txt", uploadOp.getString("name"));
        assertEquals(3, uploadOp.getUnsignedLong("size"));
        assertEquals(sha, uploadOp.getString("sha256"));
        assertEquals(1, uploads.size());
        assertEquals(7L, uploads.get(0)[0]);
        assertEquals(11L, uploads.get(0)[1]);
        assertEquals(12L, uploads.get(0)[2]);
        assertEquals(6L, uploads.get(0)[3]);
        assertEquals(9L, uploads.get(0)[4]);
        assertEquals("/tmp/stage.part", uploads.get(0)[8]);
    }

    @Test
    public void displayScaleClampsToWindowsRangeAndFullDesktopUsesAtomicSwitchPresentation() {
        WorkHostState.Display display = new WorkHostState.Display(1, 0, 0, 1920, 1080, 100,
                "landscape", true);
        assertEquals(100, display.withScale(10).scalePct);
        assertEquals(500, display.withScale(900).scalePct);
        assertEquals(200, display.withScale(200).scalePct);
        assertTrue(display.withScale(200).rotated().isPortrait());

        ComputerDetails host = NativeApiFixtures.nativeHost("pc", "PC", true);
        HostEndpoint endpoint = HostEndpoint.of(host, "unique", NativeApiFixtures.crypto());
        List<String> calls = new ArrayList<>();
        List<String> args = new ArrayList<>();
        NativeApiClient sequencedClient = new NativeApiClient((ep, op, arg) -> {
            calls.add(ep.hostUuid + "|" + op);
            args.add(arg);
            if ("workstation.session".equals(op)) {
                Json.Obj req = Json.parseObject(arg);
                Json.Obj action = req.getObject("action");
                if ("switch_presentation".equals(action.getString("action"))) {
                    String target = action.getString("target");
                    return NativeApiFixtures.ok("{\"result\":\"ticket\",\"request_id\":4,\"ticket\":{"
                            + "\"attachment_token\":\"opaque-attachment\",\"generation\":2,"
                            + "\"role\":\"control\",\"scope\":\"" + target + "\","
                            + "\"work_alpn\":\"rubylight-work/1\",\"work_port\":47991}}");
                }
                return NativeApiFixtures.ok(TICKET_JSON);
            }
            if ("workstation.viewers".equals(op)) {
                return NativeApiFixtures.ok("{\"revision\":10,\"generation\":2,\"request_id\":5,"
                        + "\"viewers\":[{\"visit\":9,\"role\":\"viewer\",\"device\":\"Tablet\","
                        + "\"since_unix_ms\":1792303212000},{\"visit\":12,\"role\":\"viewer\","
                        + "\"device\":\"Phone\",\"since_unix_ms\":1792303224000}]}");
            }
            throw new NativeApiException(NativeApiException.Kind.UNAVAILABLE, op);
        }, endpoint);
        WorkHostState state = new WorkHostState(sequencedClient, Runnable::run, Runnable::run);
        state.applyStatusJson(Json.parseObject(CAPS_STATUS));
        state.start();
        assertEquals(1, state.viewers().size());
        calls.clear();
        args.clear();

        // 1. Atomic switch to Full Desktop disconnecting viewers sends exact SessionAction JSON.
        WorkHostState.AttachmentIdentity dialogIdentity = state.currentAttachmentIdentity();
        state.switchToFullDesktopDisconnectingViewers(
                state.captureViewerAudienceSnapshot(), dialogIdentity);
        assertEquals(WorkHostState.PresentationKind.FULL_DESKTOP, state.presentationKind());
        assertEquals(Arrays.asList("pc|workstation.session"), calls);
        Json.Obj sent = Json.parseObject(args.get(0));
        assertEquals("opaque-attachment", sent.getString("attachment"));
        assertEquals(2L, sent.getUnsignedLong("expected_generation"));
        assertEquals(7L, sent.getUnsignedLong("expected_revision"));
        Json.Obj action = sent.getObject("action");
        assertEquals("switch_presentation", action.getString("action"));
        assertEquals("desktop", action.getString("target"));
        assertTrue(action.getBoolean("disconnect_viewers"));
        assertFalse(action.has("reauthorize_viewers"));
        assertTrue(state.viewers().isEmpty());

        // 2. Switching back to Apps sends target="apps" with neither viewer option.
        calls.clear();
        args.clear();
        state.setPresentationKind(WorkHostState.PresentationKind.APPS);
        assertEquals(WorkHostState.PresentationKind.APPS, state.presentationKind());
        assertEquals(Arrays.asList("pc|workstation.session"), calls);
        Json.Obj appsAction = Json.parseObject(args.get(0)).getObject("action");
        assertEquals("switch_presentation", appsAction.getString("action"));
        assertEquals("apps", appsAction.getString("target"));
        assertFalse(appsAction.has("disconnect_viewers"));
        assertFalse(appsAction.has("reauthorize_viewers"));

        // 3. Reauthorizing explicit viewer visit IDs requires matching live viewers, then sends exact array.
        state.refreshViewers();
        assertEquals(2, state.viewers().size());
        calls.clear();
        args.clear();
        // Mismatched viewer visit set is refused locally before sending switch_presentation!
        state.switchToFullDesktopReauthorizingViewers(
                Collections.singletonList(9L), state.currentAttachmentIdentity());
        assertEquals(WorkHostState.PresentationKind.APPS, state.presentationKind());
        assertFalse("Mismatched reauthorize set must not submit switch_presentation",
                calls.contains("pc|workstation.session"));
        assertTrue("Audience drift triggers viewers refresh",
                calls.contains("pc|workstation.viewers"));

        calls.clear();
        args.clear();
        state.switchToFullDesktopReauthorizingViewers(
                Arrays.asList(9L, 12L), state.currentAttachmentIdentity());
        assertEquals(WorkHostState.PresentationKind.FULL_DESKTOP, state.presentationKind());
        Json.Obj reauthAction = Json.parseObject(args.get(0)).getObject("action");
        assertEquals("switch_presentation", reauthAction.getString("action"));
        assertEquals("desktop", reauthAction.getString("target"));
        assertFalse(reauthAction.has("disconnect_viewers"));
        assertEquals(2, reauthAction.getArray("reauthorize_viewers").length());
        assertEquals(9L, reauthAction.getArray("reauthorize_viewers").getLong(0));
        assertEquals(12L, reauthAction.getArray("reauthorize_viewers").getLong(1));
    }

    @Test
    public void startPassesObservedBaselineAndClearsStaleEndedPhaseOnTicket() {
        String endedStatus = STATUS_JSON
                .replace("\"revision\":7", "\"revision\":12")
                .replace("\"generation\":2", "\"generation\":5")
                .replace("\"phase\":\"active\"", "\"phase\":\"ended\"");
        transport.reply("pc", "workstation.status", NativeApiFixtures.ok(endedStatus));
        WorkHostState state = state();
        state.refreshStatus();
        assertTrue(state.isEnded());
        assertEquals(5, state.generation());
        assertEquals(12, state.revision());

        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        state.start();
        Json.Obj sent = body(1);
        assertEquals("start", sent.getObject("action").getString("action"));
        assertEquals(5, sent.getUnsignedLong("expected_generation"));
        assertEquals(12, sent.getUnsignedLong("expected_revision"));
        assertFalse("Stale ended phase must clear immediately on ticket acceptance", state.isEnded());
        assertEquals("active", state.phase());
    }

    @Test
    public void fullDesktopFailsClosedOnHostRefusalWrongScopeOrStaleDialogAttachment() {
        ComputerDetails host = NativeApiFixtures.nativeHost("pc", "PC", true);
        HostEndpoint endpoint = HostEndpoint.of(host, "unique", NativeApiFixtures.crypto());
        final String[] mode = {"wrong_scope"};
        final int[] viewerRefreshCount = {0};
        final int[] switchCalls = {0};
        NativeApiClient client = new NativeApiClient((ep, op, arg) -> {
            if ("workstation.session".equals(op)) {
                Json.Obj req = Json.parseObject(arg);
                if ("switch_presentation".equals(req.getObject("action").getString("action"))) {
                    switchCalls[0]++;
                    if ("wrong_scope".equals(mode[0])) {
                        return NativeApiFixtures.ok("{\"result\":\"ticket\",\"request_id\":4,"
                                + "\"ticket\":{\"attachment_token\":\"opaque-attachment\","
                                + "\"generation\":2,\"role\":\"control\",\"scope\":\"apps\","
                                + "\"work_alpn\":\"rubylight-work/1\",\"work_port\":47991}}");
                    }
                    if ("confirm_required".equals(mode[0])) {
                        return NativeApiFixtures.ok("{\"result\":\"refused\",\"request_id\":4,"
                                + "\"reason\":\"confirm_required\","
                                + "\"message\":\"Audience changed; confirm again.\"}");
                    }
                    if ("revision_conflict".equals(mode[0])) {
                        return NativeApiFixtures.ok("{\"result\":\"refused\",\"request_id\":4,"
                                + "\"reason\":\"revision_conflict\","
                                + "\"message\":\"Viewer list changed.\"}");
                    }
                    if ("not_permitted".equals(mode[0])) {
                        return NativeApiFixtures.ok("{\"result\":\"refused\",\"request_id\":4,"
                                + "\"reason\":\"not_permitted\","
                                + "\"message\":\"Desktop presentation is not permitted.\"}");
                    }
                }
                return NativeApiFixtures.ok(TICKET_JSON);
            }
            if ("workstation.viewers".equals(op)) {
                viewerRefreshCount[0]++;
                return NativeApiFixtures.ok("{\"revision\":9,\"generation\":2,\"request_id\":5,"
                        + "\"viewers\":[{\"visit\":9,\"role\":\"viewer\",\"device\":\"Tablet\","
                        + "\"since_unix_ms\":1792303212000},{\"visit\":15,\"role\":\"viewer\","
                        + "\"device\":\"Phone\",\"since_unix_ms\":1792303260000}]}");
            }
            throw new NativeApiException(NativeApiException.Kind.UNAVAILABLE, op);
        }, endpoint);
        WorkHostState state = new WorkHostState(client, Runnable::run, Runnable::run);
        state.applyStatusJson(Json.parseObject(CAPS_STATUS));
        state.start();
        java.util.Set<String> snapshot = state.captureViewerAudienceSnapshot();
        WorkHostState.AttachmentIdentity attachmentA = state.currentAttachmentIdentity();

        // Case 1: Host Ticket with scope != "desktop" keeps APPS.
        state.switchToFullDesktopDisconnectingViewers(snapshot, attachmentA);
        assertEquals(WorkHostState.PresentationKind.APPS, state.presentationKind());

        // Case 2: Refused(confirm_required) keeps APPS and refreshes viewers (now 2 viewers).
        mode[0] = "confirm_required";
        state.switchToFullDesktopDisconnectingViewers(snapshot, attachmentA);
        assertEquals(WorkHostState.PresentationKind.APPS, state.presentationKind());
        assertEquals(1, viewerRefreshCount[0]);

        // Case 2b (B2): Submitting with stale captured audience after viewers changed refuses locally
        // without calling workstation.session and refreshes viewers again!
        int switchesBeforeDrift = switchCalls[0];
        state.switchToFullDesktopDisconnectingViewers(snapshot, attachmentA);
        assertEquals(WorkHostState.PresentationKind.APPS, state.presentationKind());
        assertEquals("Stale captured viewer audience must not call switch_presentation",
                switchesBeforeDrift, switchCalls[0]);
        assertEquals(2, viewerRefreshCount[0]);

        // Re-capture updated audience snapshot for Cases 3 & 4.
        java.util.Set<String> updatedSnapshot = state.captureViewerAudienceSnapshot();

        // Case 3: Refused(revision_conflict) keeps APPS and refreshes viewers.
        mode[0] = "revision_conflict";
        state.switchToFullDesktopDisconnectingViewers(updatedSnapshot, attachmentA);
        assertEquals(WorkHostState.PresentationKind.APPS, state.presentationKind());
        assertEquals(3, viewerRefreshCount[0]);

        // Case 4: Refused(not_permitted) keeps APPS without claiming desktop.
        mode[0] = "not_permitted";
        state.switchToFullDesktopDisconnectingViewers(updatedSnapshot, attachmentA);
        assertEquals(WorkHostState.PresentationKind.APPS, state.presentationKind());

        // Case 5: Dialog identity captured on attachment A cannot commit after attachment changes to B!
        state.markTransportLost();
        state.start(); // attachment B (new epoch)
        int callsBefore = switchCalls[0];
        state.switchToFullDesktopDisconnectingViewers(updatedSnapshot, attachmentA);
        assertEquals("Dialog created on attachment A must not send switch on attachment B",
                callsBefore, switchCalls[0]);
        assertEquals(WorkHostState.PresentationKind.APPS, state.presentationKind());
    }

    @Test
    public void distinctHostStatesHaveUniqueAttachmentIdentitiesAndEmptyDisplaysFailClosed() {
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        WorkHostState stateA = state();
        stateA.start();
        WorkHostState.AttachmentIdentity idA = stateA.currentAttachmentIdentity();

        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        WorkHostState stateB = state();
        stateB.start();
        WorkHostState.AttachmentIdentity idB = stateB.currentAttachmentIdentity();

        // B4: Distinct controller/state instances with identical epochs/generations/roles/scopes
        // must NEVER compare equal!
        assertNotNull(idA);
        assertNotNull(idB);
        assertEquals(idA.epoch, idB.epoch);
        assertEquals(idA.generation, idB.generation);
        assertEquals(idA.role, idB.role);
        assertEquals(idA.scope, idB.scope);
        assertFalse("Distinct instances must have unique controllerInstanceId", idA.equals(idB));
        assertFalse(stateB.matchesAttachment(idA));
        assertTrue(stateA.matchesAttachment(idA));

        // M2: applyDisplays must refuse when no verified display list has been loaded yet.
        transport.calls.clear();
        assertTrue(stateA.displays().isEmpty());
        stateA.applyDisplays(Collections.singletonList(new WorkHostState.Display(
                1, 0, 0, 1920, 1080, 100, "landscape", true)));
        assertTrue("applyDisplays with empty monitor list must not contact host",
                transport.calls.isEmpty());
        assertNotNull(stateA.lastError());
    }

    @Test
    public void singlePanelDisplayValidationEnforcesDecision1AContract() {
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        WorkHostState state = state();
        state.start();
        state.applyDisplaysJson(Json.parseObject(
                "{\"revision\":5,\"displays\":[{\"id\":1,\"x\":0,\"y\":0,\"width\":1920,"
                        + "\"height\":1080,\"scale_pct\":100,\"orientation\":\"landscape\","
                        + "\"primary\":true}]}"));
        transport.calls.clear();
        transport.arguments.clear();

        // Wrong display ID
        state.applyDisplays(Collections.singletonList(new WorkHostState.Display(
                2, 0, 0, 1920, 1080, 100, "landscape", true)));
        // Non-zero origin / non-primary
        state.applyDisplays(Collections.singletonList(new WorkHostState.Display(
                1, 10, 0, 1920, 1080, 100, "landscape", true)));
        state.applyDisplays(Collections.singletonList(new WorkHostState.Display(
                1, 0, 0, 1920, 1080, 100, "landscape", false)));
        // Out of range / odd width
        state.applyDisplays(Collections.singletonList(new WorkHostState.Display(
                1, 0, 0, 199, 1080, 100, "landscape", true)));
        state.applyDisplays(Collections.singletonList(new WorkHostState.Display(
                1, 0, 0, 1921, 1080, 100, "landscape", true)));
        // Orientation vs width/height mismatch
        state.applyDisplays(Collections.singletonList(new WorkHostState.Display(
                1, 0, 0, 1920, 1080, 100, "portrait", true)));
        // Scale out of 100..500
        state.applyDisplays(Collections.singletonList(new WorkHostState.Display(
                1, 0, 0, 1920, 1080, 75, "landscape", true)));
        // matchClientDisplay invalid odd width and HDR=true
        state.matchClientDisplay(1081, 1920, 60000, false);
        state.matchClientDisplay(1920, 1080, 60000, true);
        assertTrue("Invalid single-panel requests must never contact the host",
                transport.calls.isEmpty());

        // Rotating landscape 1920x1080 swaps dimensions to 1080x1920 portrait (even width!).
        WorkHostState.Display rotated = state.displays().get(0).rotated();
        assertEquals("portrait", rotated.orientation);
        assertEquals(1080, rotated.width);
        assertEquals(1920, rotated.height);
        transport.reply("pc", "workstation.displays", NativeApiFixtures.ok(DISPLAYS_JSON));
        state.applyDisplays(Collections.singletonList(rotated));
        assertEquals(1, transport.calls.size());
    }

    @Test
    public void staleAsyncCallbacksFromPreviousAttachmentAreDropped() {
        List<Runnable> deferredWorker = new ArrayList<>();
        WorkHostState state = new WorkHostState(client(), deferredWorker::add, Runnable::run);
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        state.start();
        deferredWorker.remove(0).run();
        assertTrue(state.hasAttachment());

        transport.reply("pc", "workstation.apps", NativeApiFixtures.ok(APPS_JSON));
        state.refreshApps();
        assertEquals(1, deferredWorker.size());
        Runnable staleAppsJob = deferredWorker.remove(0);

        // Detach before the queued job runs.
        state.markTransportLost();
        assertFalse(state.hasAttachment());
        staleAppsJob.run();
        assertTrue("Stale job from prior attachment must not mutate apps", state.apps().isEmpty());
    }

    @Test
    public void generationChangeAfterApplyFileEventClearsUnmodifiableListsWithoutThrowing() {
        WorkHostState state = state();
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        state.start();
        assertEquals(2L, state.generation());

        // Populate transfers and fileOffers (both stored as Collections.unmodifiableList).
        state.applyFileEvent(new WorkSessionBridge.FileEvent(
                11L, "notes.txt", "download", "resumable", 10, 100, null));
        state.addFileOffer(new WorkHostState.FileOffer(
                "offer-1", "slide.pdf", "download", 2048, true));
        assertEquals(1, state.transfers().size());
        assertEquals(1, state.fileOffers().size());

        // Reattach on a DIFFERENT generation (generation 3): must NOT throw
        // UnsupportedOperationException from calling .clear() on unmodifiable lists!
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(
                "{\"result\":\"ticket\",\"request_id\":2,\"ticket\":{"
                        + "\"attachment_token\":\"gen3-token\",\"generation\":3,"
                        + "\"role\":\"control\",\"scope\":\"1\","
                        + "\"work_alpn\":\"rubylight-work/1\",\"work_port\":47991}}"));
        state.resume();
        assertNull("Generation change must not fail with UnsupportedOperationException",
                state.lastError());
        assertTrue(state.hasAttachment());
        assertEquals(3L, state.generation());
        assertTrue("Old transfers must be cleared on generation change", state.transfers().isEmpty());
        assertTrue("Old file offers must be cleared on generation change", state.fileOffers().isEmpty());
    }

    @Test
    public void attachmentInvalidationClearsCachedDisplaysAndRevision() {
        WorkHostState state = state();
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        state.start();
        transport.reply("pc", "workstation.displays", NativeApiFixtures.ok(DISPLAYS_JSON));
        state.refreshDisplays();
        assertEquals(2, state.displays().size());
        assertEquals(5L, state.displaysRevision());

        // Transport loss invalidates attachment state -> clears cached displays & revision.
        state.markTransportLost();
        assertTrue("Cached displays must be cleared on attachment invalidation",
                state.displays().isEmpty());
        assertEquals(0L, state.displaysRevision());

        // Reattaching on a new attachment must NOT reuse unverified cached displays.
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        state.resume();
        assertTrue(state.displays().isEmpty());
        assertEquals(0L, state.displaysRevision());
        transport.calls.clear();
        state.applyDisplays(Collections.singletonList(new WorkHostState.Display(
                1, 0, 0, 1920, 1080, 100, "landscape", true)));
        assertTrue("applyDisplays must fail closed until displays are refreshed for new attachment",
                transport.calls.isEmpty());
        assertNotNull(state.lastError());

        // Revocation also clears cached displays & revision.
        transport.reply("pc", "workstation.displays", NativeApiFixtures.ok(DISPLAYS_JSON));
        state.refreshDisplays();
        assertEquals(2, state.displays().size());
        assertEquals(5L, state.displaysRevision());
        state.revokeAttachment();
        assertTrue(state.displays().isEmpty());
        assertEquals(0L, state.displaysRevision());
    }

}
