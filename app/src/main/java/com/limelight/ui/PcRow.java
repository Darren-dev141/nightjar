package com.limelight.ui;

import android.content.Context;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.Outline;
import android.graphics.Paint;
import android.util.AttributeSet;
import android.view.View;
import android.view.ViewOutlineProvider;
import android.widget.AbsListView;
import android.widget.LinearLayout;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * A PC on the PCs page, the same on every form: one surface with the running game's cover or the PC's glyph, the name and one
 * status line, and under them its one action, its settings and More. The grid holds the focus and moves a selection over its
 * cards, so a card draws the app's ring itself: around the whole card, or around More once the D-pad has stepped onto it.
 */
public class PcRow extends LinearLayout {
    private final Paint lift = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final FocusRing ring;
    private final float radius;
    private final float controlRadius;
    private final int hover;
    private final int press;
    private RowHeight rowHeight;

    /** What the tallest card of a row needs. */
    public interface RowHeight {
        /** In pixels, for cards {@code width} pixels wide. */
        int at(int width);
    }

    public PcRow(Context context) {
        this(context, null);
    }

    public PcRow(Context context, AttributeSet attrs) {
        super(context, attrs);
        Resources res = context.getResources();
        setOrientation(VERTICAL);
        setClipChildren(false);
        setClipToPadding(false);
        radius = res.getDimension(R.dimen.nj_radius_group);
        controlRadius = res.getDimension(R.dimen.nj_radius_control);
        hover = MaterialColors.getColor(context, R.attr.glassHover, 0);
        press = MaterialColors.getColor(context, R.attr.glassPress, 0);
        ring = new FocusRing(context);
        setBackground(new GlassControlDrawable(context, GlassControlDrawable.Kind.GROUP, radius));
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) setDefaultFocusHighlightEnabled(false);
    }

    @Override
    protected void onFinishInflate() {
        super.onFinishInflate();
        View cover = findViewById(R.id.grid_cover_frame);
        if (cover == null) return;
        cover.setOutlineProvider(new ViewOutlineProvider() {
            @Override public void getOutline(View view, Outline outline) {
                outline.setRoundRect(0, 0, view.getWidth(), view.getHeight(), controlRadius);
            }
        });
        cover.setClipToOutline(true);
        // A picture drawn without the GPU knows no outline: the frame rounds itself there.
        if (cover instanceof RoundFrame) ((RoundFrame) cover).setRadius(controlRadius);
    }

    /** The cards beside this one are as high as it is: the grid itself would let a taller one cover the row under it. */
    public void setRowHeight(RowHeight rowHeight) {
        this.rowHeight = rowHeight;
        // The grid measures a recycled card again only when it asks, and its neighbours' words may have changed.
        forceLayout();
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        super.onMeasure(widthSpec, heightSpec);
        int row = rowHeight == null ? 0 : rowHeight.at(getMeasuredWidth());
        if (row > getMeasuredHeight()) super.onMeasure(widthSpec, MeasureSpec.makeMeasureSpec(row, MeasureSpec.EXACTLY));
    }

    /** The grid keeps a selection while focus is elsewhere; the ring is only for what the keys would act on now. */
    private boolean showsRing() {
        return isSelected() && getParent() instanceof AbsListView && ((AbsListView) getParent()).hasFocus();
    }

    /** More, while the D-pad stands on it instead of on the card. */
    private View marked() {
        if (!(getParent() instanceof AdaptiveGridView) || !((AdaptiveGridView) getParent()).isActionMarked()) return null;
        return findViewById(R.id.grid_more);
    }

    @Override
    public void setSelected(boolean selected) {
        boolean changed = selected != isSelected();
        super.setSelected(selected);
        if (changed) {
            // Its ring lies over the cards on either side.
            setTranslationZ(selected ? getResources().getDisplayMetrics().density : 0f);
            invalidate();
        }
    }

    @Override
    protected void drawableStateChanged() {
        super.drawableStateChanged();
        invalidate();
    }

    @Override
    protected void dispatchDraw(Canvas canvas) {
        int w = getWidth();
        int h = getHeight();
        if (isPressed() || isHovered()) {
            lift.setColor(isPressed() ? press : hover);
            canvas.drawRoundRect(0, 0, w, h, radius, radius, lift);
        }
        super.dispatchDraw(canvas);
        if (!showsRing()) return;
        View more = marked();
        if (more == null) {
            ring.drawRing(canvas, 0, 0, w, h, radius);
            return;
        }
        float left = more.getLeft();
        float top = more.getTop();
        for (View at = (View) more.getParent(); at != this; at = (View) at.getParent()) {
            left += at.getLeft();
            top += at.getTop();
        }
        ring.drawRing(canvas, left, top, left + more.getWidth(), top + more.getHeight(), controlRadius);
    }

    @Override
    public boolean hasOverlappingRendering() {
        return false;
    }

    /** For tests: whether the ring would draw now. */
    public boolean ringShown() {
        return showsRing();
    }
}
