package com.limelight.ui;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Shader;
import android.util.AttributeSet;
import android.view.View;

import androidx.core.graphics.ColorUtils;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * The scrim that connecting's and a failure's words bring along, over {@link StageArt} and under the words. On a phone it rises with
 * them over the art, however many lines they take. On a wide window the art has its own; this one only adds what is missing where
 * long words or large type reach past it. Shaded once for a layout, so at rest it is one quad.
 */
final class WordsScrim extends View {
    /** From this far above the words the phone's scrim begins, and it is whole this far below that. */
    static final int ABOVE_DP = 104;
    private static final int WHOLE_DP = 100;
    /** StageArt's scrim on a wide window: flat to here, gone there. */
    private static final float ART_FLAT = .38f, ART_GONE = .84f;
    private static final float FADE = .40f;
    private static final int STOPS = 24;

    private final Paint paint = new Paint(Paint.DITHER_FLAG);
    private final int canvasColor;
    private final float strength;
    private int from, to;
    private float reach;
    private boolean wide;

    public WordsScrim(Context context, AttributeSet attrs) {
        super(context, attrs);
        canvasColor = MaterialColors.getColor(context, R.attr.glassCanvas, Color.BLACK);
        strength = StageArt.wordsStrength(AppTheme.look(context));
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
    }

    @Override
    public boolean hasOverlappingRendering() {
        return false;
    }

    /** A phone's words: they start at {@code wordsTop}, and the page under them at {@code foot}. */
    void rise(int wordsTop, int foot) {
        float density = getResources().getDisplayMetrics().density;
        int top = wordsTop - Math.round(ABOVE_DP * density);
        if (!wide && paint.getShader() != null && from == top && to == foot) return;
        wide = false;
        from = top;
        to = foot;
        float high = WHOLE_DP * density;
        paint.setShader(new LinearGradient(0, top, 0, top + high,
                new int[] {veil(0f), veil(.14f), veil(.44f), veil(strength)}, new float[] {0f, .30f, .64f, 1f}, Shader.TileMode.CLAMP));
        invalidate();
    }

    /** A wide window's words, which end this many pixels from the start of a window {@code width} pixels wide. */
    void reach(int wordsEnd, int width) {
        float part = width <= 0 ? 0f : Math.min(1f, wordsEnd / (float) width);
        if (wide && reach == part) return;
        wide = true;
        reach = part;
        boolean needed = part > ART_FLAT + .02f;
        if (needed) {
            int[] colors = new int[STOPS + 1];
            float[] at = new float[STOPS + 1];
            for (int i = 0; i <= STOPS; i++) {
                at[i] = i / (float) STOPS;
                colors[i] = veil(missing(at[i], part, strength));
            }
            boolean rtl = getLayoutDirection() == LAYOUT_DIRECTION_RTL;
            paint.setShader(new LinearGradient(rtl ? width : 0, 0, rtl ? 0 : width, 0, colors, at, Shader.TileMode.CLAMP));
        } else {
            paint.setShader(null);
        }
        invalidate();
    }

    /** What must still lie over the art's own scrim at {@code x} so that both together cover it as the words need, {@code end} being theirs. */
    static float missing(float x, float end, float strength) {
        float have = strength * smooth(x, ART_FLAT, ART_GONE);
        float need = strength * smooth(x, end, Math.min(1.2f, end + FADE));
        return need <= have ? 0f : 1f - (1f - need) / (1f - have);
    }

    /** 1 up to {@code flat}, 0 from {@code gone} on, eased between. */
    private static float smooth(float x, float flat, float gone) {
        float t = Math.max(0f, Math.min(1f, (x - flat) / (gone - flat)));
        return 1f - t * t * (3f - 2f * t);
    }

    private int veil(float alpha) {
        return ColorUtils.setAlphaComponent(canvasColor, Math.round(255 * alpha));
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (paint.getShader() == null) return;
        if (wide) canvas.drawRect(0, 0, getWidth(), getHeight(), paint);
        else canvas.drawRect(0, from, getWidth(), to, paint);
    }
}
