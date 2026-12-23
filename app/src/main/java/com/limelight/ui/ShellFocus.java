package com.limelight.ui;

import android.app.Activity;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.LinearLayout;

import com.limelight.R;

/**
 * D-pad and controller focus between a screen's content and its shell bar. Up from the top of the content lands on the
 * bar's current tab (the focus search alone picks the tab nearest across, which can be another one), and Down from the
 * top row lands on the first visible content target (selecting item 0 on grids/lists). Down from the page's own head
 * comes back to the card Up left.
 */
public final class ShellFocus {
    private ShellFocus() {
    }

    /**
     * Handles an Up press that would leave {@code content} for the shell bar by focusing the bar's current tab.
     * Call it from {@code dispatchKeyEvent}; true when it moved focus and the press is used up.
     */
    public static boolean upToCurrentTab(Activity activity, KeyEvent event, View content) {
        return upToCurrentTab(activity, event, content, (View) null);
    }

    /** The same where {@code beside}, a control next to the bar (Home's View), counts as the bar too. */
    public static boolean upToCurrentTab(Activity activity, KeyEvent event, View content, View beside) {
        return upToCurrentTab(activity, event, content, new View[] {beside});
    }

    /** The same where any of {@code beside}, the controls next to the bar (a library's options and search), count too. */
    public static boolean upToCurrentTab(Activity activity, KeyEvent event, View content, View... beside) {
        if (content == null || event.getAction() != KeyEvent.ACTION_DOWN || event.getKeyCode() != KeyEvent.KEYCODE_DPAD_UP
                || !event.hasNoModifiers()) {
            return false;
        }
        // The content's own focus, so a window that is not focused yet (or a test) behaves like a live one.
        View focused = content.findFocus();
        View bar = activity.findViewById(R.id.shell_bar);
        if (focused == null || bar == null || !onFirstRow(focused)) {
            return false;
        }
        View next = focused.focusSearch(View.FOCUS_UP);
        if (next == null || !(isInside(bar, next) || isInsideAny(beside, next))) {
            return false;
        }
        View current = currentTab(bar);
        return current != null && current.requestFocus();
    }

    /**
     * Handles a Down press from the top bar ({@code topRow}) by focusing the first visible target in order.
     * For grids/lists ({@link android.widget.AbsListView}), explicitly selects index 0 so D-pad Down from a
     * right-of-left tab (like PCs) lands on the first card instead of drifting to an adjacent column or tab
     * (nightjar#7). Call from {@code dispatchKeyEvent}; true when it moved focus and consumed the event.
     */
    public static boolean downFromTopRow(KeyEvent event, View topRow, View... targets) {
        return down(event, topRow, false, targets);
    }

    /**
     * The same from the page's own head ({@code head}: its tools, a notice, Resume), but a list keeps its selected card there.
     * Up from the first row only visits the head, so Down comes back to the card it left.
     */
    public static boolean downFromHead(KeyEvent event, View head, View... targets) {
        return down(event, head, true, targets);
    }

    private static boolean down(KeyEvent event, View from, boolean keepsCard, View... targets) {
        if (from == null || targets == null || event.getAction() != KeyEvent.ACTION_DOWN
                || event.getKeyCode() != KeyEvent.KEYCODE_DPAD_DOWN || !event.hasNoModifiers()) {
            return false;
        }
        if (!from.hasFocus()) {
            return false;
        }
        for (View target : targets) {
            if (target == null || !isVisibleInTree(target)) continue;
            if (target instanceof android.widget.AbsListView) {
                android.widget.AbsListView list = (android.widget.AbsListView) target;
                if (list.getCount() == 0) continue;
                if (list.requestFocus()) {
                    // Asked with the focus there: a list scrolled by finger has nothing selected until it takes a card in view for it.
                    int card = keepsCard ? list.getSelectedItemPosition() : 0;
                    list.setSelection(Math.max(0, card));
                    return true;
                }
                continue;
            }
            if ((target.isFocusable() || target.hasFocusable()) && target.requestFocus()) {
                return true;
            }
        }
        return false;
    }

    private static boolean isVisibleInTree(View view) {
        for (View current = view; current != null; ) {
            if (current.getVisibility() != View.VISIBLE) return false;
            current = current.getParent() instanceof View ? (View) current.getParent() : null;
        }
        return true;
    }

    /**
     * Sets an explicit {@code nextFocusDown} target on every tab in {@code R.id.shell_bar_items} so TV/handheld
     * D-pad Down from the top tab bar lands directly on {@code targetId} (e.g. {@code R.id.fragmentView}).
     */
    public static void setTabsNextFocusDown(Activity activity, int targetId) {
        ViewGroup items = activity.findViewById(R.id.shell_bar_items);
        if (items == null) return;
        for (int i = 0; i < items.getChildCount(); i++) {
            items.getChildAt(i).setNextFocusDownId(targetId);
        }
    }

    /** The bar's tab for the screen shown: selected and on screen, else null. */
    static View currentTab(View bar) {
        LinearLayout items = bar.findViewById(R.id.shell_bar_items);
        for (int i = 0; items != null && i < items.getChildCount(); i++) {
            View tab = items.getChildAt(i);
            if (tab.isSelected() && tab.getVisibility() == View.VISIBLE && tab.isFocusable()) return tab;
        }
        return null;
    }

    /** A grid holds the focus itself and moves its selection: Up leaves it only from the first row. */
    static boolean onFirstRow(View focused) {
        if (focused instanceof android.widget.GridView) {
            android.widget.GridView grid = (android.widget.GridView) focused;
            int position = grid.getSelectedItemPosition();
            return position < Math.max(1, grid.getNumColumns());
        }
        if (focused instanceof android.widget.AbsListView) {
            return ((android.widget.AbsListView) focused).getSelectedItemPosition() <= 0;
        }
        return true;
    }

    private static boolean isInsideAny(View[] parents, View child) {
        if (parents == null) return false;
        for (View parent : parents) {
            if (parent != null && isInside(parent, child)) return true;
        }
        return false;
    }

    private static boolean isInside(View parent, View child) {
        for (View view = child; view != null; ) {
            if (view == parent) return true;
            view = view.getParent() instanceof ViewGroup ? (View) view.getParent() : null;
        }
        return false;
    }
}
