/** Overview tab for a live Nightjar Work destination: readiness, members and primary actions. */
package com.limelight.workstation;

import android.content.Context;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.annotation.NonNull;

import com.google.android.material.button.MaterialButton;

/**
 * Shows readiness, controller and viewer membership, the local biometric/PIN notice and the
 * primary Start / Resume / Continue here / Watch actions. It never starts a workstation merely
 * by being rendered; only an explicit tap on a primary action asks the host.
 */
public final class WorkOverviewView extends LinearLayout {
    private final WorkHostState state;
    private final TextView readinessView;
    private final TextView controllerView;
    private final TextView viewersView;
    private final TextView noticeView;
    private final TextView workspaceHeading;
    private final LinearLayout workspaceSlot;
    private final TextView workspaceHint;
    private final TextView statusMessageView;
    private final MaterialButton primaryButton;
    private final MaterialButton watchButton;
    private final MaterialButton handoffButton;
    private final MaterialButton refreshButton;

    public WorkOverviewView(@NonNull Context context, @NonNull WorkHostState state) {
        super(context);
        this.state = state;
        setOrientation(VERTICAL);
        setClipChildren(false);
        setClipToPadding(false);
        setSaveEnabled(false);
        setSaveFromParentEnabled(false);
        setPadding(0, WorkStyle.dp(context, 8), 0, WorkStyle.dp(context, 12));

        readinessView = WorkStyle.sectionTitle(context, "Workstation readiness");
        addView(readinessView, new LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        controllerView = WorkStyle.text(context, "");
        WorkStyle.addWithTopMargin(this, controllerView, 6);
        viewersView = WorkStyle.supporting(context, "");
        WorkStyle.addWithTopMargin(this, viewersView, 4);

        noticeView = WorkStyle.supporting(context, "");
        noticeView.setPadding(WorkStyle.dp(context, 10), WorkStyle.dp(context, 8),
                WorkStyle.dp(context, 10), WorkStyle.dp(context, 8));
        noticeView.setBackground(WorkStyle.rounded(context, WorkStyle.surfaceVariant(context),
                WorkStyle.accent(context), 10, 1));
        noticeView.setTextColor(WorkStyle.onSurface(context));
        WorkStyle.addWithTopMargin(this, noticeView, 10);

        LinearLayout actions = WorkStyle.row(context);
        actions.setPadding(0, WorkStyle.dp(context, 4), 0, 0);
        primaryButton = WorkStyle.button(context, "Start", true);
        primaryButton.setId(View.generateViewId());
        actions.addView(primaryButton);
        watchButton = WorkStyle.button(context, "Watch", false);
        watchButton.setId(View.generateViewId());
        LayoutParams watchParams = new LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        watchParams.setMarginStart(WorkStyle.dp(context, 8));
        actions.addView(watchButton, watchParams);
        addView(actions, new LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        LinearLayout secondary = WorkStyle.row(context);
        handoffButton = WorkStyle.smallButton(context, "Hand off control", false);
        handoffButton.setId(View.generateViewId());
        secondary.addView(handoffButton);
        refreshButton = WorkStyle.smallButton(context, "Check readiness", false);
        refreshButton.setId(View.generateViewId());
        LayoutParams refreshParams = new LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        refreshParams.setMarginStart(WorkStyle.dp(context, 8));
        secondary.addView(refreshButton, refreshParams);
        WorkStyle.addWithTopMargin(this, secondary, 8);

        statusMessageView = WorkStyle.supporting(context, "");
        statusMessageView.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        WorkStyle.addWithTopMargin(this, statusMessageView, 8);

        workspaceHeading = WorkStyle.sectionTitle(context, "Recent workspaces");
        WorkStyle.addWithTopMargin(this, workspaceHeading, 12);
        workspaceHint = WorkStyle.supporting(context,
                "Saved workspaces and their restore actions appear here when this PC shares them.");
        addView(workspaceHint, new LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        workspaceSlot = new LinearLayout(context);
        workspaceSlot.setOrientation(VERTICAL);
        workspaceSlot.setSaveEnabled(false);
        workspaceSlot.setSaveFromParentEnabled(false);
        addView(workspaceSlot, new LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        primaryButton.setOnClickListener(v -> {
            if (!state.hasStatus() || state.isEnded()) {
                state.start();
            } else {
                state.resume();
            }
        });
        watchButton.setOnClickListener(v -> state.watch());
        handoffButton.setOnClickListener(v -> WorkLifecycleDialogs.confirmHandoff(getContext(),
                state::handoff));
        refreshButton.setOnClickListener(v -> state.refreshStatus());

        render();
    }

    /** Updates the existing controls in place; the workspace slot stays mounted for its panel. */
    public void render() {
        Context context = getContext();
        if (!state.hasStatus()) {
            readinessView.setText("Workstation readiness: not checked yet");
        } else {
            String phase = state.phase();
            String label;
            if ("active".equals(phase)) label = state.isReady() ? "Active and ready" : "Active, not ready";
            else if ("detached".equals(phase)) label = "Detached — work is still running";
            else if ("blocked".equals(phase)) label = "Blocked — fresh verification required";
            else if ("ended".equals(phase)) label = "No workstation running";
            else label = "Phase: " + phase;
            readinessView.setText("Workstation readiness: " + label);
        }

        WorkHostState.Member controller = state.controller();
        controllerView.setText(controller == null
                ? "Controller: none"
                : "Controller: " + controller.device + " (" + controller.role + ")");
        StringBuilder viewerText = new StringBuilder("Viewers: ");
        if (state.viewers().isEmpty()) {
            viewerText.append("none");
        } else {
            for (int i = 0; i < state.viewers().size(); i++) {
                if (i > 0) viewerText.append(", ");
                WorkHostState.Member viewer = state.viewers().get(i);
                viewerText.append(viewer.device.isEmpty() ? "Unknown device" : viewer.device);
            }
        }
        viewersView.setText(viewerText.toString());

        WorkHostState.Grants grants = state.grants();
        if (grants.approvalRequired) {
            noticeView.setText("Local approval is required on the PC before connecting."
                    + " This device may also ask for biometric or PIN confirmation.");
        } else {
            noticeView.setText("This device may ask for biometric or PIN confirmation before connecting.");
        }

        if (!state.hasStatus() || state.isEnded()) {
            primaryButton.setText("Start");
        } else if (state.isDetached()) {
            primaryButton.setText("Resume");
        } else {
            primaryButton.setText("Continue here");
        }
        watchButton.setEnabled(state.hasStatus() && !state.isEnded());
        handoffButton.setVisibility(state.hasAttachment() && grants.control
                ? View.VISIBLE : View.GONE);
        handoffButton.setEnabled(state.hasAttachment() && grants.control);

        String message = state.lastError() != null ? state.lastError()
                : state.lastMessage() != null ? state.lastMessage() : "";
        statusMessageView.setText(message);
        statusMessageView.setVisibility(message.isEmpty() ? View.GONE : View.VISIBLE);
        statusMessageView.setTextColor(state.lastError() != null
                ? WorkStyle.accent(context) : WorkStyle.onSurfaceVariant(context));

        workspaceHint.setVisibility(workspaceSlot.getChildCount() == 0 ? View.VISIBLE : View.GONE);
        requestLayout();
    }

    /** Mounts a live WorkspacePanel inside the overview without replacing the surrounding controls. */
    public void setWorkspacePanel(View panel) {
        if (panel != null && panel.getParent() == workspaceSlot
                && workspaceSlot.getChildCount() == 1 && workspaceSlot.getChildAt(0) == panel) {
            workspaceHint.setVisibility(View.GONE);
            return;
        }
        workspaceSlot.removeAllViews();
        if (panel != null) {
            if (panel.getParent() instanceof ViewGroup) {
                ((ViewGroup) panel.getParent()).removeView(panel);
            }
            workspaceSlot.addView(panel, new LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
        workspaceHint.setVisibility(workspaceSlot.getChildCount() == 0 ? View.VISIBLE : View.GONE);
    }

    public void clearWorkspacePanel() {
        setWorkspacePanel(null);
    }

    public LinearLayout workspaceSlot() { return workspaceSlot; }
    public MaterialButton primaryButton() { return primaryButton; }
    public MaterialButton watchButton() { return watchButton; }
    public MaterialButton handoffButton() { return handoffButton; }
    public MaterialButton refreshButton() { return refreshButton; }
    public TextView readinessView() { return readinessView; }
    public TextView controllerView() { return controllerView; }
    public TextView viewersView() { return viewersView; }
    public TextView noticeView() { return noticeView; }
    public TextView statusMessageView() { return statusMessageView; }
}
