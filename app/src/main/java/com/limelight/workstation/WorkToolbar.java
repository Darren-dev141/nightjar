/** Compact, auto-hiding, zero-blur toolbar for a live Nightjar Work destination. */
package com.limelight.workstation;

import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.google.android.material.button.MaterialButton;

import java.util.ArrayList;
import java.util.List;

/**
 * Work controls stay reachable by touch and controller on phones, foldables, tablets, TV and
 * handhelds. The secondary action row auto-hides after a short idle period while the local input
 * release and indicators remain visible. Surfaces are opaque and never use blur.
 */
public final class WorkToolbar extends LinearLayout {
    private static final long AUTO_HIDE_DELAY_MS = 4000L;

    /** Parent hook for opening the shared window/display switcher strip. */
    public interface Callbacks {
        void onToggleWindowSwitcher();
    }

    private final WorkHostState state;
    private final Callbacks callbacks;
    @Nullable private final Handler handler;
    private final Runnable autoHide = this::hideControls;

    private final MaterialButton releaseButton;
    private final MaterialButton toggleButton;
    private final TextView sharingIndicator;
    private final TextView recordingIndicator;
    private final TextView audienceIndicator;
    private final HorizontalScrollView controlsScroll;
    private final LinearLayout controlsRow;
    private final MaterialButton switcherButton;
    private final MaterialButton continueButton;
    private final MaterialButton disconnectButton;
    private final MaterialButton restartButton;
    private final MaterialButton endButton;
    private boolean autoHidden;

    public WorkToolbar(@NonNull Context context, @NonNull WorkHostState state,
                       @NonNull Callbacks callbacks) {
        super(context);
        this.state = state;
        this.callbacks = callbacks;
        setOrientation(VERTICAL);
        setBackground(WorkStyle.rounded(context, WorkStyle.surface(context),
                WorkStyle.separator(context), 12, 1));
        setPadding(WorkStyle.dp(context, 8), WorkStyle.dp(context, 6),
                WorkStyle.dp(context, 8), WorkStyle.dp(context, 6));
        setSaveEnabled(false);
        setSaveFromParentEnabled(false);
        setFocusable(false);
        setDescendantFocusability(FOCUS_AFTER_DESCENDANTS);
        Looper looper = Looper.getMainLooper();
        handler = looper == null ? null : new Handler(looper);

        LinearLayout compactRow = WorkStyle.row(context);
        releaseButton = WorkStyle.smallButton(context, "Release input", true);
        releaseButton.setId(View.generateViewId());
        releaseButton.setContentDescription("Release local input immediately");
        releaseButton.setOnClickListener(v -> {
            state.releaseLocalInput();
            render();
        });
        compactRow.addView(releaseButton);

        toggleButton = WorkStyle.smallButton(context, "Controls", false);
        toggleButton.setId(View.generateViewId());
        toggleButton.setOnClickListener(v -> {
            if (autoHidden) showControls(); else hideControls();
        });
        toggleButton.setOnFocusChangeListener((v, hasFocus) -> {
            if (hasFocus && autoHidden) showControls();
        });
        LayoutParams toggleParams = new LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        toggleParams.setMarginStart(WorkStyle.dp(context, 6));
        compactRow.addView(toggleButton, toggleParams);

        sharingIndicator = WorkStyle.supporting(context, "Not sharing");
        LayoutParams indicatorParams = new LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        indicatorParams.setMarginStart(WorkStyle.dp(context, 8));
        compactRow.addView(sharingIndicator, indicatorParams);

        recordingIndicator = WorkStyle.supporting(context, "Not recording");
        LayoutParams recordingParams = new LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        recordingParams.setMarginStart(WorkStyle.dp(context, 6));
        compactRow.addView(recordingIndicator, recordingParams);

        audienceIndicator = WorkStyle.supporting(context, "Audience 0");
        LayoutParams audienceParams = new LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        audienceParams.setMarginStart(WorkStyle.dp(context, 6));
        compactRow.addView(audienceIndicator, audienceParams);
        addView(compactRow, new LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        controlsScroll = new HorizontalScrollView(context);
        controlsScroll.setHorizontalScrollBarEnabled(false);
        controlsScroll.setFocusable(false);
        controlsScroll.setSaveEnabled(false);
        controlsRow = new LinearLayout(context);
        controlsRow.setOrientation(HORIZONTAL);
        controlsRow.setGravity(Gravity.CENTER_VERTICAL);
        controlsRow.setSaveEnabled(false);
        controlsRow.setSaveFromParentEnabled(false);
        controlsRow.setPadding(0, WorkStyle.dp(context, 6), 0, 0);

        switcherButton = addControl("Switch window", false);
        switcherButton.setOnClickListener(v -> callbacks.onToggleWindowSwitcher());
        continueButton = addControl("Continue here", true);
        continueButton.setOnClickListener(v -> {
            if (!state.hasStatus() || state.isEnded()) state.start();
            else state.resume();
        });
        disconnectButton = addControl("Disconnect", false);
        disconnectButton.setContentDescription("Disconnect; work keeps running");
        disconnectButton.setOnClickListener(v -> state.disconnect());
        restartButton = addControl("Restart workstation", false);
        restartButton.setOnClickListener(v -> {
            List<String> affected = new ArrayList<>();
            for (WorkHostState.App app : state.apps()) affected.add("App " + app.appId);
            if (affected.isEmpty() && state.appCount() > 0) {
                affected.add("Workstation apps (" + state.appCount() + " reported by host)");
            }
            WorkLifecycleDialogs.confirmRestart(getContext(), affected, () -> state.restart(true));
        });
        endButton = addControl("End workstation", false);
        endButton.setOnClickListener(v ->
                WorkLifecycleDialogs.confirmEnd(getContext(), () -> state.end(true)));

        controlsScroll.addView(controlsRow, new HorizontalScrollView.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        addView(controlsScroll, new LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        setOnFocusChangeListener((v, hasFocus) -> {
            if (hasFocus) {
                showControls();
            } else if (!controlsRow.hasFocus()) {
                scheduleAutoHide();
            }
        });
        render();
        scheduleAutoHide();
    }

    private MaterialButton addControl(String label, boolean primary) {
        MaterialButton button = WorkStyle.smallButton(getContext(), label, primary);
        button.setId(View.generateViewId());
        button.setOnFocusChangeListener((v, hasFocus) -> {
            if (hasFocus) {
                showControls();
            } else if (!controlsRow.hasFocus()) {
                scheduleAutoHide();
            }
        });
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        params.setMarginEnd(WorkStyle.dp(getContext(), 6));
        controlsRow.addView(button, params);
        return button;
    }

    /** Updates indicators and labels without touching visibility or blur. */
    public void render() {
        Context context = getContext();
        sharingIndicator.setText(state.isSharing()
                ? "Sharing · " + state.audienceCount() : "Not sharing");
        sharingIndicator.setTextColor(state.isSharing()
                ? WorkStyle.accent(context) : WorkStyle.onSurfaceVariant(context));
        recordingIndicator.setText(state.isRecording() ? "Recording" : "Not recording");
        recordingIndicator.setTextColor(state.isRecording()
                ? WorkStyle.accent(context) : WorkStyle.onSurfaceVariant(context));
        audienceIndicator.setText("Audience " + state.audienceCount());
        releaseButton.setText(state.isInputReleased() ? "Input released" : "Release input");
        toggleButton.setText(autoHidden ? "Show controls" : "Hide controls");
    }

    /** Shows the secondary action row and schedules auto-hide after the idle delay. */
    public void showControls() {
        autoHidden = false;
        controlsScroll.setVisibility(View.VISIBLE);
        toggleButton.setText("Hide controls");
        scheduleAutoHide();
    }

    /** Hides the secondary action row while keeping input release and indicators reachable. */
    public void hideControls() {
        if (controlsRow.hasFocus() && !isInTouchMode()) {
            // A controller user is still inside the actions; keep them visible.
            scheduleAutoHide();
            return;
        }
        autoHidden = true;
        controlsScroll.setVisibility(View.GONE);
        toggleButton.setText("Show controls");
    }

    public boolean isAutoHidden() {
        return autoHidden;
    }

    public void scheduleAutoHide() {
        if (handler == null) return;
        handler.removeCallbacks(autoHide);
        if (autoHidden) return;
        handler.postDelayed(autoHide, AUTO_HIDE_DELAY_MS);
    }

    @Override
    protected void onDetachedFromWindow() {
        if (handler != null) handler.removeCallbacks(autoHide);
        super.onDetachedFromWindow();
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        scheduleAutoHide();
    }

    public MaterialButton releaseInputButton() { return releaseButton; }
    public MaterialButton toggleButton() { return toggleButton; }
    public MaterialButton switcherButton() { return switcherButton; }
    public MaterialButton continueButton() { return continueButton; }
    public MaterialButton disconnectButton() { return disconnectButton; }
    public MaterialButton restartButton() { return restartButton; }
    public MaterialButton endButton() { return endButton; }
    public TextView sharingIndicator() { return sharingIndicator; }
    public TextView recordingIndicator() { return recordingIndicator; }
    public TextView audienceIndicator() { return audienceIndicator; }
    @Nullable public View controlsRow() { return controlsRow; }
    @Nullable public View controlsScroll() { return controlsScroll; }
}
