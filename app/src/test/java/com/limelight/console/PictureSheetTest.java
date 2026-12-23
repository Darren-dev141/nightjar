package com.limelight.console;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Activity;
import android.app.Application;
import android.app.Dialog;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.net.Uri;
import android.os.SystemClock;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.TextView;

import com.limelight.R;
import com.limelight.grid.assets.ChosenPictures;
import com.limelight.grid.assets.DiskAssetLoader;
import com.limelight.grid.assets.MemoryAssetLoader;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.NvApp;
import com.limelight.ui.PageMetrics;
import com.limelight.ui.PictureCard;
import com.limelight.ui.ToolbarIconTintTest;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;
import org.robolectric.shadows.ShadowActivity;
import org.robolectric.shadows.ShadowDialog;
import org.robolectric.shadows.ShadowLooper;
import org.robolectric.shadows.ShadowToast;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.function.BooleanSupplier;
import java.util.function.Function;

/**
 * "Choose picture": what its sheet offers, what it asks SteamGridDB, and what a choice does. SteamGridDB is made up here.
 * On Android 8.1, whose way to read a picture also runs on the JVM.
 */
@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 27, application = Application.class, qualifiers = "w412dp-h915dp-port-xhdpi")
public class PictureSheetTest {
    private static final String PC = "0a1b2c3d-0000-4000-8000-0000000051ee";
    private static final String GAMES = "{\"success\":true,\"data\":[{\"id\":7,\"name\":\"Hades\",\"release_date\":1600300800},"
            + "{\"id\":8,\"name\":\"Hades II\"}]}";
    private static final String DESKTOPS = "{\"success\":true,\"data\":[{\"id\":5,\"name\":\"Desktop Dungeons\"},"
            + "{\"id\":6,\"name\":\"Desktop Goose\"}]}";
    private static final Uri PHOTO = Uri.parse("content://photos/1");

    private final Application app = RuntimeEnvironment.getApplication();
    private final NvApp game = new NvApp("Hades", 51, false);
    private final GameInfoModel.Transport transport = CoverSearch.transport;
    private final CoverSearch.Fetch fetch = CoverSearch.fetch;
    private final List<String> asked = Collections.synchronizedList(new ArrayList<>());
    private final List<String> loaded = Collections.synchronizedList(new ArrayList<>());
    private volatile Function<String, GameInfoModel.Reply> answers = PictureSheetTest::answer;

    /** A screen the sheet opens on. */
    public static class Page extends ToolbarIconTintTest.Screen {
        int changes;
        ComputerDetails pc;
        final PictureSheet pictures = new PictureSheet(this, new PictureSheet.Screen() {
            @Override public ComputerDetails host(String uuid) { return pc; }
            @Override public String uniqueId() { return "0123456789ABCDEF"; }
            @Override public void onPictureChanged() { changes++; }
        });
    }

    @Before public void aMadeUpService() {
        // Covers in memory are every screen's, also those of the test before.
        new MemoryAssetLoader().clearCache();
        CoverSearch.transport = request -> {
            asked.add(request.optString("url"));
            return answers.apply(request.optString("url"));
        };
        CoverSearch.fetch = (url, to) -> {
            loaded.add(url);
            try {
                Files.write(to.toPath(), png(Color.BLUE));
                return true;
            } catch (IOException e) {
                return false;
            }
        };
        key("a-key");
    }

    @After public void theRealOne() {
        CoverSearch.transport = transport;
        CoverSearch.fetch = fetch;
    }

    private void key(String key) {
        GameInfo.keyPrefs(app).edit().putString(GameInfo.KEY_STEAMGRIDDB, key).commit();
    }

    private static GameInfoModel.Reply answer(String url) {
        if (!url.contains("/grids/")) return new GameInfoModel.Reply(200, url.endsWith("/Desktop") ? DESKTOPS : GAMES, null);
        String game = url.replaceAll(".*/grids/game/(\\d+).*", "$1");
        return new GameInfoModel.Reply(200, "{\"success\":true,\"page\":0,\"total\":2,\"limit\":50,\"data\":[" + cover(game, 1) + "," + cover(game, 2) + "]}", null);
    }

    private static String cover(String game, int number) {
        return "{\"id\":" + game + number + ",\"url\":\"https://cdn2.steamgriddb.com/grid/" + game + "-" + number
                + ".png\",\"thumb\":\"https://cdn2.steamgriddb.com/thumb/" + game + "-" + number + ".jpg\",\"author\":{\"name\":\"Alex\"}}";
    }

    private static byte[] png(int colour) {
        Bitmap picture = Bitmap.createBitmap(60, 90, Bitmap.Config.ARGB_8888);
        picture.eraseColor(colour);
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        picture.compress(Bitmap.CompressFormat.PNG, 100, out);
        return out.toByteArray();
    }

    private interface Steps {
        void run(ActivityController<Page> controller) throws Exception;
    }

    private void onPage(Steps steps) throws Exception {
        try (ActivityController<Page> controller = Robolectric.buildActivity(Page.class)) {
            controller.setup().visible();
            steps.run(controller);
            if (shown() != null) shown().dismiss();
        }
    }

    private void open(Page page) {
        open(page, game);
    }

    private static void open(Page page, NvApp app) {
        page.pictures.open(new PictureChoice(PC, app));
        ShadowLooper.idleMainLooper();
        assertNotNull(shown());
    }

    /** The PC is there and has a cover of its own for the game, which this device already read. */
    private void theGameHasACover(Page page) throws IOException {
        page.pc = new ComputerDetails();
        page.pc.uuid = PC;
        File cover = new DiskAssetLoader(app).getFile(PC, "51");
        assertTrue(cover.getParentFile().isDirectory() || cover.getParentFile().mkdirs());
        Files.write(cover.toPath(), png(Color.YELLOW));
    }

    private static Dialog shown() {
        Dialog latest = ShadowDialog.getLatestDialog();
        return latest != null && latest.isShowing() ? latest : null;
    }

    private static void until(String what, BooleanSupplier reached) throws InterruptedException {
        long end = System.nanoTime() + 10_000_000_000L;
        while (!reached.getAsBoolean()) {
            assertTrue(what, System.nanoTime() < end);
            Thread.sleep(5);
            ShadowLooper.idleMainLooper();
        }
    }

    /** The shown view of the sheet that says {@code words} or is described by them. */
    private static View find(String words) {
        return shown() == null ? null : find(shown().getWindow().getDecorView(), words);
    }

    private static View find(View view, String words) {
        if (view.getVisibility() != View.VISIBLE) return null;
        CharSequence said = view instanceof TextView ? ((TextView) view).getText() : null;
        if (said != null && said.toString().startsWith(words) || words.contentEquals("" + view.getContentDescription())) return view;
        if (view instanceof ViewGroup) {
            for (int i = 0; i < ((ViewGroup) view).getChildCount(); i++) {
                View found = find(((ViewGroup) view).getChildAt(i), words);
                if (found != null) return found;
            }
        }
        return null;
    }

    private static EditText field(View view) {
        if (view instanceof EditText) return (EditText) view;
        for (int i = 0; view instanceof ViewGroup && i < ((ViewGroup) view).getChildCount(); i++) {
            EditText found = field(((ViewGroup) view).getChildAt(i));
            if (found != null) return found;
        }
        return null;
    }

    private View find(int text) {
        return find(app.getString(text));
    }

    /** Whether the shown page says just this. */
    private boolean sheetSays(int text) {
        View said = find(text);
        return said instanceof TextView && app.getString(text).contentEquals(((TextView) said).getText());
    }

    private static PictureCard card(String name) {
        View card = find(name);
        assertTrue(name + " is no card: " + card, card instanceof PictureCard);
        return (PictureCard) card;
    }

    private PictureCard card(int name) {
        return card(app.getString(name));
    }

    private String shownKey() {
        return ChosenPictures.artKey(app, PC, game);
    }

    private static boolean marked(PictureCard card) {
        return card.findViewById(R.id.picture_mark).getVisibility() == View.VISIBLE;
    }

    @Test public void withoutAKeyNothingIsAskedAndTheRestWorks() throws Exception {
        key("");
        onPage(controller -> {
            open(controller.get());
            assertTrue("as it is now", marked(card(R.string.picture_automatic)));
            assertNotNull("whose picture, and for whom", find("Hades · " + app.getString(R.string.picture_only_here)));
            assertNotNull(card(R.string.picture_from_device));
            assertNotNull(find(R.string.picture_no_key));

            find(R.string.picture_add_key).performClick();
            Intent settings = shadowOf(controller.get()).getNextStartedActivity();
            assertNotNull("the key's own row in Settings", settings);
            assertTrue(settings.getExtras().keySet().stream().anyMatch(extra -> "game_info_steamgriddb".equals(settings.getExtras().get(extra))));
            assertTrue(asked.isEmpty());

            // Back with a key, the list comes by itself.
            controller.pause();
            key("a-key");
            controller.resume();
            until("the covers", () -> find("Cover 1 by Alex") != null);
        });
    }

    @Test public void nothingIsAskedBeforeTheSheetIsOpened() throws Exception {
        onPage(controller -> {
            ShadowLooper.idleMainLooper();
            assertTrue(asked.isEmpty());
            open(controller.get());
            until("the covers", () -> find("Cover 2 by Alex") != null);
            assertEquals("the game's name, then the first game's covers", 2, asked.size());
            assertTrue(asked.get(0), asked.get(0).endsWith("/search/autocomplete/Hades"));
            assertTrue(asked.get(1), asked.get(1).contains("/grids/game/7"));
            assertNotNull("whose covers these are", find("Hades (2020)"));
        });
    }

    /** "Desktop" finds games that only have the word in their name. */
    @Test public void anEntryThatIsNoGameWaitsForThePerson() throws Exception {
        onPage(controller -> {
            open(controller.get(), new NvApp("Desktop", 52, false));
            until("the search", () -> find(R.string.picture_search_first) != null);
            assertEquals("no covers by itself: " + asked, 1, asked.size());
            assertNull("games were found", find(app.getString(R.string.picture_no_game, "Desktop")));
            find(R.string.picture_search_first).performClick();
            ShadowLooper.idleMainLooper();
            assertTrue("the page is called what its row says", sheetSays(R.string.picture_search_first) && !sheetSays(R.string.picture_search));
            find("Desktop Goose").performClick();
            until("that game's covers", () -> find("Cover 1 by Alex") != null);
            assertTrue(asked.get(1), asked.get(1).contains("/grids/game/6"));
        });
    }

    @Test public void nightjarsTileIsAChoiceOnlyBesideAnotherPicture() throws Exception {
        onPage(controller -> {
            Page page = controller.get();
            page.pc = new ComputerDetails();
            page.pc.uuid = PC;
            open(page);
            until("Automatic shows the tile", () -> card(R.string.picture_automatic).tile().getVisibility() == View.VISIBLE);
            assertNull("the same picture twice is no choice", find(R.string.picture_own_tile));
            shown().dismiss();

            theGameHasACover(page);
            open(page);
            until("the PC's cover", () -> find(R.string.picture_own_tile) != null);
            ViewGroup choices = (ViewGroup) card(R.string.picture_automatic).getParent();
            assertEquals("right after Automatic", 1, choices.indexOfChild(card(R.string.picture_own_tile)));
            assertEquals(3, choices.getChildCount());
        });
    }

    @Test public void aChosenCoverIsKeptAndTheScreenFollows() throws Exception {
        onPage(controller -> {
            open(controller.get());
            until("the covers", () -> find("Cover 2 by Alex") != null);
            loaded.clear();
            card("Cover 2 by Alex").performClick();
            until("the choice", () -> controller.get().changes == 1);
            assertTrue("the whole picture, not the small copy", loaded.contains("https://cdn2.steamgriddb.com/grid/7-2.png"));
            assertNull("the sheet has done its part", shown());
            assertTrue(ChosenPictures.isChosen(shownKey()));
            assertFalse(ChosenPictures.isOwnTile(shownKey()));

            // The next time it stands first, with the mark.
            open(controller.get());
            assertTrue(marked(card(R.string.picture_chosen)));
            assertFalse(marked(card(R.string.picture_automatic)));
        });
    }

    @Test public void theTileAndAutomaticAreOnePressEach() throws Exception {
        onPage(controller -> {
            theGameHasACover(controller.get());
            open(controller.get());
            until("the PC's cover", () -> find(R.string.picture_own_tile) != null);
            card(R.string.picture_own_tile).performClick();
            until("the tile", () -> controller.get().changes == 1);
            assertTrue(ChosenPictures.isOwnTile(shownKey()));

            open(controller.get());
            assertTrue(marked(card(R.string.picture_own_tile)));
            assertNull("the tile is no picture to show beside it", find(R.string.picture_chosen));
            card(R.string.picture_automatic).performClick();
            until("the PC's own again", () -> controller.get().changes == 2);
            assertEquals("51", shownKey());
        });
    }

    @Test public void theWordsCanBeChangedAndAnotherGamePicked() throws Exception {
        onPage(controller -> {
            open(controller.get());
            until("the covers", () -> find("Cover 1 by Alex") != null);
            find("Hades (2020)").performClick();
            ShadowLooper.idleMainLooper();
            EditText name = field(shown().getWindow().getDecorView());
            assertEquals("Hades", name.getText().toString());
            assertNotNull("the games found so far", find("Hades II"));

            asked.clear();
            name.setText("Hades 2");
            name.onEditorAction(EditorInfo.IME_ACTION_SEARCH);
            until("the question", () -> !asked.isEmpty());
            assertTrue(asked.get(0), asked.get(0).endsWith("/search/autocomplete/Hades%202"));
            until("the games", () -> find("Hades II") != null);
            find("Hades II").performClick();
            until("that game's covers", () -> find("Cover 1 by Alex") != null);
            assertTrue(asked.get(1), asked.get(1).contains("/grids/game/8"));
            assertNotNull(find("Hades II"));
        });
    }

    /** The way to a search: what was asked by {@code press}, once the games are there. */
    private List<String> questions(EditText name, Runnable press) throws InterruptedException {
        InputMethodManager keyboard = app.getSystemService(InputMethodManager.class);
        name.requestFocus();
        keyboard.showSoftInput(name, 0);
        asked.clear();
        press.run();
        until("the games", () -> !asked.isEmpty() && find("Hades II") != null);
        // A second question would come right behind the first.
        for (int i = 0; i < 20; i++) {
            Thread.sleep(5);
            ShadowLooper.idleMainLooper();
        }
        assertFalse("the keyboard makes room for the games", shadowOf(keyboard).isSoftInputVisible());
        return new ArrayList<>(asked);
    }

    /**
     * The search button of the on-screen keyboard. Nobody took it? Then Android sends an Enter key, which this window
     * would lose: it has no focus here.
     */
    private static void searchButton(EditText name) {
        if (shadowOf(name).getOnEditorActionListener().onEditorAction(name, EditorInfo.IME_ACTION_SEARCH, null)) return;
        long now = SystemClock.uptimeMillis();
        name.dispatchKeyEvent(new KeyEvent(now, now, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER, 0));
        name.dispatchKeyEvent(new KeyEvent(now, now, KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER, 0));
    }

    /** A real Enter key comes as a press, repeats and a release. */
    @Test public void oneSearchIsOneQuestion() throws Exception {
        onPage(controller -> {
            open(controller.get());
            until("the covers", () -> find("Cover 1 by Alex") != null);
            find("Hades (2020)").performClick();
            ShadowLooper.idleMainLooper();
            EditText name = field(shown().getWindow().getDecorView());
            List<String> once = Collections.singletonList("https://www.steamgriddb.com/api/v2/search/autocomplete/Hades");
            assertEquals(once, questions(name, () -> searchButton(name)));
            assertEquals(once, questions(name, () -> {
                long now = SystemClock.uptimeMillis();
                for (int repeat = 0; repeat < 3; repeat++) {
                    name.dispatchKeyEvent(new KeyEvent(now, now, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER, repeat));
                }
                name.dispatchKeyEvent(new KeyEvent(now, now, KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER, 0));
            }));

            // How a Fire TV puts its keyboard away, and a search for nothing.
            asked.clear();
            name.onEditorAction(EditorInfo.IME_ACTION_PREVIOUS);
            name.setText(" ");
            name.onEditorAction(EditorInfo.IME_ACTION_SEARCH);
            ShadowLooper.idleMainLooper();
            assertTrue(asked.toString(), asked.isEmpty());
        });
    }

    @Test public void aSearchThatFailedLeavesTheWordsOfTheGamesListed() throws Exception {
        onPage(controller -> {
            open(controller.get());
            until("the covers", () -> find("Cover 1 by Alex") != null);
            find("Hades (2020)").performClick();
            ShadowLooper.idleMainLooper();
            answers = url -> new GameInfoModel.Reply(0, "", null);
            EditText name = field(shown().getWindow().getDecorView());
            name.setText("Portal");
            searchButton(name);
            until("no answer", () -> find(R.string.picture_offline) != null);

            // Back to the covers, and to the search again.
            shown().onBackPressed();
            ShadowLooper.idleMainLooper();
            find("Hades (2020)").performClick();
            ShadowLooper.idleMainLooper();
            assertNotNull("the games found before", find("Hades II"));
            assertEquals("Hades", field(shown().getWindow().getDecorView()).getText().toString());
        });
    }

    /** The end of the list is in sight here, so the next page is wanted all the time. */
    @Test public void aPageThatFailsIsNotAskedForAgainBeforeSteamGridDbSaysSo() throws Exception {
        answers = url -> {
            if (url.endsWith("page=1")) return new GameInfoModel.Reply(429, "", 30L);
            GameInfoModel.Reply page = answer(url);
            return new GameInfoModel.Reply(200, page.body.replace("\"total\":2", "\"total\":70"), null);
        };
        onPage(controller -> {
            open(controller.get());
            until("the second page", () -> find(R.string.picture_busy) != null);
            int before = asked.size();
            assertTrue(asked.toString(), asked.get(before - 1).endsWith("page=1"));
            for (int moved = 0; moved < 5; moved++) {
                card("Cover 1 by Alex").getParent().requestLayout();
                ShadowLooper.idleMainLooper(5, TimeUnit.SECONDS);
            }
            assertEquals("25 of 30 seconds: " + asked, before, asked.size());

            // Nobody looks at it meanwhile.
            controller.pause().stop();
            ShadowLooper.idleMainLooper(10, TimeUnit.SECONDS);
            assertEquals(before, asked.size());
            answers = PictureSheetTest::answer;
            controller.start().resume();
            until("the rest", () -> find("Cover 4 by Alex") != null);
            assertEquals(before + 1, asked.size());
            assertNull("it is no longer true", find(R.string.picture_busy));
        });
    }

    @Test public void aSearchMeanwhileDoesNotLoseTheRestOfTheList() throws Exception {
        CountDownLatch held = new CountDownLatch(1);
        answers = url -> {
            GameInfoModel.Reply page = answer(url);
            if (!url.endsWith("page=1")) return new GameInfoModel.Reply(200, page.body.replace("\"total\":2", "\"total\":70"), null);
            try {
                assertTrue(held.await(10, TimeUnit.SECONDS));
            } catch (InterruptedException e) {
                throw new AssertionError(e);
            }
            return page;
        };
        onPage(controller -> {
            open(controller.get());
            until("the second page is on its way", () -> !asked.isEmpty() && asked.get(asked.size() - 1).endsWith("page=1"));
            find("Hades (2020)").performClick();
            ShadowLooper.idleMainLooper();
            field(shown().getWindow().getDecorView()).onEditorAction(EditorInfo.IME_ACTION_SEARCH);
            held.countDown();
            until("the games", () -> find("Hades II") != null);
            shown().onBackPressed();
            until("the rest", () -> find("Cover 4 by Alex") != null);
        });
    }

    @Test public void whatStandsInTheWayIsSaid() throws Exception {
        onPage(controller -> {
            answers = url -> new GameInfoModel.Reply(0, "", null);
            open(controller.get());
            until("no answer", () -> find(R.string.picture_offline) != null);
            answers = url -> new GameInfoModel.Reply(429, "", 30L);
            find(R.string.library_retry).performClick();
            until("too many questions", () -> find(R.string.picture_busy) != null);
            answers = url -> new GameInfoModel.Reply(401, "", null);
            find(R.string.library_retry).performClick();
            until("a wrong key", () -> find(R.string.picture_key_refused) != null);
            assertNotNull(find(R.string.picture_change_key));
            assertNotNull("this device's pictures need no key", card(R.string.picture_from_device));
        });
    }

    /** Seen on a handheld with a controller: the covers, or the words that there are none, lay on the ring around the row above them. */
    @Test public void theRingAroundTheGamesRowHasRoom() throws Exception {
        onPage(controller -> {
            open(controller.get());
            until("the covers", () -> find("Cover 1 by Alex") != null);
            assertClearOfTheRing(find("Cover 1 by Alex"));
        });
        answers = url -> url.contains("/grids/")
                ? new GameInfoModel.Reply(200, "{\"success\":true,\"page\":0,\"total\":0,\"limit\":50,\"data\":[]}", null) : answer(url);
        onPage(controller -> {
            open(controller.get());
            until("no covers", () -> find(R.string.picture_no_covers) != null);
            assertClearOfTheRing(find(R.string.picture_no_covers));
        });
    }

    private static void assertClearOfTheRing(View below) {
        View row = find("Hades (2020)");
        assertTrue("laid out", row.getHeight() > 0 && below.getHeight() > 0);
        int[] at = new int[2];
        row.getLocationInWindow(at);
        int end = at[1] + row.getHeight() + PageMetrics.ringReach(row.getContext());
        below.getLocationInWindow(at);
        assertTrue("the ring ends at " + end + ", what comes next begins at " + (at[1] + below.getPaddingTop()), at[1] + below.getPaddingTop() >= end);
    }

    @Test public void aNameWithoutAGameCanBeSearchedAgain() throws Exception {
        answers = url -> new GameInfoModel.Reply(200, "{\"success\":true,\"data\":[]}", null);
        onPage(controller -> {
            open(controller.get());
            until("nothing found", () -> find(R.string.picture_search_first) != null);
            String said = ((TextView) find(R.string.picture_search_first)).getText().toString();
            assertTrue(said, said.endsWith(app.getString(R.string.picture_no_game, "Hades")));
        });
    }

    @Test public void aCoverThatDoesNotArriveChangesNothing() throws Exception {
        onPage(controller -> {
            open(controller.get());
            until("the covers", () -> find("Cover 1 by Alex") != null);
            CoverSearch.fetch = (url, to) -> false;
            PictureCard cover = card("Cover 1 by Alex");
            cover.performClick();
            assertEquals("it turns meanwhile", View.VISIBLE, cover.findViewById(R.id.picture_busy).getVisibility());
            until("the end", () -> cover.findViewById(R.id.picture_busy).getVisibility() != View.VISIBLE);
            assertEquals(app.getString(R.string.picture_failed), ShadowToast.getTextOfLatestToast());
            assertNotNull("the sheet stays for another", shown());
            assertEquals("51", shownKey());
        });
    }

    /** The photo picker is another app: Android may end the screen behind it and make it anew. */
    @Test public void aPhotoOfThisDeviceArrivesAlsoAfterTheScreenWasMadeAnew() throws Exception {
        for (boolean anew : new boolean[] {false, true}) {
            onPage(controller -> {
                ChosenPictures.automatic(app, PC, game);
                shadowOf(app.getContentResolver()).registerInputStreamSupplier(PHOTO, () -> new ByteArrayInputStream(png(anew ? Color.GREEN : Color.RED)));
                open(controller.get());
                card(R.string.picture_from_device).performClick();
                ShadowActivity.IntentForResult asks = shadowOf(controller.get()).getNextStartedActivityForResult();
                assertNotNull(asks);
                assertEquals("image/*", asks.intent.getType());
                if (anew) {
                    controller.recreate();
                    assertNull("the old screen took its sheet along", shown());
                }
                Page page = controller.get();
                page.getActivityResultRegistry().dispatchResult(asks.requestCode, Activity.RESULT_OK, new Intent().setData(PHOTO));
                until("the photo", () -> page.changes == 1);
                assertTrue(ChosenPictures.isChosen(shownKey()));
                assertFalse(ChosenPictures.isOwnTile(shownKey()));
                assertNull(shown());
            });
        }
    }

    @Test public void noPhotoIsNoChoice() throws Exception {
        onPage(controller -> {
            open(controller.get());
            card(R.string.picture_from_device).performClick();
            ShadowActivity.IntentForResult asks = shadowOf(controller.get()).getNextStartedActivityForResult();
            controller.get().getActivityResultRegistry().dispatchResult(asks.requestCode, Activity.RESULT_CANCELED, null);
            ShadowLooper.idleMainLooper();
            assertNotNull("the sheet is still there", shown());
            assertEquals(0, controller.get().changes);
            assertEquals("51", shownKey());
        });
    }

    @Config(qualifiers = "w960dp-h540dp-land-television-xhdpi")
    @Test public void aTvOffersNoPhotos() throws Exception {
        onPage(controller -> {
            open(controller.get());
            assertNotNull(card(R.string.picture_automatic));
            assertNull(find(R.string.picture_from_device));
        });
    }

    @Test public void theSmallCopiesGoWithTheSheet() throws Exception {
        onPage(controller -> {
            open(controller.get());
            until("the covers", () -> find("Cover 1 by Alex") != null);
            File copies = new File(app.getCacheDir(), "covers-to-choose");
            card("Cover 1 by Alex").performClick();
            until("the choice", () -> controller.get().changes == 1);
            until("the copies", () -> {
                File[] left = copies.listFiles();
                return left == null || left.length == 0;
            });
        });
    }
}
