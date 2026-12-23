package com.limelight;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.graphics.Bitmap;
import android.net.Uri;
import android.os.ParcelFileDescriptor;

import com.limelight.grid.assets.ChosenPictures;
import com.limelight.grid.assets.DiskAssetLoader;
import com.limelight.nvstream.http.NvApp;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;

/** The posters the TV home screen's channel shows for a PC's games. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 30, application = Application.class)
public class PosterContentProviderTest {
    private static final String PC = "0123abcd-0000-0000-0000-000000000001";

    private static File cached(String appId) {
        File file = new DiskAssetLoader(RuntimeEnvironment.getApplication()).getFile(PC, appId);
        assertTrue(file.getParentFile().isDirectory() || file.getParentFile().mkdirs());
        return file;
    }

    @Test
    public void aSiblingsPosterUsesTheWholeHostKey() throws Exception {
        PosterContentProvider provider = Robolectric.buildContentProvider(PosterContentProvider.class).create().get();
        String key = PC + "#48989";
        PosterContentProvider.writeTitlePoster(RuntimeEnvironment.getApplication(), key, "23", "Game");
        try (ParcelFileDescriptor poster = provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(key, "23"), "r")) {
            assertTrue(poster.getStatSize() > 0);
        }
        assertThrows(FileNotFoundException.class,
                () -> provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(PC, "23"), "r"));
    }

    @Test
    public void aGameWithItsOwnCoverHasAPosterAndTheHostsPlaceholderIsNone() throws Exception {
        PosterContentProvider provider = Robolectric.buildContentProvider(PosterContentProvider.class).create().get();

        Bitmap cover = Bitmap.createBitmap(60, 90, Bitmap.Config.ARGB_8888);
        try (FileOutputStream out = new FileOutputStream(cached("11"))) {
            cover.compress(Bitmap.CompressFormat.PNG, 100, out);
        }
        try (ParcelFileDescriptor poster = provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(PC, "11"), "r")) {
            assertNotNull(poster);
        }

        Files.copy(new File("../protocol/client/tests/fixtures/box-placeholder.png").toPath(), cached("12").toPath(),
                StandardCopyOption.REPLACE_EXISTING);
        PosterContentProvider.writeTitlePoster(RuntimeEnvironment.getApplication(), PC, "12", "Hades II");
        try (ParcelFileDescriptor poster = provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(PC, "12"), "r")) {
            assertNotEquals("not the PC's grey box", cached("12").length(), poster.getStatSize());
        }
        assertThrows(FileNotFoundException.class,
                () -> provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(PC, "13"), "r"));
    }

    // Up to 8.1.0 the picture a PC has for its desktop was a cover, so its card got no title poster.
    @Test
    public void aCardFromBeforeKeepsThePcsPictureUntilItsPosterIsWritten() throws Exception {
        PosterContentProvider provider = Robolectric.buildContentProvider(PosterContentProvider.class).create().get();
        Files.copy(new File("../protocol/client/tests/fixtures/desktop-placeholder.png").toPath(), cached("41").toPath(),
                StandardCopyOption.REPLACE_EXISTING);
        Uri desktop = PosterContentProvider.createBoxArtUri(PC, "41");
        try (ParcelFileDescriptor poster = provider.openBoxArtFile(desktop, "r")) {
            assertEquals("no empty card", cached("41").length(), poster.getStatSize());
        }
        PosterContentProvider.writeTitlePoster(RuntimeEnvironment.getApplication(), PC, "41", "Desktop");
        long written = PosterContentProvider.titlePosterFile(RuntimeEnvironment.getApplication(), PC, "41").length();
        assertNotEquals(cached("41").length(), written);
        try (ParcelFileDescriptor poster = provider.openBoxArtFile(desktop, "r")) {
            assertEquals(written, poster.getStatSize());
        }
    }

    // The poster lies in the cache, which Android may clear; the cover is what the person turned off.
    @Test
    public void nightjarsTileNeverTurnsBackIntoTheCoverItWasChosenOver() throws Exception {
        android.content.Context context = RuntimeEnvironment.getApplication();
        PosterContentProvider provider = Robolectric.buildContentProvider(PosterContentProvider.class).create().get();
        NvApp game = new NvApp("Hades", 51, false);
        Bitmap cover = Bitmap.createBitmap(60, 90, Bitmap.Config.ARGB_8888);
        try (FileOutputStream out = new FileOutputStream(cached("51"))) {
            cover.compress(Bitmap.CompressFormat.PNG, 100, out);
        }
        assertTrue(ChosenPictures.choose(context, PC, game, null));
        String tile = ChosenPictures.artKey(context, PC, game);
        assertThrows(FileNotFoundException.class,
                () -> provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(PC, tile), "r"));
        PosterContentProvider.writeTitlePoster(context, PC, tile, "Hades");
        try (ParcelFileDescriptor poster = provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(PC, tile), "r")) {
            assertEquals(PosterContentProvider.titlePosterFile(context, PC, tile).length(), poster.getStatSize());
        }

        // A chosen picture is handed out itself; once it is gone, the game's own cover stands in.
        assertTrue(ChosenPictures.choose(context, PC, game, Files.readAllBytes(new File("../protocol/client/tests/fixtures/desktop-placeholder.png").toPath())));
        String chosen = ChosenPictures.artKey(context, PC, game);
        File picture = new DiskAssetLoader(context).getFile(PC, chosen);
        try (ParcelFileDescriptor poster = provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(PC, chosen), "r")) {
            assertEquals(picture.length(), poster.getStatSize());
        }
        assertTrue(ChosenPictures.automatic(context, PC, game));
        try (ParcelFileDescriptor poster = provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(PC, chosen), "r")) {
            assertEquals(cached("51").length(), poster.getStatSize());
        }
    }

    @Test
    public void aCardWithTheKeyOfADeletedCoverShowsTheGamesNewestOne() throws Exception {
        PosterContentProvider provider = Robolectric.buildContentProvider(PosterContentProvider.class).create().get();
        String deleted = "31-11111111-1111-1111-1111-111111111111";
        String current = "31-22222222-2222-2222-2222-222222222222";
        Bitmap cover = Bitmap.createBitmap(60, 90, Bitmap.Config.ARGB_8888);
        for (String key : new String[] {current, "3-33333333-3333-3333-3333-333333333333"}) {
            try (FileOutputStream out = new FileOutputStream(cached(key))) {
                cover.compress(Bitmap.CompressFormat.PNG, 100, out);
            }
        }
        try (ParcelFileDescriptor poster = provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(PC, deleted), "r")) {
            assertEquals(cached(current).length(), poster.getStatSize());
        }
        for (String other : new String[] {"32", "99999999999"}) {
            assertThrows("no other game's cover", FileNotFoundException.class,
                    () -> provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(PC, other), "r"));
        }
    }

    // nightjar#130: a failed poster is an empty grey card on the TV home screen, so a game without
    // a cover gets the poster with its title the channel wrote; its own cover still comes first.
    @Test
    public void aGameWithoutACoverGetsThePosterWithItsTitle() throws Exception {
        android.content.Context context = RuntimeEnvironment.getApplication();
        PosterContentProvider provider = Robolectric.buildContentProvider(PosterContentProvider.class).create().get();
        Files.copy(new File("../protocol/client/tests/fixtures/box-placeholder.png").toPath(), cached("22").toPath(),
                StandardCopyOption.REPLACE_EXISTING);
        assertThrows("nothing written yet", FileNotFoundException.class,
                () -> provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(PC, "21"), "r"));
        for (String appId : new String[] {"21", "22"}) {
            Uri uri = PosterContentProvider.createBoxArtUri(PC, appId);
            PosterContentProvider.writeTitlePoster(context, PC, appId, "Hollow Knight");
            File written = PosterContentProvider.titlePosterFile(context, PC, appId);
            try (ParcelFileDescriptor poster = provider.openBoxArtFile(uri, "r")) {
                assertNotNull(poster);
                assertEquals(written.length(), poster.getStatSize());
                assertTrue(poster.getStatSize() > 0);
            }
        }
        // A cover cached later wins over the title poster.
        Bitmap cover = Bitmap.createBitmap(60, 90, Bitmap.Config.ARGB_8888);
        try (FileOutputStream out = new FileOutputStream(cached("21"))) {
            cover.compress(Bitmap.CompressFormat.PNG, 100, out);
        }
        try (ParcelFileDescriptor poster = provider.openBoxArtFile(PosterContentProvider.createBoxArtUri(PC, "21"), "r")) {
            assertEquals(cached("21").length(), poster.getStatSize());
        }
    }
}
