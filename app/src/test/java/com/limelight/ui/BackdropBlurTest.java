package com.limelight.ui;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.graphics.Bitmap;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

/** The blur under the stage's picture is a wash of the art's colours, never the picture again. */
@RunWith(org.robolectric.RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 30, application = Application.class)
public class BackdropBlurTest {
    private static final int CANVAS = 0xFF050608;
    private static final int WIDTH = 96, HEIGHT = 54;

    private static Bitmap blur(Bitmap cover, float sigma) {
        return BackdropBlur.ambient(cover, CANVAS, WIDTH, HEIGHT, sigma, 1f);
    }

    private static Bitmap solid(int color) {
        Bitmap bitmap = Bitmap.createBitmap(300, 450, Bitmap.Config.ARGB_8888);
        bitmap.eraseColor(color);
        return bitmap;
    }

    @Test
    public void theThumbnailIsSmallOpaqueAndTheSameForTheSameCover() {
        Bitmap cover = solid(0xFF3366CC);
        Bitmap made = blur(cover, 20f);
        assertEquals(WIDTH, made.getWidth());
        assertEquals(HEIGHT, made.getHeight());
        assertFalse(made.hasAlpha());
        assertTrue(made.sameAs(blur(cover, 20f)));
    }

    @Test
    public void theCoverIsCentreCroppedNotSquashedIntoTheThumb() {
        Bitmap cover = Bitmap.createBitmap(300, 450, Bitmap.Config.ARGB_8888);
        cover.eraseColor(0xFF000000);
        // A white strip across the top: centre-cropping to 16:9 drops it (the band starts at
        // y=141 of 450); squashing the whole cover would put it at the thumb's top rows, and
        // stretching a portrait cover to landscape is what reads as an enlarged picture.
        android.graphics.Canvas canvas = new android.graphics.Canvas(cover);
        android.graphics.Paint white = new android.graphics.Paint();
        white.setColor(0xFFFFFFFF);
        canvas.drawRect(0, 0, 300, 100, white);
        Bitmap made = blur(cover, 20f);
        int top = made.getPixel(48, 2);
        assertTrue("top strip must be cropped away, got " + Integer.toHexString(top), (top & 0xFF) < 40);
    }

    @Test
    public void largeChecksMeltInsteadOfShowingAsAnEnlargedPicture() {
        Bitmap cover = Bitmap.createBitmap(400, 400, Bitmap.Config.ARGB_8888);
        cover.eraseColor(0xFF000000);
        android.graphics.Canvas canvas = new android.graphics.Canvas(cover);
        android.graphics.Paint white = new android.graphics.Paint();
        white.setColor(0xFFFFFFFF);
        for (int y = 0; y < 400; y += 80) {
            for (int x = ((y / 80) % 2) * 40; x < 400; x += 80) {
                canvas.drawRect(x, y, x + 40, y + 40, white);
            }
        }
        Bitmap made = blur(cover, 20f);
        int maxStep = 0;
        for (int x = 1; x < made.getWidth(); x++) {
            int a = (made.getPixel(x - 1, 27) >> 8) & 0xFF;
            int b = (made.getPixel(x, 27) >> 8) & 0xFF;
            maxStep = Math.max(maxStep, Math.abs(a - b));
        }
        assertTrue("40px checks melt into a wash (max neighbour step " + maxStep + ")", maxStep <= 12);
    }

    @Test
    public void centreCropOfAThinCoverIsAtLeastOnePixel() {
        // A 1px-wide cover centre-cropped to a landscape thumb: the cropped height rounds to
        // zero without the clamp, and a zero-size source rect draws nothing.
        android.graphics.Rect cropped = BackdropBlur.centerCrop(1, 1000, WIDTH, HEIGHT);
        assertEquals(1, cropped.width());
        assertEquals(1, cropped.height());
        assertTrue(cropped.left >= 0 && cropped.right <= 1 && cropped.top >= 0 && cropped.bottom <= 1000);
        // And the other branch: a 1px-tall cover into a portrait thumb.
        android.graphics.Rect wide = BackdropBlur.centerCrop(1000, 1, HEIGHT, WIDTH);
        assertEquals(1, wide.width());
        assertEquals(1, wide.height());
    }
}
