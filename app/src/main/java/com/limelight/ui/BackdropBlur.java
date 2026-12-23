package com.limelight.ui;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;

/**
 * The blurred art under the stage's picture ({@link StageArt}): centre-cropped to a small bitmap, blurred on a worker
 * thread once per picture, and drawn scaled up with filtering, which is the rest of the blur.
 */
public final class BackdropBlur {
    /** Three box passes stand in for a Gaussian. */
    private static final int PASSES = 3;

    private BackdropBlur() { }

    /** One level of noise, so the upscaled gradient does not band. The same every time for a pixel. */
    private static int dither(int color, int x, int y) {
        int hash = (x * 73856093) ^ (y * 19349663);
        int d = ((hash >>> 7) & 3) - 1;
        if (d > 1) d = 0;
        int r = Math.max(0, Math.min(255, ((color >> 16) & 0xFF) + d));
        int g = Math.max(0, Math.min(255, ((color >> 8) & 0xFF) + d));
        int b = Math.max(0, Math.min(255, (color & 0xFF) + d));
        return 0xFF000000 | r << 16 | g << 8 | b;
    }

    /**
     * The layer under the stage's picture: the art blurred and nothing else, since the stage's scrims alone make its words
     * readable. {@code sigma} is the blur in the result's pixels. Drawn scaled up with filtering.
     *
     * @param strength how much of it stands on {@code canvas}: below 1 by day and for a tile's gradient
     * @return a new opaque bitmap
     */
    static Bitmap ambient(Bitmap art, int canvas, int width, int height, float sigma, float strength) {
        int[] pixels = blurred(art, canvas, width, height, Math.max(1, Math.round(sigma - .5f)));
        for (int y = 0; y < height; y++) {
            for (int x = 0; x < width; x++) {
                int c = pixels[y * width + x];
                if (strength < 1f) c = androidx.core.graphics.ColorUtils.blendARGB(canvas | 0xFF000000, c, strength);
                pixels[y * width + x] = dither(c, x, y);
            }
        }
        return opaque(pixels, width, height);
    }

    private static int[] blurred(Bitmap cover, int canvas, int width, int height, int radius) {
        Bitmap small = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        small.eraseColor(canvas | 0xFF000000);
        if (cover != null && cover.getWidth() > 0 && cover.getHeight() > 0) draw(cover, small);

        int[] pixels = new int[width * height];
        small.getPixels(pixels, 0, width, 0, 0, width, height);
        if (cover != null) {
            int[] scratch = new int[pixels.length];
            for (int pass = 0; pass < PASSES; pass++) {
                box(pixels, scratch, width, height, radius, true);
                box(scratch, pixels, width, height, radius, false);
            }
        }
        return pixels;
    }

    private static Bitmap opaque(int[] pixels, int width, int height) {
        Bitmap result = Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888);
        result.setHasAlpha(false);
        return result;
    }

    /**
     * The cover centre-cropped to the destination's aspect, halved until it is near thumbnail size so the final
     * bilinear step does not alias. Cropping (not squashing the whole cover into the thumb) keeps faces at their
     * own proportions: a portrait cover stretched into a landscape ambient read as an enlarged, distorted picture
     * blown up over half the screen instead of a wash of colour.
     */
    private static void draw(Bitmap cover, Bitmap into) {
        Rect source = centerCrop(cover.getWidth(), cover.getHeight(), into.getWidth(), into.getHeight());
        Bitmap current = cover;
        // The artwork loader decodes straight to the GPU on newer Android; a software canvas cannot draw those.
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O
                && cover.getConfig() == Bitmap.Config.HARDWARE) {
            current = cover.copy(Bitmap.Config.ARGB_8888, false);
            if (current == null) return;
        }
        Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG);
        while (source.width() >= 4 * into.getWidth() && source.height() >= 4 * into.getHeight()) {
            Bitmap half = Bitmap.createBitmap(source.width() / 2, source.height() / 2, Bitmap.Config.ARGB_8888);
            new Canvas(half).drawBitmap(current, source, new Rect(0, 0, half.getWidth(), half.getHeight()), paint);
            current = half;
            source = new Rect(0, 0, half.getWidth(), half.getHeight());
        }
        new Canvas(into).drawBitmap(current, source, new Rect(0, 0, into.getWidth(), into.getHeight()), paint);
    }

    /** The largest centred rect of {@code coverW} × {@code coverH} with {@code intoW} × {@code intoH}'s aspect. */
    static Rect centerCrop(int coverW, int coverH, int intoW, int intoH) {
        if (coverW <= 0 || coverH <= 0 || intoW <= 0 || intoH <= 0) {
            return new Rect(0, 0, Math.max(coverW, 0), Math.max(coverH, 0));
        }
        // Cross-multiplied aspect comparison, no floats: coverW/coverH vs intoW/intoH.
        if ((long) coverW * intoH > (long) intoW * coverH) {
            int width = Math.max(1, (int) ((long) coverH * intoW / intoH));
            int left = (coverW - width) / 2;
            return new Rect(left, 0, left + width, coverH);
        }
        int height = Math.max(1, (int) ((long) coverW * intoH / intoW));
        int top = (coverH - height) / 2;
        return new Rect(0, top, coverW, top + height);
    }

    /** One box blur pass over rows or columns, clamping at the edges. */
    private static void box(int[] src, int[] dst, int width, int height, int radius, boolean horizontal) {
        int length = horizontal ? width : height;
        int lines = horizontal ? height : width;
        int step = horizontal ? 1 : width;
        int lineStep = horizontal ? width : 1;
        int divisor = 2 * radius + 1;
        for (int line = 0; line < lines; line++) {
            int base = line * lineStep;
            int r = 0, g = 0, b = 0;
            for (int i = -radius; i <= radius; i++) {
                int c = src[base + clamp(i, length) * step];
                r += (c >> 16) & 0xFF;
                g += (c >> 8) & 0xFF;
                b += c & 0xFF;
            }
            for (int i = 0; i < length; i++) {
                dst[base + i * step] = 0xFF000000 | (r / divisor) << 16 | (g / divisor) << 8 | b / divisor;
                int in = src[base + clamp(i + radius + 1, length) * step];
                int out = src[base + clamp(i - radius, length) * step];
                r += ((in >> 16) & 0xFF) - ((out >> 16) & 0xFF);
                g += ((in >> 8) & 0xFF) - ((out >> 8) & 0xFF);
                b += (in & 0xFF) - (out & 0xFF);
            }
        }
    }

    private static int clamp(int index, int length) {
        return index < 0 ? 0 : Math.min(index, length - 1);
    }
}
