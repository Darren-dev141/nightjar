package com.limelight.ui;

import android.app.Activity;
import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Resources;
import android.graphics.Rect;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import androidx.activity.ComponentActivity;
import androidx.activity.OnBackPressedCallback;
import androidx.annotation.DrawableRes;
import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;

import com.google.android.material.button.MaterialButton;
import com.google.android.material.color.MaterialColors;
import com.limelight.R;

import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;

/**
 * The menu a filter or sort button drops: rows on one floating panel in the page's own theme, the chosen one on the selected fill
 * with a check. It keeps D-pad focus and accessibility inside, takes taps beside it without passing them to the covers behind,
 * stops {@link NightjarActivity}'s shoulder and trigger tab switching while open and gives focus back to its button.
 */
public final class GlassFilterPopover {
    /** One selectable option row inside the popover. */
    public static final class Option {
        public final String key;
        public final CharSequence label;
        public final String badge;
        @DrawableRes public final int iconRes;
        public final boolean selected;

        public Option(String key, CharSequence label, String badge, @DrawableRes int iconRes, boolean selected) {
            this.key = key;
            this.label = label;
            this.badge = badge;
            this.iconRes = iconRes;
            this.selected = selected;
        }
    }

    private static final class BlockedSibling {
        final View view;
        final int prevFocusability;
        final int prevA11y;

        BlockedSibling(View view, int prevFocusability, int prevA11y) {
            this.view = view;
            this.prevFocusability = prevFocusability;
            this.prevA11y = prevA11y;
        }
    }

    private final Activity activity;
    private final FrameLayout root;
    private final FrameLayout overlay;
    private final View anchor;
    private final List<BlockedSibling> blockedSiblings;
    private final Runnable onDismiss;
    private OnBackPressedCallback backCallback;
    private boolean dismissed;

    private GlassFilterPopover(Activity activity, FrameLayout root, FrameLayout overlay, View anchor,
                               List<BlockedSibling> blockedSiblings, Runnable onDismiss) {
        this.activity = activity;
        this.root = root;
        this.overlay = overlay;
        this.anchor = anchor;
        this.blockedSiblings = blockedSiblings;
        this.onDismiss = onDismiss;
    }

    /** The button that drops the menu: a control with a chevron, on the selected fill while its menu is open. */
    public static void styleTrigger(MaterialButton button, boolean open) {
        Context context = button.getContext();
        int ink = MaterialColors.getColor(context, com.google.android.material.R.attr.colorOnSurface, 0);
        button.setBackgroundTintList(null);
        button.setIconResource(open ? R.drawable.ic_glass_up : R.drawable.ic_glass_down);
        GlassControlDrawable background = new GlassControlDrawable(context, GlassControlDrawable.Kind.CONTROL,
                context.getResources().getDimension(R.dimen.nj_radius_control));
        background.setHeld(open);
        button.setBackground(background);
        button.setStateListAnimator(Motion.press(context));
        button.setTextColor(ink);
        button.setIconTint(ColorStateList.valueOf(ink));
        button.setElevation(0f);
    }

    /** Shows the menu below {@code anchor}. */
    public static GlassFilterPopover show(Activity activity, View anchor, List<Option> options,
                                          Consumer<Option> onChoose, Runnable onDismiss) {
        FrameLayout root = activity.findViewById(android.R.id.content);
        Resources res = activity.getResources();
        float density = res.getDisplayMetrics().density;
        int ink = MaterialColors.getColor(activity, com.google.android.material.R.attr.colorOnSurface, 0);
        int inkSecondary = MaterialColors.getColor(activity, com.google.android.material.R.attr.colorOnSurfaceVariant, 0);

        // Block focus & accessibility on background siblings so D-pad / screen reader stays strictly trapped in popover.
        List<BlockedSibling> blocked = new ArrayList<>();
        for (int i = 0; i < root.getChildCount(); i++) {
            View child = root.getChildAt(i);
            int prevFocusability = child instanceof ViewGroup ? ((ViewGroup) child).getDescendantFocusability() : 0;
            int prevA11y = child.getImportantForAccessibility();
            blocked.add(new BlockedSibling(child, prevFocusability, prevA11y));
            if (child instanceof ViewGroup) {
                ((ViewGroup) child).setDescendantFocusability(ViewGroup.FOCUS_BLOCK_DESCENDANTS);
            }
            child.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        }
        if (activity instanceof NightjarActivity) {
            ((NightjarActivity) activity).setBlockingOverlay(true);
        }

        final GlassFilterPopover[] holder = new GlassFilterPopover[1];
        final LinearLayout card = new LinearLayout(activity);

        // Takes all outside touches and the Back, B and Esc keys, so nothing reaches the covers behind.
        FrameLayout overlay = new FrameLayout(activity) {
            private final Rect cardHit = new Rect();

            @Override
            public boolean dispatchTouchEvent(MotionEvent ev) {
                if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) {
                    card.getHitRect(cardHit);
                    if (!cardHit.contains(Math.round(ev.getX()), Math.round(ev.getY()))) {
                        if (holder[0] != null) holder[0].dismiss();
                        return true;
                    }
                }
                return super.dispatchTouchEvent(ev);
            }

            @Override
            public boolean onTouchEvent(MotionEvent event) {
                return true;
            }

            @Override
            public boolean dispatchKeyEvent(KeyEvent event) {
                int code = event.getKeyCode();
                if (code == KeyEvent.KEYCODE_BACK || code == KeyEvent.KEYCODE_BUTTON_B || code == KeyEvent.KEYCODE_ESCAPE) {
                    if (event.getAction() == KeyEvent.ACTION_UP && holder[0] != null) {
                        holder[0].dismiss();
                    }
                    return true;
                }
                if (code == KeyEvent.KEYCODE_BUTTON_L1 || code == KeyEvent.KEYCODE_BUTTON_R1
                        || code == KeyEvent.KEYCODE_BUTTON_L2 || code == KeyEvent.KEYCODE_BUTTON_R2) {
                    return true;
                }
                return super.dispatchKeyEvent(event);
            }
        };
        overlay.setId(R.id.glass_filter_popover_overlay);
        overlay.setClickable(true);
        overlay.setFocusable(false);

        GlassFilterPopover popover = new GlassFilterPopover(activity, root, overlay, anchor, blocked, onDismiss);
        holder[0] = popover;

        if (anchor instanceof MaterialButton) {
            styleTrigger((MaterialButton) anchor, true);
        }

        card.setId(R.id.glass_filter_popover_card);
        card.setOrientation(LinearLayout.VERTICAL);
        int pad = Math.round(8f * density);
        card.setBackground(GlassPanelDrawable.menuOnPage(activity));
        card.setElevation(12f * density);

        ScrollView scroll = new ScrollView(activity);
        scroll.setVerticalScrollBarEnabled(false);
        scroll.setOverScrollMode(View.OVER_SCROLL_NEVER);
        LinearLayout list = new LinearLayout(activity);
        list.setOrientation(LinearLayout.VERTICAL);
        list.setPadding(pad, pad, pad, pad);
        list.setClipToPadding(false);
        list.setClipChildren(false);
        scroll.addView(list, new ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        card.addView(scroll, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        View firstFocus = null;
        int rowHeight = Math.round(48f * density);
        int rowPadH = Math.round(12f * density);
        List<View> rows = new ArrayList<>(options.size());
        CharSequence paneTitle = anchor instanceof TextView && ((TextView) anchor).getText().length() > 0
                ? ((TextView) anchor).getText()
                : (anchor != null && anchor.getContentDescription() != null
                        ? anchor.getContentDescription() : activity.getString(R.string.console_all_games_title));
        ViewCompat.setAccessibilityPaneTitle(card, paneTitle);

        for (int i = 0; i < options.size(); i++) {
            Option option = options.get(i);
            LinearLayout row = new LinearLayout(activity);
            row.setId(View.generateViewId());
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setGravity(Gravity.CENTER_VERTICAL);
            row.setMinimumHeight(rowHeight);
            row.setPadding(rowPadH, Math.round(10f * density), rowPadH, Math.round(10f * density));
            row.setClickable(true);
            row.setFocusable(true);
            row.setTag(option.key);
            row.setSelected(option.selected);
            row.setBackground(new GlassControlDrawable(activity, GlassControlDrawable.Kind.ROW, res.getDimension(R.dimen.nj_radius_control)));

            if (option.iconRes != 0) {
                ImageView icon = new ImageView(activity);
                icon.setImageResource(option.iconRes);
                icon.setImageTintList(ColorStateList.valueOf(ink));
                icon.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
                LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(
                        Math.round(19f * density), Math.round(19f * density));
                iconLp.setMarginEnd(Math.round(12f * density));
                row.addView(icon, iconLp);
            }

            TextView label = new TextView(activity);
            label.setText(option.label);
            label.setTextAppearance(activity, R.style.TextAppearance_Nightjar_Label);
            label.setTextColor(ink);
            label.setSingleLine(true);
            label.setEllipsize(android.text.TextUtils.TruncateAt.END);
            LinearLayout.LayoutParams labelLp = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
            row.addView(label, labelLp);

            if (option.badge != null && !option.badge.isEmpty()) {
                TextView count = new TextView(activity);
                count.setText(option.badge);
                count.setTextAppearance(activity, R.style.TextAppearance_Nightjar_Supporting);
                count.setTextColor(inkSecondary);
                count.setFontFeatureSettings("tnum");
                count.setGravity(Gravity.END | Gravity.CENTER_VERTICAL);
                LinearLayout.LayoutParams countLp = new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
                countLp.setMarginStart(Math.round(12f * density));
                row.addView(count, countLp);
            }

            row.setOnClickListener(v -> {
                Haptics.feedback(v, Haptics.Event.CONFIRM);
                popover.dismiss();
                if (onChoose != null) onChoose.accept(option);
            });

            // Trap horizontal focus strictly inside the popover rows.
            row.setNextFocusLeftId(row.getId());
            row.setNextFocusRightId(row.getId());

            LinearLayout.LayoutParams rowLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            if (i > 0) rowLp.topMargin = Math.round(2f * density);
            list.addView(row, rowLp);
            rows.add(row);

            if (option.selected || firstFocus == null) firstFocus = row;
        }
        if (!rows.isEmpty()) {
            rows.get(0).setNextFocusUpId(rows.get(0).getId());
            View last = rows.get(rows.size() - 1);
            last.setNextFocusDownId(last.getId());
        }

        int screenW = res.getDisplayMetrics().widthPixels;
        int screenH = res.getDisplayMetrics().heightPixels;
        WindowInsetsCompat rootInsets = ViewCompat.getRootWindowInsets(root);
        Insets safe = rootInsets == null ? Insets.NONE
                : rootInsets.getInsets(WindowInsetsCompat.Type.systemBars() | WindowInsetsCompat.Type.displayCutout());
        int margin = Math.round(16f * density);
        int usableW = Math.max(Math.round(220f * density), screenW - safe.left - safe.right - margin * 2);
        int cardW = Math.min(Math.round(284f * density), usableW);

        int[] rootLoc = new int[2];
        int[] anchorLoc = new int[2];
        root.getLocationInWindow(rootLoc);
        if (anchor != null) anchor.getLocationInWindow(anchorLoc);
        int minLeft = safe.left + margin;
        int maxLeft = Math.max(minLeft, screenW - safe.right - cardW - margin);
        int left = anchor == null ? minLeft : Math.max(minLeft, Math.min(anchorLoc[0] - rootLoc[0], maxLeft));
        int minTop = safe.top + margin;
        int maxTop = Math.max(minTop, screenH - safe.bottom - Math.round(180f * density));
        int top = anchor == null ? Math.max(minTop, Math.round(96f * density))
                : Math.max(minTop, Math.min(anchorLoc[1] - rootLoc[1] + anchor.getHeight() + Math.round(8f * density), maxTop));
        int maxH = Math.min(Math.round(screenH * 0.58f),
                Math.max(Math.round(180f * density), screenH - safe.bottom - top - margin));

        FrameLayout.LayoutParams cardLp = new FrameLayout.LayoutParams(cardW, ViewGroup.LayoutParams.WRAP_CONTENT);
        cardLp.leftMargin = left;
        cardLp.topMargin = top;
        overlay.addView(card, cardLp);

        // Clamp tall lists cleanly within screen bounds.
        card.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> {
            if (b - t > maxH) {
                ViewGroup.LayoutParams lp = card.getLayoutParams();
                if (lp.height != maxH) {
                    lp.height = maxH;
                    card.setLayoutParams(lp);
                }
            }
        });

        root.addView(overlay, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        if (Motion.canAnimate(activity)) {
            card.setTranslationY(-10f * density);
            card.setAlpha(0f);
            card.animate().alpha(1f).setDuration(120).start();
            Springs.translationY(card, 0f, Springs.Kind.SHEET);
        }

        if (activity instanceof ComponentActivity) {
            popover.backCallback = new OnBackPressedCallback(true) {
                @Override public void handleOnBackPressed() {
                    popover.dismiss();
                }
            };
            ((ComponentActivity) activity).getOnBackPressedDispatcher().addCallback(popover.backCallback);
        }
        if (firstFocus != null) {
            firstFocus.requestFocus();
        }
        return popover;
    }

    /** True while this popover overlay is attached and showing. */
    public boolean isShowing() {
        return !dismissed && overlay.getParent() != null;
    }

    /** Dismisses the popover cleanly, restores blocked siblings, resets trigger styling, and returns focus to {@code anchor}. */
    public void dismiss() {
        if (dismissed) return;
        dismissed = true;
        if (backCallback != null) {
            backCallback.remove();
            backCallback = null;
        }
        root.removeView(overlay);
        for (BlockedSibling s : blockedSiblings) {
            if (s.view instanceof ViewGroup) {
                ((ViewGroup) s.view).setDescendantFocusability(s.prevFocusability);
            }
            s.view.setImportantForAccessibility(s.prevA11y);
        }
        blockedSiblings.clear();
        if (activity instanceof NightjarActivity) {
            ((NightjarActivity) activity).setBlockingOverlay(false);
        }
        if (anchor instanceof MaterialButton) {
            styleTrigger((MaterialButton) anchor, false);
        }
        if (anchor != null && anchor.isAttachedToWindow()) {
            anchor.requestFocus();
        }
        if (onDismiss != null) onDismiss.run();
    }
}
