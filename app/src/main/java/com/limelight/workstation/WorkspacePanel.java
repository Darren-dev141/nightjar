/** Compact inline workspace panel for an authenticated Nightjar Work owner. */
package com.limelight.workstation;

import android.annotation.SuppressLint;
import android.content.Context;
import android.content.res.Resources;
import android.os.Build;
import android.os.Parcelable;
import android.text.Editable;
import android.text.InputType;
import android.text.TextUtils;
import android.text.TextWatcher;
import android.util.SparseArray;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.ScrollView;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.appcompat.widget.AppCompatEditText;
import androidx.core.view.AccessibilityDelegateCompat;
import androidx.core.view.ViewCompat;
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat;

import com.google.android.material.button.MaterialButton;
import com.limelight.R;
import com.limelight.ui.ActionSheet;
import com.limelight.ui.AppTheme;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Objects;
import java.util.Set;
import java.util.function.BooleanSupplier;

/**
 * Responsive, accessible inline panel that renders the shared Rust workspace view snapshot and
 * emits bounded user action envelopes. All business rules, permissions, sync state, and validation
 * stay in the shared Rust policy; this view holds only transient inline edit state that never
 * survives version changes, hiding, detaching, or process state saving.
 */
@SuppressLint("ViewConstructor")
public class WorkspacePanel extends LinearLayout {
    /** Receives user actions encoded as {@code {"version": ..., "action": {"op": ...}}}. */
    @FunctionalInterface
    public interface Listener {
        void onAction(@NonNull JSONObject action);
    }

    private static final String STATE_READY = "ready";
    private static final String STATE_LOADING = "loading";
    private static final String STATE_SAVING = "saving";
    private static final String STATE_RETRY = "retry";
    private static final String STATE_CONFLICT = "conflict";
    private static final String STATE_FAILED = "failed";

    private static final String TEMPLATE_DEVELOPMENT = "development";
    private static final String TEMPLATE_OFFICE = "office";
    private static final String TEMPLATE_CREATIVE = "creative";
    private static final String TEMPLATE_GENERAL = "general";
    private static final String[] TEMPLATES = {
            TEMPLATE_DEVELOPMENT,
            TEMPLATE_OFFICE,
            TEMPLATE_CREATIVE,
            TEMPLATE_GENERAL
    };

    private static final String OP_REFRESH = "refresh";
    private static final String OP_RETRY = "retry";
    private static final String OP_SAVE = "save";
    private static final String OP_RENAME = "rename";
    private static final String OP_UPDATE = "update";
    private static final String OP_DELETE = "delete";
    private static final String OP_RESTORE = "restore";
    private static final String OP_AUTOSAVE = "autosave";

    private enum InlineMode {
        NONE,
        SAVE_NEW,
        RENAME,
        CONFIRM_UPDATE,
        CONFIRM_RESTORE,
        CONFIRM_DELETE,
        CONFIRM_AUTOSAVE
    }

    private enum Capability {
        NONE,
        SAVE,
        UPDATE,
        RESTORE
    }

    private enum FocusKind {
        NONE,
        INLINE_INPUT,
        INLINE_CANCEL,
        SAVE_WORKSPACE_BUTTON,
        ENTRY_RESTORE,
        ENTRY_MORE
    }

    private static final class FocusTarget {
        final FocusKind kind;
        @Nullable final String entryKey;

        FocusTarget(FocusKind kind, @Nullable String entryKey) {
            this.kind = kind;
            this.entryKey = entryKey;
        }
    }

    private static final class Entry {
        final String key;
        final String name;
        final String template;
        final long apps;
        final long displays;
        final boolean autosave;

        Entry(String key, String name, String template, long apps, long displays, boolean autosave) {
            this.key = key;
            this.name = name;
            this.template = template;
            this.apps = apps;
            this.displays = displays;
            this.autosave = autosave;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Entry)) return false;
            Entry other = (Entry) o;
            return apps == other.apps
                    && displays == other.displays
                    && autosave == other.autosave
                    && key.equals(other.key)
                    && name.equals(other.name)
                    && template.equals(other.template);
        }

        @Override
        public int hashCode() {
            return Objects.hash(key, name, template, apps, displays, autosave);
        }
    }

    private static final class ViewSnapshot {
        final String version;
        final String state;
        final boolean canSave;
        final boolean canUpdate;
        final boolean canRestore;
        final List<Entry> entries;

        ViewSnapshot(String version, String state, boolean canSave, boolean canUpdate,
                     boolean canRestore, List<Entry> entries) {
            this.version = version;
            this.state = state;
            this.canSave = canSave;
            this.canUpdate = canUpdate;
            this.canRestore = canRestore;
            this.entries = Collections.unmodifiableList(entries);
        }

        @Nullable
        Entry findEntry(@Nullable String key) {
            if (key == null || key.isEmpty()) return null;
            for (Entry entry : entries) {
                if (entry.key.equals(key)) return entry;
            }
            return null;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof ViewSnapshot)) return false;
            ViewSnapshot other = (ViewSnapshot) o;
            return canSave == other.canSave
                    && canUpdate == other.canUpdate
                    && canRestore == other.canRestore
                    && version.equals(other.version)
                    && state.equals(other.state)
                    && entries.equals(other.entries);
        }

        @Override
        public int hashCode() {
            return Objects.hash(version, state, canSave, canUpdate, canRestore, entries);
        }
    }

    @Nullable private final Listener listener;
    private final LinearLayout headerContainer;
    private final ScrollView bodyScroll;
    private final LinearLayout bodyContainer;
    private final int spaceXs;
    private final int spaceS;
    private final int spaceM;
    private final int spaceL;

    @Nullable private ViewSnapshot current;
    private int renderEpoch;
    private int uiGeneration;
    private InlineMode inlineMode = InlineMode.NONE;
    @Nullable private String inlineKey;
    private String draftName = "";
    private String draftTemplate = TEMPLATE_GENERAL;
    @Nullable private EditText activeInput;
    /** A row's open More, which must not outlive the rows it was opened on. */
    @Nullable private ActionSheet openMenu;

    public WorkspacePanel(@NonNull Context context, @Nullable Listener listener) {
        super(themedContext(context));
        this.listener = listener;

        Context ctx = getContext();
        Resources res = ctx.getResources();
        spaceXs = res.getDimensionPixelSize(R.dimen.nj_space_xs);
        spaceS = res.getDimensionPixelSize(R.dimen.nj_space_s);
        spaceM = res.getDimensionPixelSize(R.dimen.nj_space_m);
        spaceL = res.getDimensionPixelSize(R.dimen.nj_space_l);

        setOrientation(VERTICAL);
        setClickable(true);
        setFocusable(false);
        setDescendantFocusability(FOCUS_AFTER_DESCENDANTS);
        setSaveEnabled(false);
        setSaveFromParentEnabled(false);
        setClipToPadding(false);
        setClipChildren(false);
        ViewCompat.setAccessibilityPaneTitle(this, ctx.getString(R.string.ws_title));

        // A section of the page: its name with its actions, and its rows on one surface below.
        headerContainer = WorkStyle.column(ctx);
        addView(headerContainer, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));

        bodyScroll = new ScrollView(ctx);
        bodyScroll.setFillViewport(false);
        bodyScroll.setFocusable(false);
        bodyScroll.setFocusableInTouchMode(false);
        bodyScroll.setSaveEnabled(false);
        bodyScroll.setSaveFromParentEnabled(false);
        bodyScroll.setClipToPadding(false);
        bodyScroll.setClipChildren(false);
        LayoutParams scrollParams = new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT);
        scrollParams.topMargin = spaceXs;
        addView(bodyScroll, scrollParams);

        bodyContainer = new LinearLayout(ctx);
        bodyContainer.setOrientation(VERTICAL);
        bodyContainer.setClipToPadding(false);
        bodyContainer.setClipChildren(false);
        bodyContainer.setSaveEnabled(false);
        bodyContainer.setSaveFromParentEnabled(false);
        bodyScroll.addView(bodyContainer,
                new ScrollView.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));

        super.setVisibility(View.GONE);
    }

    private static Context themedContext(@NonNull Context context) {
        TypedValue tv = new TypedValue();
        if (context.getTheme() != null
                && context.getTheme().resolveAttribute(R.attr.glassDetailCardFill, tv, true)) {
            return context;
        }
        return AppTheme.wrapped(context);
    }

    /**
     * Renders the latest shared Rust workspace view snapshot. Passing {@code null} or an invalid
     * snapshot immediately clears all content and hides the panel. Any version change discards
     * active inline edits and confirmations.
     */
    public void render(@Nullable JSONObject view) {
        ViewSnapshot parsed = parseView(view);
        if (parsed == null) {
            clear();
            return;
        }
        boolean versionChanged = current == null || !current.version.equals(parsed.version);
        if (!versionChanged && current.equals(parsed) && getVisibility() == View.VISIBLE) {
            return;
        }
        renderEpoch++;
        current = parsed;
        if (versionChanged || !STATE_READY.equals(parsed.state)) {
            clearInlineState();
        } else {
            pruneInvalidInlineState(parsed);
        }
        super.setVisibility(View.VISIBLE);
        rebuildUi(null);
    }

    /** A retryable interruption still has a visible panel, but no live connection. */
    public boolean isInterrupted() {
        return current != null && STATE_RETRY.equals(current.state);
    }

    /** Immediately clears all rendered entries, transient inline edits, and hides the panel. */
    public void clear() {
        renderEpoch++;
        uiGeneration++;
        closeMenu();
        clearInlineState();
        current = null;
        headerContainer.removeAllViews();
        bodyContainer.removeAllViews();
        super.setVisibility(View.GONE);
    }

    @Override
    public void setVisibility(int visibility) {
        super.setVisibility(visibility);
        if (visibility != View.VISIBLE && inlineMode != InlineMode.NONE) {
            clearInlineState();
            if (current != null) {
                rebuildUi(null);
            }
        }
    }

    @Override
    protected void onDetachedFromWindow() {
        super.onDetachedFromWindow();
        if (inlineMode != InlineMode.NONE) {
            clearInlineState();
            if (current != null) {
                rebuildUi(null);
            }
        }
    }

    @Override
    protected void onWindowVisibilityChanged(int visibility) {
        super.onWindowVisibilityChanged(visibility);
        if (visibility != View.VISIBLE && inlineMode != InlineMode.NONE) {
            clearInlineState();
            if (current != null) {
                rebuildUi(null);
            }
        }
    }

    @Override
    protected void dispatchSaveInstanceState(SparseArray<Parcelable> container) {
        // Never save local workspace drafts or inline state into instance state.
    }

    @Override
    protected void dispatchRestoreInstanceState(SparseArray<Parcelable> container) {
        // Never restore local workspace drafts or inline state.
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (inlineMode != InlineMode.NONE
                && (event.getKeyCode() == KeyEvent.KEYCODE_ESCAPE
                || event.getKeyCode() == KeyEvent.KEYCODE_BACK)) {
            if (event.getAction() == KeyEvent.ACTION_DOWN) {
                return true;
            }
            if (event.getAction() == KeyEvent.ACTION_UP && !event.isCanceled()) {
                cancelInlineEdit();
                return true;
            }
        }
        return super.dispatchKeyEvent(event);
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        if (getVisibility() == View.GONE || MeasureSpec.getMode(heightMeasureSpec) == MeasureSpec.UNSPECIFIED) {
            super.onMeasure(widthMeasureSpec, heightMeasureSpec);
            return;
        }
        int availHeight = MeasureSpec.getSize(heightMeasureSpec);
        int vertPad = getPaddingTop() + getPaddingBottom();
        int horizPad = getPaddingLeft() + getPaddingRight();
        int innerAvailHeight = Math.max(0, availHeight - vertPad);

        int maxWidth = 0;
        LayoutParams headerLp = (LayoutParams) headerContainer.getLayoutParams();
        int headerMarginsH = headerLp.leftMargin + headerLp.rightMargin;
        int headerMarginsV = headerLp.topMargin + headerLp.bottomMargin;
        int headerWidthSpec = getChildMeasureSpec(widthMeasureSpec, horizPad + headerMarginsH, headerLp.width);
        headerContainer.measure(headerWidthSpec, MeasureSpec.makeMeasureSpec(innerAvailHeight, MeasureSpec.AT_MOST));
        int headerTotalH = headerContainer.getMeasuredHeight() + headerMarginsV;
        maxWidth = Math.max(maxWidth, headerContainer.getMeasuredWidth() + headerMarginsH);

        LayoutParams bodyLp = (LayoutParams) bodyScroll.getLayoutParams();
        int bodyMarginsH = bodyLp.leftMargin + bodyLp.rightMargin;
        int bodyMarginsV = bodyLp.topMargin + bodyLp.bottomMargin;
        int remainingHeight = Math.max(0, innerAvailHeight - headerTotalH - bodyMarginsV);
        int bodyWidthSpec = getChildMeasureSpec(widthMeasureSpec, horizPad + bodyMarginsH, bodyLp.width);
        bodyScroll.measure(bodyWidthSpec, MeasureSpec.makeMeasureSpec(remainingHeight, MeasureSpec.AT_MOST));
        int bodyTotalH = bodyScroll.getMeasuredHeight() + bodyMarginsV;
        maxWidth = Math.max(maxWidth, bodyScroll.getMeasuredWidth() + bodyMarginsH);

        int desiredWidth = maxWidth + horizPad;
        int desiredHeight = vertPad + headerTotalH + bodyTotalH;
        setMeasuredDimension(
                resolveSize(desiredWidth, widthMeasureSpec),
                resolveSize(desiredHeight, heightMeasureSpec));
    }

    private void closeMenu() {
        ActionSheet menu = openMenu;
        openMenu = null;
        if (menu != null) menu.dismiss();
    }

    private void clearInlineState() {
        inlineMode = InlineMode.NONE;
        inlineKey = null;
        draftName = "";
        draftTemplate = TEMPLATE_GENERAL;
        EditText input = activeInput;
        activeInput = null;
        if (input != null) {
            input.setText("");
        }
    }

    private void pruneInvalidInlineState(@NonNull ViewSnapshot snapshot) {
        switch (inlineMode) {
            case SAVE_NEW:
                if (!snapshot.canSave) clearInlineState();
                break;
            case RENAME:
            case CONFIRM_DELETE:
                if (snapshot.findEntry(inlineKey) == null) clearInlineState();
                break;
            case CONFIRM_UPDATE:
                if (!snapshot.canUpdate || snapshot.findEntry(inlineKey) == null) clearInlineState();
                break;
            case CONFIRM_RESTORE:
                if (!snapshot.canRestore || snapshot.findEntry(inlineKey) == null) clearInlineState();
                break;
            case CONFIRM_AUTOSAVE: {
                Entry autosaveEntry = snapshot.findEntry(inlineKey);
                if (!snapshot.canUpdate || autosaveEntry == null || autosaveEntry.autosave) {
                    clearInlineState();
                }
                break;
            }
            case NONE:
            default:
                break;
        }
    }

    private void cancelInlineEdit(int expectedUiGen) {
        if (expectedUiGen != uiGeneration) return;
        cancelInlineEdit();
    }

    private void cancelInlineEdit() {
        FocusTarget restoreTarget = cancelFocusTarget(inlineMode, inlineKey);
        clearInlineState();
        if (current != null) {
            rebuildUi(restoreTarget);
        }
    }

    @Nullable
    private static FocusTarget cancelFocusTarget(InlineMode mode, @Nullable String key) {
        switch (mode) {
            case SAVE_NEW:
                return new FocusTarget(FocusKind.SAVE_WORKSPACE_BUTTON, null);
            case RENAME:
            case CONFIRM_UPDATE:
            case CONFIRM_DELETE:
            case CONFIRM_AUTOSAVE:
                // They were chosen from the row's More, which is where the focus goes back to.
                return new FocusTarget(FocusKind.ENTRY_MORE, key);
            case CONFIRM_RESTORE:
                return new FocusTarget(FocusKind.ENTRY_RESTORE, key);
            case NONE:
            default:
                return null;
        }
    }

    private void rebuildUi(@Nullable FocusTarget focusTarget) {
        uiGeneration++;
        closeMenu();
        EditText previousInput = activeInput;
        activeInput = null;
        if (previousInput != null && inlineMode != InlineMode.SAVE_NEW && inlineMode != InlineMode.RENAME) {
            previousInput.setText("");
        }
        headerContainer.removeAllViews();
        bodyContainer.removeAllViews();

        ViewSnapshot snapshot = current;
        if (snapshot == null) {
            return;
        }

        final int boundUiGen = uiGeneration;
        Context ctx = getContext();
        final View[] pendingFocus = new View[1];

        WorkRow header = WorkRow.heading(ctx, WorkStyle.sectionTitle(ctx, ctx.getString(R.string.ws_title)));
        headerContainer.addView(header);
        LinearLayout rows = WorkStyle.group(ctx);
        bodyContainer.addView(rows, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));

        if (STATE_READY.equals(snapshot.state)) {
            MaterialButton refreshBtn = WorkStyle.link(ctx, ctx.getString(R.string.ws_refresh));
            refreshBtn.setOnClickListener(v -> emitSimpleAction(boundUiGen, snapshot.version, STATE_READY, OP_REFRESH));
            header.addAction(refreshBtn);

            if (snapshot.canSave) {
                MaterialButton saveWorkspaceBtn = WorkStyle.link(ctx, ctx.getString(R.string.ws_save_workspace));
                saveWorkspaceBtn.setOnClickListener(v -> {
                    if (boundUiGen != uiGeneration || current == null
                            || !snapshot.version.equals(current.version)
                            || !STATE_READY.equals(current.state) || !current.canSave) {
                        return;
                    }
                    if (inlineMode == InlineMode.SAVE_NEW) {
                        cancelInlineEdit(boundUiGen);
                    } else {
                        clearInlineState();
                        inlineMode = InlineMode.SAVE_NEW;
                        draftName = "";
                        draftTemplate = TEMPLATE_GENERAL;
                        rebuildUi(new FocusTarget(FocusKind.INLINE_INPUT, null));
                    }
                });
                header.addAction(saveWorkspaceBtn);
                if (matchesFocus(focusTarget, FocusKind.SAVE_WORKSPACE_BUTTON, null)) {
                    pendingFocus[0] = saveWorkspaceBtn;
                }
            }

            if (inlineMode == InlineMode.SAVE_NEW && snapshot.canSave) {
                rows.addView(buildSaveForm(boundUiGen, snapshot, focusTarget, pendingFocus));
            }

            if (snapshot.entries.isEmpty()) {
                WorkRow empty = new WorkRow(ctx, "", null);
                empty.addNote(ctx.getString(R.string.ws_empty));
                rows.addView(empty);
            } else {
                for (Entry entry : snapshot.entries) {
                    rows.addView(buildEntry(boundUiGen, snapshot, entry, focusTarget, pendingFocus));
                }
            }
        } else {
            rows.addView(buildStatus(boundUiGen, snapshot));
        }

        if (pendingFocus[0] != null) {
            pendingFocus[0].requestFocus();
        }
    }

    private LinearLayout buildStatus(int boundUiGen, @NonNull ViewSnapshot snapshot) {
        Context ctx = getContext();
        LinearLayout card = WorkStyle.block(ctx);
        boolean busy = STATE_LOADING.equals(snapshot.state) || STATE_SAVING.equals(snapshot.state);

        LinearLayout row = WorkStyle.row(ctx);
        card.addView(row, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));

        if (busy) {
            ProgressBar spinner = new ProgressBar(ctx);
            spinner.setIndeterminate(true);
            spinner.setFocusable(false);
            spinner.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            int spinnerSize = spaceL + spaceS;
            LayoutParams spinnerParams = new LayoutParams(spinnerSize, spinnerSize);
            spinnerParams.setMarginEnd(spaceM);
            row.addView(spinner, spinnerParams);
        }

        TextView message = WorkStyle.text(ctx, ctx.getString(statusMessageRes(snapshot.state)));
        ViewCompat.setAccessibilityLiveRegion(message, ViewCompat.ACCESSIBILITY_LIVE_REGION_POLITE);
        row.addView(message, new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f));

        if (STATE_RETRY.equals(snapshot.state)) {
            MaterialButton retryBtn = WorkStyle.button(ctx, ctx.getString(R.string.ws_retry), false);
            retryBtn.setOnClickListener(v -> emitSimpleAction(boundUiGen, snapshot.version, STATE_RETRY, OP_RETRY));
            LayoutParams btnParams = new LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT);
            btnParams.topMargin = spaceM;
            card.addView(retryBtn, btnParams);
        } else if (STATE_CONFLICT.equals(snapshot.state) || STATE_FAILED.equals(snapshot.state)) {
            MaterialButton refreshBtn = WorkStyle.button(ctx, ctx.getString(R.string.ws_refresh), false);
            refreshBtn.setOnClickListener(v -> emitSimpleAction(boundUiGen, snapshot.version, snapshot.state, OP_REFRESH));
            LayoutParams btnParams = new LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT);
            btnParams.topMargin = spaceM;
            card.addView(refreshBtn, btnParams);
        }

        return card;
    }

    private LinearLayout buildSaveForm(int boundUiGen,
                                       @NonNull ViewSnapshot snapshot,
                                       @Nullable FocusTarget focusTarget,
                                       View[] pendingFocus) {
        Context ctx = getContext();
        LinearLayout card = WorkStyle.block(ctx);

        EditText input = createNameInput(ctx.getString(R.string.ws_name), draftName);
        activeInput = input;
        WorkStyle.add(card, input, 0);

        List<MaterialButton> chips = new ArrayList<>(TEMPLATES.length);
        for (String template : TEMPLATES) {
            MaterialButton chip = createTemplateChip(template, template.equals(draftTemplate));
            chips.add(chip);
            chip.setOnClickListener(v -> {
                if (boundUiGen != uiGeneration || current == null
                        || !snapshot.version.equals(current.version)
                        || inlineMode != InlineMode.SAVE_NEW) {
                    return;
                }
                draftTemplate = template;
                for (int i = 0; i < TEMPLATES.length; i++) {
                    chips.get(i).setSelected(TEMPLATES[i].equals(draftTemplate));
                }
            });
        }
        WorkStyle.add(card, WorkStyle.buttons(ctx, chips.toArray(new View[0])), R.dimen.nj_space_s);

        MaterialButton cancelBtn = WorkStyle.button(ctx, ctx.getString(R.string.ws_cancel), false);
        cancelBtn.setOnClickListener(v -> cancelInlineEdit(boundUiGen));

        MaterialButton saveBtn = WorkStyle.button(ctx, ctx.getString(R.string.ws_save), true);
        Runnable submit = () -> {
            if (activeInput != input || boundUiGen != uiGeneration) return;
            String trimmed = input.getText() == null ? "" : input.getText().toString().trim();
            if (!validName(trimmed)) return;
            JSONObject body = new JSONObject();
            try {
                body.put("op", OP_SAVE);
                body.put("name", trimmed);
                body.put("template", draftTemplate);
            } catch (JSONException ignored) {
                return;
            }
            emitAction(boundUiGen, snapshot.version, STATE_READY, null, Capability.SAVE, body);
        };
        saveBtn.setEnabled(validName(draftName.trim()));
        saveBtn.setOnClickListener(v -> submit.run());
        bindInputListeners(input, saveBtn, submit);
        WorkStyle.add(card, WorkStyle.buttons(ctx, cancelBtn, saveBtn), R.dimen.nj_space_m);

        if (matchesFocus(focusTarget, FocusKind.INLINE_INPUT, null)) {
            pendingFocus[0] = input;
        }
        return card;
    }

    private View buildEntry(int boundUiGen,
                            @NonNull ViewSnapshot snapshot,
                            @NonNull Entry entry,
                            @Nullable FocusTarget focusTarget,
                            View[] pendingFocus) {
        WorkRow row = new WorkRow(getContext(), entry.name, formatEntryMetadata(entry));
        row.name().setMaxLines(2);
        row.name().setEllipsize(TextUtils.TruncateAt.END);
        boolean activeForEntry = entry.key.equals(inlineKey);
        if (activeForEntry && inlineMode == InlineMode.RENAME) {
            LinearLayout card = asking(row);
            appendInlineRename(card, boundUiGen, snapshot, entry, focusTarget, pendingFocus);
        } else if (activeForEntry && (inlineMode == InlineMode.CONFIRM_UPDATE
                || inlineMode == InlineMode.CONFIRM_RESTORE
                || inlineMode == InlineMode.CONFIRM_DELETE
                || inlineMode == InlineMode.CONFIRM_AUTOSAVE)) {
            LinearLayout card = asking(row);
            appendInlineConfirm(card, boundUiGen, snapshot, entry, inlineMode, focusTarget, pendingFocus);
        } else {
            appendEntryActions(row, boundUiGen, snapshot, entry, focusTarget, pendingFocus);
        }
        return row.getParent() instanceof View ? (View) row.getParent() : row;
    }

    /** The row with room under it for what it asks: its new name, or whether to go on. */
    private LinearLayout asking(@NonNull WorkRow row) {
        LinearLayout card = WorkStyle.block(getContext());
        row.setPadding(0, 0, 0, 0);
        row.setMinimumHeight(0);
        card.addView(row, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));
        return card;
    }

    private void appendInlineRename(@NonNull LinearLayout card,
                                    int boundUiGen,
                                    @NonNull ViewSnapshot snapshot,
                                    @NonNull Entry entry,
                                    @Nullable FocusTarget focusTarget,
                                    View[] pendingFocus) {
        Context ctx = getContext();
        String label = describeForEntry(ctx.getString(R.string.ws_name), entry.name);
        EditText input = createNameInput(label, draftName);
        activeInput = input;
        WorkStyle.add(card, input, R.dimen.nj_space_s);

        MaterialButton cancelBtn = WorkStyle.button(ctx, ctx.getString(R.string.ws_cancel), false);
        cancelBtn.setOnClickListener(v -> cancelInlineEdit(boundUiGen));

        MaterialButton saveBtn = WorkStyle.button(ctx, ctx.getString(R.string.ws_save), true);
        saveBtn.setContentDescription(describeForEntry(ctx.getString(R.string.ws_save), entry.name));
        Runnable submit = () -> {
            if (activeInput != input || boundUiGen != uiGeneration) return;
            String trimmed = input.getText() == null ? "" : input.getText().toString().trim();
            if (!validName(trimmed)) return;
            JSONObject body = new JSONObject();
            try {
                body.put("op", OP_RENAME);
                body.put("key", entry.key);
                body.put("name", trimmed);
            } catch (JSONException ignored) {
                return;
            }
            emitAction(boundUiGen, snapshot.version, STATE_READY, entry.key, Capability.NONE, body);
        };
        saveBtn.setEnabled(validName(draftName.trim()));
        saveBtn.setOnClickListener(v -> submit.run());
        bindInputListeners(input, saveBtn, submit);
        WorkStyle.add(card, WorkStyle.buttons(ctx, cancelBtn, saveBtn), R.dimen.nj_space_m);

        if (matchesFocus(focusTarget, FocusKind.INLINE_INPUT, entry.key)) {
            pendingFocus[0] = input;
        }
    }

    private void appendInlineConfirm(@NonNull LinearLayout card,
                                     int boundUiGen,
                                     @NonNull ViewSnapshot snapshot,
                                     @NonNull Entry entry,
                                     @NonNull InlineMode mode,
                                     @Nullable FocusTarget focusTarget,
                                     View[] pendingFocus) {
        Context ctx = getContext();
        int promptRes;
        int confirmLabelRes;
        String op;
        Capability capability;
        boolean destructive = false;
        switch (mode) {
            case CONFIRM_UPDATE:
                promptRes = R.string.ws_confirm_update;
                confirmLabelRes = R.string.ws_update;
                op = OP_UPDATE;
                capability = Capability.UPDATE;
                break;
            case CONFIRM_RESTORE:
                promptRes = R.string.ws_confirm_restore;
                confirmLabelRes = R.string.ws_restore;
                op = OP_RESTORE;
                capability = Capability.RESTORE;
                break;
            case CONFIRM_AUTOSAVE:
                promptRes = R.string.ws_confirm_autosave;
                confirmLabelRes = R.string.ws_autosave;
                op = OP_AUTOSAVE;
                capability = Capability.UPDATE;
                break;
            case CONFIRM_DELETE:
            default:
                promptRes = R.string.ws_confirm_delete;
                confirmLabelRes = R.string.ws_delete;
                op = OP_DELETE;
                capability = Capability.NONE;
                destructive = true;
                break;
        }

        TextView prompt = WorkStyle.text(ctx, ctx.getString(promptRes));
        ViewCompat.setAccessibilityLiveRegion(prompt, ViewCompat.ACCESSIBILITY_LIVE_REGION_POLITE);
        WorkStyle.add(card, prompt, R.dimen.nj_space_s);

        MaterialButton cancelBtn = WorkStyle.button(ctx, ctx.getString(R.string.ws_cancel), false);
        cancelBtn.setOnClickListener(v -> cancelInlineEdit(boundUiGen));

        String confirmLabel = ctx.getString(confirmLabelRes);
        MaterialButton confirmBtn = destructive
                ? WorkStyle.danger(ctx, confirmLabel)
                : WorkStyle.button(ctx, confirmLabel, true);
        confirmBtn.setContentDescription(describeForEntry(confirmLabel, entry.name));
        boolean confirmAutosave = mode == InlineMode.CONFIRM_AUTOSAVE;
        confirmBtn.setOnClickListener(v -> {
            if (confirmAutosave) {
                emitAutosaveAction(boundUiGen, snapshot.version, entry.key, true, Capability.UPDATE);
            } else {
                emitKeyAction(boundUiGen, snapshot.version, entry.key, op, capability);
            }
        });
        WorkStyle.add(card, WorkStyle.buttons(ctx, cancelBtn, confirmBtn), R.dimen.nj_space_m);

        if (matchesFocus(focusTarget, FocusKind.INLINE_CANCEL, entry.key)) {
            pendingFocus[0] = cancelBtn;
        }
    }

    /** Restore is what a saved workspace is for; what changes it is in More. */
    private void appendEntryActions(@NonNull WorkRow row,
                                    int boundUiGen,
                                    @NonNull ViewSnapshot snapshot,
                                    @NonNull Entry entry,
                                    @Nullable FocusTarget focusTarget,
                                    View[] pendingFocus) {
        Context ctx = getContext();
        if (snapshot.canRestore) {
            String restoreLabel = ctx.getString(R.string.ws_restore);
            MaterialButton restoreBtn = WorkStyle.button(ctx, restoreLabel, false);
            restoreBtn.setContentDescription(describeForEntry(restoreLabel, entry.name));
            restoreBtn.setOnClickListener(v -> openEntryInline(boundUiGen, snapshot.version, entry.key,
                    InlineMode.CONFIRM_RESTORE, Capability.RESTORE, "", FocusKind.INLINE_CANCEL));
            row.add(restoreBtn);
            if (matchesFocus(focusTarget, FocusKind.ENTRY_RESTORE, entry.key)) {
                pendingFocus[0] = restoreBtn;
            }
        }
        View more = WorkStyle.more(ctx, entry.name, sheet -> fillMenu(sheet, boundUiGen, snapshot, entry));
        row.add(more);
        if (matchesFocus(focusTarget, FocusKind.ENTRY_MORE, entry.key)) {
            pendingFocus[0] = more;
        }
    }

    private void fillMenu(@NonNull ActionSheet sheet, int boundUiGen,
                          @NonNull ViewSnapshot snapshot, @NonNull Entry entry) {
        if (boundUiGen == uiGeneration) openMenu = sheet;
        if (snapshot.canUpdate) {
            menuAction(sheet, R.string.ws_update, entry, false,
                    () -> openEntryInline(boundUiGen, snapshot.version, entry.key,
                            InlineMode.CONFIRM_UPDATE, Capability.UPDATE, "", FocusKind.INLINE_CANCEL));
        }
        if (entry.autosave) {
            announceChecked(menuAction(sheet, R.string.ws_autosave_stop, entry, false,
                    () -> emitAutosaveAction(boundUiGen, snapshot.version, entry.key, false, Capability.NONE)), () -> true);
        } else if (snapshot.canUpdate) {
            // Choosing it asks first. Only an acknowledged controller snapshot changes what is said here.
            announceChecked(menuAction(sheet, R.string.ws_autosave, entry, false,
                    () -> openEntryInline(boundUiGen, snapshot.version, entry.key,
                            InlineMode.CONFIRM_AUTOSAVE, Capability.UPDATE, "", FocusKind.INLINE_CANCEL)), () -> false);
        }
        menuAction(sheet, R.string.ws_rename, entry, false,
                () -> openEntryInline(boundUiGen, snapshot.version, entry.key,
                        InlineMode.RENAME, Capability.NONE, entry.name, FocusKind.INLINE_INPUT));
        menuAction(sheet, R.string.ws_delete, entry, true,
                () -> openEntryInline(boundUiGen, snapshot.version, entry.key,
                        InlineMode.CONFIRM_DELETE, Capability.NONE, "", FocusKind.INLINE_CANCEL));
    }

    private MaterialButton menuAction(@NonNull ActionSheet sheet, int label, @NonNull Entry entry,
                                      boolean removes, @NonNull Runnable run) {
        String text = getContext().getString(label);
        MaterialButton action = WorkStyle.sheetAction(sheet, text, removes, run);
        action.setContentDescription(describeForEntry(text, entry.name));
        return action;
    }

    private void openEntryInline(int expectedUiGen,
                                 @NonNull String expectedVersion,
                                 @NonNull String key,
                                 @NonNull InlineMode targetMode,
                                 @NonNull Capability capability,
                                 @NonNull String initialDraft,
                                 @NonNull FocusKind focusKind) {
        if (expectedUiGen != uiGeneration || current == null || getVisibility() != View.VISIBLE
                || !expectedVersion.equals(current.version)
                || !STATE_READY.equals(current.state)
                || current.findEntry(key) == null
                || !hasCapability(current, capability)) {
            return;
        }
        clearInlineState();
        inlineMode = targetMode;
        inlineKey = key;
        draftName = initialDraft;
        rebuildUi(new FocusTarget(focusKind, key));
    }

    private void emitSimpleAction(int expectedUiGen,
                                  @NonNull String expectedVersion,
                                  @NonNull String expectedState,
                                  @NonNull String op) {
        JSONObject body = new JSONObject();
        try {
            body.put("op", op);
        } catch (JSONException ignored) {
            return;
        }
        emitAction(expectedUiGen, expectedVersion, expectedState, null, Capability.NONE, body);
    }

    private void emitKeyAction(int expectedUiGen,
                               @NonNull String expectedVersion,
                               @NonNull String key,
                               @NonNull String op,
                               @NonNull Capability capability) {
        JSONObject body = new JSONObject();
        try {
            body.put("op", op);
            body.put("key", key);
        } catch (JSONException ignored) {
            return;
        }
        emitAction(expectedUiGen, expectedVersion, STATE_READY, key, capability, body);
    }

    private void emitAutosaveAction(int expectedUiGen,
                                    @NonNull String expectedVersion,
                                    @NonNull String key,
                                    boolean enabled,
                                    @NonNull Capability capability) {
        JSONObject body = new JSONObject();
        try {
            body.put("op", OP_AUTOSAVE);
            body.put("key", key);
            body.put("enabled", enabled);
        } catch (JSONException ignored) {
            return;
        }
        emitAction(expectedUiGen, expectedVersion, STATE_READY, key, capability, body);
    }

    private void emitAction(int expectedUiGen,
                            @NonNull String expectedVersion,
                            @NonNull String expectedState,
                            @Nullable String requiredKey,
                            @NonNull Capability requiredCapability,
                            @NonNull JSONObject actionBody) {
        ViewSnapshot snapshot = current;
        if (expectedUiGen != uiGeneration || snapshot == null || getVisibility() != View.VISIBLE) {
            return;
        }
        if (expectedVersion.isEmpty() || !expectedVersion.equals(snapshot.version)) {
            return;
        }
        if (!expectedState.equals(snapshot.state)) {
            return;
        }
        if (requiredKey != null && (requiredKey.isEmpty() || snapshot.findEntry(requiredKey) == null)) {
            return;
        }
        if (!hasCapability(snapshot, requiredCapability)) {
            return;
        }
        JSONObject envelope = new JSONObject();
        try {
            envelope.put("version", snapshot.version);
            envelope.put("action", actionBody);
        } catch (JSONException ignored) {
            return;
        }

        int epoch = renderEpoch;
        boolean hadInline = inlineMode != InlineMode.NONE;
        if (hadInline) {
            clearInlineState();
        }
        if (listener != null) {
            listener.onAction(envelope);
        }
        if (hadInline && renderEpoch == epoch && current != null && getVisibility() == View.VISIBLE) {
            rebuildUi(null);
        }
    }

    private static boolean hasCapability(@NonNull ViewSnapshot snapshot, @NonNull Capability capability) {
        switch (capability) {
            case SAVE:
                return snapshot.canSave;
            case UPDATE:
                return snapshot.canUpdate;
            case RESTORE:
                return snapshot.canRestore;
            case NONE:
            default:
                return true;
        }
    }

    // Keep the draft editable instead of truncating a pasted Unicode name.
    // The Rust workspace validator remains authoritative on submission.
    private static boolean validName(String name) {
        if (name.isEmpty() || name.length() > 128) return false;
        boolean content = false;
        for (int i = 0; i < name.length();) {
            int cp = name.codePointAt(i);
            if (Character.isISOControl(cp) || cp == 0x2028 || cp == 0x2029
                    || Character.getType(cp) == Character.SURROGATE) return false;
            if (!Character.isSpaceChar(cp)) content = true;
            i += Character.charCount(cp);
        }
        return content && name.getBytes(StandardCharsets.UTF_8).length <= 128;
    }

    private void bindInputListeners(@NonNull EditText input,
                                    @NonNull MaterialButton submitBtn,
                                    @NonNull Runnable submit) {
        input.addTextChangedListener(new TextWatcher() {
            @Override public void beforeTextChanged(CharSequence s, int start, int count, int after) { }
            @Override public void onTextChanged(CharSequence s, int start, int before, int count) { }
            @Override public void afterTextChanged(Editable s) {
                if (activeInput != input) return;
                draftName = s == null ? "" : s.toString();
                String name = draftName.trim();
                boolean valid = validName(name);
                submitBtn.setEnabled(valid);
                input.setError(valid || name.isEmpty() ? null : getContext().getString(R.string.ws_invalid_name));
            }
        });
        input.setOnEditorActionListener((v, actionId, event) -> {
            boolean done = actionId == EditorInfo.IME_ACTION_DONE;
            boolean enterUp = actionId == EditorInfo.IME_NULL
                    && event != null
                    && event.getKeyCode() == KeyEvent.KEYCODE_ENTER
                    && event.getAction() == KeyEvent.ACTION_UP;
            if (done || enterUp) {
                submit.run();
                return true;
            }
            return false;
        });
    }

    private EditText createNameInput(@NonNull String contentDescription, @NonNull String initialText) {
        Context ctx = getContext();
        AppCompatEditText input = new AppCompatEditText(ctx);
        input.setHint(R.string.ws_name);
        input.setContentDescription(contentDescription);
        input.setSingleLine(true);
        input.setMaxLines(1);
        input.setGravity(Gravity.CENTER_VERTICAL);
        input.setFocusable(true);
        input.setFocusableInTouchMode(true);
        input.setSaveEnabled(false);
        input.setSaveFromParentEnabled(false);
        input.setInputType(InputType.TYPE_CLASS_TEXT
                | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
                | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        input.setImeOptions(EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            input.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
        }
        WorkStyle.field(input);
        if (!initialText.isEmpty()) {
            input.setText(initialText);
            input.setSelection(initialText.length());
        }
        return input;
    }

    private MaterialButton createTemplateChip(@NonNull String template, boolean selected) {
        MaterialButton chip = WorkStyle.segment(getContext(), getContext().getString(templateLabelRes(template)));
        chip.setSelected(selected);
        announceChecked(chip, chip::isSelected);
        return chip;
    }

    /** A button that says whether it is on: the shared buttons have a look of their own and no checked state to say. */
    private static void announceChecked(@NonNull View view, @NonNull BooleanSupplier on) {
        ViewCompat.setAccessibilityDelegate(view, new AccessibilityDelegateCompat() {
            @Override
            public void onInitializeAccessibilityNodeInfo(@NonNull View host,
                                                          @NonNull AccessibilityNodeInfoCompat info) {
                super.onInitializeAccessibilityNodeInfo(host, info);
                info.setClassName(Button.class.getName());
                info.setCheckable(true);
                info.setChecked(on.getAsBoolean());
                info.setSelected(on.getAsBoolean());
            }
        });
    }

    private String formatEntryMetadata(@NonNull Entry entry) {
        Context ctx = getContext();
        String templateText = ctx.getString(templateLabelRes(entry.template));
        String appsLabel = ctx.getString(R.string.ws_apps);
        String displaysLabel = ctx.getString(R.string.ws_displays);
        return templateText + " · " + appsLabel + ": " + entry.apps + " · " + displaysLabel + ": " + entry.displays
                + (entry.autosave ? " · " + ctx.getString(R.string.ws_autosave) : "");
    }

    private static String describeForEntry(@NonNull String actionLabel, @NonNull String entryName) {
        return entryName.isEmpty() ? actionLabel : actionLabel + ": " + entryName;
    }

    private static boolean matchesFocus(@Nullable FocusTarget target,
                                        @NonNull FocusKind kind,
                                        @Nullable String entryKey) {
        if (target == null || target.kind != kind) return false;
        return Objects.equals(target.entryKey, entryKey);
    }

    private static int statusMessageRes(@NonNull String state) {
        switch (state) {
            case STATE_LOADING:
                return R.string.ws_loading;
            case STATE_SAVING:
                return R.string.ws_saving;
            case STATE_RETRY:
                return R.string.ws_interrupted;
            case STATE_CONFLICT:
                return R.string.ws_conflict;
            case STATE_FAILED:
            default:
                return R.string.ws_failed;
        }
    }

    private static int templateLabelRes(@NonNull String template) {
        switch (template) {
            case TEMPLATE_DEVELOPMENT:
                return R.string.ws_development;
            case TEMPLATE_OFFICE:
                return R.string.ws_office;
            case TEMPLATE_CREATIVE:
                return R.string.ws_creative;
            case TEMPLATE_GENERAL:
            default:
                return R.string.ws_general;
        }
    }

    @Nullable
    private static ViewSnapshot parseView(@Nullable JSONObject raw) {
        if (raw == null) return null;
        String version = optStrictNonEmptyString(raw, "version");
        String state = optStrictState(raw, "state");
        if (version == null || state == null) return null;

        boolean canSave = optStrictBoolean(raw, "can_save");
        boolean canUpdate = optStrictBoolean(raw, "can_update");
        boolean canRestore = optStrictBoolean(raw, "can_restore");

        List<Entry> entries = new ArrayList<>();
        if (raw.has("entries") && !raw.isNull("entries")) {
            Object rawEntries = raw.opt("entries");
            if (!(rawEntries instanceof JSONArray)) {
                return null;
            }
            if (STATE_READY.equals(state)) {
                JSONArray array = (JSONArray) rawEntries;
                Set<String> seenKeys = new LinkedHashSet<>();
                for (int i = 0; i < array.length(); i++) {
                    Object itemObj = array.opt(i);
                    if (!(itemObj instanceof JSONObject)) continue;
                    JSONObject item = (JSONObject) itemObj;
                    String key = optStrictNonEmptyString(item, "key");
                    if (key == null || !seenKeys.add(key)) continue;
                    String name = optStrictString(item, "name");
                    String template = normalizeTemplate(optStrictString(item, "template"));
                    long apps = optUnsignedInt(item, "apps");
                    long displays = optUnsignedInt(item, "displays");
                    boolean autosave = optStrictBoolean(item, "autosave");
                    entries.add(new Entry(key, name == null ? "" : name, template, apps, displays, autosave));
                }
            }
        }
        return new ViewSnapshot(version, state, canSave, canUpdate, canRestore, entries);
    }

    @Nullable
    private static String optStrictNonEmptyString(@NonNull JSONObject obj, @NonNull String key) {
        String value = optStrictString(obj, key);
        return (value == null || value.isEmpty()) ? null : value;
    }

    @Nullable
    private static String optStrictString(@NonNull JSONObject obj, @NonNull String key) {
        Object raw = obj.opt(key);
        return raw instanceof String ? (String) raw : null;
    }

    @Nullable
    private static String optStrictState(@NonNull JSONObject obj, @NonNull String key) {
        String value = optStrictString(obj, key);
        if (value == null) return null;
        switch (value) {
            case STATE_READY:
            case STATE_LOADING:
            case STATE_SAVING:
            case STATE_RETRY:
            case STATE_CONFLICT:
            case STATE_FAILED:
                return value;
            default:
                return null;
        }
    }

    private static String normalizeTemplate(@Nullable String raw) {
        if (raw == null) return TEMPLATE_GENERAL;
        switch (raw) {
            case TEMPLATE_DEVELOPMENT:
            case TEMPLATE_OFFICE:
            case TEMPLATE_CREATIVE:
            case TEMPLATE_GENERAL:
                return raw;
            default:
                return TEMPLATE_GENERAL;
        }
    }

    private static boolean optStrictBoolean(@NonNull JSONObject obj, @NonNull String key) {
        Object raw = obj.opt(key);
        return raw instanceof Boolean && (Boolean) raw;
    }

    private static long optUnsignedInt(@NonNull JSONObject obj, @NonNull String key) {
        Object raw = obj.opt(key);
        if (raw instanceof Integer || raw instanceof Long) {
            long value = ((Number) raw).longValue();
            return Math.max(0L, value);
        }
        return 0L;
    }
}
