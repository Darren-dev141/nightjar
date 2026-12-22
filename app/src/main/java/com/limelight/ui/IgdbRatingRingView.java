package com.limelight.ui;

import android.content.Context;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.util.AttributeSet;
import android.view.View;

import androidx.core.content.res.ResourcesCompat;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

import java.util.Locale;

/** A score out of 100 as a part of a ring, from the top clockwise, with the number inside it. */
public final class IgdbRatingRingView extends View {
    private static final float LINE_DP = 4f;
    /** What the number may take of the ring's inside, so large type stays clear of the line. */
    private static final float NUMBER_SHARE = .78f;

    private final Paint track = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint arc = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint number = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF ring = new RectF();
    private final AppTheme.Look look;
    private final float line, numberSize;
    private int score = -1;

    public IgdbRatingRingView(Context context, AttributeSet attrs) {
        super(context, attrs);
        Resources res = getResources();
        look = AppTheme.look(context);
        boolean contrast = look == AppTheme.Look.HIGH_CONTRAST;
        line = LINE_DP * res.getDisplayMetrics().density;
        for (Paint paint : new Paint[] {track, arc}) {
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(line);
        }
        track.setColor(contrast ? MaterialColors.getColor(context, R.attr.glassTrack, 0)
                : color(R.color.nj_rating_ring_track, R.color.nj_day_rating_ring_track));
        numberSize = res.getDimension(R.dimen.nj_type_body_size);
        number.setTextAlign(Paint.Align.CENTER);
        number.setTypeface(AppTheme.boldFace(context));
        number.setFontFeatureSettings("tnum");
        number.setColor(MaterialColors.getColor(context, com.google.android.material.R.attr.colorOnSurface, 0));
    }

    private int color(int night, int day) {
        return ResourcesCompat.getColor(getResources(), look == AppTheme.Look.DAY ? day : night, null);
    }

    /** {@code score} is out of 100. */
    public void setScore(int score) {
        this.score = Math.max(0, Math.min(100, score));
        arc.setColor(look == AppTheme.Look.HIGH_CONTRAST ? number.getColor()
                : this.score >= 75 ? color(R.color.nj_rating_good, R.color.nj_day_rating_good)
                : this.score >= 50 ? color(R.color.nj_rating_mid, R.color.nj_day_rating_mid)
                : color(R.color.nj_rating_low, R.color.nj_day_rating_low));
        invalidate();
    }

    /** A count in few characters: 394120 is "394k", 1420 "1.4k", 1450000 "1.5M". */
    public static String formatCount(int count) {
        if (count < 1_000) return String.valueOf(count);
        // Rounded first, so 999960 is a million and not a thousand thousands.
        boolean millions = Math.round(count / 1_000.0) >= 1_000;
        double value = millions ? count / 1_000_000.0 : count / 1_000.0;
        long tenths = Math.round(value * 10);
        String digits = value >= 10 || tenths % 10 == 0 ? String.valueOf(Math.round(value)) : String.format(Locale.getDefault(), "%.1f", tenths / 10.0);
        return digits + (millions ? "M" : "k");
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (score < 0) return;
        float size = Math.min(getWidth(), getHeight()), half = size / 2f - line / 2f;
        float x = getWidth() / 2f, y = getHeight() / 2f;
        ring.set(x - half, y - half, x + half, y + half);
        canvas.drawOval(ring, track);
        canvas.drawArc(ring, -90f, 3.6f * score, false, arc);
        String text = String.valueOf(score);
        number.setTextSize(numberSize);
        float wide = number.measureText(text), room = (size - 2 * line) * NUMBER_SHARE;
        if (wide > room) number.setTextSize(numberSize * room / wide);
        canvas.drawText(text, x, y - (number.ascent() + number.descent()) / 2f, number);
    }
}
