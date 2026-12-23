package com.limelight.console;

import static com.limelight.nativeapi.NativeApiFixtures.game;
import static com.limelight.nativeapi.NativeApiFixtures.library;
import static com.limelight.nativeapi.NativeApiFixtures.nativeHost;
import static com.limelight.nativeapi.NativeApiFixtures.ok;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;
import static org.robolectric.util.ReflectionHelpers.ClassParameter.from;

import android.app.Application;
import android.content.Intent;
import android.content.ServiceConnection;
import android.graphics.Bitmap;
import android.os.Looper;
import android.preference.PreferenceManager;
import android.view.View;
import android.view.ViewGroup;
import android.widget.ImageView;
import android.widget.TextView;

import androidx.recyclerview.widget.RecyclerView;

import com.limelight.PcViewLifecycleTest;
import com.limelight.R;
import com.limelight.computers.ComputerManagerListener;
import com.limelight.computers.ComputerManagerService;
import com.limelight.computers.HostMenuFixture;
import com.limelight.grid.assets.CachedAppAssetLoader;
import com.limelight.grid.assets.ChosenPictures;
import com.limelight.grid.assets.MemoryAssetLoader;
import com.limelight.grid.assets.ScaledBitmap;
import com.limelight.nativeapi.ConsoleSnapshot;
import com.limelight.nativeapi.KnownCapabilities;
import com.limelight.nativeapi.NativeApiFixtures;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.HostCapabilities;
import com.limelight.nvstream.http.NvApp;
import com.limelight.ui.ActionSheet;
import com.limelight.ui.AppTheme;
import com.limelight.ui.StageArt;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;
import org.robolectric.util.ReflectionHelpers;

import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.time.Duration;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * Home's stage: on a phone and a handheld the first row of the list with the game to continue, on a TV over the shelves with the game
 * the keys are on. Its words, what Play says and does, its art, and the frame around it.
 */
@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, application = Application.class, shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni", qualifiers = "w412dp-h915dp-port-night-xhdpi")
public class HomeStageTest {
    private static final String HANDHELD = "w891dp-h411dp-land-night-xxhdpi", TV = "w960dp-h540dp-land-television-night-xhdpi";
    private static final String[] TITLES = {"Hollow Knight", "Outer Wilds", "Celeste", "Hades", "Disco Elysium", "Tunic",
            "Return of the Obra Dinn", "Stardew Valley", "Slay the Spire", "Dead Cells", "Inside", "Journey"};
    /** Who started the game that runs on the PC, as its session says it. */
    private static final String NOBODY = "none", HERE = "you", ELSEWHERE = "other_device";

    /** Home without the computer manager service; starts and polls are written down. */
    public static class Home extends ConsoleHomeActivity {
        final List<String> polls = new java.util.concurrent.CopyOnWriteArrayList<>();
        final List<String> launches = new ArrayList<>();

        /** The real check would ask GitHub. */
        @Override protected void checkForUpdates() { }

        @Override protected void play(NvApp app, ComputerDetails computer, String source) { launches.add(computer.uuid); }

        @Override public boolean bindService(Intent intent, ServiceConnection connection, int flags) {
            return false;
        }
    }

    private interface Check {
        void on(Home home) throws Exception;
    }

    @Rule public TemporaryFolder temporary = new TemporaryFolder();

    private ConsoleRig rig;
    private CoverLoaders covers;

    @Before
    public void setUp() throws Exception {
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
        rig = new ConsoleRig(temporary.newFolder());
    }

    @After
    public void tearDown() {
        KnownCapabilities.clear();
        if (covers != null) covers.release();
        HeroArtLoader.clearMemoryCache();
        GameInfo.keyPrefs(RuntimeEnvironment.getApplication()).edit().clear().commit();
        // The covers in memory are every screen's: the next test starts without this one's.
        new MemoryAssetLoader().clearCache();
        rig.close();
        RuntimeEnvironment.setFontScale(1f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
    }

    private void onHome(Check check) throws Exception {
        ActivityController<Home> controller = Robolectric.buildActivity(Home.class).setup().visible();
        try {
            check.on(controller.get());
        } finally {
            controller.pause().stop().destroy();
        }
    }

    /** Lays the screen out until what one pass asks of the next has been done. */
    private static void settle(Home home) {
        View root = home.getWindow().getDecorView();
        int w = home.getResources().getDisplayMetrics().widthPixels, h = home.getResources().getDisplayMetrics().heightPixels;
        for (int i = 0; i < 4; i++) {
            root.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
            root.layout(0, 0, w, h);
            root.getViewTreeObserver().dispatchOnGlobalLayout();
            if (i < 3) shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300));
        }
    }

    /**
     * One PC with a library, shown the way a completed refresh shows it. With an {@code owner} its first game runs, started by this device
     * or another one. {@code art}: every game has its cover in memory, as after a load; without, the PC has none.
     */
    private RecyclerView show(Home home, String owner, boolean art) throws Exception {
        boolean running = !owner.equals(NOBODY);
        ComputerDetails tower = nativeHost("tower", running ? "Studio PC" : "Tower", true);
        if (!running) tower.caps = HostCapabilities.UNKNOWN;
        HostFeed feed = ReflectionHelpers.getField(home, "feed");
        ReflectionHelpers.setField(feed, "binder", new ComputerManagerService().new ComputerManagerBinder() {
            @Override public boolean isPersistent() { return false; }
            @Override public void startPolling(ComputerManagerListener listener) { }
            @Override public void stopPolling() { }
            @Override public void invalidateStateForComputer(String uuid) { }
            @Override public ComputerDetails pollComputerNow(String uuid) {
                home.polls.add(uuid);
                return nativeHost(uuid, "Tower", false);
            }
            @Override public String getUniqueId() { return null; }
            @Override public void waitForPollingStopped() { }
        });
        feed.update(tower);
        String[] listed = new String[TITLES.length];
        for (int i = 0; i < listed.length; i++) {
            listed[i] = running && i == 0 ? game("tower-g0", 1, "Redline", null, true) : game("tower-g" + i, i + 1, TITLES[i], null, false);
            if (art) continue;
            org.json.JSONObject bare = new org.json.JSONObject(listed[i]);
            bare.remove("artwork");
            listed[i] = bare.toString();
        }
        rig.transport.reply("tower", "library", ok(library("r", listed)));
        // A PC does not name another device's game to this one.
        rig.transport.reply("tower", "session", ok(!running ? NativeApiFixtures.IDLE : NativeApiFixtures.session("streaming", owner,
                owner.equals(HERE) ? "{\"install_id\":\"tower-g0\",\"app_id\":1,\"title\":\"Redline\"}" : "null", "[]")));
        ConsoleSnapshot snapshot = rig.repository.refresh(Collections.singletonList(nativeHost("tower", tower.name, true)));
        HomeModel model = HomeModel.of(snapshot, Collections.singleton("tower"));
        if (running) HomeDestinationsTest.capabilities(tower, true, true);
        MemoryAssetLoader memory = new MemoryAssetLoader();
        for (HomeModel.GameCard card : model.allGames) {
            if (!art) break;
            Bitmap picture = Bitmap.createBitmap(300, 450, Bitmap.Config.ARGB_8888);
            picture.eraseColor(0xFF000000 | card.title.hashCode());
            memory.populateCache(new CachedAppAssetLoader.LoaderTuple(tower, CoverLoaders.appOf(card.title, card.appId, card.source)),
                    new ScaledBitmap(300, 450, picture));
        }
        covers = new CoverLoaders(home, "unique", 120);
        ReflectionHelpers.setField(home, "covers", covers);
        shelves(home).setCovers(covers);
        ReflectionHelpers.callInstanceMethod(home, "show", from(int.class, ReflectionHelpers.<Integer>getField(home, "generation")),
                from(ConsoleSnapshot.class, snapshot), from(HomeModel.class, model), from(boolean.class, false), from(boolean.class, true));
        settle(home);
        return home.findViewById(R.id.console_list);
    }

    private static ConsoleHomeAdapter shelves(Home home) {
        return ReflectionHelpers.getField(home, "shelves");
    }

    private static GameStage stage(Home home) {
        GameStage stage = home.findViewById(R.id.home_stage);
        assertNotNull("the stage is on the page", stage);
        return stage;
    }

    /** What stands behind a phone's or a handheld's stage. */
    private static HomeStage words(Home home) {
        return ReflectionHelpers.getField(shelves(home), "stage");
    }

    private static String text(View root, int id) {
        return ((TextView) root.findViewById(id)).getText().toString();
    }

    private static int left(View view) {
        int[] at = new int[2];
        view.getLocationInWindow(at);
        return at[0];
    }

    private static int top(View view) {
        int[] at = new int[2];
        view.getLocationInWindow(at);
        return at[1];
    }

    private static int foot(View view) {
        return top(view) + view.getHeight();
    }

    @Test
    public void aRunningGameHasAPhonesStageWithItsStatusAndResume() throws Exception {
        onHome(home -> {
            show(home, HERE, true);
            GameStage stage = stage(home);
            assertTrue(home.findViewById(R.id.shell_home).isSelected());
            assertTrue(home.findViewById(R.id.shell_work).isShown());
            assertEquals("Studio PC", text(home.getWindow().getDecorView(), R.id.home_pc_name));
            assertEquals("Redline", text(stage, R.id.hero_title));
            assertEquals(home.getString(R.string.console_running_on, "Studio PC"), text(stage, R.id.stage_status));
            assertTrue("a state has its dot", stage.findViewById(R.id.stage_status_dot).isShown());
            assertEquals(home.getString(R.string.applist_menu_resume), stage.play().getText().toString());
            assertTrue(stage.play().isShown() && stage.play().isClickable());
            assertEquals("the art starts at the window's top", 0, top(stage));
            assertTrue("Play stands above the bar", foot(stage.play()) <= top(home.findViewById(R.id.shell_bar)));

            home.findViewById(R.id.shell_work).performClick();
            settle(home);
            assertTrue(home.findViewById(R.id.home_work_status).isShown());
            assertFalse("Work has the page to itself", stage.play().isShown());
            home.findViewById(R.id.shell_home).performClick();
            settle(home);
            assertTrue(stage.play().isShown());
        });
    }

    /** Rubylight #316: a game another device started runs on the PC too, but there is nothing to resume here. */
    @Test
    public void playSaysResumeOnlyForAGameThisDeviceStarted() throws Exception {
        for (String owner : new String[] {ELSEWHERE, HERE}) {
            onHome(home -> {
                show(home, owner, true);
                GameStage stage = stage(home);
                assertEquals("the running game leads the page", "Redline", text(stage, R.id.hero_title));
                assertEquals(home.getString(R.string.console_running_on, "Studio PC"), text(stage, R.id.stage_status));
                assertEquals("started by " + owner, home.getString(owner.equals(HERE) ? R.string.applist_menu_resume : R.string.library_play),
                        stage.play().getText().toString());
            });
        }
    }

    @Test
    @Config(qualifiers = HANDHELD)
    public void aHandheldsStageRunsFromEdgeToEdgeBehindTheBar() throws Exception {
        onHome(home -> {
            show(home, HERE, true);
            GameStage stage = stage(home);
            assertEquals(0, left(stage));
            assertEquals(0, top(stage));
            assertEquals(home.getResources().getDisplayMetrics().widthPixels, stage.getWidth());
            assertEquals("the art goes behind the bar", 0, top(stage.art()));
            assertEquals(home.getString(R.string.applist_menu_resume), stage.play().getText().toString());
            assertTrue("the words stand under the bar", top(stage.findViewById(R.id.hero_title)) >= foot(home.findViewById(R.id.shell_bar)));
            assertTrue(foot(stage.play()) <= home.getResources().getDisplayMetrics().heightPixels);
        });
    }

    @Test
    public void theOnlyPcsCompleteMenuIsBehindThePicker() throws Exception {
        onHome(home -> {
            show(home, HERE, true);
            assertNull("a PC has no card among the games", shelves(home).positionOfKey("host:tower"));
            View pc = home.findViewById(R.id.home_pc);
            assertTrue(pc.isShown() && pc.isFocusable());
            assertTrue(pc.performClick());
            ActionSheet menu = HomeShellCase.openSheet();
            assertNotNull(menu);
            List<String> labels = HostMenuFixture.titles(HomeShellCase.labels(menu));
            assertFalse(labels.contains(home.getString(R.string.console_filter_only_pc)));
            assertFalse(labels.contains(home.getString(R.string.console_filter_all_pcs)));
            for (int id : new int[] {R.string.library_open, R.string.files_menu, R.string.pc_menu_settings, R.string.host_menu_manage}) {
                assertTrue(home.getString(id) + " in " + labels, labels.contains(home.getString(id)));
            }
            HostMenuFixture.open(menu, R.string.files_menu);
            assertNotNull(HostMenuFixture.button(menu, R.string.folders_title));
            menu.findViewById(R.id.action_sheet_back).performClick();
            assertEquals(labels, HostMenuFixture.titles(HomeShellCase.labels(menu)));
            HostMenuFixture.open(menu, R.string.host_menu_manage);
            for (int id : new int[] {R.string.host_menu_rename, R.string.host_administration_menu, R.string.pcview_menu_unpair_pc,
                    R.string.pcview_menu_delete_pc}) {
                assertNotNull(home.getString(id), HostMenuFixture.button(menu, id));
            }
            HomeShellCase.closeSheet(menu);
        });
    }

    @Test
    public void aPcFilterCanBeClearedEvenAfterTheOtherPcDisappears() throws Exception {
        onHome(home -> {
            show(home, HERE, true);
            ConsoleSnapshot snapshot = ReflectionHelpers.getField(home, "shownSnapshot");
            HomeModel filtered = HomeModel.of(snapshot, Collections.singleton("tower"), Collections.emptySet(), "tower");
            ReflectionHelpers.setField(home, "model", filtered);
            HomeHostFilter.set(home, "tower");
            HostCapsule capsule = ReflectionHelpers.getField(home, "capsule");
            capsule.show(filtered);
            assertTrue(home.findViewById(R.id.home_pc).performClick());
            ActionSheet menu = HomeShellCase.openSheet();
            assertNotNull(menu);
            assertTrue(HostMenuFixture.button(menu, R.string.console_filter_all_pcs).performClick());
            assertNull(HomeHostFilter.chosen(home));
        });
    }

    @Test
    public void aGameWithOnlyACoverHasItBesideTheWordsAndBehindThem() throws Exception {
        onHome(home -> {
            show(home, NOBODY, true);
            GameStage stage = stage(home);
            assertEquals(words(home).game().title, text(stage, R.id.hero_title));
            assertEquals(home.getString(R.string.library_play), stage.play().getText().toString());
            assertTrue(stage.cover().isShown());
            assertNotNull(stage.coverImage().getDrawable());
            assertEquals("no tile over a cover", View.GONE, stage.coverText().getVisibility());
            assertTrue(stage.art().shown(), stage.art().shown().endsWith(":cover"));
        });
    }

    /** The game stays the same, only its picture is another one. */
    @Test
    public void aPictureChosenForTheGameOnTheStageShowsThereToo() throws Exception {
        onHome(home -> {
            show(home, NOBODY, true);
            StageArt art = stage(home).art();
            String before = art.shown();
            HomeModel.GameCard card = words(home).game();
            NvApp game = CoverLoaders.appOf(card.title, card.appId, card.source);
            PictureSheet.Screen screen = ReflectionHelpers.getField(ReflectionHelpers.getField(home, "pictures"), "screen");
            for (boolean chosen : new boolean[] {true, false}) {
                assertTrue(chosen ? ChosenPictures.choose(home, card.hostUuid, game, null) : ChosenPictures.automatic(home, card.hostUuid, game));
                screen.onPictureChanged();
                // Nobody tells this stage of a cover that arrives, so it shows what is known at once.
                String expected = chosen ? "tile:" + card.title : before;
                int tile = chosen ? View.VISIBLE : View.GONE;
                for (int i = 0; i < 250 && !(expected.equals(art.shown()) && stage(home).coverText().getVisibility() == tile); i++) {
                    Thread.sleep(20);
                    shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(20));
                }
                assertEquals(expected, art.shown());
                assertEquals("beside the words, too", tile, stage(home).coverText().getVisibility());
            }
        });
    }

    @Test
    public void aGameWithoutArtHasItsTileAndKeepsItsTitleAndPlay() throws Exception {
        onHome(home -> {
            show(home, NOBODY, false);
            GameStage stage = stage(home);
            String title = words(home).game().title;
            assertEquals(title, text(stage, R.id.hero_title));
            assertTrue(stage.cover().isShown());
            assertEquals("the tile says the name", title, stage.coverText().getText().toString());
            assertEquals(View.VISIBLE, stage.coverText().getVisibility());
            assertEquals("tile:" + title, stage.art().shown());
            assertTrue(stage.play().isShown() && stage.play().isEnabled());
        });
    }

    /** A refresh shows the same game again: its picture stays, with no blur baked and no fade started again. */
    @Test
    public void theSameGameAgainKeepsItsPicture() throws Exception {
        onHome(home -> {
            show(home, NOBODY, true);
            StageArt art = stage(home).art();
            for (int i = 0; i < 250 && ReflectionHelpers.getField(art, "now") == null; i++) {
                Thread.sleep(20);
                shadowOf(Looper.getMainLooper()).idle();
            }
            Object picture = ReflectionHelpers.getField(art, "now");
            assertNotNull("the picture is baked", picture);
            words(home).show(words(home).game(), true, true);
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300));
            assertSame(picture, ReflectionHelpers.getField(art, "now"));
        });
    }

    @Test
    public void theFirstShelfShowsUnderTheStageOfALargePhone() throws Exception {
        onHome(home -> assertAShelfShows(home, show(home, NOBODY, true), true));
    }

    @Test
    @Config(qualifiers = "w360dp-h800dp-port-night-xhdpi")
    public void theFirstShelfShowsUnderTheStageOfAUsualPhone() throws Exception {
        onHome(home -> assertAShelfShows(home, show(home, NOBODY, true), true));
    }

    @Test
    @Config(qualifiers = "w360dp-h640dp-port-night-xhdpi")
    public void aSmallPhoneStillShowsTheFirstShelfsHeading() throws Exception {
        onHome(home -> assertAShelfShows(home, show(home, NOBODY, true), false));
    }

    /** The first shelf's heading and, where there is room, the upper half of its covers stand above the bar. */
    private static void assertAShelfShows(Home home, RecyclerView list, boolean covers) {
        int bar = top(home.findViewById(R.id.shell_bar));
        assertTrue(foot(stage(home).play()) <= bar);
        View shelf = list.getLayoutManager().findViewByPosition(1);
        assertNotNull("the first shelf is on the screen", shelf);
        View heading = shelf.findViewById(R.id.shelf_title);
        assertTrue("its heading ends at " + foot(heading) + " over " + bar, foot(heading) <= bar);
        if (!covers) return;
        View art = ((ViewGroup) shelf.findViewById(R.id.shelf_cards)).getChildAt(0).findViewById(R.id.console_cover_frame);
        assertTrue("the middle of its covers is at " + (top(art) + art.getHeight() / 2) + " over " + bar, top(art) + art.getHeight() / 2 <= bar);
    }

    @Test
    public void aSavedGameChecksOnlyItsPcAndItsMenuLeadsToTheGamesPage() throws Exception {
        onHome(home -> {
            show(home, NOBODY, true);
            HostFeed feed = ReflectionHelpers.getField(home, "feed");
            ComputerDetails pc = nativeHost("tower", "Tower", false);
            feed.update(pc);
            ConsoleSnapshot snapshot = ReflectionHelpers.getField(home, "shownSnapshot");
            HomeModel offline = HomeModel.of(snapshot, Collections.emptySet());
            ReflectionHelpers.setField(home, "model", offline);
            ReflectionHelpers.setField(home, "repository", rig.repository);
            HostCapsule capsule = ReflectionHelpers.getField(home, "capsule");
            capsule.show(offline);
            shelves(home).submit(offline);
            settle(home);
            assertTrue(home.findViewById(R.id.home_pc).isShown() && home.findViewById(R.id.home_pc).isClickable());
            GameStage stage = stage(home);
            assertEquals(home.getString(R.string.files_refresh), stage.play().getText().toString());
            stage.play().performClick();
            stage.play().performClick();
            HomeShellCase.await(() -> !feed.rechecking());
            assertEquals(Collections.singletonList("tower"), home.polls);
            assertTrue(home.launches.isEmpty());
            assertNull(shadowOf(home).getNextStartedActivity());

            stage.findViewById(R.id.hero_more).performClick();
            androidx.appcompat.app.AlertDialog menu =
                    (androidx.appcompat.app.AlertDialog) org.robolectric.shadows.ShadowDialog.getLatestDialog();
            android.widget.ListView actions = menu.getListView();
            assertEquals(home.getString(R.string.title_details), actions.getItemAtPosition(0).toString());
            actions.performItemClick(null, 0, actions.getItemIdAtPosition(0));
            Intent details = shadowOf(home).getNextStartedActivity();
            assertEquals("tower", details.getStringExtra(GameDetailActivity.EXTRA_HOST_UUID));
            assertFalse(details.getBooleanExtra(GameDetailActivity.EXTRA_OPEN_PLAY, false));
        });
    }

    @Test
    public void aPcThatGoesAwayTurnsPlayIntoACheckAndBack() throws Exception {
        onHome(home -> {
            show(home, NOBODY, true);
            GameStage stage = stage(home);
            HomeStage words = words(home);
            HomeModel.GameCard game = words.game();
            HostFeed feed = ReflectionHelpers.getField(home, "feed");
            ComputerDetails host = feed.host(game.hostUuid);
            host.state = ComputerDetails.State.OFFLINE;
            words.show(game, true, false);
            assertEquals(home.getString(R.string.files_refresh), stage.play().getText().toString());
            assertEquals(home.getString(R.string.console_host_offline) + " · " + game.hostName, text(stage, R.id.stage_status));
            // A poll can finish while someone presses Check again: what the button said is what it does.
            host.state = ComputerDetails.State.ONLINE;
            assertTrue(stage.play().performClick());
            assertNull(shadowOf(home).getNextStartedActivity());
            assertTrue(home.launches.isEmpty());
            assertTrue(home.polls.isEmpty());
            words.show(game, true, false);
            assertEquals(home.getString(R.string.library_play), stage.play().getText().toString());

            assertTrue("the cover leads to the game's page", stage.cover().performClick());
            Intent details = shadowOf(home).getNextStartedActivity();
            assertNotNull(details);
            assertEquals(GameDetailActivity.class.getName(), details.getComponent().getClassName());
            assertEquals(game.appId, details.getIntExtra(GameDetailActivity.EXTRA_APP_ID, -1));
            assertFalse(details.getBooleanExtra(GameDetailActivity.EXTRA_OPEN_PLAY, false));
        });
    }

    @Test
    @Config(qualifiers = "de-w320dp-h640dp-port-night-xhdpi")
    public void aNarrowPhoneWithLargeTextKeepsBothActionsAndTheWholeBar() throws Exception {
        RuntimeEnvironment.setFontScale(1.5f);
        onHome(home -> {
            show(home, NOBODY, true);
            int width = home.getResources().getDisplayMetrics().widthPixels;
            int target = Math.round(48 * home.getResources().getDisplayMetrics().density);
            GameStage stage = stage(home);
            TextView play = stage.play();
            View more = stage.findViewById(R.id.hero_more);
            for (View action : new View[] {play, more}) {
                assertTrue(action.isShown() && action.isClickable());
                assertTrue(action.getWidth() >= target && action.getHeight() >= target);
            }
            assertTrue(left(play) + play.getWidth() <= left(more));
            assertTrue(left(more) + more.getWidth() <= width);
            assertEquals("nothing of the word is cut", 0, play.getLayout().getEllipsisCount(0));
            assertTrue(play.getContentDescription().toString().contains(words(home).game().title));
            ViewGroup items = home.findViewById(R.id.shell_bar_items);
            for (int i = 0; i < items.getChildCount(); i++) {
                View item = items.getChildAt(i);
                if (item.isShown()) assertTrue(item.getWidth() > 0 && left(item) >= 0 && left(item) + item.getWidth() <= width);
            }
        });
    }

    @Test
    @Config(qualifiers = TV)
    public void aTvsStageNamesTheCardTheKeysAreOn() throws Exception {
        onHome(home -> {
            RecyclerView list = show(home, NOBODY, true);
            GameStage stage = stage(home);
            assertTrue("it stands over the shelves", foot(stage) <= top(list) && stage.getParent() != list);
            Object root = ReflectionHelpers.callInstanceMethod(home.getWindow().getDecorView(), "getViewRootImpl");
            ReflectionHelpers.callInstanceMethod(root, "ensureTouchMode", from(boolean.class, false));
            RecyclerView cards = list.getChildAt(0).findViewById(R.id.shelf_cards);
            assertNotNull("a shelf of cards", cards);
            for (int at : new int[] {1, 0}) {
                assertTrue(cards.getChildAt(at).requestFocus());
                settle(home);
                assertEquals(shelves(home).itemAt(new ConsoleHomeAdapter.Cursor(0, at)).game.title, text(stage, R.id.hero_title));
                assertTrue(stage.art().shown(), stage.art().shown().endsWith(":cover"));
            }
        });
    }

    /** The words' box is as wide as its widest line: beside a short name the lines above and below it were cut to the name's width. */
    @Test
    @Config(qualifiers = TV)
    public void theLinesAroundAShortNameAreShownWhole() throws Exception {
        onHome(home -> {
            show(home, NOBODY, true);
            GameStage stage = stage(home);
            for (boolean low : new boolean[] {false, true}) {
                stage.setLow(low);
                for (String name : new String[] {"Hue", "Salt Flats Rally", "Hue"}) {
                    stage.setStatus("Steam · Living-room PC", 0);
                    stage.setTitle(name);
                    stage.setFacts("Action · 42 h played · Played yesterday", 0);
                    settle(home);
                    for (int id : new int[] {R.id.stage_status, R.id.hero_title, R.id.hero_line}) {
                        TextView line = stage.findViewById(id);
                        String what = line.getText() + " beside " + name + (low ? ", low" : "");
                        android.text.Layout set = line.getLayout();
                        assertTrue(what, line.isShown());
                        assertEquals(what + " on one line", 1, set.getLineCount());
                        assertEquals(what + " is cut", 0, set.getEllipsisCount(0));
                        assertTrue(what + " in " + line.getWidth(), line.getWidth() >= line.getPaint().measureText(line.getText().toString()));
                    }
                }
            }
        });
    }

    /** From a short name to a longer one the box kept the short one's width: "Cinde…" for Cinder Road on a real TV with large covers. */
    @Test
    @Config(qualifiers = TV)
    public void aLongerNameAfterAShortOneIsShownWhole() throws Exception {
        onHome(home -> {
            show(home, NOBODY, true);
            GameStage stage = stage(home);
            TextView title = stage.findViewById(R.id.hero_title);
            for (boolean low : new boolean[] {false, true}) {
                stage.setLow(low);
                for (String name : new String[] {"Hue", "Cinder Road", "Salt Flats Rally"}) {
                    stage.setStatus("Steam", 0);
                    stage.setTitle(name);
                    settle(home);
                    android.text.Layout set = title.getLayout();
                    assertEquals(name + " is cut", 0, set.getEllipsisCount(set.getLineCount() - 1));
                    assertEquals(name + " on one line", 1, set.getLineCount());
                    assertTrue(name + " in " + title.getWidth(), title.getWidth() >= title.getPaint().measureText(name));
                }
            }
        });
    }

    @Test
    @Config(qualifiers = TV)
    public void aTvsStageTakesTheWideArtOnceItIsThereAndNeverALatePicture() throws Exception {
        GameInfo previous = ReflectionHelpers.getStaticField(GameInfo.class, "instance");
        try {
            onHome(home -> {
                show(home, NOBODY, true);
                StageArt art = stage(home).art();
                ConsoleSnapshot snapshot = ReflectionHelpers.getField(home, "shownSnapshot");
                HomeModel model = HomeModel.of(snapshot, Collections.singleton("tower"));
                HomeModel.GameCard first = model.library.get(0), other = model.library.get(1);
                // The first game has a wide picture on this device, as if its page had just been open.
                GameInfo.Game game = GameInfo.Game.of(CoverLoaders.appOf(first.title, first.appId, first.source));
                String key = GameInfoModel.clean(game.name, game.gameId, game.storeSource, game.storeId).key;
                String url = "https://example.invalid/hero.png";
                File dir = temporary.newFolder();
                ReflectionHelpers.setStaticField(GameInfo.class, "instance", new GameInfo(dir, request -> {
                    throw new AssertionError("a cached picture needs no network");
                }, () -> GameInfo.keys(home), true));
                File image = new File(new File(dir, "img"), GameInfoModel.files(key + "-hero", url)[1]);
                Files.createDirectories(image.getParentFile().toPath());
                try (FileOutputStream stream = new FileOutputStream(image)) {
                    assertTrue(Bitmap.createBitmap(640, 300, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, stream));
                }
                Files.write(new File(dir, GameInfoModel.files(key, null)[0]).toPath(),
                        new org.json.JSONObject().put("hero", url).toString().getBytes(StandardCharsets.UTF_8));
                GameInfo.keyPrefs(home).edit().putString(GameInfo.KEY_STEAMGRIDDB, "test").commit();
                assertEquals(image, GameInfo.get(home).cachedHero(game));

                HomeAmbience ambience = ReflectionHelpers.getField(home, "ambience");
                ShelfAdapter.Item item = new ShelfAdapter.Item(first.key, first, null), next = new ShelfAdapter.Item(other.key, other, null);
                List<Runnable> queued = new ArrayList<>();
                // The made-up games share one store id, and with it one picture: only the first game's is looked up here.
                covers.heroArt().setTestHooks(queued::add, null);
                ambience.refresh(next);
                settle(home);
                queued.clear();
                ambience.refresh(item);
                assertTrue("the keys must rest before a picture is looked up", queued.isEmpty());
                settle(home);
                assertEquals("wide art is asked for though there is a cover", 1, queued.size());
                assertEquals(first.key, ambience.current());
                Runnable late = queued.remove(0);
                ambience.refresh(next);
                settle(home);
                late.run();
                settle(home);
                HostFeed feed = ReflectionHelpers.getField(home, "feed");
                assertNotNull("the picture arrived", covers.heroArt().peek(feed.host(first.hostUuid),
                        CoverLoaders.appOf(first.title, first.appId, first.source), first.source));
                assertFalse("a late one does not stand behind the next game", String.valueOf(art.shown()).endsWith(":wide"));
                ambience.refresh(item);
                settle(home);
                assertTrue("back on its game it is there at once", String.valueOf(art.shown()).endsWith(":wide"));
                ambience.clear();
                assertNull("without a card there is no picture", art.shown());
            });
        } finally {
            ReflectionHelpers.setStaticField(GameInfo.class, "instance", previous);
        }
    }

    @Test
    public void withHomesArtworkOffAPhoneKeepsTheCoversOnThePlainCanvas() throws Exception {
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().putBoolean(AppTheme.HOME_ARTWORK, false).commit();
        onHome(home -> {
            RecyclerView list = show(home, NOBODY, true);
            GameStage stage = stage(home);
            assertNull(stage.art().shown());
            assertTrue(stage.cover().isShown());
            assertNotNull(stage.coverImage().getDrawable());
            ViewGroup shelf = list.getLayoutManager().findViewByPosition(1).findViewById(R.id.shelf_cards);
            ImageView cover = shelf.getChildAt(0).findViewById(R.id.console_cover);
            assertNotNull("the shelves keep their covers", cover.getDrawable());
        });
    }

    @Test
    @Config(qualifiers = TV)
    public void withHomesArtworkOffATvAsksForNoPictureAndStillNamesTheGame() throws Exception {
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().putBoolean(AppTheme.HOME_ARTWORK, false).commit();
        onHome(home -> {
            RecyclerView list = show(home, NOBODY, true);
            List<Runnable> queued = new ArrayList<>();
            covers.heroArt().setTestHooks(queued::add, null);
            Object root = ReflectionHelpers.callInstanceMethod(home.getWindow().getDecorView(), "getViewRootImpl");
            ReflectionHelpers.callInstanceMethod(root, "ensureTouchMode", from(boolean.class, false));
            RecyclerView cards = list.getChildAt(0).findViewById(R.id.shelf_cards);
            assertTrue(cards.getChildAt(1).requestFocus());
            settle(home);
            assertNull(stage(home).art().shown());
            assertTrue(queued.isEmpty());
            assertTrue(text(stage(home), R.id.hero_title).length() > 0);
            ImageView cover = cards.getChildAt(1).findViewById(R.id.console_cover);
            assertNotNull(cover.getDrawable());
        });
    }
}
