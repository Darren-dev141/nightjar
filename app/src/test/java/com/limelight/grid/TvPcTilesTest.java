package com.limelight.grid;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.graphics.Bitmap;
import android.graphics.RectF;
import android.graphics.drawable.BitmapDrawable;
import android.preference.PreferenceManager;
import android.provider.Settings;
import android.util.TypedValue;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.TextView;

import com.limelight.PcView;
import com.limelight.R;
import com.limelight.grid.assets.DiskAssetLoader;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.NvApp;
import com.limelight.nvstream.http.PairingManager;
import com.limelight.preferences.PreferenceConfiguration;
import com.limelight.ui.AdaptiveGridView;
import com.limelight.ui.MotionTest;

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
import org.robolectric.shadows.ShadowLooper;

import java.io.File;
import java.io.FileOutputStream;

/** PC cards on a TV: their focus, their state and the game they are running. */
@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 30, application = Application.class, qualifiers = "w960dp-h540dp-land-television-xhdpi",
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class TvPcTilesTest {
    private ActivityController<MotionTest.Screen> controller;

    @Before
    public void setUp() {
        Settings.Global.putFloat(RuntimeEnvironment.getApplication().getContentResolver(),
                Settings.Global.ANIMATOR_DURATION_SCALE, 1f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
        inlineCoverLoads(true);
    }

    @After
    public void tearDown() {
        inlineCoverLoads(false);
        if (controller != null) controller.close();
        RuntimeEnvironment.setFontScale(1f);
    }

    /** Let activity previews exercise the same disk decode and cache without sleeping for a worker. */
    public static void inlineCoverLoads(boolean enabled) {
        TileBackdrops.clear();
        TileBackdrops.setWorker(enabled ? Runnable::run : null);
    }

    private MotionTest.Screen screen() {
        controller = Robolectric.buildActivity(MotionTest.Screen.class).setup().visible();
        return controller.get();
    }

    private static int attr(MotionTest.Screen screen, int attr) {
        TypedValue value = new TypedValue();
        assertTrue(screen.getTheme().resolveAttribute(attr, value, true));
        return value.resourceId;
    }

    private static PcView.ComputerObject pc(String uuid, ComputerDetails.State state, PairingManager.PairState pairing, NvApp running) {
        ComputerDetails details = new ComputerDetails();
        details.uuid = uuid;
        details.name = "PC " + uuid;
        details.state = state;
        details.pairState = pairing;
        if (running != null) details.runningGameId = running.getAppId();
        PcView.ComputerObject computer = new PcView.ComputerObject(details);
        computer.runningGame = running;
        return computer;
    }

    /** The one focus look of the app: a ring around the card, which neither grows nor moves (PcRow). */
    @Test
    public void aSelectedCardStaysPut() {
        MotionTest.Screen screen = screen();
        View card = screen.getLayoutInflater().inflate(R.layout.pc_grid_item, new FrameLayout(screen), false);
        card.setSelected(true);
        assertEquals(1f, card.getScaleX(), 0f);
        assertEquals(1f, card.getScaleY(), 0f);
        assertTrue("its ring lies over its neighbours", card.getTranslationZ() > 0);
    }

    @Test
    public void eachStateHasItsDotAndItsBackground() {
        assertEquals(R.drawable.tv_dot_live, PcGridAdapter.dot(PcGridAdapter.RowState.RUNNING));
        assertEquals(R.drawable.tv_dot_live, PcGridAdapter.dot(PcGridAdapter.RowState.READY));
        assertEquals(R.drawable.tv_dot_suspended, PcGridAdapter.dot(PcGridAdapter.RowState.NOT_PAIRED));
        assertEquals(R.drawable.tv_dot_suspended, PcGridAdapter.dot(PcGridAdapter.RowState.WAKING));
        assertEquals(R.drawable.tv_dot_idle, PcGridAdapter.dot(PcGridAdapter.RowState.OFFLINE));
        // Phone rows: the theme's ok dot for a PC that is up, the same neutral dot and ring otherwise.
        assertEquals(R.drawable.status_dot_ok, PcGridAdapter.phoneDot(PcGridAdapter.RowState.RUNNING));
        assertEquals(R.drawable.status_dot_ok, PcGridAdapter.phoneDot(PcGridAdapter.RowState.READY));
        assertEquals(R.drawable.tv_dot_suspended, PcGridAdapter.phoneDot(PcGridAdapter.RowState.CHECKING));
        assertEquals(R.drawable.tv_dot_idle, PcGridAdapter.phoneDot(PcGridAdapter.RowState.OFFLINE));
    }

    @Test
    public void aPcsWordsSayItsStateAndItsOneAction() {
        MotionTest.Screen screen = screen();
        NvApp game = new NvApp("Racing Game", 2, false);
        PcView.ComputerObject playing = pc("a", ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, game);
        assertEquals("Racing Game", PcGridAdapter.shortStatus(screen, playing));
        assertEquals(R.string.applist_menu_resume, PcGridAdapter.actionWord(screen, playing));
        PcView.ComputerObject ready = pc("b", ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, null);
        assertEquals(screen.getString(R.string.pc_status_online), PcGridAdapter.shortStatus(screen, ready));
        assertEquals(R.string.console_hint_open, PcGridAdapter.actionWord(screen, ready));
        PcView.ComputerObject locked = pc("c", ComputerDetails.State.ONLINE, PairingManager.PairState.NOT_PAIRED, null);
        assertEquals(screen.getString(R.string.pc_status_not_paired), PcGridAdapter.shortStatus(screen, locked));
        assertEquals(R.string.pcview_menu_pair_pc, PcGridAdapter.actionWord(screen, locked));
        // Away with no address saved: no Wake to promise, but it can be asked again.
        PcView.ComputerObject away = pc("d", ComputerDetails.State.OFFLINE, PairingManager.PairState.PAIRED, null);
        assertEquals(screen.getString(R.string.pc_offline), PcGridAdapter.shortStatus(screen, away));
        assertEquals(R.string.files_refresh, PcGridAdapter.actionWord(screen, away));
        away.checking = true;
        assertEquals(screen.getString(R.string.pc_checking), PcGridAdapter.shortStatus(screen, away));
        assertEquals("the action stays in its place meanwhile", R.string.files_refresh, PcGridAdapter.actionWord(screen, away));
    }

    /** The keys stop at the card as a whole, so a TV shows no gear they cannot reach; a phone's fingers can. */
    @Test
    public void onlyATouchScreensCardHasTheGear() {
        MotionTest.Screen screen = screen();
        assertEquals(View.GONE, gear(screen).getVisibility());
    }

    @Test
    @Config(qualifiers = "w411dp-h891dp-port-xxhdpi")
    public void aPhonesCardHasTheGear() {
        MotionTest.Screen screen = screen();
        assertEquals(View.VISIBLE, gear(screen).getVisibility());
    }

    private static View gear(MotionTest.Screen screen) {
        PcGridAdapter adapter = new PcGridAdapter(screen, PreferenceConfiguration.readPreferences(screen));
        adapter.addComputer(pc("den", ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, null));
        return bind(screen, adapter, 0).findViewById(R.id.grid_settings);
    }

    private static View bind(MotionTest.Screen screen, PcGridAdapter adapter, int position) {
        return adapter.getView(position, null, new FrameLayout(screen));
    }

    @Test
    public void aRunningGamesCoverFillsTheSquareAndRecyclingClearsIt() throws Exception {
        MotionTest.Screen screen = screen();
        NvApp game = new NvApp("Racing Game", 2, false);
        writeCover(screen, "live", game, 0xFFCC4422);

        PcGridAdapter adapter = new PcGridAdapter(screen, PreferenceConfiguration.readPreferences(screen));
        adapter.addComputer(pc("live", ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, game));
        adapter.addComputer(pc("away", ComputerDetails.State.OFFLINE, PairingManager.PairState.PAIRED, null));
        View playing = bind(screen, adapter, 0);
        ShadowLooper.idleMainLooper();
        ImageView backdrop = playing.findViewById(R.id.grid_backdrop);
        assertTrue(backdrop.getDrawable() instanceof BitmapDrawable);
        layOutTile(playing, screen);
        Bitmap shown = assertFillsSquare(backdrop, 60);
        assertEquals("the cover's own colour, not darkened", 0xFFCC4422, shown.getPixel(shown.getWidth() / 2, shown.getHeight() / 2));
        TextView status = playing.findViewById(R.id.grid_status);
        assertNotNull("the dot", status.getCompoundDrawablesRelative()[0]);
        // Bound again from the cache: still the cover alone.
        ImageView again = bind(screen, adapter, 0).findViewById(R.id.grid_backdrop);
        assertTrue(again.getDrawable() instanceof BitmapDrawable);

        View away = adapter.getView(1, playing, new FrameLayout(screen));
        assertNull(((ImageView) away.findViewById(R.id.grid_backdrop)).getDrawable());
        assertEquals("a tile keeps its name at the foot when no PC has an update",
                View.GONE, away.findViewById(R.id.grid_update).getVisibility());
    }

    @Test
    public void aLandscapeCoverFillsTheSquareToo() throws Exception {
        MotionTest.Screen screen = screen();
        NvApp game = new NvApp("Wide Game", 9, false);
        writeCover(screen, "wide", game, 0xFF336699, 160, 90);
        PcGridAdapter adapter = new PcGridAdapter(screen, PreferenceConfiguration.readPreferences(screen));
        adapter.addComputer(pc("wide", ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, game));
        View tile = bind(screen, adapter, 0);
        ShadowLooper.idleMainLooper();
        layOutTile(tile, screen);
        assertFillsSquare(tile.findViewById(R.id.grid_backdrop), 90);
    }

    /** The picture is cut to a square of its short side before it is kept (TileBackdrops), and stretched by nothing. */
    private static Bitmap assertFillsSquare(ImageView backdrop, int side) {
        Bitmap shown = ((BitmapDrawable) backdrop.getDrawable()).getBitmap();
        assertEquals(side, shown.getWidth());
        assertEquals(side, shown.getHeight());
        assertEquals("the middle of the cover, undistorted", ImageView.ScaleType.CENTER_CROP, backdrop.getScaleType());
        assertEquals("a square", backdrop.getWidth(), backdrop.getHeight());
        RectF art = new RectF(backdrop.getDrawable().getBounds());
        backdrop.getImageMatrix().mapRect(art);
        assertTrue("no gap beside the art: " + art, art.left <= 1 && art.top <= 1
                && art.right >= backdrop.getWidth() - 1 && art.bottom >= backdrop.getHeight() - 1);
        assertEquals("centred", art.centerX(), backdrop.getWidth() / 2f, 1.5f);
        assertEquals(art.centerY(), backdrop.getHeight() / 2f, 1.5f);
        return shown;
    }

    @Test
    public void aRunningGameWithNoCoverOnDiskKeepsThePcsGlyph() {
        MotionTest.Screen screen = screen();
        PcGridAdapter adapter = new PcGridAdapter(screen, PreferenceConfiguration.readPreferences(screen));
        adapter.addComputer(pc("bare", ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, new NvApp("Game", 5, false)));
        View tile = bind(screen, adapter, 0);
        ShadowLooper.idleMainLooper();
        ImageView backdrop = tile.findViewById(R.id.grid_backdrop);
        assertNull(backdrop.getDrawable());
    }

    @Test
    public void aRunningGameWhoseCoverIsTheHostsPlaceholderKeepsThePcsGlyph() throws Exception {
        MotionTest.Screen screen = screen();
        NvApp game = new NvApp("Coverless Game", 6, false);
        File file = new DiskAssetLoader(screen).getFile("grey", game.getAssetCacheKey());
        assertTrue(file.getParentFile().isDirectory() || file.getParentFile().mkdirs());
        java.nio.file.Files.copy(new File("../protocol/client/tests/fixtures/box-placeholder.png").toPath(), file.toPath(),
                java.nio.file.StandardCopyOption.REPLACE_EXISTING);
        PcGridAdapter adapter = new PcGridAdapter(screen, PreferenceConfiguration.readPreferences(screen));
        adapter.addComputer(pc("grey", ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, game));
        View tile = bind(screen, adapter, 0);
        ShadowLooper.idleMainLooper();
        ImageView backdrop = tile.findViewById(R.id.grid_backdrop);
        assertNull("no grey box", backdrop.getDrawable());
    }

    private static void writeCover(MotionTest.Screen screen, String uuid, NvApp game, int color) throws Exception {
        writeCover(screen, uuid, game, color, 60, 90);
    }

    private static void writeCover(MotionTest.Screen screen, String uuid, NvApp game, int color, int width, int height) throws Exception {
        File file = new DiskAssetLoader(screen).getFile(uuid, game.getAssetCacheKey());
        assertTrue(file.getParentFile().isDirectory() || file.getParentFile().mkdirs());
        Bitmap cover = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        cover.eraseColor(color);
        try (FileOutputStream out = new FileOutputStream(file)) {
            cover.compress(Bitmap.CompressFormat.PNG, 100, out);
        }
    }

    @Test
    public void aCoverFetchedAfterAMissShowsOnALaterBind() throws Exception {
        MotionTest.Screen screen = screen();
        NvApp game = new NvApp("Late Game", 7, false);
        PcGridAdapter adapter = new PcGridAdapter(screen, PreferenceConfiguration.readPreferences(screen));
        adapter.addComputer(pc("late", ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, game));
        View tile = adapter.getView(0, null, new FrameLayout(screen));
        ShadowLooper.idleMainLooper();
        assertNull("not on disk yet", ((ImageView) tile.findViewById(R.id.grid_backdrop)).getDrawable());

        writeCover(screen, "late", game, 0xFF2244CC);
        // A rebind straight away does not hit the disk again...
        tile = adapter.getView(0, tile, new FrameLayout(screen));
        ShadowLooper.idleMainLooper();
        assertNull(((ImageView) tile.findViewById(R.id.grid_backdrop)).getDrawable());
        // ...a later one does, and finds it.
        ShadowLooper.idleMainLooper(TileBackdrops.RETRY_MS, java.util.concurrent.TimeUnit.MILLISECONDS);
        tile = adapter.getView(0, tile, new FrameLayout(screen));
        ShadowLooper.idleMainLooper();
        ImageView backdrop = tile.findViewById(R.id.grid_backdrop);
        assertTrue(backdrop.getDrawable() instanceof BitmapDrawable);
    }

    @Test
    public void aNewPcsScreenLooksForAMissingCoverAgain() throws Exception {
        MotionTest.Screen screen = screen();
        NvApp game = new NvApp("Late Game", 8, false);
        PcGridAdapter first = new PcGridAdapter(screen, PreferenceConfiguration.readPreferences(screen));
        first.addComputer(pc("again", ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, game));
        bind(screen, first, 0);
        ShadowLooper.idleMainLooper();
        writeCover(screen, "again", game, 0xFF22CC44);
        PcGridAdapter second = new PcGridAdapter(screen, PreferenceConfiguration.readPreferences(screen));
        second.addComputer(pc("again", ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, game));
        View tile = bind(screen, second, 0);
        ShadowLooper.idleMainLooper();
        assertTrue(((ImageView) tile.findViewById(R.id.grid_backdrop)).getDrawable() instanceof BitmapDrawable);
    }

    /** Lays a tile out as the grid does: its cell's width, as tall as it wants. */
    private static void layOutTile(View tile, MotionTest.Screen screen) {
        int width = screen.getResources().getDimensionPixelSize(R.dimen.pc_card_min);
        tile.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED));
        tile.layout(0, 0, tile.getMeasuredWidth(), tile.getMeasuredHeight());
    }

    private static android.graphics.Rect rectIn(ViewGroup ancestor, View view) {
        android.graphics.Rect rect = new android.graphics.Rect(0, 0, view.getWidth(), view.getHeight());
        ancestor.offsetDescendantRectToMyCoords(view, rect);
        return rect;
    }

    /** A white cover leaves the name on the card's own surface beside it. */
    @Test
    public void aCardsNameStandsBesideTheCoverNotOnIt() throws Exception {
        MotionTest.Screen screen = screen();
        NvApp game = new NvApp("Snow Game", 3, false);
        writeCover(screen, "white", game, 0xFFFFFFFF);
        PcGridAdapter adapter = new PcGridAdapter(screen, PreferenceConfiguration.readPreferences(screen));
        adapter.addComputer(pc("white", ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, game));
        ViewGroup tile = (ViewGroup) bind(screen, adapter, 0);
        ShadowLooper.idleMainLooper();
        assertTrue(((ImageView) tile.findViewById(R.id.grid_backdrop)).getDrawable() instanceof BitmapDrawable);
        layOutTile(tile, screen);
        assertTrue(rectIn(tile, tile.findViewById(R.id.grid_text)).left >= rectIn(tile, tile.findViewById(R.id.grid_cover_frame)).right);
    }

    private void textStaysClearOfTheGlyph(float fontScale) {
        RuntimeEnvironment.setFontScale(fontScale);
        MotionTest.Screen screen = screen();
        PcGridAdapter adapter = new PcGridAdapter(screen, PreferenceConfiguration.readPreferences(screen));
        adapter.addComputer(pc("big", ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, null));
        ViewGroup tile = (ViewGroup) bind(screen, adapter, 0);
        TextView update = tile.findViewById(R.id.grid_update);
        update.setText("Update 3.1 available");
        update.setVisibility(View.VISIBLE);
        layOutTile(tile, screen);
        android.graphics.Rect glyph = rectIn(tile, tile.findViewById(R.id.grid_cover_frame));
        android.graphics.Rect name = rectIn(tile, tile.findViewById(R.id.grid_text));
        android.graphics.Rect notice = rectIn(tile, update);
        android.graphics.Rect actions = rectIn(tile, tile.findViewById(R.id.grid_actions));
        assertTrue("at " + fontScale + " the name stays beside the glyph", name.left >= glyph.right);
        assertTrue("at " + fontScale + " the notice stays under the name", notice.top >= name.bottom);
        assertTrue("at " + fontScale + " the actions stay under both", actions.top >= notice.bottom && actions.top >= glyph.bottom);
        assertTrue("and inside the card", actions.bottom <= tile.getHeight());
        View more = tile.findViewById(R.id.grid_more);
        int touch = screen.getResources().getDimensionPixelSize(R.dimen.touch_target);
        assertTrue("More keeps a full target", more.getWidth() >= touch && more.getHeight() >= touch);
        assertTrue("inside the card", rectIn(tile, more).right <= tile.getWidth());
    }

    @Test
    public void atALargerFontTheTileGrowsSoItsTextStaysClearOfTheGlyph() {
        textStaysClearOfTheGlyph(1.3f);
    }

    @Test
    public void atTheLargestFontTheTileGrowsSoItsTextStaysClearOfTheGlyph() {
        textStaysClearOfTheGlyph(1.5f);
    }

    @Test
    public void atTheDefaultFontTheTextStaysClearToo() {
        textStaysClearOfTheGlyph(1f);
    }

    private static AdaptiveGridView grid(MotionTest.Screen screen, int pcs) {
        AdaptiveGridView grid = (AdaptiveGridView) screen.getLayoutInflater().inflate(R.layout.pc_grid_view,
                (ViewGroup) screen.findViewById(android.R.id.content), false);
        PcGridAdapter adapter = new PcGridAdapter(screen, PreferenceConfiguration.readPreferences(screen));
        for (int i = 0; i < pcs; i++) {
            adapter.addComputer(pc("pc" + i, ComputerDetails.State.ONLINE, PairingManager.PairState.PAIRED, null));
        }
        grid.setAdapter(adapter);
        grid.setColumnPolicy(true, com.limelight.console.HomeView.Size.MEDIUM);
        return grid;
    }

    /** The visible colour a selector draws for a focused, selected item: 0 when it draws nothing. */
    private static int focusedSelectorAlpha(android.graphics.drawable.Drawable selector) {
        selector.setState(new int[]{android.R.attr.state_focused, android.R.attr.state_selected, android.R.attr.state_enabled});
        android.graphics.drawable.Drawable shown = selector.getCurrent();
        if (shown instanceof android.graphics.drawable.ColorDrawable) {
            return ((android.graphics.drawable.ColorDrawable) shown).getAlpha();
        }
        return shown == null ? 0 : 255;
    }

    @Test
    public void theGridsDrawNoSecondRingOverTheTiles() {
        MotionTest.Screen screen = screen();
        assertEquals(0, focusedSelectorAlpha(grid(screen, 2).getSelector()));
        android.widget.GridView apps = (android.widget.GridView) screen.getLayoutInflater().inflate(R.layout.app_grid_view,
                (ViewGroup) screen.findViewById(android.R.id.content), false);
        assertEquals(0, focusedSelectorAlpha(apps.getSelector()));
    }

    /** The width a 1080p TV leaves inside its overscan: 864dp, at xhdpi. */
    private static final int CONTENT = 864 * 2;

    private static void measure(View grid) {
        grid.measure(View.MeasureSpec.makeMeasureSpec(CONTENT, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY));
    }

    /** Two equal columns whatever the count: a single PC has the place and the width it keeps when the second one appears. */
    @Test
    public void tvCardsStandInTwoColumnsFromTheStartEdge() {
        for (int count : new int[] {1, 2, 3, 4, 5}) {
            AdaptiveGridView grid = grid(screen(), count);
            measure(grid);
            grid.layout(0, 0, CONTENT, grid.getMeasuredHeight());
            assertEquals(2, grid.getNumColumns());
            assertEquals((CONTENT - grid.getHorizontalSpacing()) / 2, grid.getChildAt(0).getWidth());
            assertEquals(0, grid.getChildAt(0).getLeft());
            controller.close();
            controller = null;
        }
    }
}
