package com.limelight.ui;

import android.content.Context;
import android.content.ContextWrapper;
import android.content.res.TypedArray;
import android.graphics.Color;
import android.util.AttributeSet;
import android.view.Gravity;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;

import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * The frame every page shares: one bar on top of a wide window, one across the bottom of a phone, with the same controls in the same
 * places whatever the page. Over Games and Work a phone also has the PC picker and Search at its top ({@code shellPhoneTop}). The
 * page's content is the first child, and {@link SafeAreaListener} tells it how much the window's own bars and these take from each
 * side. A page with a stage draws behind the top bar ({@code shellOverStage}), which is see-through until the page has scrolled
 * ({@link #setScrolled}). {@link ShellBar} fills the bar.
 */
public final class ShellFrame extends GlassHost {
    private static final int PHONE_TOP_LEAST_DP = 8;
    private final boolean overStage;
    private final boolean withPhoneTop;
    private final GlassForm form;
    private final PageMetrics metrics;
    private final int canvas;
    private View bar;
    private View phoneTop;
    private int barHeight;
    private int windowTop;
    private boolean scrolled;

    public ShellFrame(Context context) {
        this(context, null);
    }

    public ShellFrame(Context context, AttributeSet attrs) {
        super(context, attrs);
        TypedArray a = context.obtainStyledAttributes(attrs, R.styleable.ShellFrame);
        overStage = a.getBoolean(R.styleable.ShellFrame_shellOverStage, false);
        withPhoneTop = a.getBoolean(R.styleable.ShellFrame_shellPhoneTop, false);
        a.recycle();
        form = GlassForm.of(context);
        metrics = PageMetrics.of(context);
        canvas = MaterialColors.getColor(context, R.attr.glassCanvas, Color.BLACK);
        setBackgroundColor(canvas);
    }

    @Override
    protected void onFinishInflate() {
        super.onFinishInflate();
        // The bar keeps the app's size on a page that is compact on a TV: it must not change between its destinations.
        LayoutInflater inflater = LayoutInflater.from(full(getContext()));
        boolean phone = form == GlassForm.PHONE;
        if (phone && withPhoneTop) {
            phoneTop = inflater.inflate(R.layout.view_shell_phone_top, this, false);
            addView(phoneTop);
        }
        bar = inflater.inflate(phone ? R.layout.view_shell_bottom : R.layout.view_shell_top, this, false);
        barHeight = bar.getLayoutParams().height;
        ((LayoutParams) bar.getLayoutParams()).gravity = phone ? Gravity.BOTTOM : Gravity.TOP;
        addView(bar);
        if (!phone && !overStage) bar.setBackgroundColor(canvas);
    }

    private static Context full(Context context) {
        for (Context at = context; at instanceof ContextWrapper; at = ((ContextWrapper) at).getBaseContext()) {
            if (at instanceof NightjarActivity) return ((NightjarActivity) at).fullSizeContext();
        }
        return context;
    }

    /** The bar itself: on top of a wide window, at the foot of a phone. */
    public View bar() {
        return bar;
    }

    /** What holds the PC picker and Search: a phone's own top row, else the bar. */
    public View topRow() {
        return phoneTop != null ? phoneTop : form == GlassForm.PHONE ? null : bar;
    }

    /** The window's own inset at the top, which the bar stands under. */
    public int windowTop() {
        return windowTop;
    }

    /** A page that scrolls under the top bar tells it when it has left its start: the bar then stands on the canvas. */
    public void setScrolled(boolean now) {
        if (scrolled == now || form == GlassForm.PHONE || !overStage) return;
        scrolled = now;
        bar.setBackgroundColor(now ? canvas : Color.TRANSPARENT);
    }

    @Override
    void setSafeArea(int left, int top, int right, int bottom) {
        windowTop = top;
        if (bar == null) {
            super.setSafeArea(left, top, right, bottom);
            return;
        }
        ViewGroup.LayoutParams params = bar.getLayoutParams();
        if (form != GlassForm.PHONE) {
            bar.setPadding(left, top, right, 0);
            params.height = barHeight + top;
            bar.setLayoutParams(params);
            super.setSafeArea(left, top + barHeight, right, bottom);
            return;
        }
        WindowInsetsCompat insets = ViewCompat.getRootWindowInsets(this);
        // While someone types the keyboard has the bar's place.
        boolean typing = insets != null && insets.isVisible(WindowInsetsCompat.Type.ime());
        bar.setVisibility(typing ? GONE : VISIBLE);
        bar.setPadding(left, 0, right, bottom);
        params.height = barHeight + bottom;
        bar.setLayoutParams(params);
        int foot = top;
        if (phoneTop != null) {
            LayoutParams row = (LayoutParams) phoneTop.getLayoutParams();
            row.gravity = Gravity.TOP;
            row.setMargins(left + metrics.marginPx(), Math.max(top, metrics.px(PHONE_TOP_LEAST_DP)), right + metrics.marginPx(), 0);
            phoneTop.setLayoutParams(row);
            foot = row.topMargin + getResources().getDimensionPixelSize(R.dimen.touch_target);
        }
        super.setSafeArea(left, foot, right, typing ? bottom : bottom + barHeight);
    }
}
