/**
 * The modules at the head of the Control Center ({@link ControlCenterDock}): up to eight names, four to a row, on one surface, the
 * chosen one on the neutral selected fill. A window too low for two rows has them in one that scrolls. A tap or a swipe chooses, and
 * so do the triggers and the D-pad's left and right; down and OK go on into the page. The D-pad has one stop here, the chosen module.
 */
package com.limelight.ui;

import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.drawable.GradientDrawable;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;

import androidx.core.content.ContextCompat;

import com.google.android.material.button.MaterialButton;
import com.limelight.R;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;

final class ControlCenterModules {
    /** Room for the focus ring around the outer cells, inside what the scroller clips. */
    private static final int RING_ROOM_DP = 8;

    private final Context context;
    private final FrameLayout surface;
    private final Scroller scroller;
    private final Grid grid;
    private final Map<String, MaterialButton> entries = new LinkedHashMap<>();
    private List<String> modules = new ArrayList<>();
    private String selected;
    private Consumer<String> onSelect;
    private Runnable onEnterPage;

    ControlCenterModules(Context context) {
        this.context = context;
        Resources res = context.getResources();
        float density = res.getDisplayMetrics().density;
        surface = new FrameLayout(context);
        surface.setClipChildren(false);
        surface.setClipToPadding(false);
        GradientDrawable fill = new GradientDrawable();
        fill.setCornerRadius(res.getDimension(R.dimen.nj_radius_control));
        if (AppTheme.isHighContrast(context)) {
            fill.setColor(ContextCompat.getColor(context, R.color.nj_hc_color_night));
            fill.setStroke(Math.round(2 * density), ContextCompat.getColor(context, R.color.nj_hc_color_rim));
        } else {
            fill.setColor(ContextCompat.getColor(context, R.color.nj_surface_control_center_rail_fill));
        }
        surface.setBackground(fill);

        scroller = new Scroller(context);
        scroller.setFillViewport(true);
        scroller.setHorizontalScrollBarEnabled(false);
        scroller.setOverScrollMode(View.OVER_SCROLL_NEVER);
        scroller.setFocusable(false);
        scroller.setClipToPadding(false);
        grid = new Grid(context);
        scroller.addView(grid, new FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT));
        surface.addView(scroller, new FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT));
        place();
    }

    /** One row fades at the surface's own edges; two reach a little past them, for the ring around an outer cell. */
    private void place() {
        int pad = context.getResources().getDimensionPixelSize(R.dimen.control_center_module_pad);
        int room = Math.round(RING_ROOM_DP * context.getResources().getDisplayMetrics().density);
        int beside = grid.oneRow ? 0 : room;
        scroller.setPadding(beside, room, beside, room);
        FrameLayout.LayoutParams inside = (FrameLayout.LayoutParams) scroller.getLayoutParams();
        inside.setMargins(grid.oneRow ? 0 : pad - room, pad - room, grid.oneRow ? 0 : pad - room, pad - room);
        scroller.setLayoutParams(inside);
    }

    View view() {
        return surface;
    }

    /** Two rows of four where the window has the height for them, else one that scrolls. */
    void setOneRow(boolean oneRow) {
        if (grid.oneRow == oneRow) return;
        grid.oneRow = oneRow;
        scroller.setHorizontalFadingEdgeEnabled(oneRow);
        scroller.setFadingEdgeLength(oneRow ? Math.round(24 * context.getResources().getDisplayMetrics().density) : 0);
        place();
        grid.requestLayout();
        scroller.post(this::reveal);
    }

    void setCallbacks(Consumer<String> onSelect, Runnable onEnterPage) {
        this.onSelect = onSelect;
        this.onEnterPage = onEnterPage;
    }

    void setModules(List<String> shown, String selected) {
        this.selected = selected;
        if (!shown.equals(modules)) {
            modules = new ArrayList<>(shown);
            rebuild();
        } else {
            mark();
        }
    }

    MaterialButton entry(String module) {
        return entries.get(module);
    }

    boolean isFocused(View currentFocus) {
        return currentFocus != null && currentFocus.getParent() == grid;
    }

    void focusSelected(View panel) {
        MaterialButton entry = entries.get(selected);
        if (entry != null && !panel.isInTouchMode()) entry.requestFocus();
    }

    private void rebuild() {
        boolean had = isFocused(grid.findFocus());
        grid.removeAllViews();
        entries.clear();
        for (String module : modules) {
            MaterialButton cell = cell(module);
            grid.addView(cell);
            entries.put(module, cell);
        }
        mark();
        if (had) focusSelected(surface);
    }

    private MaterialButton cell(String module) {
        Resources res = context.getResources();
        int name = ControlCenterCards.label(module);
        CharSequence text = name == 0 ? module : context.getString(name);
        MaterialButton cell = new MaterialButton(context, null, androidx.appcompat.R.attr.borderlessButtonStyle);
        cell.setText(text);
        cell.setAllCaps(false);
        cell.setTextAppearance(context, R.style.TextAppearance_Nightjar_Name);
        cell.setTextColor(new ColorStateList(new int[][] {new int[] {android.R.attr.state_selected}, new int[] {}},
                new int[] {ContextCompat.getColor(context, R.color.nj_color_on_selected),
                        ContextCompat.getColor(context, R.color.nj_surface_control_center_label_secondary)}));
        cell.setMaxLines(1);
        cell.setEllipsize(TextUtils.TruncateAt.END);
        cell.setGravity(Gravity.CENTER);
        cell.setMinHeight(0);
        cell.setMinimumHeight(0);
        cell.setMinWidth(0);
        cell.setMinimumWidth(0);
        cell.setInsetTop(0);
        cell.setInsetBottom(0);
        cell.setPadding(0, 0, 0, 0);
        cell.setBackground(new ControlCenterCards.Tint(context, ControlCenterCards.Tint.Kind.MODULE, res.getDimension(R.dimen.nj_radius_tab_inset)));
        cell.setStateListAnimator(null);
        cell.setContentDescription(text);
        cell.setTag(module);
        cell.setOnClickListener(pressed -> {
            if (module.equals(selected)) {
                if (!surface.isInTouchMode() && onEnterPage != null) onEnterPage.run();
            } else if (onSelect != null) {
                onSelect.accept(module);
            }
        });
        return cell;
    }

    private void mark() {
        for (Map.Entry<String, MaterialButton> item : entries.entrySet()) {
            boolean on = item.getKey().equals(selected);
            item.getValue().setSelected(on);
            // One stop for the D-pad: up from the page always lands on the chosen module.
            item.getValue().setFocusable(on);
        }
        scroller.post(this::reveal);
    }

    private void reveal() {
        MaterialButton entry = entries.get(selected);
        if (entry == null || !grid.oneRow) {
            scroller.scrollTo(0, 0);
            return;
        }
        scroller.scrollTo(Math.max(0, entry.getLeft() - (scroller.getWidth() - entry.getWidth()) / 2), 0);
    }

    /** Left and right step through the modules in their order, whatever row they stand in; down and OK go into the page. */
    boolean onKey(View panel, int key, boolean down, boolean first, Consumer<Boolean> onStep) {
        boolean rtl = panel.getLayoutDirection() == View.LAYOUT_DIRECTION_RTL;
        int back = rtl ? KeyEvent.KEYCODE_DPAD_RIGHT : KeyEvent.KEYCODE_DPAD_LEFT;
        int forward = rtl ? KeyEvent.KEYCODE_DPAD_LEFT : KeyEvent.KEYCODE_DPAD_RIGHT;
        if (key == back || key == forward) {
            if (down && onStep != null) onStep.accept(key == forward);
            return true;
        }
        if (key == KeyEvent.KEYCODE_DPAD_DOWN || key == KeyEvent.KEYCODE_DPAD_CENTER
                || key == KeyEvent.KEYCODE_ENTER || key == KeyEvent.KEYCODE_NUMPAD_ENTER
                || key == KeyEvent.KEYCODE_BUTTON_A) {
            if (first && onEnterPage != null) {
                Haptics.feedback(panel, Haptics.Event.CONFIRM);
                onEnterPage.run();
            }
            return true;
        }
        return false;
    }

    /**
     * Scrolls the one row of a low window. Two rows are as wide as it is, so they are measured with that width: a scroller asks its
     * child without one first and takes its own height from the answer, and how many rows there are depends on the width.
     */
    private static final class Scroller extends HorizontalScrollView {
        Scroller(Context context) {
            super(context);
        }

        @Override
        protected void measureChildWithMargins(View child, int widthSpec, int widthUsed, int heightSpec, int heightUsed) {
            if (((Grid) child).oneRow || MeasureSpec.getMode(widthSpec) == MeasureSpec.UNSPECIFIED) {
                super.measureChildWithMargins(child, widthSpec, widthUsed, heightSpec, heightUsed);
                return;
            }
            int width = Math.max(0, MeasureSpec.getSize(widthSpec) - getPaddingLeft() - getPaddingRight());
            child.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED));
        }

        /** Nothing around it clips, for the rings: without this the names further on would stand over the game. */
        @Override
        public void draw(Canvas canvas) {
            int saved = canvas.save();
            if (((Grid) getChildAt(0)).oneRow) {
                int ring = getPaddingTop();
                int left = getScrollX() - (canScrollHorizontally(-1) ? 0 : ring);
                int right = getScrollX() + getWidth() + (canScrollHorizontally(1) ? 0 : ring);
                canvas.clipRect(left, 0, right, getHeight());
            }
            super.draw(canvas);
            canvas.restoreToCount(saved);
        }
    }

    /**
     * The cells. A column is as wide as its longest name needs and shares what is left with the others; names too long for that get
     * smaller together, and where that is not enough, as with very large type, there are fewer to a row.
     */
    private static final class Grid extends ViewGroup {
        private static final int COLUMNS = 4;
        /** The smallest a name gets, as a part of its own size; on a TV none does. */
        private static final float LEAST = .86f;
        private final int gap, cellHeight, side, rowSide, pad;
        private final float textSize, least;
        private boolean oneRow;
        private int columns = 1, high;
        private int[] widths = new int[0];

        Grid(Context context) {
            super(context);
            Resources res = context.getResources();
            float density = res.getDisplayMetrics().density;
            gap = res.getDimensionPixelSize(R.dimen.control_center_module_gap);
            cellHeight = res.getDimensionPixelSize(R.dimen.control_center_module);
            side = Math.round(4 * density);
            rowSide = Math.round(14 * density);
            pad = res.getDimensionPixelSize(R.dimen.control_center_module_pad);
            textSize = res.getDimension(R.dimen.nj_type_sub_size);
            least = ControlCenterCards.television(context) ? textSize : textSize * LEAST;
            setClipChildren(false);
            setClipToPadding(false);
            setChildrenDrawingOrderEnabled(true);
        }

        /** The focused cell last: its ring lies over its neighbours. */
        @Override
        protected int getChildDrawingOrder(int count, int position) {
            View focused = getFocusedChild();
            int at = focused == null ? -1 : indexOfChild(focused);
            if (at < 0 || position < at) return position;
            return position == count - 1 ? at : position + 1;
        }

        private float name(int index) {
            MaterialButton cell = (MaterialButton) getChildAt(index);
            android.text.TextPaint paint = new android.text.TextPaint(cell.getPaint());
            paint.setTextSize(textSize);
            return (float) Math.ceil(paint.measureText(cell.getText().toString()));
        }

        /** The columns' widths for this many to a row at this size of the names, or null when they do not fit. */
        private int[] fit(int columns, int room, float scale) {
            int[] wide = new int[columns];
            for (int i = 0; i < getChildCount(); i++) {
                int column = i % columns;
                wide[column] = Math.max(wide[column], (int) Math.ceil(name(i) * scale) + 2 * side);
            }
            int free = room - gap * (columns - 1);
            int even = free / columns;
            // Columns alike while every name fits; else a longer one takes from those that have room to spare.
            int over = 0, spare = 0;
            for (int w : wide) {
                over += Math.max(0, w - even);
                spare += Math.max(0, even - w);
            }
            if (over > spare) return null;
            int[] out = new int[columns];
            for (int c = 0; c < columns; c++) {
                out[c] = wide[c] >= even || spare == 0 ? Math.max(wide[c], over == 0 ? even : wide[c])
                        : even - (int) Math.ceil(over * (even - wide[c]) / (float) spare);
            }
            return out;
        }

        @Override
        protected void onMeasure(int widthSpec, int heightSpec) {
            int count = getChildCount();
            boolean bounded = MeasureSpec.getMode(widthSpec) == MeasureSpec.EXACTLY;
            int room = MeasureSpec.getSize(widthSpec);
            float size = textSize;
            high = Math.max(cellHeight, Math.round(textSize * 1.4f) + 2 * side);
            if (count == 0) {
                setMeasuredDimension(bounded ? room : 0, 0);
                return;
            }
            if (oneRow) {
                columns = count;
                widths = new int[count];
                int all = 2 * pad + gap * (count - 1);
                for (int i = 0; i < count; i++) all += widths[i] = Math.max(high, Math.round(name(i)) + 2 * rowSide);
                if (bounded && all < room) for (int i = 0; i < count; i++) widths[i] += (room - all) / count;
                room = Math.max(all, bounded ? room : 0);
            } else if (!bounded) {
                // Asked how wide it would be: as wide as there is room.
                setMeasuredDimension(0, high);
                return;
            } else {
                int[] found = null;
                for (columns = Math.min(COLUMNS, count); columns >= 1; columns--) {
                    for (float scale = 1f; found == null && textSize * scale >= least - .01f; scale -= .02f) {
                        found = fit(columns, room, scale);
                        if (found != null) size = textSize * scale;
                    }
                    if (found != null || columns == 1) break;
                }
                widths = found != null ? found : new int[] {room};
            }
            for (int i = 0; i < count; i++) {
                MaterialButton cell = (MaterialButton) getChildAt(i);
                if (Math.abs(cell.getTextSize() - size) > .1f) cell.setTextSize(TypedValue.COMPLEX_UNIT_PX, size);
                cell.measure(MeasureSpec.makeMeasureSpec(widths[i % columns], MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(high, MeasureSpec.EXACTLY));
            }
            int rows = (count + columns - 1) / columns;
            setMeasuredDimension(room, rows * high + (rows - 1) * gap);
        }

        @Override
        protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
            boolean rtl = getLayoutDirection() == LAYOUT_DIRECTION_RTL;
            int x = 0;
            for (int i = 0; i < getChildCount(); i++) {
                if (i % columns == 0) x = oneRow ? pad : 0;
                View cell = getChildAt(i);
                int y = i / columns * (high + gap);
                int at = rtl ? right - left - x - cell.getMeasuredWidth() : x;
                cell.layout(at, y, at + cell.getMeasuredWidth(), y + high);
                x += cell.getMeasuredWidth() + gap;
            }
        }
    }
}
