/**
 * The Control Center over a stream: one floating panel with the game's name over a line of facts, over a split
 * screen the switch between its sides ({@link ControlCenterSides}), the modules, the chosen module's
 * page of tiles, switches and rows, and under every page Return to stream, Disconnect and Quit game. It stands at the end edge of a
 * wide window (a TV, a handheld, an unfolded fold, a phone on its side) and at the bottom of an upright phone
 * ({@link ControlCenterFrame}).
 *
 * <p>Closed, it holds nothing. Open, {@code LB}/{@code RB} and {@code LT}/{@code RT} step through the modules, {@code Y}/{@code X} run
 * the tiles bound to them, and {@code B}, {@code Escape} and {@code Back} leave a page a level down and then close. What it is drawn on
 * is {@link ControlCenterSurface}'s decision.
 */
package com.limelight.ui;

import android.app.Activity;
import android.app.Dialog;
import android.content.Context;
import android.content.res.Resources;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.core.view.ViewCompat;
import androidx.core.view.WindowCompat;

import com.google.android.material.button.MaterialButton;
import com.limelight.R;

import java.util.ArrayList;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Consumer;
import java.util.function.IntPredicate;

public final class ControlCenterDock extends Dialog implements ControlCenterFrame.Listener {
    private static final int START = 1, SELECT = 2, LB = 4, RB = 8, CHORD = START | SELECT | LB | RB;

    /** A sheet in a window lower than this, for type at its usual size, has its ways out in the page. */
    private static final int LOW_SHEET_DP = 400;

    private final Activity owner;
    private final Context context;
    private final boolean television;
    private final int spacing;
    private final LinearLayout panel, footer;
    private final android.widget.FrameLayout pageBox;
    private final ActionSheet.FooterBar exits;
    private final Map<MaterialButton, Integer> exitMarks = new LinkedHashMap<>();
    private final ControlCenterHeader header;
    private final ControlCenterSides sides;
    private final ControlCenterModules rail;
    private final ControlCenterFrame frame;
    private final ControlCenterPage page;
    private final ControlCenterSurface.Glass glass;
    private final ControlCenterSurface surface;
    private final DpadEchoFilter dpadEchoes = new DpadEchoFilter();
    private final Set<Integer> handledKeys = new HashSet<>();
    private List<String> modules = new ArrayList<>();
    private String placement, shownModule;
    private boolean compact, footInPage, overBoth;
    private MaterialButton primary;
    private CharSequence primaryLabel;
    private Runnable backHandler, onClosed, onClosing;
    private IntPredicate keyHandler;
    private Consumer<String> onSelect;
    private Consumer<Boolean> onStep;
    private View startFocus;
    private boolean capsShown, focusPlaced, guideDown, chordArmed;
    private int held, padVendor, windowHeightDp;
    // A trigger as a key and as an axis: one pull is one step, whichever of them says it, and a trigger already held when
    // the Control Center opened steps nothing.
    private final boolean[] triggerKey = new boolean[2];
    private final Boolean[] triggerAxis = new Boolean[2];

    public ControlCenterDock(Activity owner, CharSequence title) {
        super(AppTheme.wrapControlCenter(owner, R.style.ControlCenterWindow), R.style.ControlCenterWindow);
        this.owner = owner;
        setOwnerActivity(owner);
        context = getContext();
        // The window's theme is the stream's night palette whatever the app's is; high contrast and the font go on top.
        AppTheme.applyOverlays(owner, context.getTheme());
        television = ControlCenterCards.television(context);
        Resources res = context.getResources();
        spacing = Math.round(8 * res.getDisplayMetrics().density);
        Window window = getWindow();
        window.requestFeature(Window.FEATURE_NO_TITLE);
        window.clearFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
        window.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT);
        window.setWindowAnimations(Motion.reduced(context) ? 0 : R.style.TvSheetAnimation);
        WindowCompat.setDecorFitsSystemWindows(window, false);
        window.setStatusBarColor(android.graphics.Color.TRANSPARENT);
        window.setNavigationBarColor(android.graphics.Color.TRANSPARENT);
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.P) {
            WindowManager.LayoutParams params = window.getAttributes();
            params.layoutInDisplayCutoutMode = android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.R
                    ? WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                    : WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            window.setAttributes(params);
        }

        glass = new ControlCenterSurface.Glass(context);
        panel = new LinearLayout(context);
        panel.setOrientation(LinearLayout.VERTICAL);
        panel.setBackground(glass);
        panel.setClipToOutline(true);
        ViewCompat.setAccessibilityPaneTitle(panel, title);
        // The ring of a control at the panel's side stands in the panel's own padding.
        panel.setClipChildren(false);
        panel.setClipToPadding(false);
        header = new ControlCenterHeader(context, title, () -> { if (backHandler != null) backHandler.run(); });
        panel.addView(header.view);
        sides = new ControlCenterSides(context);
        panel.addView(sides.view(), new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT));
        rail = new ControlCenterModules(context);
        rail.setCallbacks(module -> { if (onSelect != null) onSelect.accept(module); }, () -> {
            View target = first();
            if (!panel.isInTouchMode() && target != null) target.requestFocus();
        });
        panel.addView(rail.view(), new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT));
        page = new ControlCenterPage(context);
        // What scrolls ends at this box, whose sides reach into the panel's padding by the room the page keeps for the focus ring.
        pageBox = new android.widget.FrameLayout(context);
        pageBox.addView(page.scroll(), new android.widget.FrameLayout.LayoutParams(
                android.widget.FrameLayout.LayoutParams.MATCH_PARENT, android.widget.FrameLayout.LayoutParams.MATCH_PARENT));
        LinearLayout.LayoutParams pageParams = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1);
        pageParams.setMarginStart(-spacing);
        pageParams.setMarginEnd(-spacing);
        panel.addView(pageBox, pageParams);
        footer = new LinearLayout(context);
        footer.setOrientation(LinearLayout.VERTICAL);
        footer.setClipChildren(false);
        footer.setClipToPadding(false);
        exits = new ActionSheet.FooterBar(context, res.getDimensionPixelSize(R.dimen.control_center_gap));
        exits.setClipChildren(false);
        exits.setClipToPadding(false);
        panel.addView(footer, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT));
        frame = new ControlCenterFrame(context, panel, this);
        setContentView(frame);
        surface = new ControlCenterSurface(owner, panel, glass);
        // Over a whole split screen its shape is that screen's, as with one stream, and not the half's it acts on.
        Window over = StreamWindow.dialogWindow(owner);
        overBoth = over != null;
        View decor = (overBoth ? over : owner.getWindow()).getDecorView();
        float density = res.getDisplayMetrics().density;
        android.content.res.Configuration config = (overBoth ? over.getContext().getResources() : res).getConfiguration();
        decide(decor.getWidth() > 0 ? decor.getWidth() : Math.round(config.screenWidthDp * density),
                decor.getHeight() > 0 ? decor.getHeight() : Math.round(config.screenHeightDp * density));
        assemble();
    }

    // Where it sits in a window of this size, whether at the narrower width, and which height the tiles take.
    private boolean decide(int width, int height) {
        Resources res = context.getResources();
        float density = res.getDisplayMetrics().density;
        float widthDp = width / density;
        float heightDp = height / density;
        android.content.res.Configuration config = res.getConfiguration();
        if (overBoth) {
            config = new android.content.res.Configuration(config);
            config.orientation = width > height ? android.content.res.Configuration.ORIENTATION_LANDSCAPE
                    : android.content.res.Configuration.ORIENTATION_PORTRAIT;
        }
        String form = ViewportScaler.form(config, widthDp);
        String now = ControlCenterModel.placement(form, widthDp, heightDp);
        int nextHeightDp = Math.round(heightDp);
        boolean tight = television || widthDp < 600f || ControlCenterCards.isMediumWindow(context, nextHeightDp);
        boolean inPage = ControlCenterModel.SHEET.equals(now) && heightDp < LOW_SHEET_DP * res.getConfiguration().fontScale;
        boolean changed = !now.equals(placement) || tight != compact || inPage != footInPage
                || ControlCenterCards.cardHeight(context, nextHeightDp) != ControlCenterCards.cardHeight(context, windowHeightDp);
        placement = now;
        compact = tight;
        footInPage = inPage;
        windowHeightDp = nextHeightDp;
        page.setWindowHeightDp(nextHeightDp);
        return changed;
    }

    private boolean isSheet() {
        return ControlCenterModel.SHEET.equals(placement);
    }

    // The same parts everywhere, one under the other; a low window and a TV have a little less around and between them.
    private void assemble() {
        Resources res = context.getResources();
        boolean sheet = isSheet(), low = ControlCenterCards.isLowWindow(context, windowHeightDp);
        boolean tight = compact && !sheet;
        float r = res.getDimension(R.dimen.nj_radius_sheet);
        float[] radii = new float[] {r, r, r, r, r, r, r, r};
        glass.setRadii(radii);
        int side = res.getDimensionPixelSize(tight ? R.dimen.control_center_pad_tight : R.dimen.control_center_pad);
        panel.setPadding(side, res.getDimensionPixelSize(tight ? R.dimen.control_center_pad_top_tight : R.dimen.control_center_pad_top), side, side);
        int gap = res.getDimensionPixelSize(tight && !television ? R.dimen.control_center_part_gap_tight : R.dimen.control_center_part_gap);
        rail.setOneRow(low);
        // A long name has two lines where the window is tall enough for them.
        header.heading.setMaxLines(low ? 1 : 2);
        header.subtitle.setMaxLines(low ? 1 : 2);
        margins(rail.view(), gap, 0);
        placeSides(low, gap);
        // The page brings the ring's room itself: it starts and ends this much closer to its neighbours.
        margins(pageBox, gap - spacing, footInPage ? 0 : gap - spacing);
        placeFooter();
        placeActions();
        frame.place(sheet, compact, radii, page.scroll());
    }

    /**
     * In a low window a split screen's side switch, which names both games, stands in place of the title rather than
     * under it: the page keeps the room it has over one stream. A page a level down has its title and Back.
     */
    private void placeSides(boolean low, int gap) {
        boolean instead = low && !isSheet() && sides.showing();
        header.view.setVisibility(instead ? View.GONE : View.VISIBLE);
        margins(sides.view(), instead ? 0 : gap, 0);
    }

    private void placeSides() {
        boolean tight = compact && !isSheet();
        placeSides(ControlCenterCards.isLowWindow(context, windowHeightDp), context.getResources().getDimensionPixelSize(
                tight && !television ? R.dimen.control_center_part_gap_tight : R.dimen.control_center_part_gap));
    }

    // Under the page, always in sight; a phone's low window with large type has no room for both, so there they scroll with it.
    private void placeFooter() {
        ViewGroup home = footInPage ? page.holder() : panel;
        if (footer.getParent() != home) {
            if (footer.getParent() != null) ((ViewGroup) footer.getParent()).removeView(footer);
            home.addView(footer);
        }
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        // The page is wider than its tiles by the focus ring's room.
        if (footInPage) params.setMargins(spacing, 0, spacing, spacing);
        footer.setLayoutParams(params);
    }

    private static void margins(View view, int top, int bottom) {
        LinearLayout.LayoutParams params = (LinearLayout.LayoutParams) view.getLayoutParams();
        params.topMargin = top;
        params.bottomMargin = bottom;
        view.setLayoutParams(params);
    }

    /** The modules that have something, in order, and the chosen one. */
    void setRail(List<String> shown, String selected) {
        modules = new ArrayList<>(shown);
        rail.setModules(shown, selected);
        shownModule = selected;
        showTriggers();
    }

    /**
     * The two sides of a split screen, over the modules: the one this Control Center acts on is marked, and choosing the
     * other shows that one. Null names for a stream with the screen to itself.
     */
    void setSides(String[] names, int shown, Runnable showOther) {
        sides.set(names, shown, showOther);
        placeSides();
    }

    /** A side's name in the switch, or null without a split screen. */
    MaterialButton side(int side) {
        return sides.entry(side);
    }

    private void showTriggers() {
        int at = modules.indexOf(shownModule);
        header.showTriggers(capsShown && modules.size() > 1, at > 0, at < modules.size() - 1);
    }

    /** {@link ControlCenterModel#SHEET} or {@link ControlCenterModel#DOCK}. */
    public String placement() {
        return placement;
    }

    ControlCenterPage page() {
        return page;
    }

    ControlCenterFrame frame() {
        return frame;
    }

    /** The Control Center itself, inside its window. */
    View panel() {
        return panel;
    }

    /** The surface the modules stand on. */
    View railView() {
        return rail.view();
    }

    /** A module's name on it, or null when it is not shown. */
    MaterialButton railEntry(String module) {
        return rail.entry(module);
    }

    /** The key of the trigger that steps on (RT) or back (LT), in the header. */
    TextView hint(boolean forward) {
        return header.hint(forward);
    }

    ControlCenterSurface surface() {
        return surface;
    }

    /** The blur under the Control Center while it is open and blurred; null otherwise. */
    MenuBlurWindow blurWindow() {
        return surface.blurWindow();
    }

    /** A module was chosen; LB/RB, the triggers, an arrow or a swipe asked for the next one (true) or the one before. */
    void setNavigation(Consumer<String> onSelect, Consumer<Boolean> onStep) {
        this.onSelect = onSelect;
        this.onStep = onStep;
    }

    /** The tiles' buttons: true when the key ran something. */
    public void setKeyHandler(IntPredicate handler) {
        keyHandler = handler;
    }

    /** Runs when the Control Center closes, however it closes. */
    public void setOnClosed(Runnable onClosed) {
        this.onClosed = onClosed;
    }

    /** Runs as the Control Center starts to close, its views still in their window: the focus is still where it was. */
    void setOnClosing(Runnable onClosing) {
        this.onClosing = onClosing;
    }

    @Override
    public void dismiss() {
        if (isShowing() && onClosing != null && android.os.Looper.myLooper() == android.os.Looper.getMainLooper()) {
            Runnable closing = onClosing;
            onClosing = null;
            closing.run();
        }
        super.dismiss();
    }

    /** While set, Back, Escape and B run {@code handler} instead of closing: a page a level down has no modules over it. */
    public void setBackHandler(Runnable handler) {
        backHandler = handler;
        header.setOnPage(handler != null);
        rail.view().setVisibility(handler != null ? View.GONE : View.VISIBLE);
        sides.setHidden(handler != null);
        placeSides();
        showTriggers();
    }

    public void setHeading(CharSequence title) {
        header.heading.setText(title);
        ViewCompat.setAccessibilityPaneTitle(panel, title);
    }

    CharSequence heading() {
        return header.heading.getText();
    }

    /** The line of facts under the title; null or empty for none. */
    public void setSubtitle(CharSequence text) {
        header.subtitle.setText(text);
        header.subtitle.setVisibility(text != null && text.length() > 0 ? View.VISIBLE : View.GONE);
    }

    public TextView subtitle() {
        return header.subtitle;
    }

    /** Shows the controller's buttons beside what they run; they work either way. */
    void setCapsShown(boolean shown) {
        capsShown = shown;
        page.setCapsShown(shown);
        sides.setCapsShown(shown);
        showTriggers();
    }

    /** The ways out keep their names even where the window is low and Return to stream is its icon beside them. */
    MaterialButton setPrimary(CharSequence label) {
        boolean had = primary != null && primary.hasFocus();
        footer.removeAllViews();
        exits.removeAllViews();
        exitMarks.clear();
        primaryLabel = label;
        primary = ControlCenterCards.primary(context, footer, label, capsShown ? "B" : null);
        primary.setOnClickListener(view -> dismiss());
        footer.addView(primary);
        footer.addView(exits);
        placeActions();
        if (had) primary.requestFocus();
        return primary;
    }

    private void placeActions() {
        if (primary == null) return;
        boolean inline = !isSheet() && ControlCenterCards.isLowWindow(context, windowHeightDp);
        Resources res = context.getResources();
        int gap = res.getDimensionPixelSize(R.dimen.control_center_gap);
        int touch = res.getDimensionPixelSize(R.dimen.nj_size_touch_min);
        int full = LinearLayout.LayoutParams.MATCH_PARENT, wrap = LinearLayout.LayoutParams.WRAP_CONTENT;
        footer.setOrientation(inline ? LinearLayout.HORIZONTAL : LinearLayout.VERTICAL);
        footer.setGravity(android.view.Gravity.CENTER_VERTICAL);
        footer.setBaselineAligned(false);
        primary.setText(inline ? null : primaryLabel);
        ViewCompat.setTooltipText(primary, inline ? primaryLabel : null);
        if (inline) primary.setIconResource(R.drawable.ic_glass_play);
        else primary.setIcon(null);
        primary.setIconPadding(0);
        int side = inline ? (touch - primary.getIconSize()) / 2 : gap * 2;
        primary.setPaddingRelative(side, 0, side, 0);
        primary.setLayoutParams(new LinearLayout.LayoutParams(inline ? touch : full, inline ? touch : wrap));
        LinearLayout.LayoutParams actions = new LinearLayout.LayoutParams(inline ? 0 : full, wrap, inline ? 1f : 0f);
        if (inline) actions.setMarginStart(gap);
        else actions.topMargin = gap;
        exits.setLayoutParams(actions);
        markExits(!inline);
    }

    // Beside Return to stream's icon the ways out are their names alone: with icons a long one would take a line of its own.
    private void markExits(boolean marks) {
        for (Map.Entry<MaterialButton, Integer> exit : exitMarks.entrySet()) {
            if (!marks) exit.getKey().setIcon(null);
            else if (exit.getKey().getIcon() == null) exit.getKey().setIconResource(exit.getValue());
        }
    }

    /** A way out under Return to stream; a {@code destructive} one ends something and is in the danger ink. */
    MaterialButton addExit(int icon, CharSequence label, boolean destructive, String hotkey) {
        MaterialButton button = ActionSheetRows.addFooterAction(context, exits, icon, label, destructive, hotkey, spacing,
                capsShown, television);
        int touch = context.getResources().getDimensionPixelSize(R.dimen.nj_size_touch_min);
        button.setMinHeight(touch);
        button.setMinimumHeight(touch);
        exitMarks.put(button, icon);
        markExits(footer.getOrientation() == LinearLayout.VERTICAL);
        return button;
    }

    /** Return to stream. */
    MaterialButton primary() {
        return primary;
    }

    /** The ways out, in order. */
    ViewGroup exits() {
        return exits;
    }

    /** Where the focus goes when the Control Center opens, such as the card it was on when it closed; null for the first. */
    void setStartFocus(View view) {
        startFocus = view;
    }

    private View start() {
        if (startFocus != null && startFocus.isAttachedToWindow() && startFocus.isShown()) return startFocus;
        return first();
    }

    private View first() {
        return page.firstAction() != null ? page.firstAction() : primary;
    }

    /**
     * Opened by a controller after a touch: the window leaves touch mode and the starting card shows focus at once.
     */
    public void focusFirstActionFromController() {
        panel.post(() -> {
            View start = start();
            if (start != null && isShowing()) start.requestFocusFromTouch();
        });
    }

    /** Moves D-pad and keyboard focus to the page's first card or row, as when a page opens. */
    public void focusFirstAction() {
        View first = first();
        if (!panel.isInTouchMode() && first != null) first.requestFocus();
    }

    boolean railFocused() {
        return rail.isFocused(getCurrentFocus());
    }

    /** Puts the focus on the chosen module. */
    void focusRail() {
        rail.focusSelected(panel);
    }

    @Override
    public void show() {
        if (isShowing()) return;
        surface.open();
        try {
            super.show();
        } catch (RuntimeException e) {
            surface.close();
            throw e;
        }
        View start = start();
        if (!panel.isInTouchMode() && start != null) start.requestFocus();
        panel.post(() -> {
            View now = start();
            if (!panel.isInTouchMode() && isShowing() && panel.findFocus() == null && now != null) now.requestFocus();
        });
    }

    @Override
    protected void onStop() {
        super.onStop();
        surface.close();
        if (onClosed != null) onClosed.run();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        if (!hasFocus) {
            dpadEchoes.reset();
            held = 0;
            chordArmed = guideDown = false;
            triggerKey[0] = triggerKey[1] = false;
        }
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus && !focusPlaced) {
            focusPlaced = true;
            View start = start();
            if (!owner.getWindow().getDecorView().isInTouchMode() && panel.findFocus() == null && start != null) {
                start.requestFocusFromTouch();
            }
        }
    }

    @Override
    public void onBackPressed() {
        Haptics.feedback(panel, Haptics.Event.BACK);
        if (backHandler != null) backHandler.run();
        else dismiss();
    }

    @Override
    public void onOutsideTap() {
        cancel();
    }

    @Override
    public void onDraggedAway() {
        if (getWindow() != null) getWindow().setWindowAnimations(0);
        cancel();
    }

    @Override
    public void onSwipe(boolean forward) {
        step(forward);
    }

    @Override
    public void onPanelMoved() {
        if (surface != null) surface.place();
    }

    @Override
    public void onResized(int width, int height) {
        if (!decide(width, height)) return;
        panel.post(() -> {
            View focus = getCurrentFocus();
            boolean onRail = railFocused();
            surface.bake();
            assemble();
            if (onRail) focusRail();
            else if (focus != null && focus.isAttachedToWindow()) focus.requestFocus();
        });
    }

    private void step(boolean forward) {
        if (onStep == null || modules.size() < 2) return;
        Haptics.feedback(panel, Haptics.Event.FOCUS_TICK);
        onStep.accept(forward);
    }

    private void padSeen(int vendor) {
        if (vendor != padVendor) {
            padVendor = vendor;
            header.setPadVendor(vendor);
            sides.setPadVendor(vendor);
        }
        if (!capsShown) {
            setCapsShown(true);
            if (primary != null && primaryLabel != null) {
                primary.setContentDescription(primaryLabel + ", B");
            }
            for (int i = 0; i < exits.getChildCount(); i++) {
                View child = exits.getChildAt(i);
                if (child instanceof TileGrid.Tile) {
                    TileGrid.Tile tile = (TileGrid.Tile) child;
                    tile.setCapShown(true);
                    if (tile.hotkey() != null && tile.getText() != null) {
                        tile.setContentDescription(tile.getText() + ", " + tile.hotkey());
                    }
                }
            }
        }
    }

    // "Buttons to show/hide the Control Center": Start+Select+LB+RB is the chord below, as before the setting;
    // another chosen combo's buttons go through the gate (nightjar-policy menu_combo); none when Unset.
    private boolean builtInChord = true;
    private int menuCombo;
    private final int[] menuComboGate = new int[4];

    /**
     * The chosen Control Center combo as button flags (NightjarInputJni.menuComboMask), which closes the Control
     * Center: Start+Select+LB+RB works as it always has, another one's buttons do nothing here on the way; 0 for none.
     */
    public void setMenuCombo(int mask) {
        builtInChord = mask == com.limelight.nvstream.jni.NightjarInputJni.menuComboMask("start_select_lb_rb", "off");
        menuCombo = builtInChord ? 0 : mask;
        java.util.Arrays.fill(menuComboGate, 0);
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (event.getAction() == KeyEvent.ACTION_DOWN) {
            InputSource source = InputSource.of(event);
            if (source != null) InputSource.remember(source);
            if (source == InputSource.PAD) padSeen(InputSource.vendorOf(event));
        }
        if (menuCombo != 0 && fromController(event)) {
            int bit = com.limelight.nvstream.jni.NightjarInputJni.quitButtonFlag(event.getKeyCode());
            if (bit != 0) {
                if (event.getRepeatCount() > 0) {
                    if ((menuComboGate[1] & bit) != 0) return true;
                } else if (event.getAction() == KeyEvent.ACTION_DOWN || event.getAction() == KeyEvent.ACTION_UP) {
                    int step = com.limelight.nvstream.jni.NightjarInputJni.menuComboGateStep(menuComboGate, bit,
                            event.getAction() == KeyEvent.ACTION_DOWN, menuCombo);
                    if (step == 1) return true;
                    if (step == 3) {
                        dismiss();
                        return true;
                    }
                    // A combo button held back on its press runs now, as a whole press; not when the release
                    // was cancelled (focus taken, the pad gone), which never let go of it here.
                    if (step == 2 && event.isCanceled()) return true;
                    if (step == 2) {
                        KeyEvent press = KeyEvent.changeAction(event, KeyEvent.ACTION_DOWN);
                        if (!steer(press.getKeyCode(), press)) super.dispatchKeyEvent(press);
                    }
                }
            }
        }
        return dpadEchoes.drop(event) || steer(event.getKeyCode(), event) || super.dispatchKeyEvent(event);
    }

    // Real controller keys; the USB driver's keys come already gated (UsbInputStates::steer_menu_with_triggers).
    private static boolean fromController(KeyEvent event) {
        int source = event.getSource();
        return (source & android.view.InputDevice.SOURCE_GAMEPAD) == android.view.InputDevice.SOURCE_GAMEPAD
                || (source & android.view.InputDevice.SOURCE_JOYSTICK) == android.view.InputDevice.SOURCE_JOYSTICK;
    }

    private static int chordBit(int key) {
        switch (key) {
            case KeyEvent.KEYCODE_BUTTON_START: return START;
            case KeyEvent.KEYCODE_BUTTON_SELECT: return SELECT;
            case KeyEvent.KEYCODE_BUTTON_L1: return LB;
            case KeyEvent.KEYCODE_BUTTON_R1: return RB;
            default: return 0;
        }
    }

    // Keys handled by the Control Center: LB/RB and LT/RT step through the modules; Y/X run the tiles bound to them.
    private boolean steer(int key, KeyEvent event) {
        boolean down = event.getAction() == KeyEvent.ACTION_DOWN, up = event.getAction() == KeyEvent.ACTION_UP;
        boolean first = down && event.getRepeatCount() == 0;
        if (key == KeyEvent.KEYCODE_ESCAPE || key == KeyEvent.KEYCODE_BUTTON_B) {
            if (!event.hasNoModifiers()) return false;
            if (up && !event.isCanceled()) onBackPressed();
            return true;
        }
        if (key == KeyEvent.KEYCODE_BUTTON_L2 || key == KeyEvent.KEYCODE_BUTTON_R2) {
            int side = key == KeyEvent.KEYCODE_BUTTON_R2 ? 1 : 0;
            if (first) pull(side, true, true);
            else if (up) pull(side, true, false);
            return true;
        }
        if (key == KeyEvent.KEYCODE_BUTTON_MODE) {
            if (first) guideDown = true;
            else if (up) {
                boolean close = guideDown && !event.isCanceled();
                guideDown = false;
                if (close) dismiss();
            }
            return true;
        }
        int bit = chordBit(key);
        if (bit != 0) {
            boolean chording = (held & (START | SELECT)) != 0;
            if (first) {
                held |= bit;
                // Another chosen menu combo, or Unset, replaces the built-in chord (setMenuCombo).
                if (held == CHORD && builtInChord) chordArmed = true;
            } else if (up) {
                held &= ~bit;
                if (chordArmed && held == 0) {
                    chordArmed = false;
                    dismiss();
                    return true;
                }
            }
            if ((bit == LB || bit == RB) && (chording || chordArmed)) return true;
        }
        if (keyHandler != null && event.hasNoModifiers()) {
            if (down) {
                if (event.getRepeatCount() > 0 ? handledKeys.contains(key) : keyHandler.test(key)) {
                    handledKeys.add(key);
                    return true;
                }
            } else if (up && handledKeys.remove(key)) {
                return true;
            }
        }
        if (railFocused() && rail.onKey(panel, key, down, first, this::step)) return true;
        return UiNavigation.swallowsPadY(key, getCurrentFocus());
    }

    private void pull(int side, boolean key, boolean pressed) {
        boolean was = triggerKey[side] || Boolean.TRUE.equals(triggerAxis[side]);
        if (key) triggerKey[side] = pressed;
        else triggerAxis[side] = pressed;
        if (pressed && !was) step(side == 1);
    }

    @Override
    public boolean dispatchGenericMotionEvent(MotionEvent event) {
        if ((event.getSource() & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK
                && event.getActionMasked() == MotionEvent.ACTION_MOVE) {
            axis(0, Math.max(event.getAxisValue(MotionEvent.AXIS_LTRIGGER), event.getAxisValue(MotionEvent.AXIS_BRAKE)));
            axis(1, Math.max(event.getAxisValue(MotionEvent.AXIS_RTRIGGER), event.getAxisValue(MotionEvent.AXIS_GAS)));
        }
        return super.dispatchGenericMotionEvent(event);
    }

    private void axis(int side, float value) {
        if (triggerAxis[side] == null) {
            triggerAxis[side] = value >= 0.5f;
        } else if (value >= 0.5f && !triggerAxis[side]) {
            pull(side, false, true);
        } else if (value <= 0.25f && triggerAxis[side]) {
            pull(side, false, false);
        }
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent event) {
        if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
            InputSource source = InputSource.of(event);
            if (source != null) InputSource.remember(source);
        }
        return super.dispatchTouchEvent(event);
    }
}
