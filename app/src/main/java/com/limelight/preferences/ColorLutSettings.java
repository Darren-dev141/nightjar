/**
 * Settings activity for managing per-display SDR and HDR10 Adobe {@code .cube} 3D color LUTs
 * stored via {@link ColorLutStore} ({@code nightjar#356}).
 */
package com.limelight.preferences;

import android.app.Application;
import android.content.ActivityNotFoundException;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.provider.OpenableColumns;
import android.view.View;
import android.view.ViewGroup;
import android.widget.LinearLayout;
import android.widget.Toast;

import androidx.lifecycle.AndroidViewModel;
import androidx.lifecycle.MutableLiveData;
import androidx.lifecycle.ViewModelProvider;

import com.google.android.material.appbar.MaterialToolbar;
import com.limelight.R;
import com.limelight.ui.GlassButton;
import com.limelight.ui.NightjarActivity;
import com.limelight.ui.RowGroup;
import com.limelight.ui.SubPageFocus;
import com.limelight.ui.TopAppBar;
import com.limelight.ui.WrapRow;
import com.limelight.utils.ColorLutStore;
import com.limelight.utils.UiHelper;

import java.io.IOException;
import java.io.InputStream;
import java.util.concurrent.Callable;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;

public class ColorLutSettings extends NightjarActivity {
    private static final int IMPORT_SDR = 1;
    private static final int IMPORT_HDR = 2;
    private static final String STATE_PENDING_DISPLAY_ID = "lut_pending_display_id";
    private static final String STATE_PENDING_DISPLAY_NAME = "lut_pending_display_name";
    private static final String STATE_PENDING_KIND = "lut_pending_kind";
    private static final String STATE_PENDING_SEQ = "lut_pending_seq";

    private LutWork work;
    private String focusKey;
    private String activeDisplayId;
    private String activeDisplayName = "";
    private String pendingDisplayId;
    private String pendingDisplayName;
    private String pendingKindWire;
    private long pendingPickerSeq;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        if (state != null) {
            pendingDisplayId = state.getString(STATE_PENDING_DISPLAY_ID);
            pendingDisplayName = state.getString(STATE_PENDING_DISPLAY_NAME);
            pendingKindWire = state.getString(STATE_PENDING_KIND);
            pendingPickerSeq = state.getLong(STATE_PENDING_SEQ, 0L);
        }
        UiHelper.setLocale(this);
        setContentView(R.layout.activity_color_lut_settings);
        MaterialToolbar toolbar = TopAppBar.configure(this, R.id.color_lut_toolbar, getString(R.string.color_lut_title), 0);
        TopAppBar.setUpNavigation(toolbar, R.id.color_lut_back, view -> finish());
        work = new ViewModelProvider(this).get(LutWork.class);
        if (pendingPickerSeq > 0L) {
            work.restorePickerRevision(pendingPickerSeq);
        }
        work.busy.observe(this, ignored -> refresh());
        work.message.observe(this, ignored -> refresh());
        UiHelper.notifyNewRootView(this);
        View root = findViewById(android.R.id.content);
        View content = findViewById(R.id.color_lut_root);
        root.addOnLayoutChangeListener((view, left, top, right, bottom, oldLeft, oldTop, oldRight, oldBottom) -> {
            if (content.getLeft() != view.getPaddingLeft() || content.getTop() != view.getPaddingTop() ||
                    content.getRight() != view.getWidth() - view.getPaddingRight() ||
                    content.getBottom() != view.getHeight() - view.getPaddingBottom()) {
                content.post(content::requestLayout);
            }
        });
    }

    @Override
    protected void onSaveInstanceState(Bundle outState) {
        super.onSaveInstanceState(outState);
        if (pendingDisplayId != null) {
            outState.putString(STATE_PENDING_DISPLAY_ID, pendingDisplayId);
            outState.putString(STATE_PENDING_DISPLAY_NAME, pendingDisplayName);
            outState.putString(STATE_PENDING_KIND, pendingKindWire);
            outState.putLong(STATE_PENDING_SEQ, pendingPickerSeq);
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        refresh();
    }

    private void refresh() {
        LinearLayout content = findViewById(R.id.color_lut_content);
        View focused = content.findFocus();
        if (focused != null && focused.getTag(R.id.focus_key) != null) {
            focusKey = (String) focused.getTag(R.id.focus_key);
        }
        content.removeAllViews();
        RowPage page = new RowPage(content);

        StreamScreen screen = StreamScreen.of(this);
        activeDisplayId = screen == null ? null : screen.id;
        activeDisplayName = screen == null ? "" : screen.label(this);

        boolean busy = Boolean.TRUE.equals(work.busy.getValue());
        if (activeDisplayId == null) {
            page.text(getString(R.string.color_lut_unknown_display));
            restoreFocus(content, busy);
            SubPageFocus.apply(this, content);
            return;
        }
        ColorLutStore.DisplayEntry entry = ColorLutStore.get(this, activeDisplayId);

        page.text(getString(R.string.color_lut_display_header, activeDisplayName) + "\n" + getString(R.string.color_lut_explanation));
        if (entry != null && entry.isFallback) {
            page.text(getString(R.string.color_lut_inherited_note));
        }

        addSlotSection(page, ColorLutStore.Kind.SDR, R.string.color_lut_sdr_title,
                entry, busy);
        addSlotSection(page, ColorLutStore.Kind.HDR, R.string.color_lut_hdr_title,
                entry, busy);

        String message = busy ? getString(R.string.color_lut_working) : work.message.getValue();
        if (message != null && !message.isEmpty()) {
            page.text(message).setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        }

        restoreFocus(content, busy);
        SubPageFocus.apply(this, content);
    }

    private void addSlotSection(RowPage page, ColorLutStore.Kind kind, int headingRes,
                                ColorLutStore.DisplayEntry entry, boolean busy) {
        RowGroup group = page.group(getText(headingRes));
        ColorLutStore.Slot slot = entry == null ? null : entry.slot(kind);
        String targetKey = entry != null ? entry.matchedKey : activeDisplayId;
        boolean exactMatch = entry != null && !entry.isFallback;

        if (slot == null) {
            page.row(group, getText(R.string.color_lut_not_assigned), null, null);
        } else {
            boolean filePresent = ColorLutStore.assetExists(this, slot);
            int state = !filePresent ? R.string.color_lut_status_missing
                    : slot.enabled ? R.string.color_lut_status_enabled : R.string.color_lut_status_disabled;
            View enable = page.toggle(group, getText(R.string.color_lut_enable_toggle),
                    getString(R.string.color_lut_slot_detail, slot.label, slot.gridSummary(), getString(state)), slot.enabled, isChecked -> {
                        Context app = getApplicationContext();
                        work.run(activeDisplayId + ":" + kind.wire, () -> {
                            boolean saved = ColorLutStore.setEnabled(app, targetKey, kind, isChecked);
                            return saved ? null : app.getString(R.string.color_lut_save_failed);
                        });
                    });
            enable.setTag(R.id.focus_key, "toggle:" + kind.wire);
            RowPage.enable(enable, !busy && filePresent);
        }

        WrapRow buttons = page.buttons();
        GlassButton importButton = page.button(buttons, R.string.color_lut_import, false, () -> launchPicker(kind));
        importButton.setEnabled(!busy);
        importButton.setTag(R.id.focus_key, "import:" + kind.wire);
        // Only this screen's own table can be removed, not the one it takes from the built-in display.
        if (slot != null && exactMatch) {
            GlassButton removeButton = page.button(buttons, R.string.color_lut_remove, false, () -> {
                Context app = getApplicationContext();
                String id = activeDisplayId;
                work.run(id + ":" + kind.wire, () -> {
                    boolean removed = ColorLutStore.removeSlot(app, id, kind);
                    return app.getString(removed ? R.string.color_lut_removed : R.string.color_lut_save_failed);
                });
            });
            removeButton.setDanger();
            removeButton.setEnabled(!busy);
            removeButton.setTag(R.id.focus_key, "remove:" + kind.wire);
        }
    }

    private void launchPicker(ColorLutStore.Kind kind) {
        if (activeDisplayId == null || activeDisplayId.isEmpty()) return;
        int requestCode = kind == ColorLutStore.Kind.HDR ? IMPORT_HDR : IMPORT_SDR;
        // Persist initiating display identity, slot kind, and picker revision across activity
        // recreation or fold changes while the system document picker is open.
        pendingDisplayId = activeDisplayId;
        pendingDisplayName = activeDisplayName;
        pendingKindWire = kind.wire;
        pendingPickerSeq = work.nextPickerRevision();
        try {
            // Android does not define a standard MIME type for Adobe .cube files.
            startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("*/*"), requestCode);
        } catch (ActivityNotFoundException e) {
            clearPendingPicker();
            Toast.makeText(this, R.string.color_lut_no_picker, Toast.LENGTH_LONG).show();
        }
    }

    private void clearPendingPicker() {
        pendingDisplayId = null;
        pendingDisplayName = null;
        pendingKindWire = null;
        pendingPickerSeq = 0L;
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != IMPORT_SDR && requestCode != IMPORT_HDR) {
            return;
        }
        String targetDisplayId = pendingDisplayId;
        String targetDisplayName = pendingDisplayName;
        String targetKindWire = pendingKindWire;
        long pickerSeq = pendingPickerSeq;
        clearPendingPicker();
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            return;
        }
        ColorLutStore.Kind kind = requestCode == IMPORT_HDR ? ColorLutStore.Kind.HDR : ColorLutStore.Kind.SDR;
        if (targetDisplayId == null || targetDisplayId.isEmpty()
                || !kind.wire.equals(targetKindWire)
                || !work.isCurrentPickerRevision(pickerSeq)) {
            // Initiating picker target was lost or superseded; abort rather than writing to another display.
            return;
        }
        Uri uri = data.getData();
        Context app = getApplicationContext();
        String displayName = targetDisplayName == null ? "" : targetDisplayName;
        work.run(targetDisplayId + ":" + kind.wire, () -> {
            String fileName = queryDisplayName(app, uri);
            try (InputStream in = app.getContentResolver().openInputStream(uri)) {
                if (in == null) throw new IOException("Cannot open selected .cube file");
                ColorLutStore.ImportResult res = ColorLutStore.importCube(
                        app, targetDisplayId, displayName, kind, in, fileName);
                if (!res.isOk()) {
                    return app.getString(R.string.color_lut_import_failed, res.error);
                }
                return app.getString(R.string.color_lut_imported, res.slot.label, res.slot.gridSummary());
            }
        });
    }

    private static String queryDisplayName(Context context, Uri uri) {
        try (Cursor cursor = context.getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME},
                null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                int idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (idx >= 0) return cursor.getString(idx);
            }
        } catch (RuntimeException ignored) {
            // Fallback to URI last path segment or parsed .cube TITLE.
        }
        return uri.getLastPathSegment();
    }

    private void restoreFocus(LinearLayout content, boolean busy) {
        if (focusKey == null) return;
        View target = findByFocusKey(content, focusKey);
        if (target != null && target.isEnabled() && target.requestFocus()) {
            focusKey = null;
        } else if (!busy) {
            focusKey = null;
        }
    }

    private static View findByFocusKey(View view, String key) {
        if (key.equals(view.getTag(R.id.focus_key))) return view;
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) {
                View found = findByFocusKey(group.getChildAt(i), key);
                if (found != null) return found;
            }
        }
        return null;
    }

    public static final class LutWork extends AndroidViewModel {
        final MutableLiveData<Boolean> busy = new MutableLiveData<>(false);
        final MutableLiveData<String> message = new MutableLiveData<>();
        private final ExecutorService executor = Executors.newSingleThreadExecutor();
        private final AtomicInteger pending = new AtomicInteger();
        private final AtomicLong seq = new AtomicLong();
        private final AtomicLong pickerSeq = new AtomicLong();
        private final ConcurrentHashMap<String, Long> tagSeq = new ConcurrentHashMap<>();

        public LutWork(Application application) {
            super(application);
        }

        long nextPickerRevision() {
            return pickerSeq.incrementAndGet();
        }

        void restorePickerRevision(long restored) {
            if (restored > 0L) {
                pickerSeq.accumulateAndGet(restored, Math::max);
            }
        }

        boolean isCurrentPickerRevision(long rev) {
            return rev > 0L && pickerSeq.get() == rev;
        }

        void run(String tag, Callable<String> operation) {
            final long ticket = seq.incrementAndGet();
            final String key = tag == null ? "" : tag;
            tagSeq.put(key, ticket);
            pending.incrementAndGet();
            busy.setValue(true);
            executor.execute(() -> {
                try {
                    // Discard superseded queued work for the same (display, slot) before committing.
                    Long latestForTag = tagSeq.get(key);
                    if (latestForTag == null || latestForTag != ticket) {
                        return;
                    }
                    String result = operation.call();
                    if (seq.get() == ticket) {
                        message.postValue(result);
                    }
                } catch (Exception e) {
                    if (seq.get() == ticket) {
                        message.postValue(getApplication().getString(R.string.color_lut_import_failed, e.getMessage()));
                    }
                } finally {
                    if (pending.decrementAndGet() == 0) {
                        busy.postValue(false);
                    }
                }
            });
        }

        @Override
        protected void onCleared() {
            executor.shutdown();
        }
    }
}
