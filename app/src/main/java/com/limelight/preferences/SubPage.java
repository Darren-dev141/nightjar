package com.limelight.preferences;

import android.content.Intent;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.TextView;

import androidx.annotation.LayoutRes;
import androidx.annotation.StringRes;
import androidx.appcompat.app.AppCompatActivity;
import androidx.lifecycle.Lifecycle;
import androidx.lifecycle.LifecycleEventObserver;

import com.google.android.material.appbar.MaterialToolbar;
import com.google.android.material.color.MaterialColors;
import com.limelight.R;
import com.limelight.ui.ContentFrame;
import com.limelight.ui.GlassForm;
import com.limelight.ui.GlassHost;
import com.limelight.ui.Haptics;
import com.limelight.ui.PageMetrics;
import com.limelight.ui.ShellBar;
import com.limelight.ui.ShellFrame;
import com.limelight.ui.TopAppBar;

/**
 * A page below the top level, built like Settings: the way back and the page's name in one line, then one column of rows. The pages
 * under Settings have the frame's bar ({@link #inFrame}). The controller pages have none, since they hear every button of the
 * controller and L1 or R1 would leave them, and neither do the pages other apps and the launcher open ({@link #alone}).
 */
public final class SubPage {
    /** Asks before the page is left, for one with changes that are not saved: it runs {@code then} once it may go. */
    interface Leaving {
        void leave(Runnable then);
    }

    /** Between the frame's bar, or the window's own, and a page's head. */
    static final int OVER_PAGE_DP = 8;
    private static final int TV_OVERSCAN_DP = 24;

    private SubPage() {
    }

    /** Shows a page with the frame's bar and returns the area under its head. {@code up} runs for the way back. */
    public static FrameLayout inFrame(AppCompatActivity activity, @StringRes int title, Runnable up) {
        return show(activity, R.layout.activity_sub_page, title, up);
    }

    /** The same without the bar. */
    public static FrameLayout alone(AppCompatActivity activity, @StringRes int title, Runnable up) {
        return show(activity, R.layout.activity_sub_page_alone, title, up);
    }

    private static FrameLayout show(AppCompatActivity activity, @LayoutRes int layout, @StringRes int title, Runnable up) {
        activity.setContentView(layout);
        MaterialToolbar head = TopAppBar.configure(activity, R.id.page_toolbar, activity.getString(title), 0);
        TopAppBar.setUpNavigation(head, R.id.page_navigate_up, view -> up.run());
        place(activity, head, Runnable::run);
        return activity.findViewById(R.id.page_content);
    }

    /** Gives {@code head}, whose title and way back are set, its look, and puts the page of an own layout in the frame. */
    static void place(AppCompatActivity activity, MaterialToolbar head, Leaving leaving) {
        GlassHost host = activity.findViewById(R.id.glass_host);
        dress(head);
        boolean bar = host instanceof ShellFrame;
        if (bar) fillBar(activity, leaving);
        PageMetrics metrics = PageMetrics.of(activity);
        ContentFrame page = (ContentFrame) host.getChildAt(0);
        // The rows keep a gutter of their own, which their focus rings stand in: the page's margin is what is left of it.
        int gutter = activity.getResources().getDimensionPixelSize(R.dimen.screen_gutter);
        page.setMaxContentWidth(activity.getResources().getDimensionPixelSize(R.dimen.nj_layout_settings_max_width) + 2 * gutter);
        int side = Math.max(0, metrics.marginPx() - gutter);
        int over = metrics.px(OVER_PAGE_DP);
        // The bar already stands clear of a TV's edges.
        int overscan = !bar && metrics.form == GlassForm.TELEVISION ? metrics.px(TV_OVERSCAN_DP) : 0;
        host.setSafeAreaListener((left, top, right, bottom) -> page.setPadding(left + side,
                (metrics.phone() ? Math.max(top, over) : top + over) + overscan, right + side, bottom + overscan));
    }

    private static void fillBar(AppCompatActivity activity, Leaving leaving) {
        ShellBar.install(activity, ShellBar.Destination.SETTINGS);
        for (ShellBar.Destination destination : ShellBar.Destination.values()) {
            View item = activity.findViewById(destination.buttonId);
            if (item == null) continue;
            item.setOnClickListener(view -> {
                Haptics.perform(view, Haptics.Kind.NAVIGATION);
                leaving.leave(() -> {
                    if (destination == ShellBar.Destination.SETTINGS) toSettings(activity);
                    else ShellBar.open(activity, ShellBar.Destination.SETTINGS, destination);
                });
            });
        }
        // The PC and the library it names can change while another page is in front.
        activity.getLifecycle().addObserver((LifecycleEventObserver) (owner, event) -> {
            if (event == Lifecycle.Event.ON_RESUME) ShellBar.refresh(activity);
        });
    }

    /** Up to Settings: the page is under this one, or starts now. */
    private static void toSettings(AppCompatActivity activity) {
        activity.startActivity(ShellBar.intentFor(activity, ShellBar.Destination.SETTINGS)
                .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP));
        activity.finish();
    }

    /** The bar's toolbar as a page's head: a control for the way back and a large title, on two lines where it needs them. */
    private static void dress(MaterialToolbar head) {
        android.content.res.Resources res = head.getResources();
        int gutter = res.getDimensionPixelSize(R.dimen.screen_gutter);
        head.setMinimumHeight(res.getDimensionPixelSize(R.dimen.touch_target));
        head.setPaddingRelative(gutter, 0, gutter, 0);
        head.setContentInsetStartWithNavigation(0);
        head.setTitleMargin(res.getDimensionPixelSize(R.dimen.space_m), 0, res.getDimensionPixelSize(R.dimen.space_s), 0);
        head.setTitleTextAppearance(head.getContext(), R.style.TextAppearance_Nightjar_Glass_LargeTitle);
        head.setTitleTextColor(MaterialColors.getColor(head, com.google.android.material.R.attr.colorOnSurface));
        // The way back's focus ring stands outside it.
        head.setClipChildren(false);
        head.setClipToPadding(false);
        for (int i = 0; i < head.getChildCount(); i++) {
            View child = head.getChildAt(i);
            if (child instanceof android.widget.ImageButton) {
                child.setBackgroundResource(R.drawable.button_control);
                if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) child.setDefaultFocusHighlightEnabled(false);
            } else if (child instanceof TextView && android.text.TextUtils.equals(((TextView) child).getText(), head.getTitle())) {
                ((TextView) child).setSingleLine(false);
                ((TextView) child).setMaxLines(2);
                androidx.core.view.ViewCompat.setAccessibilityHeading(child, true);
            }
        }
    }
}
