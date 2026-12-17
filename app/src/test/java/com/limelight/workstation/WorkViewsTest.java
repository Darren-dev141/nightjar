/** Offline Robolectric tests for the Work destination views, toolbar, switcher and dialogs. */
package com.limelight.workstation;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Application;
import android.content.Context;
import android.content.DialogInterface;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.os.Looper;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.SeekBar;
import android.widget.TextView;

import androidx.appcompat.app.AlertDialog;
import androidx.appcompat.app.AppCompatActivity;

import com.google.android.material.button.MaterialButton;
import com.google.android.material.materialswitch.MaterialSwitch;
import com.limelight.R;
import com.limelight.nativeapi.HostEndpoint;
import com.limelight.nativeapi.NativeApiClient;
import com.limelight.nativeapi.NativeApiFixtures;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.jni.Json;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowDialog;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;

/** Verifies Work sub-views, explicit host actions, confirmations, grant gates and freeform intent. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class WorkViewsTest {
    public static final class TestScreen extends AppCompatActivity {
        @Override
        protected void onCreate(Bundle savedInstanceState) {
            setTheme(R.style.AppTheme);
            super.onCreate(savedInstanceState);
            setContentView(new FrameLayout(this));
        }
    }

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

    private static final String APPS_JSON = "{"
            + "\"revision\":4,\"generation\":2,\"request_id\":3,\"apps\":["
            + "{\"app_id\":101,\"state\":\"running\",\"presentation\":1},"
            + "{\"app_id\":202,\"state\":\"closed\"},"
            + "{\"app_id\":303,\"state\":\"preparing\",\"presentation\":2}]}";

    private static final String DISPLAYS_JSON = "{"
            + "\"revision\":5,\"generation\":2,\"request_id\":3,\"displays\":["
            + "{\"id\":1,\"x\":0,\"y\":0,\"width\":1920,\"height\":1080,\"scale_pct\":100,"
            + "\"orientation\":\"landscape\",\"primary\":true},"
            + "{\"id\":2,\"x\":1920,\"y\":0,\"width\":1080,\"height\":1920,\"scale_pct\":125,"
            + "\"orientation\":\"portrait\",\"primary\":false}]}";

    private static final String MANAGE_JSON = "{"
            + "\"revision\":6,\"generation\":2,\"request_id\":3,"
            + "\"processes\":[{\"pid\":4298,\"created_unix_ms\":1792303200100,\"kind\":\"app\"},"
            + "{\"pid\":1884,\"created_unix_ms\":1792303190000,\"kind\":\"worker\"}],"
            + "\"peripherals\":[{\"id\":11,\"class\":\"playback\",\"attached\":true},"
            + "{\"id\":12,\"class\":\"microphone\",\"attached\":true},"
            + "{\"id\":13,\"class\":\"webcam\",\"attached\":false}],"
            + "\"terminal\":{\"app_id\":404,\"since_unix_ms\":1792303220000}}";

    private final NativeApiFixtures.FakeTransport transport = new NativeApiFixtures.FakeTransport();

    private NativeApiClient client() {
        ComputerDetails host = NativeApiFixtures.nativeHost("pc", "PC", true);
        HostEndpoint endpoint = HostEndpoint.of(host, "unique", NativeApiFixtures.crypto());
        return new NativeApiClient(transport, endpoint);
    }

    private WorkHostState connectedState() {
        WorkHostState state = new WorkHostState(client(), Runnable::run, Runnable::run);
        state.applyStatusJson(Json.parseObject(STATUS_JSON));
        transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
        state.start();
        transport.calls.clear();
        transport.arguments.clear();
        return state;
    }

    private static void idle() {
        shadowOf(Looper.getMainLooper()).idle();
    }

    private static void collectText(View view, List<String> out) {
        if (view instanceof TextView) {
            CharSequence text = ((TextView) view).getText();
            if (text != null) out.add(text.toString());
        }
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) collectText(group.getChildAt(i), out);
        }
    }

    private static List<String> texts(View root) {
        List<String> out = new ArrayList<>();
        collectText(root, out);
        return out;
    }

    private static MaterialButton findButton(View root, String label) {
        if (root instanceof MaterialButton
                && label.contentEquals(((MaterialButton) root).getText())) {
            return (MaterialButton) root;
        }
        if (root instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) root;
            for (int i = 0; i < group.getChildCount(); i++) {
                MaterialButton found = findButton(group.getChildAt(i), label);
                if (found != null) return found;
            }
        }
        return null;
    }

    private static MaterialButton button(View root, String label) {
        MaterialButton found = findButton(root, label);
        assertNotNull("Missing button: " + label, found);
        return found;
    }

    private static void click(View root, String label) {
        button(root, label).performClick();
        idle();
    }

    private static SeekBar firstSeekBar(View root) {
        if (root instanceof SeekBar) return (SeekBar) root;
        if (root instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) root;
            for (int i = 0; i < group.getChildCount(); i++) {
                SeekBar found = firstSeekBar(group.getChildAt(i));
                if (found != null) return found;
            }
        }
        return null;
    }

    private static AlertDialog latestDialog() {
        idle();
        Object dialog = ShadowDialog.getLatestDialog();
        assertNotNull("Expected a confirmation dialog", dialog);
        assertTrue(dialog instanceof AlertDialog);
        return (AlertDialog) dialog;
    }

    private static String dialogMessage(AlertDialog dialog) {
        TextView message = dialog.findViewById(android.R.id.message);
        return message == null ? "" : message.getText().toString();
    }

    private Json.Obj body(int index) {
        return Json.parseObject(transport.arguments.get(index));
    }

    @Test
    public void tabsAndOverviewNeverStartAStreamUntilAnExplicitPrimaryAction() throws Exception {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            WorkHostState state = connectedState();
            WorkSubViews views = new WorkSubViews(activity, state);
            try {
                assertEquals(6, views.tabRow().getChildCount());
                assertTrue(transport.calls.isEmpty());
                for (String tab : Arrays.asList(WorkSubViews.TAB_OVERVIEW, WorkSubViews.TAB_APPLICATIONS,
                        WorkSubViews.TAB_DISPLAYS, WorkSubViews.TAB_DEVICES, WorkSubViews.TAB_FILES,
                        WorkSubViews.TAB_PERFORMANCE, WorkSubViews.TAB_OVERVIEW)) {
                    views.selectTab(tab);
                    assertEquals(tab, views.selectedTab());
                }
                assertTrue("Switching tabs never contacts the host", transport.calls.isEmpty());

                assertTrue(texts(views.overviewView()).contains("Workstation readiness: Active and ready"));
                assertTrue(texts(views.overviewView()).contains("Controller: Laptop (control)"));
                assertTrue(texts(views.overviewView()).contains("Viewers: Tablet"));
                assertTrue(texts(views.overviewView()).stream()
                        .anyMatch(text -> text.contains("biometric or PIN")));
                assertEquals("Continue here", views.overviewView().primaryButton().getText().toString());
                assertEquals("Watch", views.overviewView().watchButton().getText().toString());

                String detached = STATUS_JSON.replace("\"phase\":\"active\"", "\"phase\":\"detached\"");
                state.applyStatusJson(Json.parseObject(detached));
                assertEquals("Resume", views.overviewView().primaryButton().getText().toString());
                transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
                views.overviewView().primaryButton().performClick();
                idle();
                assertEquals(Arrays.asList("pc|workstation.session"), transport.calls);
                assertEquals("resume", body(0).getObject("action").getString("action"));

                transport.calls.clear();
                transport.arguments.clear();
                String ended = STATUS_JSON.replace("\"phase\":\"active\"", "\"phase\":\"ended\"");
                state.applyStatusJson(Json.parseObject(ended));
                assertEquals("Start", views.overviewView().primaryButton().getText().toString());
                views.overviewView().primaryButton().performClick();
                idle();
                assertEquals(Arrays.asList("pc|workstation.session"), transport.calls);
                assertEquals("start", body(0).getObject("action").getString("action"));
            } finally {
                views.dispose();
            }
        }
    }

    @Test
    public void applicationsSupportSearchPinLaunchTransferTaskManagerAndGatedTerminal() throws Exception {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            WorkHostState state = connectedState();
            transport.reply("pc", "workstation.apps", NativeApiFixtures.ok(APPS_JSON));
            transport.reply("pc", "workstation.manage", NativeApiFixtures.ok(MANAGE_JSON));
            WorkSubViews views = new WorkSubViews(activity, state);
            try {
                views.selectTab(WorkSubViews.TAB_APPLICATIONS);
                state.applyAppsJson(Json.parseObject(APPS_JSON));
                state.applyManageJson(Json.parseObject(MANAGE_JSON));
                List<String> appTexts = texts(views.appsList());
                assertTrue(appTexts.stream().anyMatch(text -> text.contains("App 101")));
                assertTrue(appTexts.stream().anyMatch(text -> text.contains("Pinned") == false));

                views.appSearch().setText("303");
                List<String> filtered = texts(views.appsList());
                assertTrue(filtered.stream().anyMatch(text -> text.contains("App 303")));
                assertFalse(filtered.stream().anyMatch(text -> text.contains("App 101")));
                views.appSearch().setText("");

                click(views.appsList(), "Pin");
                assertTrue(state.isPinned(101));
                click(views.appsList(), "Unpin");
                assertFalse(state.isPinned(101));

                click(views.appsList(), "Launch");
                assertEquals("launch", body(0).getObject("operation").getString("op"));
                assertEquals(101, body(0).getObject("operation").getUnsignedLong("app_id"));
                click(views.appsList(), "Close window");
                assertEquals("close_window", body(1).getObject("operation").getString("op"));

                click(views.appsList(), "Transfer…");
                AlertDialog transfer = latestDialog();
                assertTrue(dialogMessage(transfer).contains("Nothing moves silently"));
                assertEquals(2, transport.calls.size());
                transfer.getButton(DialogInterface.BUTTON_POSITIVE).performClick();
                idle();
                assertEquals(3, transport.calls.size());
                Json.Obj transferOp = body(2).getObject("operation");
                assertEquals("transfer", transferOp.getString("op"));
                assertEquals(101, transferOp.getUnsignedLong("app_id"));
                assertEquals(2, transferOp.getUnsignedLong("presentation"));

                List<String> taskTexts = texts(views.taskManagerList());
                assertTrue(taskTexts.stream().anyMatch(text -> text.contains("PID 4298")));
                assertTrue(taskTexts.stream().anyMatch(text -> text.contains("1792303200100")));
                click(views.taskManagerList(), "End process");
                Json.Obj terminate = body(3).getObject("operation");
                assertEquals("terminate_process", terminate.getString("op"));
                assertEquals(4298, terminate.getInt("pid"));
                assertEquals(1792303200100L, terminate.getUnsignedLong("created_unix_ms"));

                // The terminal grant gates the integrated terminal strictly.
                state.applyStatusJson(Json.parseObject(
                        STATUS_JSON.replace("\"terminal\":true", "\"terminal\":false")));
                assertNull(findButton(views.terminalSection(), "Open Terminal"));
                assertTrue(texts(views.terminalSection()).stream()
                        .anyMatch(text -> text.contains("terminal grant is required")));
                state.applyStatusJson(Json.parseObject(STATUS_JSON));
                assertNotNull(findButton(views.terminalSection(), "Open Terminal"));
                int before = transport.calls.size();
                click(views.terminalSection(), "Open Terminal");
                assertEquals(before + 1, transport.calls.size());
                assertEquals("open_terminal", body(before).getObject("operation").getString("op"));
            } finally {
                views.dispose();
            }
        }
    }

    @Test
    public void displaysDraftScaleRotateApplyMatchClientAndExternalMapping() throws Exception {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            WorkHostState state = connectedState();
            transport.reply("pc", "workstation.displays", NativeApiFixtures.ok(DISPLAYS_JSON));
            WorkSubViews views = new WorkSubViews(activity, state);
            try {
                views.selectTab(WorkSubViews.TAB_DISPLAYS);
                state.applyDisplaysJson(Json.parseObject(DISPLAYS_JSON));
                List<String> displayTexts = texts(views.displaysList());
                assertTrue(displayTexts.stream().anyMatch(text -> text.contains("Display 1 (Primary)")));
                assertTrue(displayTexts.stream().anyMatch(text -> text.contains("1920×1080")));
                assertTrue(displayTexts.stream().anyMatch(text -> text.contains("portrait")));
                assertEquals(2, views.displayDraft().size());

                click(views.displaysList(), "Scale +");
                assertEquals(125, views.displayDraft().get(0).scalePct);
                click(views.displaysList(), "Rotate");
                assertEquals("portrait", views.displayDraft().get(0).orientation);
                assertEquals(1080, views.displayDraft().get(0).width);
                assertEquals(1920, views.displayDraft().get(0).height);

                click(views.displaysList(), "Apply displays");
                assertEquals(Arrays.asList("pc|workstation.displays"), transport.calls);
                Json.Obj apply = body(0).getObject("operation");
                assertEquals("apply", apply.getString("op"));
                assertEquals(5, apply.getUnsignedLong("expected_revision"));
                assertEquals(2, apply.getArray("displays").length());
                assertEquals(125, apply.getArray("displays").getObject(0).getInt("scale_pct"));
                assertEquals("portrait", apply.getArray("displays").getObject(0).getString("orientation"));

                click(views.displaysPage(), "Match client display");
                assertEquals(2, transport.calls.size());
                Json.Obj match = body(1).getObject("operation");
                assertEquals("match_client", match.getString("op"));
                assertTrue(match.getObject("preferred").getInt("width") > 0);
                assertTrue(match.getObject("preferred").getInt("height") > 0);
                assertTrue(match.getObject("preferred").getInt("refresh_millihz") >= 1000);

                boolean hasExternal = views.externalDisplayCount() > 0;
                assertEquals(hasExternal, views.externalDisplayButton().isEnabled());
                if (!hasExternal) {
                    assertEquals("No external display detected.",
                            views.externalDisplayView().getText().toString());
                }
            } finally {
                views.dispose();
            }
        }
    }

    @Test
    public void devicesGatePeripheralClipboardAndNotificationTogglesOnLiveGrants() throws Exception {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            WorkHostState state = connectedState();
            transport.reply("pc", "workstation.manage", NativeApiFixtures.ok(MANAGE_JSON));
            WorkSubViews views = new WorkSubViews(activity, state);
            try {
                views.selectTab(WorkSubViews.TAB_DEVICES);
                state.applyManageJson(Json.parseObject(MANAGE_JSON));
                assertTrue(views.peripheralSwitch("playback").isEnabled());
                assertTrue(views.peripheralSwitch("playback").isChecked());
                assertTrue(views.peripheralSwitch("microphone").isEnabled());
                assertFalse(views.peripheralSwitch("webcam").isEnabled());
                assertFalse(views.peripheralSwitch("webcam").isChecked());
                assertFalse(views.peripheralSwitch("printer").isEnabled());
                assertTrue(views.clipboardReadSwitch().isEnabled());
                assertTrue(views.clipboardReadSwitch().isChecked());
                assertFalse(views.clipboardWriteSwitch().isEnabled());
                assertFalse(views.clipboardWriteSwitch().isChecked());
                assertTrue(views.notificationsSwitch().isEnabled());
                assertTrue(views.notificationsSwitch().isChecked());

                views.peripheralSwitch("playback").performClick();
                idle();
                assertFalse(state.isPeripheralClassEnabled("playback"));
                assertEquals(Arrays.asList("pc|workstation.manage"), transport.calls);
                Json.Obj detach = body(0).getObject("operation");
                assertEquals("detach_peripheral", detach.getString("op"));
                assertEquals(11, detach.getUnsignedLong("peripheral"));

                views.clipboardReadSwitch().performClick();
                idle();
                assertFalse(state.clipboardReadEnabled());
                views.notificationsSwitch().performClick();
                idle();
                assertFalse(state.notificationsEnabled());
            } finally {
                views.dispose();
            }
        }
    }

    @Test
    public void filesShowOffersMountsTransfersAndRequireConsentToAcceptOrResume() throws Exception {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            WorkHostState state = connectedState();
            state.setFileOffers(Collections.singletonList(
                    new WorkHostState.FileOffer("offer-1", "report.pdf", "incoming", 4096, true)));
            state.setMounts(Collections.singletonList(
                    new WorkHostState.MountSummary("Shared", "/work/shared", "read/write")));
            state.setTransfers(Collections.singletonList(
                    new WorkHostState.FileTransfer("old", "draft.txt", "outgoing", 10, 100, "resumable", true)));
            WorkSubViews views = new WorkSubViews(activity, state);
            try {
                views.selectTab(WorkSubViews.TAB_FILES);
                List<String> texts = texts(views.filesPage());
                assertTrue(texts.stream().anyMatch(text -> text.contains("report.pdf")));
                assertTrue(texts.stream().anyMatch(text -> text.contains("Consent required")));
                assertTrue(texts.stream().anyMatch(text -> text.contains("Shared")));
                assertTrue(texts.stream().anyMatch(text -> text.contains("/work/shared")));
                assertTrue(texts.stream().anyMatch(text -> text.contains("draft.txt")));
                assertTrue(texts.stream().anyMatch(text -> text.contains("resumable")));

                click(views.filesPage(), "Accept");
                AlertDialog accept = latestDialog();
                assertTrue(dialogMessage(accept).contains("Only this file offer is approved"));
                accept.getButton(DialogInterface.BUTTON_NEGATIVE).performClick();
                idle();
                assertEquals(1, state.fileOffers().size());
                click(views.filesPage(), "Accept");
                latestDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick();
                idle();
                assertTrue(state.fileOffers().isEmpty());
                assertEquals(2, state.transfers().size());

                click(views.filesPage(), "Resume");
                AlertDialog resume = latestDialog();
                assertTrue(dialogMessage(resume).contains("fresh consent is required"));
                resume.getButton(DialogInterface.BUTTON_POSITIVE).performClick();
                idle();
                assertEquals("active", state.transfers().get(0).state);

                click(views.filesPage(), "Cancel");
                assertTrue(state.transfers().get(0).isCancelled());
            } finally {
                views.dispose();
            }
        }
    }

    @Test
    public void performanceOffersQualityModesProfilesCustomLimitsAndScopedTelemetry() throws Exception {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            WorkHostState state = connectedState();
            WorkSubViews views = new WorkSubViews(activity, state);
            try {
                views.selectTab(WorkSubViews.TAB_PERFORMANCE);
                List<String> texts = texts(views.performancePage());
                for (WorkHostState.QualityMode mode : WorkHostState.QualityMode.values()) {
                    assertTrue("Missing quality mode " + mode.label,
                            texts.stream().anyMatch(text -> text.equals(mode.label)));
                }
                assertTrue(texts.stream().anyMatch(text -> text.contains("Compatibility badge")));
                assertTrue(texts.stream().anyMatch(text -> text.contains("Workstation stream only")));
                assertTrue(texts.stream().anyMatch(text -> text.contains("60.000 Hz")));
                assertTrue(texts.stream().anyMatch(text -> text.contains("45000 kbps")));
                assertTrue(texts.stream().anyMatch(text -> text.contains("120 ms")));

                click(views.performancePage(), "Lossless desktop");
                assertEquals(WorkHostState.QualityMode.LOSSLESS_DESKTOP, state.qualityMode());

                click(views.performancePage(), "Custom");
                assertEquals(WorkHostState.ResourceProfile.CUSTOM, state.resourceProfile());
                assertNotNull(button(views.performancePage(), "Apply custom limits"));
                SeekBar cpu = firstSeekBar(views.performancePage());
                assertNotNull(cpu);
                cpu.setProgress(20);
                click(views.performancePage(), "Apply custom limits");
                assertEquals(25, state.customCpuLimitPercent());

                click(views.performancePage(), "Workstation priority");
                assertEquals(WorkHostState.ResourceProfile.WORKSTATION_PRIORITY, state.resourceProfile());
                assertNull(findButton(views.performancePage(), "Apply custom limits"));
                assertTrue(transport.calls.isEmpty());
            } finally {
                views.dispose();
            }
        }
    }

    @Test
    public void toolbarAutoHidesKeepsReleaseVisibleAndConfirmsRestartAndEnd() throws Exception {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            WorkHostState state = connectedState();
            transport.reply("pc", "workstation.session", NativeApiFixtures.ok(TICKET_JSON));
            AtomicInteger switches = new AtomicInteger();
            WorkToolbar toolbar = new WorkToolbar(activity, state, switches::incrementAndGet);
            state.applyAppsJson(Json.parseObject(APPS_JSON));

            assertEquals(View.VISIBLE, toolbar.releaseInputButton().getVisibility());
            assertTrue(texts(toolbar).contains("Sharing · 1"));
            assertTrue(texts(toolbar).contains("Not recording"));
            assertTrue(texts(toolbar).contains("Audience 1"));
            assertEquals("Release input", toolbar.releaseInputButton().getText().toString());

            toolbar.releaseInputButton().performClick();
            idle();
            assertTrue(state.isInputReleased());
            assertEquals("Input released", toolbar.releaseInputButton().getText().toString());

            state.setRecording(true);
            toolbar.render();
            assertTrue(texts(toolbar).contains("Recording"));

            toolbar.hideControls();
            assertEquals(View.GONE, toolbar.controlsScroll().getVisibility());
            assertTrue(toolbar.isAutoHidden());
            assertEquals(View.VISIBLE, toolbar.releaseInputButton().getVisibility());
            toolbar.showControls();
            assertEquals(View.VISIBLE, toolbar.controlsScroll().getVisibility());
            assertFalse(toolbar.isAutoHidden());

            toolbar.switcherButton().performClick();
            assertEquals(1, switches.get());

            toolbar.continueButton().performClick();
            idle();
            assertEquals(Arrays.asList("pc|workstation.session"), transport.calls);
            assertEquals("resume", body(0).getObject("action").getString("action"));

            transport.calls.clear();
            transport.arguments.clear();
            toolbar.disconnectButton().performClick();
            idle();
            assertEquals("disconnect", body(0).getObject("action").getString("action"));
            assertFalse(state.hasAttachment());

            // Reconnect for restart/end which need the live attachment.
            state.start();
            idle();
            transport.calls.clear();
            transport.arguments.clear();

            toolbar.restartButton().performClick();
            AlertDialog restart = latestDialog();
            String restartMessage = dialogMessage(restart);
            assertTrue(restartMessage.contains("PC itself is not rebooted"));
            assertTrue(restartMessage.contains("App 101"));
            restart.getButton(DialogInterface.BUTTON_NEGATIVE).performClick();
            idle();
            assertTrue("Cancel never restarts", transport.calls.isEmpty());
            toolbar.restartButton().performClick();
            AlertDialog restartAgain = latestDialog();
            restartAgain.getButton(DialogInterface.BUTTON_POSITIVE).performClick();
            idle();
            assertEquals("restart", body(0).getObject("action").getString("action"));
            assertTrue(body(0).getObject("action").getBoolean("confirm_restart"));

            transport.calls.clear();
            transport.arguments.clear();
            toolbar.endButton().performClick();
            AlertDialog end = latestDialog();
            String endMessage = dialogMessage(end);
            assertTrue(endMessage.contains("Unsaved documents and work may be lost"));
            assertTrue(endMessage.contains("Disconnect"));
            assertTrue("Cancel holds focus by default",
                    end.getButton(DialogInterface.BUTTON_NEGATIVE).hasFocus());
            end.getButton(DialogInterface.BUTTON_NEGATIVE).performClick();
            idle();
            assertTrue("Cancel never ends the workstation", transport.calls.isEmpty());
            toolbar.endButton().performClick();
            AlertDialog endAgain = latestDialog();
            endAgain.getButton(DialogInterface.BUTTON_POSITIVE).performClick();
            idle();
            assertEquals("end", body(0).getObject("action").getString("action"));
            assertTrue(body(0).getObject("action").getBoolean("confirm_end"));
            assertEquals("ended", state.phase());
        }
    }

    @Test
    public void windowSwitcherShowsSurfacesSelectsAndExposesFreeformHook() throws Exception {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            WorkHostState state = connectedState();
            transport.reply("pc", "workstation.apps", NativeApiFixtures.ok(APPS_JSON));
            state.applyAppsJson(Json.parseObject(APPS_JSON));
            state.applyDisplaysJson(Json.parseObject(DISPLAYS_JSON));
            WorkWindowSwitcher switcher = new WorkWindowSwitcher(activity, state);
            assertEquals(View.GONE, switcher.getVisibility());
            assertFalse(switcher.isOpen());
            assertEquals(5, switcher.surfaceCount());

            List<String> selected = new ArrayList<>();
            switcher.setSelectionListener(new WorkWindowSwitcher.SelectionListener() {
                @Override public void onSelectApp(WorkHostState.App app) {
                    selected.add("app:" + app.appId);
                }
                @Override public void onSelectDisplay(WorkHostState.Display display) {
                    selected.add("display:" + display.id);
                }
            });
            switcher.show();
            assertEquals(View.VISIBLE, switcher.getVisibility());
            assertTrue(switcher.isOpen());
            assertTrue(texts(switcher).stream().anyMatch(text -> text.contains("App 101")));
            assertTrue(texts(switcher).stream().anyMatch(text -> text.contains("Display 2")));
            click(switcher, "App 101 · running");
            click(switcher, "Display 2 · 1080×1920");
            assertEquals(Arrays.asList("app:101", "display:2"), selected);
            assertTrue("Selecting a surface does not start an app by itself", transport.calls.isEmpty());
            switcher.toggle();
            assertEquals(View.GONE, switcher.getVisibility());

            Intent intent = WorkWindowSwitcher.freeformWindowIntent(activity, 303);
            assertEquals(WorkWindowSwitcher.ACTION_WORK_APP_WINDOW, intent.getAction());
            assertEquals(activity.getPackageName(), intent.getPackage());
            assertEquals(303, intent.getLongExtra(WorkWindowSwitcher.EXTRA_APP_ID, 0));
            assertFalse(intent.toUri(Intent.URI_INTENT_SCHEME).contains("opaque-attachment"));

            shadowOf(activity.getPackageManager()).setSystemFeature(
                    PackageManager.FEATURE_FREEFORM_WINDOW_MANAGEMENT, false);
            assertFalse(WorkWindowSwitcher.supportsFreeformWindows(activity));
            assertFalse(WorkWindowSwitcher.launchInFreeformWindow(activity, 101, null));
            shadowOf(activity.getPackageManager()).setSystemFeature(
                    PackageManager.FEATURE_FREEFORM_WINDOW_MANAGEMENT, true);
            assertTrue(WorkWindowSwitcher.supportsFreeformWindows(activity));
        }
    }

    @Test
    public void devicesShowsSecurityKeysAndWebAuthnBannerRequiresExplicitApproval() throws Exception {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            WorkHostState state = connectedState();
            state.applyStatusJson(Json.parseObject(STATUS_JSON
                    .replace("\"peripherals\":[\"playback\",\"microphone\"]",
                            "\"peripherals\":[\"playback\",\"microphone\",\"security_key\"]")
                    .replace("\"telemetry\":{",
                            "\"capabilities\":{\"security_key\":true},\"telemetry\":{")));
            final byte[] ceremony = new byte[16];
            java.util.Arrays.fill(ceremony, (byte) 0x5c);
            final byte[] cbor = new byte[]{0x02, (byte) 0xa1, 0x01, 0x02};
            final byte[] response = new byte[]{0x00, (byte) 0xa1, 0x02, 0x03};
            final java.util.ArrayDeque<WorkSessionBridge.WebAuthnMessage> queue =
                    new java.util.ArrayDeque<>();
            final int[] cancelCount = {0};
            final byte[][] responded = {null};
            WorkTestBridge webAuthnTransport = new WorkTestBridge() {
                @Override
                public WorkSessionBridge.WebAuthnMessage pollWebAuthn() {
                    return queue.pollFirst();
                }

                @Override
                public boolean respondWebAuthn(byte[] ceremonyId, byte[] cborResponse) {
                    if (!java.util.Arrays.equals(ceremony, ceremonyId)) return false;
                    responded[0] = cborResponse.clone();
                    return true;
                }

                @Override
                public boolean cancelWebAuthn(byte[] ceremonyId) {
                    if (!java.util.Arrays.equals(ceremony, ceremonyId)) return false;
                    cancelCount[0]++;
                    return true;
                }
            };
            final int[] approved = {0};
            WorkWebAuthnBridge.Authenticator auth = new WorkWebAuthnBridge.Authenticator() {
                @Override
                public void perform(WorkWebAuthnBridge.Request request,
                                    WorkWebAuthnBridge.Authenticator.Callback callback) {
                    approved[0]++;
                    callback.onResponse(response.clone());
                }

                @Override
                public void cancel() {
                }
            };
            WorkWebAuthnBridge bridge = new WorkWebAuthnBridge(
                    webAuthnTransport, auth, "Studio PC");
            bridge.setEnabled(true);
            WorkSubViews views = new WorkSubViews(activity, state, bridge);
            try {
                views.selectTab(WorkSubViews.TAB_DEVICES);
                MaterialSwitch securityKeys = views.peripheralSwitch("security_key");
                assertNotNull(securityKeys);
                assertTrue(securityKeys.isEnabled());
                assertEquals(View.GONE, views.webAuthnBanner().getVisibility());

                queue.addLast(WorkSessionBridge.WebAuthnMessage.request(
                        ceremony, "github.com", 30_000, cbor));
                bridge.poll();
                idle();
                assertEquals(View.VISIBLE, views.webAuthnBanner().getVisibility());
                assertEquals("Studio PC is asking for a security key for github.com",
                        views.webAuthnMessage().getText().toString());
                assertEquals(View.VISIBLE, views.webAuthnApproveButton().getVisibility());
                assertEquals("Use security key", views.webAuthnApproveButton().getText().toString());
                assertEquals("Cancel", views.webAuthnCancelButton().getText().toString());
                assertEquals(0, approved[0]);

                views.webAuthnApproveButton().performClick();
                idle();
                assertEquals(1, approved[0]);
                assertNotNull(responded[0]);
                assertTrue(java.util.Arrays.equals(response, responded[0]));
                assertEquals(View.GONE, views.webAuthnBanner().getVisibility());

                // A second request cancelled from the banner never invokes the authenticator.
                queue.addLast(WorkSessionBridge.WebAuthnMessage.request(
                        ceremony, "github.com", 30_000, cbor));
                bridge.poll();
                idle();
                assertEquals(View.VISIBLE, views.webAuthnBanner().getVisibility());
                views.webAuthnCancelButton().performClick();
                idle();
                assertEquals(1, approved[0]);
                assertEquals(1, cancelCount[0]);
                assertEquals(View.GONE, views.webAuthnBanner().getVisibility());
            } finally {
                views.dispose();
            }

            // Without the capability the Security keys switch stays disabled.
            WorkHostState legacy = connectedState();
            legacy.applyStatusJson(Json.parseObject(STATUS_JSON));
            WorkSubViews legacyViews = new WorkSubViews(activity, legacy);
            try {
                legacyViews.selectTab(WorkSubViews.TAB_DEVICES);
                MaterialSwitch legacySwitch = legacyViews.peripheralSwitch("security_key");
                assertNotNull(legacySwitch);
                assertFalse(legacySwitch.isEnabled());
                assertTrue(texts(legacyViews.devicesPage()).contains("Security keys"));
                assertTrue(texts(legacyViews.devicesPage()).stream()
                        .noneMatch(text -> text.toLowerCase(java.util.Locale.ROOT)
                                .contains("experimental")));
                assertFalse(texts(legacyViews.devicesPage()).stream()
                        .anyMatch(text -> text.toLowerCase(java.util.Locale.ROOT)
                                .contains("dvcs")));
            } finally {
                legacyViews.dispose();
            }
        }
    }

    @Test
    public void lifecycleDialogsAlwaysRequireExplicitConfirmation() throws Exception {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            AtomicInteger confirmed = new AtomicInteger();

            AlertDialog restart = WorkLifecycleDialogs.confirmRestart(activity,
                    Arrays.asList("App 101", "App 303"), confirmed::incrementAndGet);
            String restartMessage = dialogMessage(restart);
            assertTrue(restartMessage.contains("PC itself is not rebooted"));
            assertTrue(restartMessage.contains("App 101, App 303"));
            restart.getButton(DialogInterface.BUTTON_NEGATIVE).performClick();
            idle();
            assertEquals(0, confirmed.get());

            AlertDialog end = WorkLifecycleDialogs.confirmEnd(activity, confirmed::incrementAndGet);
            assertTrue(dialogMessage(end).contains("Unsaved documents and work may be lost"));
            idle();
            assertTrue("Cancel is the default", end.getButton(DialogInterface.BUTTON_NEGATIVE).hasFocus());
            end.getButton(DialogInterface.BUTTON_POSITIVE).performClick();
            idle();
            assertEquals(1, confirmed.get());

            AlertDialog handoff = WorkLifecycleDialogs.confirmHandoff(activity, confirmed::incrementAndGet);
            assertTrue(dialogMessage(handoff).contains("Work keeps running"));
            handoff.getButton(DialogInterface.BUTTON_POSITIVE).performClick();
            idle();
            assertEquals(2, confirmed.get());

            AlertDialog transfer = WorkLifecycleDialogs.confirmTransfer(activity, 101, 2,
                    confirmed::incrementAndGet);
            assertTrue(dialogMessage(transfer).contains("original window may close"));
            transfer.getButton(DialogInterface.BUTTON_POSITIVE).performClick();
            idle();
            assertEquals(3, confirmed.get());

            AlertDialog accept = WorkLifecycleDialogs.confirmFileTransfer(activity, "report.pdf",
                    false, confirmed::incrementAndGet);
            assertTrue(dialogMessage(accept).contains("Only this file offer is approved"));
            accept.getButton(DialogInterface.BUTTON_POSITIVE).performClick();
            idle();
            assertEquals(4, confirmed.get());

            AlertDialog resume = WorkLifecycleDialogs.confirmFileTransfer(activity, "draft.txt",
                    true, confirmed::incrementAndGet);
            assertTrue(dialogMessage(resume).contains("fresh consent is required"));
            resume.getButton(DialogInterface.BUTTON_NEGATIVE).performClick();
            idle();
            assertEquals(4, confirmed.get());
        }
    }
}
