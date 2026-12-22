package com.limelight.console;

import static com.limelight.console.HomeLibraryRowsTest.found;
import static com.limelight.console.HomeLibraryRowsTest.game;
import static com.limelight.nativeapi.NativeApiFixtures.library;
import static com.limelight.nativeapi.NativeApiFixtures.nativeHost;
import static com.limelight.nativeapi.NativeApiFixtures.ok;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;
import android.view.View;
import android.view.ContextThemeWrapper;
import android.widget.FrameLayout;

import com.limelight.R;
import com.limelight.nativeapi.ConsoleSnapshot;
import com.limelight.nativeapi.NativeApiFixtures;
import com.limelight.nvstream.http.ComputerDetails;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;

/** The library's cards: the line under a cover, the grey of a game not installed, a shelf's heading and the All games filters. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class, qualifiers = "w960dp-h540dp-television-xhdpi")
public class LibraryCardsTest {
    @Rule public TemporaryFolder temporary = new TemporaryFolder();

    private ConsoleRig rig;
    private Context context;
    private final List<String> opened = new ArrayList<>();
    private final List<String> games = new ArrayList<>();

    @Before
    public void setUp() throws Exception {
        rig = new ConsoleRig(temporary.newFolder());
        context = new ContextThemeWrapper(RuntimeEnvironment.getApplication(), R.style.AppTheme);
    }

    @After
    public void tearDown() {
        rig.close();
    }

    private void tower(List<String> features, String... list) {
        StringBuilder names = new StringBuilder("[\"library\"");
        for (String feature : features) names.append(",\"").append(feature).append('"');
        rig.transport.reply("tower", "capabilities", ok("{\"api_version\":1,\"features\":" + names + "],"
                + "\"permissions\":{\"list\":true,\"view\":true,\"launch\":true}}"));
        rig.transport.reply("tower", "library", ok(library("t", list)));
        rig.transport.reply("tower", "session", ok(NativeApiFixtures.IDLE));
    }

    private HomeModel model() throws Exception {
        return HomeModel.of(rig.repository.refresh(Collections.singletonList(nativeHost("tower", "Tower", true))),
                new HashSet<>(Collections.singletonList("tower")));
    }

    private final ConsoleHomeAdapter.Listener listener = new ConsoleHomeAdapter.Listener() {
        @Override public void onGame(HomeModel.GameCard card) { games.add(card.title); }
        @Override public void onGameMenu(HomeModel.GameCard card) { }
        @Override public void onGameToggleFavourite(HomeModel.GameCard card) { }
        @Override public void onHost(HomeModel.HostCard card) { }
        @Override public void onHostOptions(HomeModel.HostCard card) { }
        @Override public void onAllGames(String filter) { opened.add(filter); }
    };

    private ConsoleHomeAdapter adapter(HomeModel model) {
        ConsoleHomeAdapter adapter = new ConsoleHomeAdapter(context, null, uuid -> null, listener);
        adapter.setTelevision(com.limelight.ui.GlassForm.of(context) == com.limelight.ui.GlassForm.TELEVISION);
        adapter.submit(model);
        return adapter;
    }

    private ShelfAdapter.CardHolder card(ConsoleHomeAdapter adapter, String row, int card) {
        ConsoleHomeAdapter.ShelfHolder shelf = shelf(adapter, row);
        FrameLayout parent = new FrameLayout(context);
        ShelfAdapter.CardHolder holder = shelf.adapter.onCreateViewHolder(parent, shelf.adapter.getItemViewType(card));
        shelf.adapter.onBindViewHolder(holder, card);
        return holder;
    }

    private ConsoleHomeAdapter.ShelfHolder shelf(ConsoleHomeAdapter adapter, String row) {
        int at = -1;
        for (int i = 0; i < adapter.rowCount(); i++) {
            if (row.equals(adapter.rowKey(i))) at = i;
        }
        assertTrue(row + " is a shelf", at >= 0);
        ConsoleHomeAdapter.ShelfHolder shelf = adapter.onCreateViewHolder(new FrameLayout(context), 0);
        adapter.onBindViewHolder(shelf, at);
        return shelf;
    }

    private static int count(ConsoleHomeAdapter adapter, String row) {
        for (int i = 0; i < adapter.rowCount(); i++) {
            if (row.equals(adapter.rowKey(i))) return adapter.cardCount(i);
        }
        return -1;
    }

    @Test
    @Config(qualifiers = "w411dp-h891dp-xxhdpi")
    public void aGameNotInstalledIsGreyFromTheBindAndSaysSoUnderItsName() throws Exception {
        tower(Collections.emptyList(), game(1, "Portal", "steam", false, null), game(2, "Doom", "steam", true, null));
        ConsoleHomeAdapter adapter = adapter(model());
        ShelfAdapter.CardHolder doom = card(adapter, "shelf:store:steam", 0);
        ShelfAdapter.CardHolder portal = card(adapter, "shelf:store:steam", 1);
        assertNull("an installed poster keeps its colours", doom.image.getColorFilter());
        assertNotNull("a poster not installed is grey", portal.image.getColorFilter());
        assertEquals("Portal", portal.title.getText().toString());
        assertEquals(View.VISIBLE, portal.badge.getVisibility());
        assertEquals(context.getString(R.string.console_chip_not_installed), portal.badge.getText().toString());
        assertNull("no dot: it is no state", portal.badge.getCompoundDrawablesRelative()[0]);
        // An installed game keeps the line's room, so the shelf is as high as its neighbours, and says nothing.
        assertEquals(View.INVISIBLE, doom.badge.getVisibility());
        assertEquals("", doom.badge.getText().toString());
        String description = portal.itemView.getContentDescription().toString();
        assertTrue(description, description.startsWith("Portal, Steam, "));
        assertTrue(description, description.contains(context.getString(R.string.console_chip_not_installed)));
        assertTrue(description, description.contains(context.getString(R.string.console_card_on_host, "Tower")));
        // The same holder, recycled for an installed game, loses the grey.
        ConsoleHomeAdapter.ShelfHolder shelf = shelf(adapter, "shelf:store:steam");
        ShelfAdapter.CardHolder reused = shelf.adapter.onCreateViewHolder(new FrameLayout(context),
                shelf.adapter.getItemViewType(1));
        shelf.adapter.onBindViewHolder(reused, 1);
        assertNotNull(reused.image.getColorFilter());
        shelf.adapter.onBindViewHolder(reused, 0);
        assertNull("the recycled poster keeps no grey", reused.image.getColorFilter());
        assertNotEquals(context.getString(R.string.console_chip_not_installed), reused.badge.getText().toString());
    }

    /** Collided with every logotype on the real TV ("OCEA[badge]N"): a poster is its art, the stage names the store. */
    @Test
    public void aPosterCarriesNoStoreMarkAndTheStageNamesTheStore() throws Exception {
        tower(Collections.emptyList(),
                "{\"install_id\":\"i1\",\"app_id\":1,\"title\":\"Tetris\",\"game_id\":\"g1\","
                        + "\"store\":{\"source\":\"itch\",\"name\":\"itch.io\"},\"installed\":true,\"running\":false}",
                game(2, "Desktop", null, true, null), game(3, "Doom", "steam", true, null));
        HomeModel model = model();
        ConsoleHomeAdapter adapter = adapter(model);
        for (ShelfAdapter.CardHolder poster : new ShelfAdapter.CardHolder[] {card(adapter, "shelf:store:itch", 0), card(adapter, "shelf:store:steam", 0)}) {
            assertEquals("no words and no glyph on the art", 0, visibleChips(poster.frame));
        }
        String where = context.getString(R.string.console_card_on_host, "Tower");
        assertEquals("itch.io · " + where, status(named(model, "Tetris")));
        assertEquals("Steam · " + where, status(named(model, "Doom")));
        assertEquals("an app of no store says only where it is", where, status(named(model, "Desktop")));
    }

    /** The stage with this game on it. */
    private GameStage stage(HomeModel.GameCard card) {
        GameStage view = new GameStage(context);
        new HomeStage(view, listener, () -> null, uuid -> nativeHost("tower", "Tower", true)).show(card, false, false);
        return view;
    }

    private String status(HomeModel.GameCard card) {
        return ((android.widget.TextView) stage(card).findViewById(R.id.stage_status)).getText().toString();
    }

    private String facts(HomeModel.GameCard card) {
        return ((android.widget.TextView) stage(card).findViewById(R.id.hero_line)).getText().toString();
    }

    @Test
    public void aRunningGamesStageSaysWhereItRunsAndItsStoreUnderTheTitle() throws Exception {
        tower(Collections.emptyList(), NativeApiFixtures.game("t-1", 1, "Portal", "steam:1", true));
        HomeModel.GameCard portal = named(model(), "Portal");
        assertEquals(context.getString(R.string.console_running_on, "Tower"), status(portal));
        assertEquals("Steam", facts(portal));
    }

    @Test
    public void theStagesFactsHavePlayTimeAndTheLastTime() throws Exception {
        long now = System.currentTimeMillis() / 1000L, twoDaysAgo = now - 2 * 86_400L;
        tower(Collections.emptyList(),
                "{\"install_id\":\"i1\",\"app_id\":1,\"title\":\"Hades\",\"game_id\":\"g1\","
                        + "\"store\":{\"source\":\"steam\",\"name\":\"Steam\"},\"installed\":true,\"running\":false,"
                        + "\"playtime_minutes\":150,\"last_played\":" + twoDaysAgo + "}");
        assertEquals(context.getString(R.string.console_played_time, "2.5\u00a0h") + " · "
                + ConsoleHomeListAdapter.listLine(context, null, twoDaysAgo, now), facts(named(model(), "Hades")));
        assertEquals("45\u00a0min", HomeStage.playtime(context, 45L));
        assertEquals("42\u00a0h", HomeStage.playtime(context, 2520L));
        assertNull(HomeStage.playtime(context, 0L));
        assertEquals("two genres at most", Arrays.asList("Action", "Roguelike"),
                HomeStage.genresOf(new org.json.JSONObject("{\"genres\":[\"Action\",\"Roguelike\",\"Indie\"]}")));
    }

    /** "Steam 10", as the target has it: a TV's headings count their games too. */
    @Test
    public void aShelfOnATvCountsItsGames() throws Exception {
        String[] list = new String[23];
        for (int i = 0; i < list.length; i++) list[i] = game(i + 1, String.format("Game %02d", i), "steam", true, null);
        tower(Collections.emptyList(), list);
        assertEquals("23", shelf(adapter(model()), "shelf:store:steam").count.getText().toString());
    }

    private static HomeModel.GameCard named(HomeModel model, String title) {
        for (HomeModel.GameCard game : model.allGames) {
            if (game.title.equals(title)) return game;
        }
        throw new AssertionError(title);
    }

    private static int visibleChips(View view) {
        if (view.getVisibility() != View.VISIBLE) return 0;
        if (view instanceof android.widget.TextView && !(view instanceof com.limelight.ui.NoArtTile)) {
            android.widget.TextView text = (android.widget.TextView) view;
            if (text.length() > 0 || text.getCompoundDrawablesRelative()[0] != null) return 1;
        }
        int chips = 0;
        if (view instanceof android.view.ViewGroup) {
            android.view.ViewGroup group = (android.view.ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) chips += visibleChips(group.getChildAt(i));
        }
        return chips;
    }

    @Test
    @Config(qualifiers = "w411dp-h891dp-xxhdpi")
    public void aRunningGameHasTheLiveDotAndAStarredOneSaysSoToAScreenReader() throws Exception {
        tower(Collections.emptyList(), NativeApiFixtures.game("t-1", 1, "Portal", "steam:1", true));
        rig.repository.setFavourite("tower", "Tower", "t-1", 1, "Portal", true);
        ConsoleHomeAdapter adapter = adapter(model());
        ShelfAdapter.CardHolder portal = card(adapter, "shelf:store:steam", 0);
        assertEquals(View.VISIBLE, portal.badge.getVisibility());
        assertEquals(context.getString(R.string.console_badge_running), portal.badge.getText().toString());
        assertNotNull("Running has the green dot", portal.badge.getCompoundDrawablesRelative()[0]);
        String description = portal.itemView.getContentDescription().toString();
        assertTrue(description, description.contains(context.getString(R.string.console_favourite_description)));
    }

    @Test
    public void aRowPastTwentyShowsTwentyAndItsHeadingOpensThemAll() throws Exception {
        String[] list = new String[23];
        for (int i = 0; i < list.length; i++) list[i] = game(i + 1, String.format("Game %02d", i), "steam", true, null);
        tower(Collections.emptyList(), list);
        ConsoleHomeAdapter adapter = adapter(model());
        assertEquals(HomeModel.ROW_CAP, count(adapter, "shelf:store:steam"));
        ConsoleHomeAdapter.ShelfHolder steam = shelf(adapter, "shelf:store:steam");
        assertEquals("Steam", steam.title.getText().toString());
        assertEquals("the heading counts them all", "23", steam.count.getText().toString());
        assertEquals("and has the chevron", View.VISIBLE, steam.more.getVisibility());
        assertTrue(steam.head.isFocusable() && steam.head.isClickable());
        assertEquals(context.getResources().getQuantityString(R.plurals.console_all_tile_description, 23, "Steam", 23),
                steam.head.getContentDescription().toString());
        steam.head.performClick();
        assertEquals(Collections.singletonList("store:steam"), opened);
    }

    @Test
    public void aRowOfTwentyShowsThemAll() throws Exception {
        String[] list = new String[20];
        for (int i = 0; i < list.length; i++) list[i] = game(i + 1, "Game " + i, "steam", true, null);
        tower(Collections.emptyList(), list);
        assertEquals(20, count(adapter(model()), "shelf:store:steam"));
    }

    @Test
    public void aGameNotAddedSaysWhatAddingTakes() throws Exception {
        tower(Collections.singletonList("library.unadded"), game(1, "Portal", "steam", true, null), found("Hades", "epic"));
        HomeModel model = model();
        ShelfAdapter.CardHolder hades = card(adapter(model), "shelf:unadded", 0);
        assertFalse(model.row("shelf:unadded").cards.get(0).addable);
        assertEquals(context.getString(R.string.console_add_on_pc), hades.badge.getText().toString());
        assertEquals("Hades", hades.imageText.getText().toString());
        assertTrue(hades.itemView.getContentDescription().toString()
                .contains(context.getString(R.string.console_add_on_pc)));
    }

    @Test
    public void aGameNotAddedOnAHostThatAddsSaysNotAdded() throws Exception {
        tower(Arrays.asList("library.unadded", "library.add"), game(1, "Portal", "steam", true, null), found("Hades", "epic"));
        HomeModel model = model();
        assertTrue(model.row("shelf:unadded").cards.get(0).addable);
        assertEquals(context.getString(R.string.console_chip_not_added),
                card(adapter(model), "shelf:unadded", 0).badge.getText().toString());
    }

    @Test
    public void addingAGameAsksTheHostAndReturnsTheEntryItAdded() throws Exception {
        tower(Arrays.asList("library.unadded", "library.add"), found("Hades", "epic"));
        model();
        rig.transport.reply("tower", "library_add", ok("{\"install_id\":\"i9\",\"app_id\":9,\"title\":\"Hades\","
                + "\"game_id\":\"found:Hades\",\"added\":true}"));
        ComputerDetails tower = nativeHost("tower", "Tower", true);
        ConsoleSnapshot.AddedGame added = rig.repository.addToLibrary(tower, "found:Hades");
        assertNotNull(added);
        assertEquals(9, added.appId);
        assertEquals("i9", added.installId);
        assertEquals("tower|library_add", rig.transport.calls.get(rig.transport.calls.size() - 1));
        assertTrue(rig.transport.arguments.get(rig.transport.arguments.size() - 1).contains("found:Hades"));
        // The answer is one entry, never the library: what is saved stays the host's last library until a refresh.
        HomeModel saved = HomeModel.of(rig.repository.cached(Collections.singletonList(tower)),
                new HashSet<>(Collections.singletonList("tower")));
        assertEquals(1, saved.row("shelf:unadded").cards.size());
        assertEquals(1, saved.allGames.size());

        // The reload after an add reads the library, which now lists it.
        rig.transport.reply("tower", "library", ok(library("t2",
                "{\"install_id\":\"i9\",\"app_id\":9,\"title\":\"Hades\",\"game_id\":\"found:Hades\","
                        + "\"store\":{\"source\":\"epic\"},\"installed\":true,\"added\":true,\"running\":false}")));
        HomeModel fresh = model();
        assertNull(fresh.row("shelf:unadded"));
        assertEquals(9, fresh.row("shelf:store:epic").cards.get(0).appId);
    }

    @Test
    public void aHostThatAnswersAnAddWithItsLibraryStillGivesTheEntryAndNothingIsSaved() throws Exception {
        tower(Arrays.asList("library.unadded", "library.add"), found("Hades", "epic"));
        model();
        rig.transport.reply("tower", "library_add", ok(library("t2",
                "{\"install_id\":\"i9\",\"app_id\":9,\"title\":\"Hades\",\"game_id\":\"found:Hades\",\"added\":true}")));
        ComputerDetails tower = nativeHost("tower", "Tower", true);
        assertEquals(9, rig.repository.addToLibrary(tower, "found:Hades").appId);
        HomeModel saved = HomeModel.of(rig.repository.cached(Collections.singletonList(tower)),
                new HashSet<>(Collections.singletonList("tower")));
        assertNotNull(saved.row("shelf:unadded"));
    }

    @Test
    public void aGameNotAddedOnAHostThatDeniesLaunchIsAddedOnThePc() throws Exception {
        tower(Arrays.asList("library.unadded", "library.add"), found("Hades", "epic"));
        HomeModel model = HomeModel.of(rig.repository.refresh(Collections.singletonList(nativeHost("tower", "Tower", true))),
                new HashSet<>(Collections.singletonList("tower")), new HashSet<>(Collections.singletonList("tower")));
        assertFalse(model.row("shelf:unadded").cards.get(0).addable);
        assertEquals(context.getString(R.string.console_add_on_pc),
                card(adapter(model), "shelf:unadded", 0).badge.getText().toString());

        ComputerDetails denied = nativeHost("tower", "Tower", true);
        denied.permission = ComputerDetails.PERMISSION_LIST;
        ComputerDetails allowed = nativeHost("pc", "PC", true);
        assertEquals(Collections.singleton("tower"), HomeModel.launchDenied(Arrays.asList(denied, allowed)));
    }

    @Test
    public void allGamesHasAChipPerSourceAndEachShowsItsGames() throws Exception {
        tower(Collections.singletonList("library.unadded"),
                game(1, "Portal", "steam", true, null), game(2, "Doom", "steam", false, null),
                game(3, "Hades", "epic", true, null), game(4, "Desktop", null, true, null), found("Celeste", "gog"));
        HomeModel model = model();
        List<String> chips = new ArrayList<>();
        for (HomeModel.Filter f : model.filters) chips.add(f.key + "=" + f.count);
        assertEquals(Arrays.asList("all=4", "installed=3", "not-installed=1", "games=3", "store:steam=2", "store:epic=1", "other=1", "unadded=1"), chips);
        assertEquals(Arrays.asList("Doom", "Portal"), titles(AllGamesActivity.cardsOf(model, "store:steam")));
        assertEquals(Arrays.asList("Desktop", "Hades", "Portal"), titles(AllGamesActivity.cardsOf(model, "installed")));
        assertEquals(Arrays.asList("Celeste"), titles(AllGamesActivity.cardsOf(model, "unadded")));
        assertEquals("Steam", AllGamesActivity.labelOf(context, AllGamesActivity.filterOf(model, "store:steam")).toString());
        assertEquals(context.getString(R.string.console_row_other),
                AllGamesActivity.labelOf(context, AllGamesActivity.filterOf(model, "other")).toString());
        assertNull(AllGamesActivity.filterOf(model, "store:gog"));
    }

    @Test
    public void aGridSetsTheWidthOfItsCardsAndTheirCovers() throws Exception {
        tower(Collections.emptyList(), game(1, "Portal", "steam", true, null));
        HomeModel.GameCard portal = model().allGames.get(0);
        ShelfAdapter.Env env = new ShelfAdapter.Env(context, null, uuid -> null, null);
        env.cardWidthPx = 250;
        env.coverHeightPx = ShelfAdapter.coverHeight(context, true, 250);
        ShelfAdapter adapter = new ShelfAdapter(env);
        adapter.setItems("all-games", Collections.singletonList(new ShelfAdapter.Item(portal.key, portal, null)));
        FrameLayout parent = new FrameLayout(context);
        ShelfAdapter.CardHolder holder = adapter.onCreateViewHolder(parent, adapter.getItemViewType(0));
        adapter.onBindViewHolder(holder, 0);
        // The width is the column's: the card itself leaves its margins to the neighbours.
        int inset = context.getResources().getDimensionPixelSize(R.dimen.cover_inset);
        assertEquals(250 - 2 * inset, holder.itemView.getLayoutParams().width);
        assertEquals((250 - 2 * inset) * 3 / 2, holder.itemView.findViewById(R.id.console_cover_frame).getLayoutParams().height);
        // A narrower screen: the holder already made takes the new width when bound again.
        env.cardWidthPx = 200;
        adapter.onBindViewHolder(holder, 0);
        assertEquals(200 - 2 * inset, holder.itemView.getLayoutParams().width);
    }

    /** Emulator run: All games on a phone had its cards touching, as each card's margin spilled past its column. */
    @Test
    public void aPhoneCardKeepsItsMarginsInsideItsSlot() {
        android.view.ViewGroup.MarginLayoutParams margins = new android.view.ViewGroup.MarginLayoutParams(0, 0);
        margins.leftMargin = 6;
        margins.rightMargin = 6;
        assertEquals(238, ShelfAdapter.innerWidth(250, margins));
        assertEquals(250, ShelfAdapter.innerWidth(250, new android.view.ViewGroup.LayoutParams(0, 0)));
    }

    /** On a phone a shelf's PC card and a grid's cover keep their layout margins, and the margins stay inside the slot. */
    @Test
    @Config(qualifiers = "w411dp-h891dp-xxhdpi")
    public void onAPhoneShelfCardsKeepTheirMarginsInsideTheirSlot() {
        assertCardsKeepTheirMarginsInsideTheirSlot();
    }

    /**
     * A TV's PC cards keep the same 8dp margin: the first starts on the 80dp edge the posters start on, with the
     * posters' 16dp gap between cards (TV screenshot), so the card is 16dp narrower than its slot.
     */
    @Test
    public void onATvThePcCardsStartOnTheEdgeAndKeepThePostersGap() {
        assertCardsKeepTheirMarginsInsideTheirSlot();
    }

    private void assertCardsKeepTheirMarginsInsideTheirSlot() {
        ShelfAdapter.Env env = new ShelfAdapter.Env(context, null, uuid -> null, null);
        ShelfAdapter adapter = new ShelfAdapter(env);
        FrameLayout parent = new FrameLayout(context);
        int margin = context.getResources().getDimensionPixelSize(R.dimen.space_s);
        int hostSlot = context.getResources().getDimensionPixelSize(R.dimen.shelf_host_width);
        android.view.ViewGroup.MarginLayoutParams host = (android.view.ViewGroup.MarginLayoutParams)
                adapter.onCreateViewHolder(parent, ShelfAdapter.HOST).itemView.getLayoutParams();
        assertEquals(margin, host.getMarginStart());
        assertEquals(margin, host.getMarginEnd());
        assertEquals(hostSlot - 2 * margin, host.width);

        env.cardWidthPx = 250;
        android.view.ViewGroup.LayoutParams cover = adapter.onCreateViewHolder(parent, ShelfAdapter.COVER_GAME)
                .itemView.getLayoutParams();
        int sides = cover instanceof android.view.ViewGroup.MarginLayoutParams
                ? ((android.view.ViewGroup.MarginLayoutParams) cover).leftMargin
                        + ((android.view.ViewGroup.MarginLayoutParams) cover).rightMargin : 0;
        assertEquals("a cover's margins and width fill its slot", 250, cover.width + sides);
    }

    private static List<String> titles(List<HomeModel.GameCard> cards) {
        List<String> titles = new ArrayList<>();
        for (HomeModel.GameCard card : cards) titles.add(card.title);
        return titles;
    }
}
