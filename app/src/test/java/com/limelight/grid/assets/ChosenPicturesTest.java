package com.limelight.grid.assets;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;

import com.limelight.nvstream.http.NvApp;
import com.limelight.utils.FrontendSync;
import com.limelight.utils.TvChannelHelper;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.io.File;
import java.nio.file.Files;
import java.util.Collections;

/** The picture somebody chose for a PC's app: its key, its file and how long the choice holds. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class)
public class ChosenPicturesTest {
    private static final String PC = "0a1b2c3d-0000-4000-8000-00000000c0de", OTHER_PC = "0a1b2c3d-0000-4000-8000-00000000beef";
    private static final byte[] PICTURE = {1, 2, 3}, ANOTHER = {4, 5, 6, 7};

    private final Context context = RuntimeEnvironment.getApplication();

    private static NvApp app(String name, int id, String uuid, String stable) {
        NvApp app = new NvApp(name, id, false);
        app.setAppUuid(uuid);
        app.setStableId(stable);
        return app;
    }

    private String key(String pc, NvApp app) {
        return ChosenPictures.artKey(context, pc, app);
    }

    @Test public void aChosenPictureHasAKeyAndAFileOfItsOwn() throws Exception {
        NvApp desktop = app("Desktop", 51, "", "");
        assertEquals("nothing chosen", "51", key(PC, desktop));
        assertFalse(ChosenPictures.isChosen("51"));

        assertTrue(ChosenPictures.choose(context, PC, desktop, PICTURE));
        String chosen = key(PC, desktop);
        assertTrue(chosen, chosen.startsWith("51-"));
        assertTrue(ChosenPictures.isChosen(chosen));
        assertFalse(ChosenPictures.isOwnTile(chosen));
        assertTrue("shortcuts and cards on the TV's home screen take it", DiskAssetLoader.isValidCacheKey(chosen));
        File file = new DiskAssetLoader(context).getFile(PC, chosen);
        assertArrayEquals(PICTURE, Files.readAllBytes(file.toPath()));
        assertFalse("Android may empty the cache", file.getPath().startsWith(context.getCacheDir().getPath()));

        assertEquals("52", key(PC, app("Work", 52, "", "")));
        assertEquals("another PC has its own", "51", key(OTHER_PC, desktop));

        assertTrue(ChosenPictures.choose(context, PC, desktop, ANOTHER));
        assertNotEquals("every cache keeps the two apart", chosen, key(PC, desktop));
        assertFalse("the picture before goes", file.exists());

        assertTrue(ChosenPictures.automatic(context, PC, desktop));
        assertEquals("the PC's again", "51", key(PC, desktop));
    }

    @Test public void nightjarsOwnTileIsAChoiceWithoutAFile() {
        NvApp game = app("Hades", 7, "", "");
        assertTrue(ChosenPictures.choose(context, PC, game, null));
        String tile = key(PC, game);
        assertTrue(ChosenPictures.isChosen(tile));
        assertTrue(ChosenPictures.isOwnTile(tile));
        assertFalse(new DiskAssetLoader(context).getFile(PC, tile).exists());
    }

    /** Rubylight names an app for good. Sunshine gives it another number as soon as its cover changes. */
    @Test public void aChoiceOutlivesANewNumberOfTheApp() {
        String game = "11111111-2222-4333-8444-555555555555";
        assertTrue(ChosenPictures.choose(context, PC, app("Celeste", 900, "", game), PICTURE));
        assertTrue(ChosenPictures.isChosen(key(PC, app("Celeste (new name)", 901, "", game))));
        String another = key(PC, app("Celeste", 902, "", "99999999-2222-4333-8444-555555555555"));
        assertFalse("another game of that name", ChosenPictures.isChosen(another));

        assertTrue(ChosenPictures.choose(context, OTHER_PC, app("Celeste", 900, "", ""), PICTURE));
        String after = key(OTHER_PC, app("Celeste", 4711, "", ""));
        assertTrue("the key goes with the number", after.startsWith("4711-"));
        assertTrue(ChosenPictures.isChosen(after));
    }

    @Test public void aPcsCoverIsNoChoice() {
        // What NvApp makes of a cover's version is a UUID of version 3, what an app is named by one of version 4.
        NvApp game = app("Tunic", 33, "7d4f4b52-1111-4222-8333-abcdefabcdef", "");
        assertFalse(ChosenPictures.isChosen(game.getAssetCacheKey()));
        game.setArtVersion("v2");
        assertFalse(game.getAssetCacheKey(), ChosenPictures.isChosen(game.getAssetCacheKey()));
        for (String key : new String[] {null, "", "33", "-00000000-0000-8000-8000-000000000000", "00000000-0000-8000-8000-000000000000"}) {
            assertFalse("" + key, ChosenPictures.isChosen(key));
        }
    }

    @Test public void theAutomaticPictureCanBeAskedForBesideAChoice() {
        NvApp game = app("Tunic", 33, "", "");
        assertTrue(ChosenPictures.choose(context, PC, game, PICTURE));
        NvApp automatic = app("Tunic", 33, "", "");
        automatic.setAutomaticPicture();
        assertEquals("33", key(PC, automatic));
        assertNotEquals("33", key(PC, game));
    }

    /** Shortcuts, the cards on a TV's home screen and the lists for other launchers. */
    @Test public void whatStandsOutsideTheAppFollowsTheChoice() {
        NvApp game = app("Tunic", 33, "", "");
        String before = fingerprint(game);
        assertEquals("33", TvChannelHelper.resolveShortcutArtKey(context, PC, game, 33, null));

        assertTrue(ChosenPictures.choose(context, PC, game, PICTURE));
        String chosen = key(PC, game);
        assertEquals("also over the key it was made with", chosen, TvChannelHelper.resolveShortcutArtKey(context, PC, game, 33, "33"));
        assertNotEquals("the exported games are written anew", before, fingerprint(game));

        assertTrue(ChosenPictures.automatic(context, PC, game));
        assertEquals("a shortcut from before no longer names the old choice", "33",
                TvChannelHelper.resolveShortcutArtKey(context, PC, game, 33, chosen));
        assertEquals(before, fingerprint(game));
    }

    private String fingerprint(NvApp game) {
        return FrontendSync.fingerprint("PC", Collections.singletonList(game), app -> key(PC, app));
    }
}
