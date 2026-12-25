/** Whether the focus ring around a view can be drawn whole: what clips between it and its window. */
package com.limelight.ui;

import static org.junit.Assert.assertTrue;

import android.graphics.Rect;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;

/** For tests. The ring stands {@link PageMetrics#ringReach} outside what it is around, so no container may cut there. */
public final class FocusRingReach {
    private FocusRingReach() {
    }

    public static void assertWhole(View view) {
        int reach = PageMetrics.ringReach(view.getContext());
        Rect ring = new Rect(-reach, -reach, view.getWidth() + reach, view.getHeight() + reach);
        View child = view;
        for (ViewParent parent = view.getParent(); parent instanceof ViewGroup; parent = child.getParent()) {
            ViewGroup group = (ViewGroup) parent;
            // A parent that clips its children cuts each at its own bounds, so the ring around anything inside it too.
            if (group.getClipChildren()) {
                assertTrue(view + ": the ring " + ring + " is cut by " + group + " at its child " + child,
                        ring.left >= 0 && ring.top >= 0 && ring.right <= child.getWidth() && ring.bottom <= child.getHeight());
            }
            ring.offset(child.getLeft() - group.getScrollX(), child.getTop() - group.getScrollY());
            if (group.getClipToPadding() && (group.getPaddingLeft() | group.getPaddingTop()) != 0 && group.isScrollContainer()) {
                assertTrue(view + ": the ring is cut at the padding of " + group, ring.left >= group.getPaddingLeft()
                        && ring.top >= group.getPaddingTop() && ring.right <= group.getWidth() - group.getPaddingRight()
                        && ring.bottom <= group.getHeight() - group.getPaddingBottom());
            }
            child = group;
        }
    }
}
