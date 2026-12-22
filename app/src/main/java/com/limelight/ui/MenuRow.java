package com.limelight.ui;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.drawable.Drawable;
import android.text.TextPaint;
import android.text.TextUtils;
import android.view.Gravity;

import androidx.appcompat.content.res.AppCompatResources;

import com.google.android.material.button.MaterialButton;
import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * A row of the Control Center, and of a failed start's page: its name at the start, its value in the quiet colour at the end, and after
 * it a chevron where it leads somewhere, or a check on the chosen one of several.
 */
public final class MenuRow extends MaterialButton {
    private final Drawable chevron;
    private final TextPaint valuePaint = new TextPaint(Paint.ANTI_ALIAS_FLAG);
    private final int chevronSize;
    private final int gap;
    /** From the row's edges to its name and to its chevron. */
    private int insetStart, insetEnd;
    private CharSequence value;
    private final KeyCap key;
    private Drawable mark;
    private String hotkey;
    private boolean capShown;

    MenuRow(Context context, CharSequence label, CharSequence value) {
        this(context, (android.util.AttributeSet) null);
        setText(label);
        setValue(value);
    }

    public MenuRow(Context context, android.util.AttributeSet attrs) {
        super(context, attrs, androidx.appcompat.R.attr.borderlessButtonStyle);
        android.content.res.Resources res = context.getResources();
        boolean tv = ControlCenterCards.television(context);
        setAllCaps(false);
        setTextAppearance(context, R.style.TextAppearance_Nightjar_RowName);
        setTextColor(MaterialColors.getColor(context, com.google.android.material.R.attr.colorOnSurface, 0));
        setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
        setSingleLine(false);
        setMaxLines(2);
        setEllipsize(TextUtils.TruncateAt.END);
        setInsetTop(0);
        setInsetBottom(0);
        int height = res.getDimensionPixelSize(R.dimen.stream_menu_row_height);
        setMinHeight(height);
        setMinimumHeight(height);
        gap = Math.round(res.getDisplayMetrics().density * 8);
        insetStart = insetEnd = gap;
        chevronSize = Math.round(res.getDisplayMetrics().density * 18);
        setPaddingRelative(insetStart, gap / 2, baseEndPadding(), gap / 2);
        setBackground(new GlassControlDrawable(context, GlassControlDrawable.Kind.ROW, res.getDimension(R.dimen.nj_radius_control)));
        chevron = AppCompatResources.getDrawable(context, R.drawable.settings_chevron);
        valuePaint.setTextSize(res.getDimension(R.dimen.nj_type_sub_size));
        valuePaint.setColor(MaterialColors.getColor(context, com.google.android.material.R.attr.colorOnSurfaceVariant, 0));
        valuePaint.setTypeface(AppTheme.face(context));
        valuePaint.setFontFeatureSettings("tnum");
        key = new KeyCap(context);
        mark = chevron;
    }

    /**
     * The controller button that opens the row ({@code "Y"}), drawn before the chevron as a way out's cap is and said with its
     * name while {@code shown}; a remote has no face buttons, so then it is neither drawn nor said. Null for none.
     */
    void setHotkey(String hotkey, boolean shown) {
        this.hotkey = hotkey;
        capShown = shown;
        // The name ends before the cap, as before the chevron.
        int end = baseEndPadding();
        setPaddingRelative(getPaddingStart(), getPaddingTop(), end, getPaddingBottom());
        setValue(value);
        requestLayout();
    }

    /** A row on a surface of its own stands further in than one straight on a panel. */
    void setInsets(int start, int end) {
        if (insetStart == start && insetEnd == end) return;
        insetStart = start;
        insetEnd = end;
        setPaddingRelative(insetStart, getPaddingTop(), baseEndPadding(), getPaddingBottom());
        requestLayout();
        invalidate();
    }

    /** A row that acts at once, where it stands, leads nowhere: it has no chevron. */
    void setActs() {
        mark = null;
        invalidate();
    }

    /** One of several to choose from: a check stands on the chosen one, which is announced as selected. */
    void setChoice(boolean chosen) {
        mark = chosen ? AppCompatResources.getDrawable(getContext(), R.drawable.ic_check).mutate() : null;
        if (mark != null) {
            mark.setTint(androidx.core.content.ContextCompat.getColor(getContext(),
                    AppTheme.isHighContrast(getContext()) ? R.color.nj_hc_color_moon : R.color.nj_color_moon_ink));
        }
        androidx.core.view.ViewCompat.setStateDescription(this, getContext().getString(chosen
                ? R.string.stream_choice_selected : R.string.stream_choice_not_selected));
        invalidate();
    }

    void setCapShown(boolean shown) {
        if (capShown == shown) return;
        setHotkey(hotkey, shown);
    }

    private int baseEndPadding() {
        return insetEnd + gap + chevronSize + (capShown() ? Math.round(capWidth()) + gap : 0);
    }

    String hotkey() {
        return hotkey;
    }

    boolean capShown() {
        return hotkey != null && capShown;
    }

    private float capWidth() {
        return capShown() ? key.width(hotkey) : 0;
    }

    /** Its name over a quieter line, for a value too long to stand beside the name. */
    void setDetail(CharSequence label, CharSequence detail) {
        android.text.SpannableStringBuilder text = new android.text.SpannableStringBuilder(label).append('\n');
        int start = text.length();
        text.append(detail);
        int end = text.length();
        text.setSpan(new android.text.style.AbsoluteSizeSpan(Math.round(valuePaint.getTextSize())), start, end, android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        text.setSpan(new android.text.style.ForegroundColorSpan(valuePaint.getColor()), start, end, android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        setSingleLine(false);
        setMaxLines(2);
        setPaddingRelative(insetStart, gap, baseEndPadding(), gap);
        setText(text);
        value = null;
        setContentDescription(label + ", " + detail);
    }

    public void setValue(CharSequence text) {
        value = text;
        CharSequence name = getText();
        CharSequence said = text == null || text.length() == 0 ? name : name + ", " + text;
        setContentDescription(capShown() ? said + ", " + hotkey : said);
        requestLayout();
        invalidate();
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        int baseEnd = baseEndPadding();
        int targetEnd = baseEnd;
        if (value != null && value.length() > 0 && MeasureSpec.getMode(widthMeasureSpec) != MeasureSpec.UNSPECIFIED) {
            int avail = MeasureSpec.getSize(widthMeasureSpec);
            float desired = valuePaint.measureText(value, 0, value.length());
            // Keep at least 58% of interior width for the label while reserving room so long German/2.0x labels never erase the value.
            float maxValue = Math.max(0f, (avail - getPaddingStart() - baseEnd - gap) * 0.42f);
            targetEnd = baseEnd + Math.round(Math.min(desired, maxValue)) + gap;
        }
        if (getPaddingEnd() != targetEnd) {
            setPaddingRelative(getPaddingStart(), getPaddingTop(), targetEnd, getPaddingBottom());
        }
        super.onMeasure(widthMeasureSpec, heightMeasureSpec);
    }

    public CharSequence value() {
        return value;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        boolean rtl = getLayoutDirection() == LAYOUT_DIRECTION_RTL;
        int top = (getHeight() - chevronSize) / 2;
        int inset = insetEnd;
        int chevronLeft = rtl ? inset : getWidth() - inset - chevronSize;
        if (mark != null) {
            mark.setAutoMirrored(mark == chevron);
            androidx.core.graphics.drawable.DrawableCompat.setLayoutDirection(mark, getLayoutDirection());
            mark.setBounds(chevronLeft, top, chevronLeft + chevronSize, top + chevronSize);
            mark.draw(canvas);
        }
        float cap = capWidth();
        if (cap > 0) {
            float left = rtl ? inset + chevronSize + gap : getWidth() - inset - chevronSize - gap - cap;
            key.draw(canvas, hotkey, left + cap / 2f, getHeight() / 2f, 255);
            cap += gap;
        }
        if (value == null || value.length() == 0) return;
        float label = 0f;
        android.text.Layout layout = getLayout();
        if (layout != null && layout.getLineCount() > 0) {
            for (int i = 0; i < layout.getLineCount(); i++) {
                label = Math.max(label, layout.getLineWidth(i));
            }
        } else {
            label = getPaint().measureText(getText().toString());
        }
        float valueEdge = getWidth() - inset - chevronSize - gap - cap;
        float labelEdge = getPaddingStart() + label;
        float room = valueEdge - labelEdge - gap;
        if (room <= 0) return;
        CharSequence fitted = TextUtils.ellipsize(value, valuePaint, room, TextUtils.TruncateAt.END);
        float width = valuePaint.measureText(fitted, 0, fitted.length());
        float x = rtl ? inset + chevronSize + gap + cap : getWidth() - inset - chevronSize - gap - cap - width;
        Paint.FontMetrics metrics = valuePaint.getFontMetrics();
        canvas.drawText(fitted, 0, fitted.length(), x, getHeight() / 2f - (metrics.ascent + metrics.descent) / 2f, valuePaint);
    }
}
