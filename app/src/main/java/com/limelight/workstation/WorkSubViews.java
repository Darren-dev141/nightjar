/** Sub-navigation and detail tabs for Nightjar's 8.0 Work destination. */
package com.limelight.workstation;

import android.app.Presentation;
import android.content.Context;
import android.hardware.display.DisplayManager;
import android.os.Looper;
import android.text.Editable;
import android.text.InputType;
import android.text.TextWatcher;
import android.util.DisplayMetrics;
import android.view.Display;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.SeekBar;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.appcompat.widget.AppCompatEditText;

import com.google.android.material.button.MaterialButton;
import com.google.android.material.materialswitch.MaterialSwitch;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * Hosts the Overview, Applications, Displays, Devices, Files and Performance tabs over one
 * {@link WorkHostState}. Selecting a tab or rendering never starts a stream; only explicit
 * controls invoke the host routes or confirmation dialogs.
 */
public final class WorkSubViews extends LinearLayout {
    public static final String TAB_OVERVIEW = "Overview";
    public static final String TAB_APPLICATIONS = "Applications";
    public static final String TAB_DISPLAYS = "Displays";
    public static final String TAB_DEVICES = "Devices";
    public static final String TAB_FILES = "Files";
    public static final String TAB_PERFORMANCE = "Performance";

    private static final String[] TABS = {
            TAB_OVERVIEW, TAB_APPLICATIONS, TAB_DISPLAYS,
            TAB_DEVICES, TAB_FILES, TAB_PERFORMANCE
    };
    private static final String[] PERIPHERAL_CLASSES = {
            "playback", "microphone", "webcam", "printer", "usb", "tablet", "security_key"
    };

    private final WorkHostState state;
    private final Map<String, MaterialButton> tabButtons = new LinkedHashMap<>();
    private final LinearLayout webAuthnBanner;
    private final TextView webAuthnMessage;
    private final TextView webAuthnDetail;
    private final MaterialButton webAuthnApproveButton;
    private final MaterialButton webAuthnCancelButton;
    private final LinearLayout tabRow;
    private final LinearLayout content;
    private final WorkOverviewView overviewView;
    private final LinearLayout appsPage = new LinearLayout(getContext());
    private final LinearLayout displaysPage = new LinearLayout(getContext());
    private final LinearLayout devicesPage = new LinearLayout(getContext());
    private final LinearLayout filesPage = new LinearLayout(getContext());
    private final LinearLayout performancePage = new LinearLayout(getContext());

    private final EditText appSearch;
    private final LinearLayout appsList;
    private final TextView appsSummary;
    private final LinearLayout taskManagerList;
    private final LinearLayout terminalSection;

    private final LinearLayout displaysList;
    private final TextView externalDisplayView;
    private final MaterialButton externalDisplayButton;
    @Nullable private Presentation externalPresentation;

    private final Map<String, MaterialSwitch> peripheralSwitches = new LinkedHashMap<>();
    private final MaterialSwitch clipboardReadSwitch;
    private final MaterialSwitch clipboardWriteSwitch;
    private final MaterialSwitch notificationsSwitch;

    private final WorkHostState.Listener stateListener = new WorkHostState.Listener() {
        @Override public void onWorkStateChanged(@NonNull WorkHostState ignored) {
            render();
        }
    };

    private final WorkWebAuthnBridge.Listener webAuthnListener = ignored -> runOnUi(this::renderWebAuthnBanner);
    @Nullable private WorkWebAuthnBridge boundWebAuthnBridge;

    private static void runOnUi(Runnable work) {
        if (Looper.myLooper() == Looper.getMainLooper()) work.run();
        else new android.os.Handler(Looper.getMainLooper()).post(work);
    }

    private String selectedTab = TAB_OVERVIEW;
    private List<WorkHostState.Display> displayDraft = new ArrayList<>();
    private List<WorkHostState.Display> displaySource = new ArrayList<>();
    private long displayDraftRevision = -1;
    private int customCpu;
    private int customBandwidth;
    private int customFrameRate;
    private int customGpu;
    private boolean customInitialized;
    private boolean renderingDevices;
    private boolean listening;
    private boolean disposed;

    public WorkSubViews(@NonNull Context context, @NonNull WorkHostState state) {
        this(context, state, null);
    }

    public WorkSubViews(@NonNull Context context, @NonNull WorkHostState state,
                        @Nullable WorkWebAuthnBridge webAuthnBridge) {
        super(context);
        this.state = state;
        setOrientation(VERTICAL);
        setClipChildren(false);
        setClipToPadding(false);
        setSaveEnabled(false);
        setSaveFromParentEnabled(false);

        webAuthnBanner = WorkStyle.card(context);
        webAuthnBanner.setVisibility(GONE);
        webAuthnMessage = WorkStyle.text(context, "");
        webAuthnMessage.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_ASSERTIVE);
        webAuthnBanner.addView(webAuthnMessage);
        webAuthnDetail = WorkStyle.supporting(context, "");
        WorkStyle.addWithTopMargin(webAuthnBanner, webAuthnDetail, 4);
        LinearLayout webAuthnActions = WorkStyle.row(context);
        webAuthnApproveButton = WorkStyle.smallButton(context, "Use security key", true);
        webAuthnApproveButton.setOnClickListener(v -> {
            WorkWebAuthnBridge bridge = boundWebAuthnBridge;
            if (bridge != null) bridge.approve();
        });
        webAuthnActions.addView(webAuthnApproveButton);
        webAuthnCancelButton = WorkStyle.smallButton(context, "Cancel", false);
        webAuthnCancelButton.setOnClickListener(v -> {
            WorkWebAuthnBridge bridge = boundWebAuthnBridge;
            if (bridge != null) bridge.cancel();
        });
        LinearLayout.LayoutParams cancelParams = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        cancelParams.setMarginStart(WorkStyle.dp(context, 6));
        webAuthnActions.addView(webAuthnCancelButton, cancelParams);
        WorkStyle.addWithTopMargin(webAuthnBanner, webAuthnActions, 8);
        addView(webAuthnBanner, new LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        HorizontalScrollView tabScroll = new HorizontalScrollView(context);
        tabScroll.setHorizontalScrollBarEnabled(false);
        tabScroll.setFocusable(false);
        tabScroll.setSaveEnabled(false);
        tabRow = new LinearLayout(context);
        tabRow.setOrientation(HORIZONTAL);
        tabRow.setPadding(0, WorkStyle.dp(context, 4), 0, WorkStyle.dp(context, 4));
        tabRow.setSaveEnabled(false);
        tabRow.setSaveFromParentEnabled(false);
        for (String tab : TABS) {
            MaterialButton button = WorkStyle.smallButton(context, tab, false);
            button.setId(View.generateViewId());
            button.setOnClickListener(v -> selectTab(tab));
            LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            params.setMarginEnd(WorkStyle.dp(context, 6));
            tabRow.addView(button, params);
            tabButtons.put(tab, button);
        }
        tabScroll.addView(tabRow, new HorizontalScrollView.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        addView(tabScroll, new LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        content = new LinearLayout(context);
        content.setOrientation(VERTICAL);
        content.setSaveEnabled(false);
        content.setSaveFromParentEnabled(false);
        addView(content, new LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        overviewView = new WorkOverviewView(context, state);
        content.addView(overviewView, new LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        for (LinearLayout page : new LinearLayout[]{
                appsPage, displaysPage, devicesPage, filesPage, performancePage}) {
            page.setOrientation(VERTICAL);
            page.setClipChildren(false);
            page.setClipToPadding(false);
            page.setSaveEnabled(false);
            page.setSaveFromParentEnabled(false);
            content.addView(page, new LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }

        // Applications page structure with a stable search field and lists.
        appsSummary = WorkStyle.sectionTitle(context, "Applications");
        appsPage.addView(appsSummary);
        LinearLayout appControls = WorkStyle.row(context);
        appSearch = new AppCompatEditText(context);
        appSearch.setHint("Search applications");
        appSearch.setInputType(InputType.TYPE_CLASS_TEXT);
        appSearch.setSingleLine(true);
        appSearch.setSaveEnabled(false);
        appSearch.addTextChangedListener(new TextWatcher() {
            @Override public void beforeTextChanged(CharSequence s, int start, int count, int after) { }
            @Override public void onTextChanged(CharSequence s, int start, int before, int count) { }
            @Override public void afterTextChanged(Editable s) { renderAppsList(); }
        });
        appControls.addView(appSearch, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        MaterialButton refreshApps = WorkStyle.smallButton(context, "Refresh apps", false);
        refreshApps.setOnClickListener(v -> state.refreshApps());
        LinearLayout.LayoutParams refreshParams = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        refreshParams.setMarginStart(WorkStyle.dp(context, 6));
        appControls.addView(refreshApps, refreshParams);
        WorkStyle.addWithTopMargin(appsPage, appControls, 6);

        appsList = new LinearLayout(context);
        appsList.setOrientation(VERTICAL);
        appsList.setSaveEnabled(false);
        WorkStyle.addWithTopMargin(appsPage, appsList, 6);

        WorkStyle.addWithTopMargin(appsPage,
                WorkStyle.sectionTitle(context, "Task Manager (workstation only)"), 14);
        MaterialButton refreshManage = WorkStyle.smallButton(context, "Refresh Task Manager", false);
        refreshManage.setOnClickListener(v -> state.refreshManage());
        appsPage.addView(refreshManage);
        taskManagerList = new LinearLayout(context);
        taskManagerList.setOrientation(VERTICAL);
        taskManagerList.setSaveEnabled(false);
        WorkStyle.addWithTopMargin(appsPage, taskManagerList, 6);

        WorkStyle.addWithTopMargin(appsPage,
                WorkStyle.sectionTitle(context, "Integrated Terminal"), 14);
        terminalSection = new LinearLayout(context);
        terminalSection.setOrientation(VERTICAL);
        terminalSection.setSaveEnabled(false);
        appsPage.addView(terminalSection);

        // Displays page structure with a draft layout that only applies on request.
        displaysPage.addView(WorkStyle.sectionTitle(context, "Displays"));
        LinearLayout displayControls = WorkStyle.row(context);
        MaterialButton refreshDisplays = WorkStyle.smallButton(context, "Refresh displays", false);
        refreshDisplays.setOnClickListener(v -> state.refreshDisplays());
        displayControls.addView(refreshDisplays);
        MaterialButton matchClient = WorkStyle.smallButton(context, "Match client display", false);
        matchClient.setOnClickListener(v -> matchClientDisplay());
        LinearLayout.LayoutParams matchParams = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        matchParams.setMarginStart(WorkStyle.dp(context, 6));
        displayControls.addView(matchClient, matchParams);
        WorkStyle.addWithTopMargin(displaysPage, displayControls, 6);
        displaysList = new LinearLayout(context);
        displaysList.setOrientation(VERTICAL);
        displaysList.setSaveEnabled(false);
        WorkStyle.addWithTopMargin(displaysPage, displaysList, 6);
        externalDisplayView = WorkStyle.supporting(context, "");
        WorkStyle.addWithTopMargin(displaysPage, externalDisplayView, 8);
        externalDisplayButton = WorkStyle.smallButton(context, "Map to external display", false);
        externalDisplayButton.setOnClickListener(v -> mapToExternalDisplay());
        WorkStyle.addWithTopMargin(displaysPage, externalDisplayButton, 4);

        // Devices page structure with live grant gating.
        devicesPage.addView(WorkStyle.sectionTitle(context, "Devices"));
        WorkStyle.addWithTopMargin(devicesPage,
                WorkStyle.supporting(context, "Peripheral classes are enabled only while granted on the host."), 2);
        MaterialButton refreshDevices = WorkStyle.smallButton(context, "Refresh devices", false);
        refreshDevices.setOnClickListener(v -> state.refreshPeripherals());
        WorkStyle.addWithTopMargin(devicesPage, refreshDevices, 4);
        for (String cls : PERIPHERAL_CLASSES) {
            LinearLayout row = WorkStyle.row(context);
            TextView label = WorkStyle.text(context, peripheralLabel(cls));
            row.addView(label, new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            MaterialSwitch toggle = new MaterialSwitch(context);
            toggle.setContentDescription(peripheralLabel(cls));
            toggle.setSaveEnabled(false);
            row.addView(toggle);
            WorkStyle.addWithTopMargin(devicesPage, row, 6);
            peripheralSwitches.put(cls, toggle);
        }
        WorkStyle.addWithTopMargin(devicesPage,
                WorkStyle.sectionTitle(context, "Clipboard and notifications"), 12);
        clipboardReadSwitch = addSwitchRow(devicesPage, "Clipboard read");
        clipboardWriteSwitch = addSwitchRow(devicesPage, "Clipboard write");
        notificationsSwitch = addSwitchRow(devicesPage, "Notifications");

        // Files page is rebuilt on each render; Performance too.
        performancePage.setPadding(0, 0, 0, 0);

        bindWebAuthnBridge(webAuthnBridge != null ? webAuthnBridge : state.webAuthnBridge());
        listen();
        render();
    }

    /** Selects the security-key bridge whose RP ID confirmation banner this view shows. */
    public void setWebAuthnBridge(@Nullable WorkWebAuthnBridge bridge) {
        bindWebAuthnBridge(bridge);
        renderWebAuthnBanner();
    }

    private void bindWebAuthnBridge(@Nullable WorkWebAuthnBridge bridge) {
        if (boundWebAuthnBridge == bridge) return;
        if (boundWebAuthnBridge != null) {
            boundWebAuthnBridge.removeListener(webAuthnListener);
        }
        boundWebAuthnBridge = bridge;
        if (boundWebAuthnBridge != null && listening) {
            boundWebAuthnBridge.addListener(webAuthnListener);
        }
    }

    private void renderWebAuthnBanner() {
        WorkWebAuthnBridge bridge = boundWebAuthnBridge;
        WorkWebAuthnBridge.Prompt prompt = bridge == null ? null : bridge.prompt();
        if (prompt == null) {
            webAuthnBanner.setVisibility(GONE);
            return;
        }
        webAuthnMessage.setText(prompt.message());
        webAuthnDetail.setText(prompt.detail());
        webAuthnApproveButton.setVisibility(prompt.awaitingApproval ? VISIBLE : GONE);
        webAuthnCancelButton.setVisibility(VISIBLE);
        webAuthnBanner.setVisibility(VISIBLE);
    }

    private void listen() {
        if (listening || disposed) return;
        state.addListener(stateListener);
        bindWebAuthnBridge(boundWebAuthnBridge != null
                ? boundWebAuthnBridge : state.webAuthnBridge());
        if (boundWebAuthnBridge != null) {
            boundWebAuthnBridge.addListener(webAuthnListener);
        }
        listening = true;
    }

    private void unlisten() {
        if (!listening) return;
        state.removeListener(stateListener);
        if (boundWebAuthnBridge != null) {
            boundWebAuthnBridge.removeListener(webAuthnListener);
        }
        listening = false;
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        listen();
        if (!disposed) render();
    }

    @Override
    protected void onDetachedFromWindow() {
        unlisten();
        super.onDetachedFromWindow();
    }

    private MaterialSwitch addSwitchRow(LinearLayout parent, String labelText) {
        LinearLayout row = WorkStyle.row(getContext());
        TextView label = WorkStyle.text(getContext(), labelText);
        row.addView(label, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        MaterialSwitch toggle = new MaterialSwitch(getContext());
        toggle.setContentDescription(labelText);
        toggle.setSaveEnabled(false);
        row.addView(toggle);
        WorkStyle.addWithTopMargin(parent, row, 6);
        return toggle;
    }

    private static String peripheralLabel(String cls) {
        switch (cls) {
            case "playback": return "Playback";
            case "microphone": return "Microphone";
            case "webcam": return "Webcam";
            case "printer": return "Printer";
            case "usb": return "USB devices";
            case "tablet": return "Drawing tablet";
            case "security_key": return "Security keys";
            default: return cls;
        }
    }

    /** Removes the state listener; call before discarding this view. */
    public void dispose() {
        disposed = true;
        unlisten();
        if (boundWebAuthnBridge != null) {
            boundWebAuthnBridge.removeListener(webAuthnListener);
        }
        dismissExternalPresentation();
    }

    /** Selects one of the six Work tabs by its visible label. */
    public void selectTab(String label) {
        if (label == null || !tabButtons.containsKey(label)) return;
        selectedTab = label;
        render();
    }

    public String selectedTab() {
        return selectedTab;
    }

    @Nullable
    public MaterialButton tabButton(String label) {
        return tabButtons.get(label);
    }

    /** Re-renders every tab from the current WorkHostState without contacting the host. */
    public void render() {
        Context context = getContext();
        for (Map.Entry<String, MaterialButton> entry : tabButtons.entrySet()) {
            entry.getValue().setSelected(entry.getKey().equals(selectedTab));
        }
        boolean overview = TAB_OVERVIEW.equals(selectedTab);
        overviewView.setVisibility(overview ? View.VISIBLE : View.GONE);
        appsPage.setVisibility(TAB_APPLICATIONS.equals(selectedTab) ? View.VISIBLE : View.GONE);
        displaysPage.setVisibility(TAB_DISPLAYS.equals(selectedTab) ? View.VISIBLE : View.GONE);
        devicesPage.setVisibility(TAB_DEVICES.equals(selectedTab) ? View.VISIBLE : View.GONE);
        filesPage.setVisibility(TAB_FILES.equals(selectedTab) ? View.VISIBLE : View.GONE);
        performancePage.setVisibility(TAB_PERFORMANCE.equals(selectedTab) ? View.VISIBLE : View.GONE);

        overviewView.render();
        renderAppsPage();
        renderDisplaysPage();
        renderDevicesPage();
        renderWebAuthnBanner();
        renderFilesPage();
        renderPerformancePage();
        requestLayout();
    }

    // ------------------------------------------------------------------
    // Applications
    // ------------------------------------------------------------------

    private void renderAppsPage() {
        Context context = getContext();
        appsSummary.setText("Applications (" + state.appCount() + ")");
        renderAppsList();
        renderTaskManager();
        renderTerminal();
    }

    private void renderAppsList() {
        Context context = getContext();
        appsList.removeAllViews();
        String query = appSearch.getText() == null ? "" : appSearch.getText().toString().trim().toLowerCase(Locale.ROOT);
        List<WorkHostState.App> ordered = new ArrayList<>();
        for (WorkHostState.App app : state.apps()) {
            if (state.isPinned(app.appId)) ordered.add(0, app);
            else ordered.add(app);
        }
        int shown = 0;
        for (WorkHostState.App app : ordered) {
            String haystack = ("app " + app.appId + " " + app.state
                    + (app.presentation == null ? "" : " presentation " + app.presentation))
                    .toLowerCase(Locale.ROOT);
            if (!query.isEmpty() && !haystack.contains(query)) continue;
            shown++;
            LinearLayout card = WorkStyle.card(context);
            String title = "App " + app.appId + " · " + app.state
                    + (app.presentation == null ? "" : " · presentation " + app.presentation)
                    + (state.isPinned(app.appId) ? " · Pinned" : "");
            card.addView(WorkStyle.text(context, title));
            LinearLayout actions = WorkStyle.row(context);
            MaterialButton pin = WorkStyle.smallButton(context,
                    state.isPinned(app.appId) ? "Unpin" : "Pin", false);
            pin.setOnClickListener(v -> {
                state.togglePinned(app.appId);
                renderAppsList();
            });
            actions.addView(pin);
            MaterialButton launch = WorkStyle.smallButton(context, "Launch", true);
            launch.setOnClickListener(v -> state.launchApp(app.appId));
            addAction(actions, launch);
            MaterialButton close = WorkStyle.smallButton(context, "Close window", false);
            close.setOnClickListener(v -> state.closeAppWindow(app.appId));
            addAction(actions, close);
            final long targetPresentation = app.presentation != null && app.presentation == 1L ? 2L : 1L;
            MaterialButton transfer = WorkStyle.smallButton(context, "Transfer…", false);
            transfer.setOnClickListener(v -> WorkLifecycleDialogs.confirmTransfer(context, app.appId,
                    targetPresentation, () -> state.transferApp(app.appId, targetPresentation)));
            addAction(actions, transfer);
            WorkStyle.addWithTopMargin(card, actions, 6);
            WorkStyle.addWithTopMargin(appsList, card, 6);
        }
        if (state.apps().isEmpty()) {
            appsList.addView(WorkStyle.supporting(context,
                    "No app states loaded. Refresh apps to list approved workstation apps."));
        } else if (shown == 0) {
            appsList.addView(WorkStyle.supporting(context, "No applications match this search."));
        }
    }

    private static void addAction(LinearLayout row, View action) {
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        params.setMarginStart(WorkStyle.dp(row.getContext(), 6));
        row.addView(action, params);
    }

    private void renderTaskManager() {
        Context context = getContext();
        taskManagerList.removeAllViews();
        if (state.processes().isEmpty()) {
            taskManagerList.addView(WorkStyle.supporting(context,
                    "No workstation processes loaded. Refresh to list processes scoped to this workstation."));
            return;
        }
        for (WorkHostState.Process process : state.processes()) {
            LinearLayout row = WorkStyle.card(context);
            row.addView(WorkStyle.text(context,
                    "PID " + process.pid + " · started " + process.createdUnixMs + " · " + process.kind));
            MaterialButton terminate = WorkStyle.smallButton(context, "End process", false);
            terminate.setOnClickListener(v ->
                    state.terminateProcess(process.pid, process.createdUnixMs));
            WorkStyle.addWithTopMargin(row, terminate, 6);
            WorkStyle.addWithTopMargin(taskManagerList, row, 6);
        }
    }

    private void renderTerminal() {
        Context context = getContext();
        terminalSection.removeAllViews();
        if (!state.grants().terminal) {
            terminalSection.addView(WorkStyle.supporting(context,
                    "The terminal grant is required before the integrated terminal can open."));
            return;
        }
        MaterialButton open = WorkStyle.smallButton(context, "Open Terminal", true);
        open.setOnClickListener(v -> state.openTerminal());
        terminalSection.addView(open);
        if (state.terminal() != null) {
            terminalSection.addView(WorkStyle.supporting(context,
                    "Terminal app " + state.terminal().appId + " · since " + state.terminal().sinceUnixMs));
        }
    }

    // ------------------------------------------------------------------
    // Displays
    // ------------------------------------------------------------------

    private void renderDisplaysPage() {
        if (displayDraftRevision != state.displaysRevision()
                || !sameDisplays(displaySource, state.displays())) {
            displaySource = new ArrayList<>(state.displays());
            displayDraft = new ArrayList<>(state.displays());
            displayDraftRevision = state.displaysRevision();
        }
        renderDisplaysList();
        renderExternalDisplay();
    }

    private static boolean sameDisplays(List<WorkHostState.Display> a,
                                        List<WorkHostState.Display> b) {
        if (a.size() != b.size()) return false;
        for (int i = 0; i < a.size(); i++) {
            WorkHostState.Display x = a.get(i);
            WorkHostState.Display y = b.get(i);
            if (x.id != y.id || x.x != y.x || x.y != y.y || x.width != y.width
                    || x.height != y.height || x.scalePct != y.scalePct
                    || !x.orientation.equals(y.orientation) || x.primary != y.primary) return false;
        }
        return true;
    }

    private void renderDisplaysList() {
        Context context = getContext();
        displaysList.removeAllViews();
        if (displayDraft.isEmpty()) {
            displaysList.addView(WorkStyle.supporting(context,
                    "No display layout loaded. Refresh displays to read the workstation topology."));
            return;
        }
        for (int i = 0; i < displayDraft.size(); i++) {
            final int index = i;
            WorkHostState.Display display = displayDraft.get(i);
            LinearLayout card = WorkStyle.card(context);
            card.addView(WorkStyle.text(context, "Display " + display.id
                    + (display.primary ? " (Primary)" : "")));
            card.addView(WorkStyle.supporting(context,
                    display.width + "×" + display.height + " · position (" + display.x + ", "
                            + display.y + ") · scale " + display.scalePct + "% · " + display.orientation));
            LinearLayout actions = WorkStyle.row(context);
            MaterialButton down = WorkStyle.smallButton(context, "Scale -", false);
            down.setOnClickListener(v -> {
                WorkHostState.Display current = displayDraft.get(index);
                displayDraft.set(index, current.withScale(current.scalePct - 25));
                renderDisplaysList();
            });
            actions.addView(down);
            MaterialButton up = WorkStyle.smallButton(context, "Scale +", false);
            up.setOnClickListener(v -> {
                WorkHostState.Display current = displayDraft.get(index);
                displayDraft.set(index, current.withScale(current.scalePct + 25));
                renderDisplaysList();
            });
            addAction(actions, up);
            MaterialButton rotate = WorkStyle.smallButton(context, "Rotate", false);
            rotate.setOnClickListener(v -> {
                displayDraft.set(index, displayDraft.get(index).rotated());
                renderDisplaysList();
            });
            addAction(actions, rotate);
            WorkStyle.addWithTopMargin(card, actions, 6);
            WorkStyle.addWithTopMargin(displaysList, card, 6);
        }
        MaterialButton apply = WorkStyle.button(context, "Apply displays", true);
        apply.setOnClickListener(v -> state.applyDisplays(new ArrayList<>(displayDraft)));
        WorkStyle.addWithTopMargin(displaysList, apply, 8);
    }

    private void matchClientDisplay() {
        DisplayMetrics metrics = getContext().getResources().getDisplayMetrics();
        int width = Math.max(1, metrics.widthPixels);
        int height = Math.max(1, metrics.heightPixels);
        int refreshMillihz = 60000;
        DisplayManager manager = (DisplayManager) getContext().getSystemService(Context.DISPLAY_SERVICE);
        if (manager != null) {
            Display display = manager.getDisplay(Display.DEFAULT_DISPLAY);
            if (display != null) {
                float refresh = display.getRefreshRate();
                if (refresh > 0.5f && refresh < 1000f) refreshMillihz = Math.round(refresh * 1000f);
            }
        }
        state.matchClientDisplay(width, height, refreshMillihz, false);
    }

    private void renderExternalDisplay() {
        List<Display> externals = externalDisplays();
        Context context = getContext();
        if (externals.isEmpty()) {
            externalDisplayView.setText("No external display detected.");
            externalDisplayButton.setEnabled(false);
        } else {
            Display display = externals.get(0);
            DisplayMetrics metrics = new DisplayMetrics();
            display.getMetrics(metrics);
            externalDisplayView.setText("External display: " + display.getName()
                    + " (" + metrics.widthPixels + "×" + metrics.heightPixels + ")");
            externalDisplayButton.setEnabled(true);
        }
    }

    private List<Display> externalDisplays() {
        List<Display> result = new ArrayList<>();
        DisplayManager manager = (DisplayManager) getContext().getSystemService(Context.DISPLAY_SERVICE);
        if (manager == null) return result;
        Display[] displays = manager.getDisplays(DisplayManager.DISPLAY_CATEGORY_PRESENTATION);
        for (Display display : displays) {
            if (display != null && display.getDisplayId() != Display.DEFAULT_DISPLAY) result.add(display);
        }
        return result;
    }

    public int externalDisplayCount() {
        return externalDisplays().size();
    }

    private void mapToExternalDisplay() {
        List<Display> externals = externalDisplays();
        if (externals.isEmpty()) return;
        dismissExternalPresentation();
        try {
            Presentation presentation = new Presentation(getContext(), externals.get(0));
            TextView text = new TextView(presentation.getContext());
            text.setText("Nightjar Work — mapped workstation display");
            text.setGravity(Gravity.CENTER);
            presentation.setContentView(text);
            presentation.show();
            externalPresentation = presentation;
        } catch (RuntimeException ignored) {
            // Some contexts cannot host a Presentation (for example a non-visual wrapper).
        }
    }

    private void dismissExternalPresentation() {
        if (externalPresentation != null) {
            try {
                externalPresentation.dismiss();
            } catch (RuntimeException ignored) {
            }
            externalPresentation = null;
        }
    }

    // ------------------------------------------------------------------
    // Devices
    // ------------------------------------------------------------------

    private void renderDevicesPage() {
        renderingDevices = true;
        try {
            for (String cls : PERIPHERAL_CLASSES) {
                MaterialSwitch toggle = peripheralSwitches.get(cls);
                if (toggle == null) continue;
                boolean granted = state.grants().hasPeripheral(cls)
                        && (!"security_key".equals(cls) || state.supportsSecurityKeys());
                toggle.setOnCheckedChangeListener(null);
                toggle.setEnabled(granted);
                toggle.setChecked(granted && state.isPeripheralClassEnabled(cls));
                toggle.setAlpha(granted ? 1f : 0.5f);
                toggle.setOnCheckedChangeListener((button, checked) -> {
                    if (!renderingDevices) state.setPeripheralClassEnabled(cls, checked);
                });
            }

            configureGrantSwitch(clipboardReadSwitch, state.grants().clipboardRead,
                    state.clipboardReadEnabled(), state::setClipboardReadEnabled);
            configureGrantSwitch(clipboardWriteSwitch, state.grants().clipboardWrite,
                    state.clipboardWriteEnabled(), state::setClipboardWriteEnabled);
            configureGrantSwitch(notificationsSwitch, state.grants().notifications,
                    state.notificationsEnabled(), state::setNotificationsEnabled);
        } finally {
            renderingDevices = false;
        }
    }

    private void configureGrantSwitch(MaterialSwitch toggle, boolean granted, boolean checked,
                                      java.util.function.Consumer<Boolean> setter) {
        toggle.setOnCheckedChangeListener(null);
        toggle.setEnabled(granted);
        toggle.setChecked(granted && checked);
        toggle.setAlpha(granted ? 1f : 0.5f);
        toggle.setOnCheckedChangeListener((button, isChecked) -> {
            if (!renderingDevices) setter.accept(isChecked);
        });
    }

    public MaterialSwitch peripheralSwitch(String cls) {
        return peripheralSwitches.get(cls);
    }

    public LinearLayout webAuthnBanner() { return webAuthnBanner; }
    public TextView webAuthnMessage() { return webAuthnMessage; }
    public TextView webAuthnDetail() { return webAuthnDetail; }
    public MaterialButton webAuthnApproveButton() { return webAuthnApproveButton; }
    public MaterialButton webAuthnCancelButton() { return webAuthnCancelButton; }
    public MaterialSwitch clipboardReadSwitch() { return clipboardReadSwitch; }
    public MaterialSwitch clipboardWriteSwitch() { return clipboardWriteSwitch; }
    public MaterialSwitch notificationsSwitch() { return notificationsSwitch; }

    // ------------------------------------------------------------------
    // Files
    // ------------------------------------------------------------------

    private void renderFilesPage() {
        Context context = getContext();
        filesPage.removeAllViews();
        filesPage.addView(WorkStyle.sectionTitle(context, "Files"));

        filesPage.addView(WorkStyle.sectionTitle(context, "File offers"));
        if (state.fileOffers().isEmpty()) {
            filesPage.addView(WorkStyle.supporting(context, "No file offers."));
        } else {
            for (WorkHostState.FileOffer offer : state.fileOffers()) {
                LinearLayout card = WorkStyle.card(context);
                card.addView(WorkStyle.text(context, offer.name + " · " + offer.direction
                        + " · " + offer.sizeBytes + " bytes"));
                if (offer.requiresConsent) {
                    card.addView(WorkStyle.supporting(context,
                            "Consent required for this entry only."));
                }
                MaterialButton accept = WorkStyle.smallButton(context, "Accept", true);
                accept.setOnClickListener(v -> WorkLifecycleDialogs.confirmFileTransfer(context,
                        offer.name, false, () -> state.acceptFileOffer(offer.id, true)));
                WorkStyle.addWithTopMargin(card, accept, 6);
                WorkStyle.addWithTopMargin(filesPage, card, 6);
            }
        }

        WorkStyle.addWithTopMargin(filesPage, WorkStyle.sectionTitle(context, "Mounts"), 12);
        if (state.mounts().isEmpty()) {
            filesPage.addView(WorkStyle.supporting(context, "No shared folders or mounted drives."));
        } else {
            for (WorkHostState.MountSummary mount : state.mounts()) {
                LinearLayout card = WorkStyle.card(context);
                card.addView(WorkStyle.text(context, mount.name + " · " + mount.access));
                card.addView(WorkStyle.supporting(context, mount.path));
                WorkStyle.addWithTopMargin(filesPage, card, 6);
            }
        }

        WorkStyle.addWithTopMargin(filesPage, WorkStyle.sectionTitle(context, "Transfers"), 12);
        if (state.transfers().isEmpty()) {
            filesPage.addView(WorkStyle.supporting(context, "No active or resumable transfers."));
        } else {
            for (WorkHostState.FileTransfer transfer : state.transfers()) {
                LinearLayout card = WorkStyle.card(context);
                card.addView(WorkStyle.text(context, transfer.name + " · " + transfer.state));
                card.addView(WorkStyle.supporting(context,
                        transfer.bytesDone + " / " + transfer.totalBytes + " bytes"));
                LinearLayout actions = WorkStyle.row(context);
                if (transfer.isResumable() && !transfer.isCancelled()) {
                    MaterialButton resume = WorkStyle.smallButton(context, "Resume", true);
                    resume.setOnClickListener(v -> WorkLifecycleDialogs.confirmFileTransfer(context,
                            transfer.name, true, () -> state.resumeTransfer(transfer.id, true)));
                    actions.addView(resume);
                }
                if (!transfer.isCancelled()) {
                    MaterialButton cancel = WorkStyle.smallButton(context, "Cancel", false);
                    cancel.setOnClickListener(v -> state.cancelTransfer(transfer.id));
                    if (actions.getChildCount() > 0) addAction(actions, cancel);
                    else actions.addView(cancel);
                }
                if (actions.getChildCount() > 0) WorkStyle.addWithTopMargin(card, actions, 6);
                WorkStyle.addWithTopMargin(filesPage, card, 6);
            }
        }
    }

    // ------------------------------------------------------------------
    // Performance
    // ------------------------------------------------------------------

    private void renderPerformancePage() {
        Context context = getContext();
        performancePage.removeAllViews();
        performancePage.addView(WorkStyle.sectionTitle(context, "Performance"));

        performancePage.addView(WorkStyle.sectionTitle(context, "Image quality"));
        LinearLayout qualityRow = WorkStyle.row(context);
        for (WorkHostState.QualityMode mode : WorkHostState.QualityMode.values()) {
            MaterialButton button = WorkStyle.smallButton(context, mode.label, false);
            button.setSelected(mode == state.qualityMode());
            button.setOnClickListener(v -> state.setQualityMode(mode));
            LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            params.setMarginEnd(WorkStyle.dp(context, 6));
            qualityRow.addView(button, params);
        }
        HorizontalScrollView qualityScroll = new HorizontalScrollView(context);
        qualityScroll.setHorizontalScrollBarEnabled(false);
        qualityScroll.setFocusable(false);
        qualityScroll.addView(qualityRow, new HorizontalScrollView.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        WorkStyle.addWithTopMargin(performancePage, qualityScroll, 4);
        TextView badge = WorkStyle.supporting(context,
                "Compatibility badge · Lossless desktop requires a compatible encoder, color space"
                        + " and display. Exact decoded samples are not available on every configuration.");
        badge.setPadding(WorkStyle.dp(context, 10), WorkStyle.dp(context, 6),
                WorkStyle.dp(context, 10), WorkStyle.dp(context, 6));
        badge.setBackground(WorkStyle.rounded(context, WorkStyle.surfaceVariant(context),
                state.qualityMode() == WorkHostState.QualityMode.LOSSLESS_DESKTOP
                        ? WorkStyle.accent(context) : WorkStyle.separator(context), 8, 1));
        WorkStyle.addWithTopMargin(performancePage, badge, 6);

        WorkStyle.addWithTopMargin(performancePage,
                WorkStyle.sectionTitle(context, "Resource profile"), 12);
        LinearLayout profileRow = WorkStyle.row(context);
        for (WorkHostState.ResourceProfile profile : WorkHostState.ResourceProfile.values()) {
            MaterialButton button = WorkStyle.smallButton(context, profile.label, false);
            button.setSelected(profile == state.resourceProfile());
            button.setOnClickListener(v -> state.setResourceProfile(profile));
            LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            params.setMarginEnd(WorkStyle.dp(context, 6));
            profileRow.addView(button, params);
        }
        HorizontalScrollView profileScroll = new HorizontalScrollView(context);
        profileScroll.setHorizontalScrollBarEnabled(false);
        profileScroll.setFocusable(false);
        profileScroll.addView(profileRow, new HorizontalScrollView.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        WorkStyle.addWithTopMargin(performancePage, profileScroll, 4);

        if (state.resourceProfile() == WorkHostState.ResourceProfile.CUSTOM) {
            if (!customInitialized) {
                customCpu = state.customCpuLimitPercent();
                customBandwidth = state.customBandwidthLimitKbps();
                customFrameRate = state.customFrameRateLimitHz();
                customGpu = state.customGpuLimitPercent();
                customInitialized = true;
            }
            performancePage.addView(WorkStyle.supporting(context,
                    "Only controls the workstation provider can enforce are offered."));
            addCustomSlider(context, "CPU limit", 5, 100, customCpu, "%", value -> customCpu = value);
            addCustomSlider(context, "Bandwidth limit", 1000, 100000, customBandwidth, " kbps",
                    value -> customBandwidth = value);
            addCustomSlider(context, "Frame rate limit", 15, 240, customFrameRate, " Hz",
                    value -> customFrameRate = value);
            addCustomSlider(context, "GPU limit", 5, 100, customGpu, "%", value -> customGpu = value);
            MaterialButton apply = WorkStyle.smallButton(context, "Apply custom limits", true);
            apply.setOnClickListener(v -> state.setCustomLimits(customCpu, customBandwidth,
                    customFrameRate, customGpu));
            WorkStyle.addWithTopMargin(performancePage, apply, 6);
        }

        WorkStyle.addWithTopMargin(performancePage,
                WorkStyle.sectionTitle(context, "Scoped telemetry"), 12);
        WorkHostState.Telemetry telemetry = state.telemetry();
        if (telemetry == null) {
            performancePage.addView(WorkStyle.supporting(context,
                    "No scoped telemetry yet. Measurements cover only this workstation stream."));
        } else {
            String hz = String.format(Locale.ROOT, "%.3f Hz", telemetry.videoRateMillihz / 1000.0);
            performancePage.addView(WorkStyle.text(context,
                    "Workstation stream only · Video rate: " + hz
                            + " · Bitrate: " + telemetry.bitrateKbps + " kbps"
                            + " · Sample age: " + telemetry.sampleAgeMs + " ms"));
        }
    }

    private interface IntSetter {
        void set(int value);
    }

    private void addCustomSlider(Context context, String label, int min, int max, int value,
                                 String unit, IntSetter setter) {
        LinearLayout card = WorkStyle.card(context);
        TextView labelView = WorkStyle.text(context, label + ": " + value + unit);
        card.addView(labelView);
        SeekBar seek = new SeekBar(context);
        seek.setMax(max - min);
        seek.setProgress(Math.max(0, Math.min(max - min, value - min)));
        seek.setContentDescription(label);
        seek.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override public void onProgressChanged(SeekBar bar, int progress, boolean fromUser) {
                int actual = min + progress;
                setter.set(actual);
                labelView.setText(label + ": " + actual + unit);
            }
            @Override public void onStartTrackingTouch(SeekBar bar) { }
            @Override public void onStopTrackingTouch(SeekBar bar) { }
        });
        WorkStyle.addWithTopMargin(card, seek, 4);
        WorkStyle.addWithTopMargin(performancePage, card, 6);
    }

    // ------------------------------------------------------------------
    // Accessors for tests and parent wiring
    // ------------------------------------------------------------------

    public WorkOverviewView overviewView() { return overviewView; }
    public LinearLayout appsPage() { return appsPage; }
    public LinearLayout displaysPage() { return displaysPage; }
    public LinearLayout devicesPage() { return devicesPage; }
    public LinearLayout filesPage() { return filesPage; }
    public LinearLayout performancePage() { return performancePage; }
    public EditText appSearch() { return appSearch; }
    public LinearLayout appsList() { return appsList; }
    public LinearLayout taskManagerList() { return taskManagerList; }
    public LinearLayout terminalSection() { return terminalSection; }
    public LinearLayout displaysList() { return displaysList; }
    public TextView externalDisplayView() { return externalDisplayView; }
    public MaterialButton externalDisplayButton() { return externalDisplayButton; }
    public List<WorkHostState.Display> displayDraft() { return displayDraft; }
    public LinearLayout tabRow() { return tabRow; }
}
