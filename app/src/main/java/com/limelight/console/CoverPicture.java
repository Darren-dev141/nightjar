/**
 * A picture as it is kept once somebody chose it: upright, no larger than a cover needs and cut to the part a frame can
 * show, without anything else the file said, such as where a photo was taken.
 */
package com.limelight.console;

import android.content.ContentResolver;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.ImageDecoder;
import android.graphics.Matrix;
import android.graphics.Rect;
import android.media.ExifInterface;
import android.net.Uri;
import android.os.Build;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;

final class CoverPicture {
    /** SteamGridDB's covers have this size; it is enough for the largest frame on a TV. */
    private static final int WIDTH = 600, HEIGHT = 900;
    /** Frames show the middle of a picture: more than this along a side is never seen. */
    private static final int LONGEST = 1200;
    private static final int QUALITY = 92;

    private interface Open {
        InputStream stream() throws IOException;
    }

    private CoverPicture() {
    }

    static byte[] of(File file) throws IOException {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) return kept(decode(ImageDecoder.createSource(file)));
        return kept(decode(() -> new FileInputStream(file)));
    }

    static byte[] of(Context context, Uri picture) throws IOException {
        ContentResolver resolver = context.getContentResolver();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) return kept(decode(ImageDecoder.createSource(resolver, picture)));
        return kept(decode(() -> {
            InputStream stream = resolver.openInputStream(picture);
            if (stream == null) throw new IOException("no picture");
            return stream;
        }));
    }

    /** The size a picture is scaled to: it covers a cover's box, and is never made larger. */
    static int[] scaled(int width, int height) {
        float scale = Math.min(1f, Math.max((float) WIDTH / width, (float) HEIGHT / height));
        return new int[] {Math.max(1, Math.round(width * scale)), Math.max(1, Math.round(height * scale))};
    }

    /** The middle that is kept of a picture scaled to {@code width} by {@code height}: left, top, right, bottom. */
    static int[] middle(int width, int height) {
        int keptWidth = Math.min(width, LONGEST), keptHeight = Math.min(height, LONGEST);
        int left = (width - keptWidth) / 2, top = (height - keptHeight) / 2;
        return new int[] {left, top, left + keptWidth, top + keptHeight};
    }

    @androidx.annotation.RequiresApi(Build.VERSION_CODES.P)
    private static Bitmap decode(ImageDecoder.Source source) throws IOException {
        return ImageDecoder.decodeBitmap(source, (decoder, info, from) -> {
            // Its pixels are read again to write the file.
            decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
            int[] size = scaled(info.getSize().getWidth(), info.getSize().getHeight());
            decoder.setTargetSize(size[0], size[1]);
            int[] kept = middle(size[0], size[1]);
            decoder.setCrop(new Rect(kept[0], kept[1], kept[2], kept[3]));
        });
    }

    /** Before Android 9: the size and the way a photo was held are two reads of their own. */
    private static Bitmap decode(Open open) throws IOException {
        BitmapFactory.Options options = new BitmapFactory.Options();
        options.inJustDecodeBounds = true;
        try (InputStream in = open.stream()) {
            BitmapFactory.decodeStream(in, null, options);
        }
        if (options.outWidth <= 0 || options.outHeight <= 0) throw new IOException("not a picture");
        int turned = 0;
        try (InputStream in = open.stream()) {
            turned = turn(new ExifInterface(in).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL));
        } catch (IOException | RuntimeException e) {
            // Only photos say how they were held.
        }
        boolean onItsSide = turned % 180 != 0;
        int[] size = onItsSide ? scaled(options.outHeight, options.outWidth) : scaled(options.outWidth, options.outHeight);
        options.inJustDecodeBounds = false;
        options.inSampleSize = 1;
        int wide = onItsSide ? size[1] : size[0];
        while (options.outWidth / (options.inSampleSize * 2) >= wide) options.inSampleSize *= 2;
        Bitmap read;
        try (InputStream in = open.stream()) {
            read = BitmapFactory.decodeStream(in, null, options);
        }
        if (read == null) throw new IOException("not a picture");
        Matrix place = new Matrix();
        float scale = (float) wide / read.getWidth();
        place.postScale(scale, scale);
        place.postRotate(turned);
        Bitmap upright = Bitmap.createBitmap(read, 0, 0, read.getWidth(), read.getHeight(), place, true);
        int[] kept = middle(upright.getWidth(), upright.getHeight());
        return Bitmap.createBitmap(upright, kept[0], kept[1], kept[2] - kept[0], kept[3] - kept[1]);
    }

    static int turn(int orientation) {
        switch (orientation) {
            case ExifInterface.ORIENTATION_ROTATE_90: return 90;
            case ExifInterface.ORIENTATION_ROTATE_180: return 180;
            case ExifInterface.ORIENTATION_ROTATE_270: return 270;
            default: return 0;
        }
    }

    private static byte[] kept(Bitmap picture) throws IOException {
        ByteArrayOutputStream out = new ByteArrayOutputStream(256 * 1024);
        // A picture one can see through keeps that: as a JPEG it would stand on black.
        Bitmap.CompressFormat format = seeThrough(picture) ? Bitmap.CompressFormat.PNG : Bitmap.CompressFormat.JPEG;
        if (!picture.compress(format, QUALITY, out)) throw new IOException("the picture could not be written");
        return out.toByteArray();
    }

    static boolean seeThrough(Bitmap picture) {
        if (!picture.hasAlpha()) return false;
        int[] row = new int[picture.getWidth()];
        for (int y = 0; y < picture.getHeight(); y++) {
            picture.getPixels(row, 0, row.length, 0, y, row.length, 1);
            for (int pixel : row) {
                if (pixel >>> 24 < 250) return true;
            }
        }
        return false;
    }
}
