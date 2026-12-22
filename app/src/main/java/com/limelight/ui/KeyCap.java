package com.limelight.ui;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.widget.TextView;

import androidx.core.content.ContextCompat;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * A controller button beside what it runs in the Control Center: its name on a small raised key, outlined in high contrast. Drawn by the
 * tile or row it stands on, or as a view of its own for the triggers in the header. It is never focused and never said by itself.
 */
final class KeyCap {
    private static final float HIGH = 1.6f, SIDE = .5f, LEAST = 1.9f, CORNER = 6f;

    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF box = new RectF();
    private final int fill, rim, ink;
    private final float density;

    KeyCap(Context context) {
        boolean contrast = AppTheme.isHighContrast(context);
        density = context.getResources().getDisplayMetrics().density;
        paint.setTextSize(context.getResources().getDimension(R.dimen.control_center_key_text));
        paint.setTypeface(AppTheme.strongFace(context));
        fill = contrast ? 0 : ContextCompat.getColor(context, R.color.nj_color_surface_bright);
        rim = contrast ? ContextCompat.getColor(context, R.color.nj_hc_color_rim) : 0;
        ink = ContextCompat.getColor(context, R.color.nj_surface_control_center_label);
    }

    float width(String name) {
        return Math.max(paint.measureText(name) + 2 * SIDE * paint.getTextSize(), LEAST * paint.getTextSize());
    }

    float height() {
        return HIGH * paint.getTextSize();
    }

    /** The key with its middle there; {@code alpha} fades it with a button that cannot be pressed. */
    void draw(Canvas canvas, String name, float centerX, float centerY, int alpha) {
        float w = width(name), h = height();
        box.set(centerX - w / 2f, centerY - h / 2f, centerX + w / 2f, centerY + h / 2f);
        float corner = Math.min(CORNER * density, h / 2f);
        if (fill != 0) {
            paint.setColor(fill);
            paint.setAlpha(alpha);
            canvas.drawRoundRect(box, corner, corner, paint);
        } else {
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(density);
            paint.setColor(rim);
            paint.setAlpha(alpha);
            box.inset(density / 2f, density / 2f);
            canvas.drawRoundRect(box, corner, corner, paint);
            paint.setStyle(Paint.Style.FILL);
        }
        paint.setColor(ink);
        paint.setAlpha(alpha);
        Paint.FontMetrics metrics = paint.getFontMetrics();
        canvas.drawText(name, centerX - paint.measureText(name) / 2f, centerY - (metrics.ascent + metrics.descent) / 2f, paint);
    }

    /** The key alone, in a header. */
    static TextView view(Context context, String name) {
        boolean contrast = AppTheme.isHighContrast(context);
        float density = context.getResources().getDisplayMetrics().density;
        TextView key = new TextView(context);
        key.setText(name);
        key.setTextAppearance(context, R.style.TextAppearance_Nightjar_Name);
        key.setTextSize(TypedValue.COMPLEX_UNIT_PX, context.getResources().getDimension(R.dimen.nj_type_tab_size));
        key.setTextColor(ContextCompat.getColor(context, R.color.nj_surface_control_center_label));
        key.setGravity(Gravity.CENTER);
        android.graphics.drawable.GradientDrawable box = new android.graphics.drawable.GradientDrawable();
        box.setCornerRadius(CORNER * density);
        if (contrast) box.setStroke(Math.max(1, Math.round(density)), ContextCompat.getColor(context, R.color.nj_hc_color_rim));
        else box.setColor(MaterialColors.getColor(context, R.attr.glassControlFill, 0));
        key.setBackground(box);
        int side = Math.round(5 * density);
        key.setPadding(side, 0, side, 0);
        key.setMinWidth(Math.round(26 * density));
        key.setMinHeight(Math.round(22 * density));
        key.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        key.setFocusable(false);
        return key;
    }
}
