package com.limelight.ui;

import android.content.Context;
import android.graphics.Canvas;
import android.view.View;
import android.view.ViewGroup;

import com.google.android.material.button.MaterialButton;
import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * The stream menu's grid, compact like desktop Nightjar's: tiles in equal columns, every tile in a row as tall as
 * the tallest. As many columns as fit while each tile stays wide enough for its label (six at most on a handheld,
 * four on a TV), at least two.
 */
public final class TileGrid extends ViewGroup {
    /** Desktop Nightjar's columns; a TV's grid keeps them. */
    public static final int COLUMNS = 4;
    private final int gap;
    private final int maxColumns;
    private final int minTile;
    private int columns = COLUMNS;
    private boolean capsShown = true;

    /** The stream menu's grid, sized by {@code dimens_stream_menu} for this device. */
    public TileGrid(Context context) {
        this(context, context.getResources().getDimensionPixelSize(R.dimen.stream_tile_gap),
                context.getResources().getInteger(R.integer.stream_tile_columns),
                Math.round(context.getResources().getDimension(R.dimen.stream_tile_min_width) / context.getResources().getDisplayMetrics().density));
    }

    /** {@code maxColumns} tiles to a row while each stays at least {@code minTileDp} wide at this font size. */
    public TileGrid(Context context, int gap, int maxColumns, int minTileDp) {
        super(context);
        setChildrenDrawingOrderEnabled(true);
        this.gap = gap;
        this.maxColumns = maxColumns;
        float scale = context.getResources().getConfiguration().fontScale;
        minTile = Math.round(minTileDp * Math.max(1f, scale) * context.getResources().getDisplayMetrics().density);
    }

    /** The gap between tiles, in pixels. */
    public int gap() {
        return gap;
    }

    /** How many tiles share a row now. */
    public int columns() {
        return columns;
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        int width = MeasureSpec.getSize(widthSpec);
        int room = width - getPaddingLeft() - getPaddingRight();
        columns = maxColumns;
        while (columns > 2 && (room - gap * (columns - 1)) / columns < minTile) columns--;
        int columnWidth = Math.max(0, (room - gap * (columns - 1)) / columns);
        int count = getChildCount();
        int height = getPaddingTop() + getPaddingBottom();
        for (int start = 0; start < count; start += columns) {
            // Only the two-column Control Center uses a full-width final action. The compact
            // shortcut editor and keyboard grids keep a uniform key size on every row.
            int tile = maxColumns == 2 && count - start == 1 ? Math.max(0, room) : columnWidth;
            int tallest = 0;
            for (int i = start; i < Math.min(count, start + columns); i++) {
                View child = getChildAt(i);
                child.measure(MeasureSpec.makeMeasureSpec(tile, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED));
                tallest = Math.max(tallest, Math.max(child.getMeasuredHeight(), child.getMinimumHeight()));
            }
            for (int i = start; i < Math.min(count, start + columns); i++) {
                getChildAt(i).measure(MeasureSpec.makeMeasureSpec(tile, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(tallest, MeasureSpec.EXACTLY));
            }
            height += tallest + (start > 0 ? gap : 0);
        }
        setMeasuredDimension(width, height);
    }

    /** The focused tile last: its ring lies over its neighbours. */
    @Override
    protected int getChildDrawingOrder(int count, int position) {
        View focused = getFocusedChild();
        int at = focused == null ? -1 : indexOfChild(focused);
        if (at < 0 || position < at) return position;
        return position == count - 1 ? at : position + 1;
    }

    @Override
    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        boolean rtl = getLayoutDirection() == LAYOUT_DIRECTION_RTL;
        int y = getPaddingTop();
        int count = getChildCount();
        for (int start = 0; start < count; start += columns) {
            int tallest = 0;
            for (int i = start; i < Math.min(count, start + columns); i++) {
                View child = getChildAt(i);
                int x = (i - start) * (child.getMeasuredWidth() + gap);
                int childLeft = rtl ? right - left - getPaddingRight() - x - child.getMeasuredWidth() : getPaddingLeft() + x;
                child.layout(childLeft, y, childLeft + child.getMeasuredWidth(), y + child.getMeasuredHeight());
                tallest = Math.max(tallest, child.getMeasuredHeight());
            }
            y += tallest + gap;
        }
    }

    /**
     * A tile. In the Control Center its icon stands before its name and its state ({@link #setCard}); elsewhere the icon stands over a
     * label of up to two lines. The controller button that runs it stands at the end of a Control Center's tile and of a way out under
     * the pages; a tile too narrow for its name beside it has it under the icon. On, it takes the selected fill and its ink; focused, the app's ring.
     */
    public static final class Tile extends MaterialButton {
        private static final float[] NAME_STEPS = {1f, .933f, .867f};
        private final KeyCap key;
        private final float dp;
        // A remote has no Y or RB: the keys only show while a controller is there to press them.
        private boolean capShown = true;
        private String hotkey;
        private boolean isSwitch;
        private boolean card, hotkeyAtEnd, keyUnder;
        private android.graphics.drawable.Drawable cardIcon;
        private android.content.res.ColorStateList cardTint;
        private int iconSize, side, iconGap;
        private float nameSize, leastName;

        public Tile(Context context) {
            this(context, com.google.android.material.R.attr.materialButtonOutlinedStyle);
        }

        Tile(Context context, int style) {
            super(context, null, style);
            dp = context.getResources().getDisplayMetrics().density;
            key = new KeyCap(context);
        }

        /** The controller button that runs it, {@code "Y"}, or null. */
        public void setHotkey(String hotkey) {
            this.hotkey = hotkey;
            if (card) pad();
            invalidate();
        }

        /** A way out has the button at its end, in the middle of its height; a tile whose icon stands over its label has it in the corner. */
        public void setHotkeyAtEnd(boolean atEnd) {
            hotkeyAtEnd = atEnd;
            invalidate();
        }

        /** A tile of the Control Center: its icon before its words. {@code least} is the smallest its name may get to keep a word whole. */
        void setCard(int iconRes, android.content.res.ColorStateList tint, int iconSize, int side, int iconGap, float least) {
            card = true;
            super.setIcon(null);
            cardTint = tint;
            nameSize = getTextSize();
            leastName = least;
            this.iconSize = iconSize;
            this.side = side;
            this.iconGap = iconGap;
            setIconResource(iconRes);
            pad();
        }

        private void pad() {
            int above = Math.round(6 * dp);
            // The words end before the key, as before the tile's edge.
            setPaddingRelative(side + iconSize + iconGap, above, side + (keyUnder ? 0 : keyRoom()), above);
        }

        private int keyRoom() {
            return hotkey != null && capShown ? Math.round(key.width(hotkey) + 8 * dp) : 0;
        }

        /** The size at which no word of a tile's name is wider than {@code room}, or 0. */
        private float nameSize(float room) {
            for (float step : NAME_STEPS) {
                float size = Math.max(leastName, nameSize * step);
                if (wordsFit(size, room)) return size;
            }
            return 0f;
        }

        /** The height and the icon for a window as tall as it is now. */
        void fit(int height, int iconSize) {
            setMinHeight(height);
            setMinimumHeight(height);
            if (this.iconSize == iconSize) return;
            this.iconSize = iconSize;
            pad();
            requestLayout();
            invalidate();
        }

        boolean isCard() {
            return card;
        }

        @Override
        public void setIconResource(int iconResourceId) {
            if (!card) {
                super.setIconResource(iconResourceId);
                return;
            }
            android.graphics.drawable.Drawable raw = androidx.appcompat.content.res.AppCompatResources.getDrawable(getContext(), iconResourceId);
            cardIcon = raw == null ? null : raw.mutate();
            invalidate();
        }

        @Override
        public android.graphics.drawable.Drawable getIcon() {
            return cardIcon != null ? cardIcon : super.getIcon();
        }

        private boolean wordsFit(float size, float room) {
            CharSequence text = getText();
            int end = text.toString().indexOf('\n');
            android.text.TextPaint paint = new android.text.TextPaint(getPaint());
            paint.setTextSize(size);
            for (String word : text.subSequence(0, end < 0 ? text.length() : end).toString().split("\\s+")) {
                if (paint.measureText(word) > room) return false;
            }
            return true;
        }

        /** Whether the button is shown; it works either way. */
        void setCapShown(boolean shown) {
            if (capShown == shown) return;
            capShown = shown;
            if (card) pad();
            if (!card && hotkeyAtEnd && hotkey != null) {
                int spacing = Math.round(8 * dp);
                setPaddingRelative(getPaddingStart(), getPaddingTop(), shown ? spacing * 5 : spacing * 3 / 2, getPaddingBottom());
                requestLayout();
            }
            invalidate();
        }

        boolean capShown() {
            return capShown;
        }

        public String hotkey() {
            return hotkey;
        }

        // MaterialButton drops a change of checkable once a background of the app's own replaces its shape.
        @Override
        public void setCheckable(boolean checkable) {
            isSwitch = checkable;
            refreshDrawableState();
        }

        @Override
        public boolean isCheckable() {
            return isSwitch;
        }

        /** A switch's state, or null for an action. A switch flips {@code isChecked()} on click before its listener runs. */
        public void setOn(Boolean on) {
            setCheckable(on != null);
            setChecked(Boolean.TRUE.equals(on));
            invalidate();
        }

        /**
         * A word wider than the tile (Bildschirmtasten) first makes the name a little smaller, and breaks at a syllable only when that
         * is not enough. PC commands wraps between its words and not inside one.
         */
        @Override
        protected void onMeasure(int widthSpec, int heightSpec) {
            if (MeasureSpec.getMode(widthSpec) != MeasureSpec.UNSPECIFIED) {
                boolean fits;
                if (card) {
                    float room = MeasureSpec.getSize(widthSpec) - 2 * side - iconSize - iconGap;
                    float size = nameSize(room - keyRoom());
                    boolean under = size == 0f && keyRoom() > 0;
                    if (under != keyUnder) {
                        keyUnder = under;
                        pad();
                    }
                    if (under) size = nameSize(room);
                    fits = size > 0f;
                    if (!fits) size = Math.max(leastName, nameSize * NAME_STEPS[NAME_STEPS.length - 1]);
                    if (size != getTextSize()) setTextSize(android.util.TypedValue.COMPLEX_UNIT_PX, size);
                } else {
                    fits = wordsFit(getTextSize(), MeasureSpec.getSize(widthSpec) - getCompoundPaddingLeft() - getCompoundPaddingRight());
                }
                int frequency = fits ? android.text.Layout.HYPHENATION_FREQUENCY_NONE : android.text.Layout.HYPHENATION_FREQUENCY_FULL;
                if (getHyphenationFrequency() != frequency) setHyphenationFrequency(frequency);
            }
            super.onMeasure(widthSpec, heightSpec);
        }

        @Override
        protected void onDraw(Canvas canvas) {
            super.onDraw(canvas);
            boolean rtl = getLayoutDirection() == LAYOUT_DIRECTION_RTL;
            boolean cap = hotkey != null && capShown;
            int alpha = isEnabled() ? 255 : 102;
            if (!card) {
                if (!cap) return;
                float in = 10 * dp + key.width(hotkey) / 2f;
                key.draw(canvas, hotkey, rtl ? in : getWidth() - in, hotkeyAtEnd ? getHeight() / 2f : 8 * dp + key.height() / 2f, alpha);
                return;
            }
            float middle = side + iconSize / 2f;
            if (rtl) middle = getWidth() - middle;
            float below = cap && keyUnder ? 4 * dp + key.height() : 0f;
            int top = Math.round((getHeight() - iconSize - below) / 2f);
            if (cardIcon != null) {
                int left = Math.round(middle - iconSize / 2f);
                if (cardTint != null) cardIcon.setTint(cardTint.getColorForState(getDrawableState(), getCurrentTextColor()));
                cardIcon.setAlpha(alpha);
                cardIcon.setBounds(left, top, left + iconSize, top + iconSize);
                cardIcon.draw(canvas);
            }
            if (!cap) return;
            float in = side + key.width(hotkey) / 2f;
            if (keyUnder) key.draw(canvas, hotkey, middle, top + iconSize + below - key.height() / 2f, alpha);
            else key.draw(canvas, hotkey, rtl ? in : getWidth() - in, getHeight() / 2f, alpha);
        }
    }

    /** Draws the controller caps on the tiles added from here on. */
    public void setCapsShown(boolean shown) {
        capsShown = shown;
    }

    /** A tile in this grid: the glass control fill, the selected tint while on, the ring on focus. */
    public Tile addTile(int icon, CharSequence label, CharSequence detail, Boolean on, String hotkey) {
        Context context = getContext();
        android.content.res.Resources res = context.getResources();
        Tile tile = new Tile(context);
        tile.setText(detail == null ? label : withDetail(context, label, detail));
        tile.setAllCaps(false);
        tile.setTextAppearance(context, R.style.TextAppearance_Nightjar_Tile);
        tile.setSingleLine(false);
        // A name on two lines leaves its keys two more, so Ctrl + Shift + Esc wraps instead of being cut.
        tile.setMaxLines(detail == null ? 2 : 4);
        tile.setEllipsize(android.text.TextUtils.TruncateAt.END);
        // Layout's constant (API 23) is LineBreaker's (API 29) by value; lint knows only the newer one.
        //noinspection WrongConstant
        tile.setBreakStrategy(android.text.Layout.BREAK_STRATEGY_BALANCED);
        tile.setIconResource(icon);
        tile.setIconGravity(MaterialButton.ICON_GRAVITY_TOP);
        tile.setIconSize(res.getDimensionPixelSize(R.dimen.stream_tile_icon));
        tile.setIconPadding(res.getDimensionPixelSize(R.dimen.stream_tile_icon_gap));
        int minHeight = res.getDimensionPixelSize(R.dimen.stream_tile_min_height);
        tile.setMinHeight(minHeight);
        tile.setMinimumHeight(minHeight);
        tile.setMinWidth(0);
        tile.setMinimumWidth(0);
        tile.setInsetTop(0);
        tile.setInsetBottom(0);
        int side = res.getDimensionPixelSize(R.dimen.stream_tile_pad_side);
        tile.setPaddingRelative(side, res.getDimensionPixelSize(R.dimen.stream_tile_pad_top), side,
                res.getDimensionPixelSize(R.dimen.stream_tile_pad_bottom));
        int[][] states = {new int[] {android.R.attr.state_checked}, new int[] {}};
        android.content.res.ColorStateList ink = new android.content.res.ColorStateList(states, new int[] {
                MaterialColors.getColor(context, R.attr.glassOnSelected, 0),
                MaterialColors.getColor(context, com.google.android.material.R.attr.colorOnSurface, 0)});
        tile.setTextColor(ink);
        tile.setIconTint(ink);
        tile.setBackground(new GlassControlDrawable(context, GlassControlDrawable.Kind.CONTROL, res.getDimension(R.dimen.stream_tile_corner)));
        tile.setCapShown(capsShown);
        tile.setOn(on);
        tile.setHotkey(hotkey);
        // On a TV the ring grows the tile a little, as the sheet's toggles do.
        if ((res.getConfiguration().uiMode & android.content.res.Configuration.UI_MODE_TYPE_MASK)
                == android.content.res.Configuration.UI_MODE_TYPE_TELEVISION) {
            tile.setStateListAnimator(Motion.press(context));
        }
        if (hotkey != null) {
            tile.setContentDescription(label + (detail == null ? "" : ", " + detail) + ", " + hotkey);
        } else if (detail != null) {
            tile.setContentDescription(label + ", " + detail);
        }
        addView(tile);
        return tile;
    }

    private static CharSequence withDetail(Context context, CharSequence label, CharSequence detail) {
        android.text.SpannableStringBuilder text = new android.text.SpannableStringBuilder(label).append('\n');
        int start = text.length();
        text.append(detail);
        text.setSpan(new android.text.style.TextAppearanceSpan(context, R.style.TextAppearance_Nightjar_TileDetail),
                start, text.length(), 0);
        text.setSpan(new android.text.style.ForegroundColorSpan(MaterialColors.getColor(context,
                com.google.android.material.R.attr.colorOnSurfaceVariant, 0)), start, text.length(), 0);
        return text;
    }
}
