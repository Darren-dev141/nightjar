package com.limelight.files;

import android.content.Context;
import android.text.format.DateUtils;
import android.text.format.Formatter;
import android.view.View;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.ScrollView;
import android.widget.TextView;

import com.google.android.material.progressindicator.LinearProgressIndicator;
import com.limelight.R;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.HostCapabilities;
import com.limelight.nvstream.http.PairingManager;
import com.limelight.preferences.RowPage;
import com.limelight.ui.WrapRow;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.function.BiConsumer;
import java.util.function.Consumer;
import java.util.function.LongConsumer;

/**
 * View construction and focus-preserving list rendering (PC picker, active/finished transfers and remote folder
 * entries) for {@link FileTransferActivity}. Rebuilds button groups only when their keys change so D-pad focus
 * and in-progress clicks are not dropped during polling or transfer progress updates.
 */
final class FileTransferViews {
    private final Context context;
    private RowPage page;

    TextView status;
    LinearLayout pcs;
    Button send;
    Button refresh;
    TextView transfersHeading;
    LinearLayout transfers;
    Button clearFinished;
    TextView filesHeading;
    TextView folder;
    LinearLayout files;

    /**
     * What {@link #pcs}, {@link #transfers} and {@link #files} show, one key per button set: every PC is polled
     * every 1.5 s, a transfer reports its progress many times a second and the folder is read after every upload.
     * Buttons made again on each of those lost a press before it was let go (a remote's OK button, a tap) and the
     * D-pad focus with it (issue 56).
     */
    private final List<String> shownPcs = new ArrayList<>();
    private final List<String> shownRows = new ArrayList<>();
    private final List<String> shownFiles = new ArrayList<>();

    FileTransferViews(Context context) {
        this.context = context;
    }

    View buildPage(Runnable onSend, Runnable onRefresh, Runnable onClearFinished) {
        ScrollView scroll = new ScrollView(context);
        scroll.setFillViewport(true);
        LinearLayout column = new LinearLayout(context);
        column.setOrientation(LinearLayout.VERTICAL);
        int gutter = context.getResources().getDimensionPixelSize(R.dimen.screen_gutter);
        column.setPadding(gutter, context.getResources().getDimensionPixelSize(R.dimen.space_s), gutter,
                context.getResources().getDimensionPixelSize(R.dimen.space_xl));
        scroll.addView(column);
        page = new RowPage(column);

        status = page.text("");
        status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        pcs = page.group(null);
        pcs.setVisibility(View.GONE);

        WrapRow actions = page.buttons();
        send = page.button(actions, R.string.files_send, true, onSend);
        refresh = page.button(actions, R.string.files_refresh, false, onRefresh);

        transfersHeading = page.heading(context.getText(R.string.files_transfers));
        transfers = page.surface();
        transfers.setVisibility(View.GONE);
        clearFinished = page.button(page.buttons(), R.string.files_clear_finished, false, onClearFinished);

        filesHeading = page.heading(context.getText(R.string.files_on_pc));
        files = page.surface();
        folder = page.text("");
        return scroll;
    }

    /** A surface without rows is not there. */
    private static void showIfFilled(LinearLayout group) {
        group.setVisibility(group.getChildCount() > 0 ? View.VISIBLE : View.GONE);
    }

    void clearPcs() {
        pcs.removeAllViews();
        showIfFilled(pcs);
        shownPcs.clear();
    }

    /**
     * The PCs a share can go to; false when there is none. The buttons are made again only when the PCs or their
     * names change, and the PC that had the focus keeps it.
     */
    boolean showPcs(Map<String, ComputerDetails> computers, BiConsumer<String, ComputerDetails> onPick) {
        List<ComputerDetails> online = new ArrayList<>();
        List<String> keys = new ArrayList<>();
        for (ComputerDetails details : computers.values()) {
            if (details.state != ComputerDetails.State.ONLINE || details.pairState != PairingManager.PairState.PAIRED
                    || !details.caps.has(HostCapabilities.Feature.NATIVE_API)) {
                continue;
            }
            online.add(details);
            keys.add(details.uuid + "\n" + details.displayName());
        }
        if (keys.equals(shownPcs)) return !keys.isEmpty();
        FileTransferActivity.Focus focused = focusIn(pcs);
        boolean appeared = shownPcs.isEmpty();
        pcs.removeAllViews();
        shownPcs.clear();
        shownPcs.addAll(keys);
        for (ComputerDetails details : online) {
            // By name: the label used to be the string resource 0, which crashed every share.
            page.action(pcs, details.displayName(), null, page.open(pcs), () -> onPick.accept(details.uuid, details))
                    .setTag("pc:" + details.uuid);
        }
        showIfFilled(pcs);
        // A PC that went away hands the focus to its neighbour. When the list first shows, the first PC takes
        // the focus: it was on the Up button, and a remote's first OK closed the screen.
        restoreFocus(pcs, focused, null);
        if (focused == null && appeared && pcs.getChildCount() > 0) takesFocus(pcs.getChildAt(0));
        return !keys.isEmpty();
    }

    /**
     * The transfers and the downloads left behind. While the same transfers keep the same buttons, a change only
     * updates their texts and progress bars; otherwise the rows are made again, and the focus stays on its button,
     * or goes to the same row's other button or a neighbouring row's (see {@link #restoreFocus}).
     */
    void showTransfers(FileTransferActivity.TransferWork work, List<FileRow> rows,
                       LongConsumer onCancel, Consumer<FileRow> onRetry) {
        work.seen(rows);
        List<String> keys = new ArrayList<>();
        boolean finished = false;
        for (FileRow row : rows) {
            keys.add(rowKey(row));
            finished |= row.isFinished();
        }
        for (String name : work.leftovers) keys.add("left\n" + name);
        boolean shown = !rows.isEmpty() || !work.leftovers.isEmpty();
        transfersHeading.setVisibility(shown ? View.VISIBLE : View.GONE);
        clearFinished.setVisibility(finished || !work.leftovers.isEmpty() ? View.VISIBLE : View.GONE);
        if (keys.equals(shownRows)) {
            for (int i = 0; i < rows.size(); i++) updateRow((RowViews) transfers.getChildAt(i).getTag(), rows.get(i));
        } else {
            FileTransferActivity.Focus focused = focusIn(transfers);
            transfers.removeAllViews();
            shownRows.clear();
            shownRows.addAll(keys);
            for (FileRow row : rows) transfers.addView(transferRow(row, onCancel, onRetry));
            for (String name : work.leftovers) {
                page.row(transfers, context.getString(R.string.files_partial_left, name), null, null);
            }
            showIfFilled(transfers);
            restoreFocus(transfers, focused, clearFinished.getVisibility() == View.VISIBLE ? clearFinished : send,
                    otherButton(focused));
        }
    }

    /**
     * The PC's folder. It is read again after every upload and on Check again; its rows are made again only when
     * its files change, and the focus stays on the Download it was on or goes to a neighbouring one.
     */
    void showFiles(RemoteFiles list, FileProblems.Access downloadAccess, Consumer<RemoteFiles.Entry> onDownload) {
        List<String> keys = new ArrayList<>();
        if (list != null && list.problem != null) {
            folder.setText(FileProblems.text(list.problem));
        } else if (list != null) {
            folder.setText(context.getString(R.string.files_folder, list.folder,
                    Formatter.formatShortFileSize(context, list.freeBytes)));
            if (downloadAccess == FileProblems.Access.READY) {
                if (list.files.isEmpty()) keys.add("empty");
                for (RemoteFiles.Entry entry : list.files) {
                    keys.add(entry.name + "\n" + entry.size + "\n" + entry.modifiedUnixMs);
                }
            }
        }
        if (keys.equals(shownFiles)) return;
        FileTransferActivity.Focus focused = focusIn(files);
        files.removeAllViews();
        shownFiles.clear();
        shownFiles.addAll(keys);
        if (keys.isEmpty() || list.files.isEmpty()) {
            if (!keys.isEmpty()) page.row(files, context.getText(R.string.files_empty), null, null);
            showIfFilled(files);
            restoreFocus(files, focused, refresh);
            return;
        }
        for (RemoteFiles.Entry entry : list.files) {
            LinearLayout actions = new LinearLayout(context);
            page.button(actions, R.string.files_download, false, () -> onDownload.accept(entry)).setTag("download:" + entry.name);
            page.row(files, entry.name, context.getString(R.string.files_entry, Formatter.formatShortFileSize(context, entry.size),
                    DateUtils.formatDateTime(context, entry.modifiedUnixMs,
                            DateUtils.FORMAT_SHOW_DATE | DateUtils.FORMAT_SHOW_TIME)), actions);
        }
        showIfFilled(files);
        restoreFocus(files, focused, refresh);
    }

    /** What decides a transfer row's views: the transfer, whether it has a progress bar, and its buttons. */
    static String rowKey(FileRow row) {
        return row.id + "\n" + (row.state == FileRow.State.RUNNING) + "\n" + (!row.isFinished() && !row.cancelling)
                + "\n" + row.canRetry;
    }

    /** The other button of a focused transfer button's row: Try again for Cancel and the other way round. */
    static Object otherButton(FileTransferActivity.Focus focus) {
        if (focus == null || !(focus.tag instanceof String)) return null;
        String tag = (String) focus.tag;
        if (tag.startsWith("cancel:")) return "retry:" + tag.substring("cancel:".length());
        if (tag.startsWith("retry:")) return "cancel:" + tag.substring("retry:".length());
        return null;
    }

    static boolean takesFocus(View view) {
        return view.getVisibility() == View.VISIBLE && view.requestFocus();
    }

    /** The state line of a transfer. */
    static String describe(Context context, FileRow row) {
        switch (row.state) {
            case QUEUED:
                return context.getString(R.string.files_queued);
            case RUNNING:
                if (row.cancelling) return context.getString(R.string.files_cancelling);
                if (row.percent() < 0) {
                    return context.getString(R.string.files_receiving_unknown, Formatter.formatShortFileSize(context, row.done));
                }
                return context.getString(row.upload ? R.string.files_sending : R.string.files_receiving, row.percent(),
                        Formatter.formatShortFileSize(context, row.done), Formatter.formatShortFileSize(context, row.total));
            case DONE:
                if (!row.upload) return context.getString(R.string.files_saved);
                return row.savedName != null && !row.savedName.equals(row.name) ?
                        context.getString(R.string.files_sent_as, row.savedName) : context.getString(R.string.files_sent);
            case CANCELLED:
                return context.getString(R.string.files_cancelled);
            case FAILED:
            default:
                return context.getString(FileProblems.text(row.problem));
        }
    }

    /** The focus in {@code group}, or null when it is elsewhere. */
    private static FileTransferActivity.Focus focusIn(LinearLayout group) {
        View focused = group.findFocus();
        if (focused == null) return null;
        View row = focused;
        while (row.getParent() != group) row = (View) row.getParent();
        return new FileTransferActivity.Focus(focused.getTag(), group.indexOfChild(row));
    }

    /**
     * Gives the focus back after {@code group} was made again: to the view with the same tag, else to one of
     * {@code others}, else to the row now at the old index or the nearest one after or before it that takes the
     * focus, else to {@code last}. Without a place it falls to the toolbar's Up button, and the next OK of a
     * remote closes the screen and cancels the transfers.
     */
    private static void restoreFocus(LinearLayout group, FileTransferActivity.Focus focus, View last, Object... others) {
        if (focus == null) return;
        if (focus.tag != null && focusTagged(group, focus.tag)) return;
        for (Object other : others) {
            if (other != null && focusTagged(group, other)) return;
        }
        int count = group.getChildCount();
        for (int step = 0; step < count; step++) {
            int after = focus.index + step;
            int before = focus.index - step - 1;
            if (after < count && takesFocus(group.getChildAt(after))) return;
            if (before >= 0 && before < count && takesFocus(group.getChildAt(before))) return;
        }
        if (last != null && last.isShown()) last.requestFocus();
    }

    private static boolean focusTagged(LinearLayout group, Object tag) {
        View view = group.findViewWithTag(tag);
        return view != null && takesFocus(view);
    }

    /** A transfer row's views that change while it runs. */
    private static final class RowViews {
        TextView title;
        TextView detail;
        ProgressBar bar;
    }

    private String rowTitle(FileRow row) {
        return row.upload && !row.name.equals(row.localName) ?
                context.getString(R.string.files_upload_name, row.localName, row.name) : row.upload ? row.name : row.localName;
    }

    private void updateRow(RowViews views, FileRow row) {
        views.title.setText(rowTitle(row));
        views.detail.setText(describe(context, row));
        if (views.bar != null) {
            int percent = row.percent();
            views.bar.setIndeterminate(percent < 0);
            if (percent >= 0) views.bar.setProgress(percent);
        }
    }

    private View transferRow(FileRow row, LongConsumer onCancel, Consumer<FileRow> onRetry) {
        LinearLayout actions = new LinearLayout(context);
        if (!row.isFinished() && !row.cancelling) {
            page.button(actions, android.R.string.cancel, false, () -> onCancel.accept(row.id)).setTag("cancel:" + row.id);
        }
        if (row.canRetry) {
            page.button(actions, R.string.files_retry, false, () -> onRetry.accept(row)).setTag("retry:" + row.id);
        }
        LinearLayout item = new LinearLayout(context);
        item.setOrientation(LinearLayout.VERTICAL);
        item.setClipChildren(false);
        // The line under the name is there from the start: it says how far the transfer is.
        View line = page.row(item, rowTitle(row), describe(context, row), actions.getChildCount() == 0 ? null : actions);
        RowViews views = new RowViews();
        item.setTag(views);
        views.title = line.findViewById(android.R.id.title);
        views.detail = line.findViewById(android.R.id.summary);
        if (row.state == FileRow.State.RUNNING) {
            views.bar = new LinearProgressIndicator(context);
            views.bar.setMax(100);
            LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
            int inset = context.getResources().getDimensionPixelSize(R.dimen.settings_row_inset);
            params.setMargins(inset, 0, inset, context.getResources().getDimensionPixelSize(R.dimen.space_m));
            item.addView(views.bar, params);
        }
        updateRow(views, row);
        return item;
    }
}
