package com.limelight;

import android.content.res.Configuration;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.AbsListView;
import android.widget.LinearLayout;
import android.widget.TextView;

import com.limelight.computers.HostMenu;
import com.limelight.console.HomeHints;
import com.limelight.grid.PcGridAdapter;
import com.limelight.preferences.PreferenceConfiguration;
import com.limelight.ui.AdaptiveGridView;
import com.limelight.ui.GlassForm;
import com.limelight.ui.InputSource;
import com.limelight.ui.PageMetrics;
import com.limelight.ui.ShellFocus;
import com.limelight.ui.ShellFrame;

/**
 * The PCs page in the frame: where its head and list stand, the footer under the list, the keys' line, the switch to first run with
 * its scan pulse, and the focus after a stream or another screen, for {@link PcView}.
 */
final class PcViewChrome {
    private final PcView view;

    /** The scan pulse is this large where there is room, and is left out where less than its smallest is free. */
    private static final int PULSE_MOST_DP = 232;
    private static final int PULSE_LEAST_DP = 96;

    /** How long "searching" stands before the words say what to check instead. */
    private static final long STILL_LOOKING_MS = 8000;

    /** From the frame's bar to the head, from the head to the list, and the keys' line at the foot. */
    private static final int OVER_HEAD_DP = 8, UNDER_HEAD_DP = 12, HINTS_BOTTOM_DP = 18, HINTS_ROOM_DP = 48;

    private View noPcFoundLayout;
    private android.widget.TextView discoveryMessage;
    private android.widget.TextView discoveryHint;
    /** PCs are being looked for: the poller runs. */
    private boolean discovering;
    private final android.os.Handler handler = new android.os.Handler(android.os.Looper.getMainLooper());
    private final Runnable stillLooking;
    private com.limelight.ui.ScanPulseView pulse;
    private AbsListView pcList;
    private boolean listWasEmpty = true;
    /** Resumed and not yet back in the window's focus: the first focus after a stream or another screen. */
    private boolean resumedFocusPending;
    // What the keys do on the selected PC shows once a key or button was the last input, not a touch; a TV has only keys.
    private boolean keysAreLastInput;
    private InputSource hintSource;
    private int hintVendor;
    /** Set with the page's views: the activity makes this object before it has a window to ask. */
    private GlassForm form;
    /** What the list keeps free under its last row. */
    private int listFoot;
    private final androidx.activity.OnBackPressedCallback unmarkBack =
            new androidx.activity.OnBackPressedCallback(false) {
                @Override
                public void handleOnBackPressed() {
                    if (pcList instanceof com.limelight.ui.AdaptiveGridView) {
                        ((com.limelight.ui.AdaptiveGridView) pcList).clearMarkedAction();
                    }
                    setEnabled(false);
                }
            };

    PcViewChrome(PcView view) {
        this.view = view;
        // Assigned here, after view: a field initializer runs before the constructor sets the blank final view.
        stillLooking = () -> {
            if (discovering && discoveryMessage != null
                    && (view.pcGridAdapter == null || view.pcGridAdapter.getCount() == 0)) {
                discoveryMessage.setText(R.string.guide_title);
                discoveryHint.setText(R.string.discovery_still_looking);
            }
        };
    }

    void bindViews() {
        discoveryMessage = view.findViewById(R.id.discovery_message);
        discoveryHint = view.findViewById(R.id.discovery_hint);
        noPcFoundLayout = view.findViewById(R.id.no_pc_found_layout);
        pulse = view.findViewById(R.id.first_run_pulse);
        noPcFoundLayout.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> fitPulse());
        // Translated recovery text can wrap differently without resizing the window.
        View.OnLayoutChangeListener wrapped = (v, l, t, r, b, ol, ot, or, ob) -> {
            if (b - t != ob - ot) fitPulse();
        };
        discoveryMessage.addOnLayoutChangeListener(wrapped);
        discoveryHint.addOnLayoutChangeListener(wrapped);
        setDiscovering(discovering);
    }

    /** Discovery started or stopped. */
    void setDiscovering(boolean discovering) {
        this.discovering = discovering;
        showScan();
        // Bounded settle: "searching" only stands for a while, then the words guide instead.
        handler.removeCallbacks(stillLooking);
        if (discoveryMessage != null) {
            discoveryMessage.setText(discovering ? R.string.searching_pc : R.string.guide_title);
            discoveryHint.setText(R.string.discovery_start);
            view.findViewById(R.id.pc_list_spinner).setVisibility(discovering && !com.limelight.ui.Motion.reduced(view)
                    ? View.VISIBLE : View.GONE);
        }
        if (discovering && (view.pcGridAdapter == null || view.pcGridAdapter.getCount() == 0)) {
            handler.postDelayed(stillLooking, STILL_LOOKING_MS);
        }
    }

    /** The pulse runs while PCs are looked for and none is listed; the view itself rests while it is not on screen. */
    private void showScan() {
        if (pulse != null) pulse.setScanning(discovering && view.pcGridAdapter != null && view.pcGridAdapter.getCount() == 0);
    }

    /**
     * Gives the pulse the room first run's words and actions leave in the window, up to its size. Their column wraps its
     * content inside a scroller, so it cannot hand out that room itself; a window too short for the pulse goes without.
     */
    private void fitPulse() {
        android.view.ViewGroup column = view.findViewById(R.id.first_run);
        if (pulse == null || column == null || noPcFoundLayout.getHeight() == 0) return;
        float density = view.getResources().getDisplayMetrics().density;
        android.view.ViewGroup.MarginLayoutParams at = (android.view.ViewGroup.MarginLayoutParams) pulse.getLayoutParams();
        int others = column.getPaddingTop() + column.getPaddingBottom() + at.topMargin + at.bottomMargin;
        for (int i = 0; i < column.getChildCount(); i++) {
            View child = column.getChildAt(i);
            if (child == pulse || child.getVisibility() == View.GONE) continue;
            android.view.ViewGroup.MarginLayoutParams margins = (android.view.ViewGroup.MarginLayoutParams) child.getLayoutParams();
            others += child.getMeasuredHeight() + margins.topMargin + margins.bottomMargin;
        }
        int side = com.limelight.ui.ScanPulseView.side(column.getWidth() - column.getPaddingLeft() - column.getPaddingRight(),
                noPcFoundLayout.getHeight() - noPcFoundLayout.getPaddingTop() - noPcFoundLayout.getPaddingBottom() - others,
                Math.round(PULSE_MOST_DP * density), Math.round(PULSE_LEAST_DP * density));
        int visibility = side == 0 ? View.GONE : View.VISIBLE;
        if (at.width == side && at.height == side && pulse.getVisibility() == visibility) return;
        // Not from inside this layout pass, whose views would not be measured again.
        pulse.post(() -> {
            at.width = side;
            at.height = side;
            pulse.setLayoutParams(at);
            pulse.setVisibility(visibility);
        });
    }

    void onResume() {
        resumedFocusPending = true;
    }

    void onDestroy() {
        handler.removeCallbacks(stillLooking);
    }

    /** The page's parts in the frame: its head under the bar, the list under the head, the keys' line at the foot. */
    void setUpGlass() {
        form = GlassForm.of(view);
        ShellFrame frame = view.findViewById(R.id.glass_host);
        TextView addLabel = view.findViewById(R.id.pc_add_label);
        int screenWidth = view.getResources().getDisplayMetrics().widthPixels;
        if (addLabel.getPaint().measureText(addLabel.getText().toString()) > screenWidth * .32f) {
            addLabel.setText(null);
            addLabel.setCompoundDrawablePadding(0);
        }
        ((LinearLayout.LayoutParams) view.findViewById(R.id.manuallyAddPc).getLayoutParams())
                .setMarginStart(view.getResources().getDimensionPixelSize(R.dimen.space_s));
        if (form == GlassForm.TELEVISION) {
            setUpTvPage();
        } else {
            View hint = view.findViewById(R.id.pc_options_hint);
            ((ViewGroup) hint.getParent()).removeView(hint);
            ((ViewGroup) view.findViewById(R.id.pc_content)).addView(hint, new android.widget.FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT,
                    Gravity.BOTTOM | (form == GlassForm.PHONE ? Gravity.CENTER_HORIZONTAL : Gravity.START)));
        }
        hintSource = InputSource.last() != null ? InputSource.last() : com.limelight.ui.StreamMenuHint.hasGamepad() ? InputSource.PAD : InputSource.REMOTE;
        keysAreLastInput = form == GlassForm.TELEVISION;
        // Last: the frame reports the safe area at once, and that needs everything in its place.
        frame.setSafeAreaListener(this::layOutInFrame);
    }

    /** A TV's grid gets what the head and the keys' line leave. */
    private void setUpTvPage() {
        LinearLayout page = view.findViewById(R.id.pc_chrome);
        page.getLayoutParams().height = ViewGroup.LayoutParams.MATCH_PARENT;
        View list = view.findViewById(R.id.pc_list_frame);
        ((ViewGroup) list.getParent()).removeView(list);
        LinearLayout.LayoutParams grid = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f);
        int reach = view.getResources().getDimensionPixelSize(R.dimen.tile_glow);
        grid.leftMargin = grid.rightMargin = -reach;
        page.addView(list, page.indexOfChild(view.findViewById(R.id.pc_options_hint)), grid);
    }

    /** The content's place, inside what the frame's bars and the window leave. */
    private void layOutInFrame(int left, int top, int right, int bottom) {
        android.content.res.Resources res = view.getResources();
        PageMetrics metrics = PageMetrics.of(view);
        int start = left + metrics.marginPx(), end = right + metrics.marginPx();
        int headTop = top + metrics.px(OVER_HEAD_DP);
        view.findViewById(R.id.first_run).setPadding(0, 0, 0, res.getDimensionPixelSize(R.dimen.space_l));
        if (form == GlassForm.TELEVISION) {
            view.findViewById(R.id.pc_chrome).setPadding(start, headTop, end, bottom + metrics.px(HINTS_BOTTOM_DP));
            return;
        }
        view.findViewById(R.id.pc_top_row).setPadding(start, headTop, end, 0);
        View list = view.findViewById(R.id.pc_list_frame);
        android.widget.FrameLayout.LayoutParams params = (android.widget.FrameLayout.LayoutParams) list.getLayoutParams();
        params.topMargin = headTop + res.getDimensionPixelSize(R.dimen.glass_capsule) + metrics.px(UNDER_HEAD_DP);
        // The list ends above the bars; nothing of it stands behind them.
        params.bottomMargin = bottom;
        android.widget.FrameLayout.LayoutParams hint = (android.widget.FrameLayout.LayoutParams)
                view.findViewById(R.id.pc_options_hint).getLayoutParams();
        if (form == GlassForm.PHONE) {
            // The grid has the page's margin itself.
            params.leftMargin = left;
            params.rightMargin = right;
            listFoot = res.getDimensionPixelSize(R.dimen.space_l);
            hint.bottomMargin = bottom + res.getDimensionPixelSize(R.dimen.space_m);
        } else {
            // A card keeps room for its glow around it: the card itself stands on the page's margin.
            int glow = res.getDimensionPixelSize(R.dimen.tile_glow);
            params.leftMargin = start - glow;
            params.rightMargin = end - glow;
            ((com.limelight.ui.ContentFrame) list).setMaxContentWidth(Integer.MAX_VALUE);
            listFoot = metrics.px(HINTS_ROOM_DP);
            hint.leftMargin = start;
            hint.bottomMargin = bottom + metrics.px(HINTS_BOTTOM_DP);
        }
        list.setLayoutParams(params);
        applyListFoot();
    }

    void applyListFoot() {
        if (pcList != null && listFoot != pcList.getPaddingBottom()) {
            pcList.setPadding(pcList.getPaddingLeft(), pcList.getPaddingTop(), pcList.getPaddingRight(), listFoot);
        }
    }

    /** What the keys do on the selected PC. */
    void showSelection() {
        if (pcList == null) return;
        Object item = pcList.getSelectedItem();
        PcView.ComputerObject computer = item instanceof PcView.ComputerObject ? (PcView.ComputerObject) item : null;
        TextView hint = view.findViewById(R.id.pc_options_hint);
        if (hintSource == null) return;
        boolean options = form == GlassForm.TELEVISION && pcList instanceof AdaptiveGridView
                && ((AdaptiveGridView) pcList).isActionMarked();
        String more = view.getString(R.string.console_hint_options);
        CharSequence line = computer == null ? null : HomeHints.line(view, hintSource, hintVendor,
                options ? more : goWord(computer), options ? null : more);
        setSelectionText(hint, line != null ? line : "");
    }

    private static void setSelectionText(TextView label, CharSequence text) {
        if (TextUtils.equals(text, label.getText())) return;
        label.setText(text);
        // A selection may arrive during grid layout, after the title and key caps were measured.
        if (label.isInLayout()) label.post(label::requestLayout);
    }

    /** What OK does on this PC, which is what a tap does: the word must not promise anything else. */
    private CharSequence goWord(PcView.ComputerObject computer) {
        PcGridAdapter.RowState state = computer.rowState();
        boolean quickResume = false;
        try {
            quickResume = android.preference.PreferenceManager.getDefaultSharedPreferences(view)
                    .getBoolean("checkbox_quick_resume", false);
        } catch (ClassCastException ignored) {
        }
        if (LaunchPolicy.resumesOnPcTap(quickResume, state == PcGridAdapter.RowState.RUNNING)) {
            return view.getString(R.string.applist_menu_resume);
        }
        if (state == PcGridAdapter.RowState.RUNNING) return view.getString(R.string.console_hint_open);
        int word = PcGridAdapter.actionWord(view, computer);
        return word == 0 ? null : view.getString(word);
    }

    boolean onKeyEvent(KeyEvent event) {
        if (event.getAction() == KeyEvent.ACTION_DOWN) {
            InputSource source = InputSource.of(event);
            if (source != null) {
                InputSource.remember(source);
                hintSource = source;
                hintVendor = InputSource.vendorOf(event);
            }
            setKeysAreLastInput(true);
        }
        // Up from the page goes to the current item of the bar, as on Home; on a phone that one is at the foot.
        if (form == null || form == GlassForm.PHONE) return false;
        View bar = ((ShellFrame) view.findViewById(R.id.glass_host)).topRow(), head = view.findViewById(R.id.pc_top_row);
        View list = pcList != null ? pcList : view.findViewById(R.id.fragmentView), add = view.findViewById(R.id.discovery_add);
        return ShellFocus.upToCurrentTab(view, event, list, bar) || ShellFocus.upToCurrentTab(view, event, head, bar)
                || ShellFocus.upToCurrentTab(view, event, noPcFoundLayout, bar)
                || ShellFocus.downFromTopRow(event, bar, list, add) || ShellFocus.downFromTopRow(event, head, list, add);
    }

    void onTouchEvent(MotionEvent event) {
        if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
            setKeysAreLastInput(false);
        }
    }

    private void setKeysAreLastInput(boolean keys) {
        keysAreLastInput = keys;
        updateOptionsHint();
        showSelection();
    }

    private void updateOptionsHint() {
        View hint = view.findViewById(R.id.pc_options_hint);
        if (hint != null && view.pcGridAdapter != null) {
            // Invisible, not gone, while a pointer is in use: the list must not resize on every input switch.
            boolean onList = form != GlassForm.TELEVISION || (pcList != null && pcList.hasFocus());
            hint.setVisibility(view.pcGridAdapter.getCount() == 0 ? View.GONE
                    : keysAreLastInput && onList ? View.VISIBLE : View.INVISIBLE);
        }
    }

    void updateEmptyState() {
        boolean empty = view.pcGridAdapter.getCount() == 0;
        updateOptionsHint();
        noPcFoundLayout.setVisibility(empty ? View.VISIBLE : View.GONE);
        if (empty && !listWasEmpty) {
            // Removing the last PC starts a fresh search with the same help as first run.
            setDiscovering(discovering);
        } else {
            if (!empty) handler.removeCallbacks(stillLooking);
            showScan();
        }
        if (form != GlassForm.PHONE) showSelection();
        view.findViewById(R.id.pcFragmentContainer).setVisibility(empty ? View.GONE : View.VISIBLE);
        view.findViewById(R.id.manuallyAddPc).setVisibility(empty ? View.GONE : View.VISIBLE);
        if (form != GlassForm.PHONE) ShellFocus.setTabsNextFocusDown(view, empty ? R.id.discovery_add : R.id.fragmentView);
        placeListFooter();
        boolean filled = listWasEmpty && !empty;
        listWasEmpty = empty;
        if (filled && pcList != null && !pcList.isInTouchMode()) {
            // The first PC replaced the empty state, which held focus; give it to the list, not the shell bar.
            claimListFocus();
        }
    }

    /**
     * Puts the footer just under the last PC, as long as every PC shows and the footer fits above the tab bar; otherwise it
     * waits, invisible. It fills the screen a few PCs leave empty with what a new user needs next: the list is still
     * looking, and how to connect a PC that does not appear. A TV has none: its tiles sit centred on the screen.
     * <p>It is placed by its top margin, not a translation, which focus search ignores; while it shows, Down from the
     * last row goes through its link.
     */
    void placeListFooter() {
        View footer = view.findViewById(R.id.pc_list_footer);
        View container = view.findViewById(R.id.pcFragmentContainer);
        if (footer == null || pcList == null || view.pcGridAdapter == null) return;
        boolean television = (view.getResources().getConfiguration().uiMode & Configuration.UI_MODE_TYPE_MASK)
                == Configuration.UI_MODE_TYPE_TELEVISION;
        int count = view.pcGridAdapter.getCount();
        boolean show = false;
        if (!television && count > 0 && container.getVisibility() == View.VISIBLE && pcList.getFirstVisiblePosition() == 0
                && pcList.getChildCount() == count) {
            View last = pcList.getChildAt(count - 1);
            int top = container.getTop() + pcList.getTop() + last.getBottom()
                    + view.getResources().getDimensionPixelSize(R.dimen.space_l);
            int room = ((View) footer.getParent()).getHeight() - listFoot;
            android.view.ViewGroup.MarginLayoutParams params = (android.view.ViewGroup.MarginLayoutParams) footer.getLayoutParams();
            if (params.topMargin != top) {
                params.topMargin = top;
                footer.setLayoutParams(params);
            }
            show = top + footer.getHeight() <= room;
        }
        int visibility = show ? View.VISIBLE : View.INVISIBLE;
        if (footer.getVisibility() != visibility) footer.setVisibility(visibility);
        linkListFooter(show);
    }

    /** With the footer shown its link sits under the PCs, for the D-pad and for a screen reader. */
    private void linkListFooter(boolean shown) {
        View help = view.findViewById(R.id.pc_list_help);
        pcList.setNextFocusDownId(shown ? R.id.pc_list_help : View.NO_ID);
        help.setNextFocusUpId(R.id.fragmentView);
        // A screen reader reads the views in layout order, footer last, unless told where the footer comes.
        help.setAccessibilityTraversalAfter(R.id.fragmentView);
    }

    private boolean focusIsLoose() {
        View focus = view.getCurrentFocus();
        return focus == null || isInside(focus, R.id.shell_bar) || isInside(focus, R.id.no_pc_found_layout);
    }

    void onWindowFocusChanged(boolean hasFocus) {
        if (!hasFocus || !resumedFocusPending) return;
        resumedFocusPending = false;
        // Back from a stream a pad or a remote drove (its menu's Disconnect), the PC that runs the game takes the ring, so A
        // acts at once. This window can still be in the touch mode its last tap left: the keys of the screen before end it.
        if (pcList == null || view.pcGridAdapter == null || view.pcGridAdapter.getCount() == 0) return;
        boolean touch = pcList.isInTouchMode();
        InputSource last = InputSource.last();
        if (touch && (last == null || last == InputSource.NONE)) return;
        boolean ringShown = !touch && pcList.hasFocus() && pcList.getSelectedItemPosition() != android.widget.AdapterView.INVALID_POSITION;
        if (ringShown || (!pcList.hasFocus() && !focusIsLoose())) return;
        // Out of touch mode first: a list in touch mode keeps no selection.
        if (touch) pcList.requestFocusFromTouch();
        for (int i = 0; i < view.pcGridAdapter.getCount(); i++) {
            Object item = view.pcGridAdapter.getItem(i);
            if (item instanceof PcView.ComputerObject && ((PcView.ComputerObject) item).rowState() == PcGridAdapter.RowState.RUNNING) {
                pcList.setSelection(i);
                break;
            }
        }
        if (!touch) claimListFocus();
    }

    private void claimListFocus() {
        if (!focusIsLoose() || pcList.requestFocus()) return;
        // The list cannot take focus yet; it tries again after its next layout. Not from inside that layout: the grid asks
        // for a layout of its own to mark the selected PC, and a request made while its layout runs is lost.
        pcList.addOnLayoutChangeListener(new View.OnLayoutChangeListener() {
            @Override
            public void onLayoutChange(View v, int l, int t, int r, int b, int ol, int ot, int or, int ob) {
                v.removeOnLayoutChangeListener(this);
                v.post(() -> {
                    if (!v.isInTouchMode() && focusIsLoose()) v.requestFocus();
                });
            }
        });
    }

    private boolean isInside(View target, int containerId) {
        if (target.getId() == containerId) return true;
        android.view.ViewParent p = target.getParent();
        while (p != null) {
            if (p instanceof View && ((View) p).getId() == containerId) return true;
            p = p.getParent();
        }
        return false;
    }

    void bindListView(AbsListView listView, PcViewActions actions) {
        pcList = listView;
        listView.setAdapter(view.pcGridAdapter);
        view.pcGridAdapter.setList(listView);
        applyListFoot();
        view.pcGridAdapter.setActions(new PcGridAdapter.Actions() {
            @Override public void onResume(PcView.ComputerObject computer) { actions.onComputerAction(computer, HostMenu.RESUME); }
            @Override public void onMain(PcView.ComputerObject computer) { actions.onComputerTapped(computer); }
            @Override public void onSettings(PcView.ComputerObject computer) { actions.onComputerAction(computer, HostMenu.PC_SETTINGS); }
            @Override public void onUpdateHost(PcView.ComputerObject computer) { actions.onComputerAction(computer, HostMenu.UPDATE_HOST); }
        });
        listView.setOnItemSelectedListener(new android.widget.AdapterView.OnItemSelectedListener() {
            @Override public void onItemSelected(android.widget.AdapterView<?> parent, View v, int position, long id) { showSelection(); }
            @Override public void onNothingSelected(android.widget.AdapterView<?> parent) { showSelection(); }
        });
        listView.setOnItemClickListener((parent, v, position, id) ->
                actions.onComputerTapped((PcView.ComputerObject) view.pcGridAdapter.getItem(position)));
        listView.setOnItemLongClickListener((parent, v, position, id) -> {
            view.showComputerMenu((PcView.ComputerObject) view.pcGridAdapter.getItem(position));
            return true;
        });
        if (listView instanceof AdaptiveGridView) {
            AdaptiveGridView grid = (AdaptiveGridView) listView;
            grid.setEndFocusTarget(view.findViewById(R.id.manuallyAddPc));
            unmarkBack.remove();
            unmarkBack.setEnabled(grid.isActionMarked());
            grid.setOnMarkChanged(() -> {
                unmarkBack.setEnabled(grid.isActionMarked());
                if (form == GlassForm.TELEVISION) showSelection();
            });
            view.getOnBackPressedDispatcher().addCallback(view, unmarkBack);
        } else {
            unmarkBack.setEnabled(false);
        }
        if (form == GlassForm.TELEVISION) {
            listView.setPadding(0, 0, 0, 0);
            listView.setOnFocusChangeListener((v, focused) -> updateOptionsHint());
        }
        listView.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> {
            placeListFooter();
            // A game title can arrive after selection, without moving the D-pad.
            if (form == GlassForm.TELEVISION) showSelection();
        });
        listView.setOnScrollListener(new AbsListView.OnScrollListener() {
            @Override public void onScrollStateChanged(AbsListView v, int state) { }
            @Override public void onScroll(AbsListView v, int first, int visible, int total) { placeListFooter(); }
        });
        if (view.pcGridAdapter.getCount() == 0) view.findViewById(R.id.discovery_add).requestFocus();
        else if (!listView.isInTouchMode()) listView.requestFocus(); // content first, not the shell bar
    }
}
