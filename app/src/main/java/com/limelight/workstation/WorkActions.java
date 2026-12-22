/** The Work page's actions: beside each other on a wide window, the ruby one over the others from edge to edge on a phone. */
package com.limelight.workstation;

import android.annotation.SuppressLint;
import android.content.Context;
import android.view.View;
import android.view.ViewGroup;

import com.limelight.R;
import com.limelight.ui.PageMetrics;

/** Its lines break where the next button no longer fits. On a phone each line fills the width and the first action has its own. */
@SuppressLint("ViewConstructor")
final class WorkActions extends ViewGroup {
    /** A phone in two hands: past this width the buttons keep their own. */
    private static final int FILLED_MOST_DP = 600;
    private final PageMetrics metrics;
    private final int gap;
    private boolean filled;

    WorkActions(Context context, View... actions) {
        super(context);
        metrics = PageMetrics.of(context);
        gap = getResources().getDimensionPixelSize(R.dimen.nj_space_s);
        setClipChildren(false);
        setClipToPadding(false);
        setSaveEnabled(false);
        setSaveFromParentEnabled(false);
        for (View action : actions) addView(action);
    }

    /** One past the last child of the line that starts at {@code from}. */
    private int lineEnd(int from, int room) {
        int used = 0;
        for (int i = from; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) continue;
            int with = used == 0 ? child.getMeasuredWidth() : used + gap + child.getMeasuredWidth();
            if (used > 0 && (with > room || filled && isFirst(from))) return i;
            used = with;
        }
        return getChildCount();
    }

    /** Whether no shown child stands before {@code index}. */
    private boolean isFirst(int index) {
        for (int i = 0; i < index; i++) if (getChildAt(i).getVisibility() != GONE) return false;
        return true;
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        int free = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
        boolean open = MeasureSpec.getMode(widthSpec) == MeasureSpec.UNSPECIFIED;
        int room = open ? Integer.MAX_VALUE / 4 : MeasureSpec.getSize(widthSpec);
        filled = !open && metrics.phone() && room <= metrics.px(FILLED_MOST_DP);
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() != GONE) child.measure(open ? free : MeasureSpec.makeMeasureSpec(room, MeasureSpec.AT_MOST), free);
        }
        int height = 0, widest = 0;
        for (int from = 0; from < getChildCount(); ) {
            int to = lineEnd(from, room), count = 0, used = 0, tall = 0;
            for (int i = from; i < to; i++) {
                View child = getChildAt(i);
                if (child.getVisibility() == GONE) continue;
                used += (count++ == 0 ? 0 : gap) + child.getMeasuredWidth();
            }
            int spare = filled ? Math.max(0, room - used) : 0;
            for (int i = from, left = count; i < to; i++) {
                View child = getChildAt(i);
                if (child.getVisibility() == GONE) continue;
                if (filled) {
                    int more = spare / left--;
                    spare -= more;
                    child.measure(MeasureSpec.makeMeasureSpec(child.getMeasuredWidth() + more, MeasureSpec.EXACTLY), free);
                }
                tall = Math.max(tall, child.getMeasuredHeight());
            }
            if (count > 0) {
                height += (height == 0 ? 0 : gap) + tall;
                widest = Math.max(widest, used);
            }
            from = to;
        }
        setMeasuredDimension(open ? widest : room, height);
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        boolean rtl = getLayoutDirection() == LAYOUT_DIRECTION_RTL;
        int room = r - l, y = 0;
        for (int from = 0; from < getChildCount(); ) {
            int to = lineEnd(from, room), x = 0, tall = 0;
            for (int i = from; i < to; i++) {
                if (getChildAt(i).getVisibility() != GONE) tall = Math.max(tall, getChildAt(i).getMeasuredHeight());
            }
            for (int i = from; i < to; i++) {
                View child = getChildAt(i);
                if (child.getVisibility() == GONE) continue;
                int width = child.getMeasuredWidth(), top = y + (tall - child.getMeasuredHeight()) / 2;
                int left = rtl ? room - x - width : x;
                child.layout(left, top, left + width, top + child.getMeasuredHeight());
                x += width + gap;
            }
            if (tall > 0) y += tall + gap;
            from = to;
        }
    }
}
