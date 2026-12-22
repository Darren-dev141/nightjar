package com.limelight.ui;

import android.view.Choreographer;
import android.view.View;
import android.widget.AbsListView;
import android.widget.AdapterView;
import android.widget.TextView;

import com.limelight.AppView;
import com.limelight.grid.AppGridAdapter;

/**
 * What a PC's games show about the one that has the selection: its title and what the keys do on it over the grid. In
 * touch mode nothing has the selection, and the first game (a running one is pinned there) stands in. The selection
 * moves in {@code onKeyDown}; this follows it a moment later, and only once per frame, so a held key costs nothing.
 */
public final class LibraryAmbience implements Choreographer.FrameCallback {
    private final TextView title;
    private final TextView status;
    private AppGridAdapter adapter;
    private AbsListView grid;

    private AppView.AppObject pending;
    private boolean queued;
    private boolean cleared;
    private java.util.function.Function<AppView.AppObject, CharSequence> line;

    /** Either part may be missing, as on a phone. */
    public LibraryAmbience(TextView title, TextView status) {
        this.title = title;
        this.status = status;
    }

    /** What the second line says about a game; without one it stays empty. */
    public void setLine(java.util.function.Function<AppView.AppObject, CharSequence> line) {
        this.line = line;
    }

    /** Follows the grid's selection. */
    public void bind(AbsListView grid, AppGridAdapter adapter) {
        this.grid = grid;
        this.adapter = adapter;
        grid.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
            @Override public void onItemSelected(AdapterView<?> parent, View view, int position, long id) {
                Object item = position >= 0 && position < parent.getCount() ? parent.getItemAtPosition(position) : null;
                if (item instanceof AppView.AppObject) select((AppView.AppObject) item);
            }

            @Override public void onNothingSelected(AdapterView<?> parent) { }
        });
        // The grid's first selection is made when the adapter is set and is never reported, so the line would stay
        // empty until the first key: show the game that already has the selection.
        refresh();
    }

    private AppView.AppObject selected() {
        if (grid == null) return null;
        Object item = grid.getSelectedItem();
        return item instanceof AppView.AppObject ? (AppView.AppObject) item : null;
    }

    /** The game this page is about: the selection, or the first game while a finger leaves nothing selected. */
    private AppView.AppObject shown() {
        AppView.AppObject app = selected();
        if (app == null && adapter != null && adapter.getCount() > 0) app = (AppView.AppObject) adapter.getItem(0);
        return app;
    }

    /** The selected game's chips can change under it (it starts or stops running, is hidden); say so on the line. */
    public void refresh() {
        AppView.AppObject app = shown();
        if (app != null) select(app);
    }

    private void queueLine() {
        if (!queued && (title != null || status != null)) {
            queued = true;
            Choreographer.getInstance().postFrameCallback(this);
        }
    }

    private void select(AppView.AppObject app) {
        pending = app;
        cleared = false;
        queueLine();
    }

    /** The grid has no games to select (a search with no match, a host with none). */
    public void clear() {
        pending = null;
        cleared = true;
        if (title != null) title.setText("");
        if (status != null) status.setText("");
    }

    @Override
    public void doFrame(long frameTimeNanos) {
        queued = false;
        AppView.AppObject app = pending;
        if (app == null || cleared) return;
        // The same game told twice (the grid repeats its selection after a layout) costs no text layout.
        if (title != null && !app.app.getAppName().contentEquals(title.getText())) title.setText(app.app.getAppName());
        if (status != null && line != null) {
            CharSequence said = line.apply(app);
            status.setText(said);
            // A phone's line floats over the foot, and is not there at all for a finger.
            if (title == null) status.setVisibility(said.length() == 0 ? View.GONE : View.VISIBLE);
        }
    }
}
