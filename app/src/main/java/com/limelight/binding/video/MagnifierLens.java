package com.limelight.binding.video;

/**
 * What the magnifier shows, for a presenter (docs/designs/38-magnifier.md): the lens and the spot the
 * picture is enlarged about, as fractions of the presenter's surface from its top left, and the zoom.
 * {@link #CLOSED} draws no lens. The native renderers have the same as {@code LensDraw} (jni/lens_draw.h).
 */
public final class MagnifierLens {
    public static final MagnifierLens CLOSED = new MagnifierLens(0, 0, 0, 0, 0, 0, 0);

    final float x, y, width, height, spotX, spotY, zoom;

    public MagnifierLens(float x, float y, float width, float height, float spotX, float spotY, float zoom) {
        this.x = x;
        this.y = y;
        this.width = width;
        this.height = height;
        this.spotX = spotX;
        this.spotY = spotY;
        this.zoom = zoom;
    }

    boolean open() {
        return zoom > 0;
    }

    /**
     * The OpenGL viewport and scissor, {x, y, width, height} each, of the second draw of a picture whose
     * first one had the viewport {@code picture} in a surface of {@code width} x {@code height}: enlarged
     * about the spot, and cut to the lens. As lensPass() in jni/lens_draw.h, with OpenGL's origin at the
     * bottom left. The zoom is held to viewports of {@code maxViewport} pixels a side, past which OpenGL
     * would shrink them unasked. Null when nothing of the lens is on the surface.
     */
    int[] glPass(int[] picture, int surfaceWidth, int surfaceHeight, int maxViewport) {
        if (!(zoom >= 1) || !(width > 0) || !(height > 0) || picture[2] <= 0 || picture[3] <= 0) return null;
        float held = Math.max(1, Math.min(zoom, (float) maxViewport / Math.max(picture[2], picture[3])));
        float centerX = spotX * surfaceWidth, centerY = (1 - spotY) * surfaceHeight;
        int left = clamp(x * surfaceWidth, surfaceWidth), right = clamp((x + width) * surfaceWidth, surfaceWidth);
        int bottom = clamp((1 - y - height) * surfaceHeight, surfaceHeight);
        int top = clamp((1 - y) * surfaceHeight, surfaceHeight);
        if (right <= left || top <= bottom) return null;
        return new int[] {
                Math.round(centerX + (picture[0] - centerX) * held), Math.round(centerY + (picture[1] - centerY) * held),
                Math.round(picture[2] * held), Math.round(picture[3] * held),
                left, bottom, right - left, top - bottom};
    }

    private static int clamp(float value, int most) {
        return Math.max(0, Math.min(most, Math.round(value)));
    }
}
