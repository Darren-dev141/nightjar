package com.limelight.console;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.media.ExifInterface;

import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;

/** What is kept of a picture somebody chose. On Android 8.1, whose way to read one also runs on the JVM. */
@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 27, application = Application.class)
public class CoverPictureTest {
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private File file(int width, int height, int colour, Bitmap.CompressFormat format) throws IOException {
        Bitmap picture = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        picture.eraseColor(colour);
        File file = folder.newFile();
        try (FileOutputStream out = new FileOutputStream(file)) {
            assertTrue(picture.compress(format, 90, out));
        }
        picture.recycle();
        return file;
    }

    private static Bitmap read(byte[] kept) {
        return BitmapFactory.decodeByteArray(kept, 0, kept.length);
    }

    @Test public void aPictureCoversTheFrameOnceAndNoMore() {
        // The picture's width and height, and what it is scaled to.
        int[][] sizes = {{3000, 4000, 675, 900}, {600, 900, 600, 900}, {4000, 6000, 600, 900}, {2400, 1200, 1800, 900},
                {900, 4000, 600, 2667}, {300, 450, 300, 450}, {500, 2000, 500, 2000}, {1, 1, 1, 1}};
        for (int[] size : sizes) {
            assertArrayEquals(size[0] + " x " + size[1], new int[] {size[2], size[3]}, CoverPicture.scaled(size[0], size[1]));
        }
        assertArrayEquals("a banner keeps its middle", new int[] {300, 0, 1500, 900}, CoverPicture.middle(1800, 900));
        assertArrayEquals("and so does a strip", new int[] {0, 733, 600, 1933}, CoverPicture.middle(600, 2667));
        assertArrayEquals(new int[] {0, 0, 675, 900}, CoverPicture.middle(675, 900));
    }

    @Test public void aLargePhotoIsKeptAtACoversSize() throws Exception {
        Bitmap kept = read(CoverPicture.of(file(1500, 2000, Color.RED, Bitmap.CompressFormat.JPEG)));
        assertEquals(675, kept.getWidth(), 1);
        assertEquals(900, kept.getHeight(), 1);
        Bitmap banner = read(CoverPicture.of(file(2400, 1200, Color.RED, Bitmap.CompressFormat.PNG)));
        assertEquals(1200, banner.getWidth(), 1);
        assertEquals(900, banner.getHeight(), 1);
    }

    @Test public void onlyAPictureOneSeesThroughStaysAPng() throws Exception {
        byte[] png = {(byte) 0x89, 'P', 'N', 'G'}, jpeg = {(byte) 0xff, (byte) 0xd8};
        assertStarts(jpeg, CoverPicture.of(file(60, 90, Color.RED, Bitmap.CompressFormat.PNG)));
        assertStarts(png, CoverPicture.of(file(60, 90, 0x40ff0000, Bitmap.CompressFormat.PNG)));
    }

    private static void assertStarts(byte[] start, byte[] kept) {
        for (int i = 0; i < start.length; i++) assertEquals(start[i], kept[i]);
    }

    /** A photo says how the phone was held and where it was taken. The first is used, neither is kept. */
    @Test public void aPhotoIsTurnedUprightAndForgetsWhereItWasTaken() throws Exception {
        File photo = file(400, 200, Color.RED, Bitmap.CompressFormat.JPEG);
        ExifInterface said = new ExifInterface(photo.getPath());
        said.setAttribute(ExifInterface.TAG_ORIENTATION, Integer.toString(ExifInterface.ORIENTATION_ROTATE_90));
        said.setAttribute(ExifInterface.TAG_GPS_LATITUDE, "52/1,31/1,0/1");
        said.setAttribute(ExifInterface.TAG_GPS_LATITUDE_REF, "N");
        said.setAttribute(ExifInterface.TAG_MAKE, "Phone of somebody");
        said.saveAttributes();
        assertTrue("the test's photo says it", new String(Files.readAllBytes(photo.toPath()), StandardCharsets.ISO_8859_1).contains("Phone of somebody"));

        byte[] kept = CoverPicture.of(photo);
        assertEquals(200, read(kept).getWidth());
        assertEquals(400, read(kept).getHeight());
        assertFalse(new String(kept, StandardCharsets.ISO_8859_1).contains("Phone of somebody"));
        assertNull(new ExifInterface(new ByteArrayInputStream(kept)).getAttribute(ExifInterface.TAG_GPS_LATITUDE));
    }

    @Test public void howAPhotoWasHeld() {
        assertEquals(0, CoverPicture.turn(ExifInterface.ORIENTATION_NORMAL));
        assertEquals(90, CoverPicture.turn(ExifInterface.ORIENTATION_ROTATE_90));
        assertEquals(180, CoverPicture.turn(ExifInterface.ORIENTATION_ROTATE_180));
        assertEquals(270, CoverPicture.turn(ExifInterface.ORIENTATION_ROTATE_270));
    }

    @Test public void whatIsNoPictureIsRefused() throws Exception {
        File text = folder.newFile();
        Files.write(text.toPath(), "<html>not found</html>".getBytes(StandardCharsets.UTF_8));
        assertThrows(IOException.class, () -> CoverPicture.of(text));
    }
}
