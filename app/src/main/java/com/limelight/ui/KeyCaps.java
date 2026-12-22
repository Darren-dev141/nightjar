package com.limelight.ui;

import android.content.Context;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.style.ReplacementSpan;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * The line that names keys ("OK Open    Hold OK Options"): each key in a filled cap with the word for what it does beside it. The
 * text stays plain words, for a screen reader and for a test.
 */
public final class KeyCaps {
    private static final int TO_WORD_DP = 8, BETWEEN_DP = 24;

    private KeyCaps() { }

    /** {@code pairs} are a key and its word in turn. A pair without a key or a word is left out; null when none is left. */
    public static CharSequence line(Context context, CharSequence... pairs) {
        SpannableStringBuilder line = new SpannableStringBuilder();
        float density = context.getResources().getDisplayMetrics().density;
        for (int i = 0; i + 1 < pairs.length; i += 2) {
            if (pairs[i] == null || pairs[i + 1] == null) continue;
            if (line.length() > 0) add(line, "    ", new GapSpan(Math.round(BETWEEN_DP * density)));
            add(line, pairs[i], new KeyCapSpan(context));
            // A line may end between two keys, never between a key and its word.
            add(line, "\u00a0", new GapSpan(Math.round(TO_WORD_DP * density)));
            line.append(pairs[i + 1]);
        }
        return line.length() == 0 ? null : line;
    }

    /** How high a line with keys in it stands in this type. */
    public static int lineHeight(Paint paint) {
        Paint.FontMetricsInt line = new Paint.FontMetricsInt();
        KeyCapSpan.makeRoom(paint, line);
        return line.bottom - line.top;
    }

    private static void add(SpannableStringBuilder line, CharSequence text, ReplacementSpan span) {
        int from = line.length();
        line.append(text);
        line.setSpan(span, from, line.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
    }

    /** Free space of one width, whatever a space measures in the face at hand. */
    private static final class GapSpan extends ReplacementSpan {
        private final int width;

        GapSpan(int width) {
            this.width = width;
        }

        @Override
        public int getSize(Paint paint, CharSequence text, int start, int end, Paint.FontMetricsInt fm) {
            return width;
        }

        @Override
        public void draw(Canvas canvas, CharSequence text, int start, int end, float x, int top, int y, int bottom, Paint paint) {
        }
    }

    /** A key's name in full ink on the fill of a control, a little smaller than the words beside it. */
    static final class KeyCapSpan extends ReplacementSpan {
        /** The name against the line's text, and the cap's height against that. */
        private static final float NAME = 13f / 14f, HEIGHT = 20f / 14f;
        private static final int PADDING_DP = 7;
        private final Paint name = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint cap = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF rect = new RectF();
        private final Typeface face;
        private final int ink, fill, rim;
        private final float padding, radius, rimWidth;

        KeyCapSpan(Context context) {
            Resources res = context.getResources();
            face = AppTheme.strongFace(context);
            ink = MaterialColors.getColor(context, com.google.android.material.R.attr.colorOnSurface, 0);
            fill = MaterialColors.getColor(context, R.attr.glassControlFill, 0);
            boolean highContrast = AppTheme.isHighContrast(context);
            rim = highContrast ? MaterialColors.getColor(context, R.attr.glassControlRim, 0) : 0;
            rimWidth = highContrast ? res.getDimension(R.dimen.nj_glass_chrome_solid_rim_width) : 0f;
            padding = PADDING_DP * res.getDisplayMetrics().density;
            radius = res.getDimension(R.dimen.nj_radius_tab_inset);
        }

        /** How high a cap stands in a line of this text size. */
        static float height(float textSize) {
            return textSize * HEIGHT;
        }

        private float width(Paint paint, CharSequence text, int start, int end) {
            name.set(paint);
            name.setTypeface(face);
            name.setTextSize(paint.getTextSize() * NAME);
            return Math.max(height(paint.getTextSize()), name.measureText(text, start, end) + 2 * padding);
        }

        @Override
        public int getSize(Paint paint, CharSequence text, int start, int end, Paint.FontMetricsInt fm) {
            if (fm != null) makeRoom(paint, fm);
            return (int) Math.ceil(width(paint, text, start, end));
        }

        /** The line makes room for the whole cap, so none is cut at its top or bottom at any density or text size (nightjar#247). */
        static void makeRoom(Paint paint, Paint.FontMetricsInt fm) {
            paint.getFontMetricsInt(fm);
            float half = height(paint.getTextSize()) / 2f;
            float middle = (fm.ascent + fm.descent) / 2f;
            int top = (int) Math.floor(middle - half);
            int bottom = (int) Math.ceil(middle + half);
            fm.ascent = Math.min(fm.ascent, top);
            fm.top = Math.min(fm.top, top);
            fm.descent = Math.max(fm.descent, bottom);
            fm.bottom = Math.max(fm.bottom, bottom);
        }

        @Override
        public void draw(Canvas canvas, CharSequence text, int start, int end, float x, int top, int y, int bottom, Paint paint) {
            float width = width(paint, text, start, end);
            float height = height(paint.getTextSize());
            Paint.FontMetrics line = paint.getFontMetrics();
            float middle = y + (line.ascent + line.descent) / 2f;
            float inset = rimWidth / 2f, corner = Math.min(radius, height / 2f) - inset;
            rect.set(x + inset, middle - height / 2f + inset, x + width - inset, middle + height / 2f - inset);
            cap.setStyle(Paint.Style.FILL);
            cap.setColor(fill);
            canvas.drawRoundRect(rect, corner, corner, cap);
            if (rimWidth > 0f) {
                cap.setStyle(Paint.Style.STROKE);
                cap.setStrokeWidth(rimWidth);
                cap.setColor(rim);
                canvas.drawRoundRect(rect, corner, corner, cap);
            }
            name.setColor(ink);
            canvas.drawText(text, start, end, x + (width - name.measureText(text, start, end)) / 2f, y, name);
        }
    }
}
