package com.limelight.console;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.util.ReflectionHelpers.ClassParameter.from;

import android.app.Application;
import android.os.Bundle;
import android.os.Parcel;

import com.limelight.grid.assets.ChosenPictures;
import com.limelight.nativeapi.ConsoleSnapshot;
import com.limelight.nativeapi.NativeApiFixtures;
import com.limelight.nvstream.http.NvApp;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

/** The game somebody chooses a picture for: one card, and every PC's copy of it. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class)
public class PictureChoiceTest {
    private static final byte[] PICTURE = {1, 2, 3};

    private final Application app = RuntimeEnvironment.getApplication();

    private static ConsoleSnapshot.Source source(String pc, int appId, String installId, String title) {
        return ReflectionHelpers.callConstructor(ConsoleSnapshot.Source.class, from(String.class, pc), from(String.class, "PC"),
                from(int.class, appId), from(String.class, installId), from(String.class, title), from(String.class, "steam:1145350"),
                from(boolean.class, false), from(String.class, null), from(String.class, null), from(Boolean.class, Boolean.TRUE),
                from(String.class, ""), from(boolean.class, false));
    }

    private boolean chosen(ConsoleSnapshot.Source source) {
        return ChosenPictures.isChosen(ChosenPictures.artKey(app, source.hostUuid, CoverLoaders.appOf(source.title, source.appId, source)));
    }

    @Test public void aCardOfSeveralPcsKeepsItsPictureWhicheverPcItShows() {
        ConsoleSnapshot.Source here = source("pc-here", 7, "here-7", "Hades II"), tower = source("pc-tower", 12, "tower-12", "Hades II"),
                other = source("pc-tower", 13, "tower-13", "Celeste"), notAdded = source("pc-tower", 0, "tower-0", "Hades II");
        PictureChoice choice = PictureChoice.of("Hades II", "pc-here", 7, here, Arrays.asList(here, tower, notAdded));
        List<String> copies = new ArrayList<>();
        choice.eachOn(pc -> pc.equals("pc-here") ? null : NativeApiFixtures.nativeHost(pc, "PC", true),
                (pc, game) -> copies.add(pc.uuid + " " + game.getAppId()));
        assertEquals("one copy each, and none of a PC that was removed", Collections.singletonList("pc-tower 12"), copies);
        assertTrue(choice.show(app, PICTURE));
        assertTrue(chosen(here));
        assertTrue("the same card, from the other PC", chosen(tower));
        assertFalse(chosen(other));
        assertTrue(ChosenPictures.isChosen(choice.artKey(app)));

        assertTrue(choice.automatic(app));
        assertFalse(chosen(here));
        assertFalse(chosen(tower));
    }

    @Test public void theAutomaticPreviewIsWhatShowsWithoutAChoice() {
        ConsoleSnapshot.Source here = source("pc-here", 21, "here-21", "Tunic");
        PictureChoice choice = PictureChoice.of("Tunic", "pc-here", 21, here, Collections.singletonList(here));
        assertTrue(choice.show(app, PICTURE));
        String automatic = ChosenPictures.artKey(app, "pc-here", choice.automaticApp());
        assertFalse(automatic, ChosenPictures.isChosen(automatic));
        assertEquals("steam:1145350", choice.automaticApp().getGameId());
        assertTrue(ChosenPictures.isChosen(choice.artKey(app)));
        assertTrue(choice.automatic(app));
        assertEquals(automatic, choice.artKey(app));
    }

    @Test public void theGameIsFoundAgainAfterAndroidEndedTheApp() {
        NvApp shown = new NvApp("Celeste", 31, false);
        shown.setAppUuid("7d4f4b52-1111-4222-8333-abcdefabcdef");
        shown.setStableId("celeste-id");
        // As Android hands it over: written out and read again.
        Parcel parcel = Parcel.obtain();
        Bundle saved;
        try {
            parcel.writeBundle(new PictureChoice("pc-here", shown).save());
            parcel.setDataPosition(0);
            saved = parcel.readBundle(getClass().getClassLoader());
        } finally {
            parcel.recycle();
        }
        PictureChoice restored = PictureChoice.restore(saved);
        assertEquals("Celeste", restored.title);
        assertEquals("pc-here", restored.hostUuid());
        assertEquals(31, restored.app().getAppId());
        assertEquals("celeste-id", restored.app().getStableId());
        assertTrue(restored.show(app, PICTURE));
        assertTrue(ChosenPictures.isChosen(ChosenPictures.artKey(app, "pc-here", shown)));

        assertNull(PictureChoice.restore(null));
        assertNull("nothing was being picked", PictureChoice.restore(new Bundle()));
    }
}
