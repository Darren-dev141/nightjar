package com.limelight.console;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;
import android.content.Intent;
import android.content.res.TypedArray;
import android.graphics.Bitmap;
import android.os.Build;
import android.preference.PreferenceManager;
import android.util.TypedValue;
import android.view.View;
import android.widget.TextView;

import androidx.appcompat.view.ContextThemeWrapper;

import com.limelight.PcViewLifecycleTest;
import com.limelight.R;
import com.limelight.nativeapi.ConsoleSnapshot;
import com.limelight.nativeapi.NativeApiFixtures;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.preferences.GlPreferences;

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
import org.robolectric.shadows.ShadowLooper;
import org.robolectric.util.ReflectionHelpers;

import java.io.File;
import java.util.Collections;
import java.util.concurrent.TimeUnit;

/**
 * Where a game's page puts Play: on the first screen, whatever the title's length and the text size, on every form and on a
 * screen as short as a phone's held sideways.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class, shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
// Real text metrics: the title's lines and the buttons' heights decide where Play lands.
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class GameDetailLayoutTest {
    /** Long enough for two lines at the hero's size on every width tested. */
    private static final String LONG_TITLE = "The Legend of Heroes: Trails through Daybreak";

    @Rule public TemporaryFolder temporary = new TemporaryFolder();

    private Context context;

    @Before
    public void setUp() throws Exception {
        context = RuntimeEnvironment.getApplication();
        PreferenceManager.getDefaultSharedPreferences(context).edit().clear().commit();
        GlPreferences gl = GlPreferences.readPreferences(context);
        gl.savedFingerprint = Build.FINGERPRINT;
        gl.glRenderer = "Test renderer";
        gl.writePreferences();
        File directory = new File(context.getFilesDir(), "console-library");
        assertTrue(directory.isDirectory() || directory.mkdirs());
        java.nio.file.Files.write(new File(directory, "tower.json").toPath(),
                "{\"fetched_ms\":1,\"library\":{\"revision\":\"r1\",\"games\":[{\"install_id\":\"i1\",\"app_id\":1,\"title\":\"Portal\"}]}}"
                        .getBytes(java.nio.charset.StandardCharsets.UTF_8));
    }

    @After
    public void tearDown() {
        RuntimeEnvironment.setFontScale(1f);
        PreferenceManager.getDefaultSharedPreferences(context).edit().clear().commit();
    }

    private GameDetailModel game() throws Exception {
        ConsoleRig rig = new ConsoleRig(temporary.newFolder());
        try {
            rig.transport.reply("tower", "library", NativeApiFixtures.ok(NativeApiFixtures.library("t1",
                    "{\"install_id\":\"t-game\",\"app_id\":11,\"title\":\"" + LONG_TITLE + "\",\"installed\":true,"
                            + "\"store\":{\"source\":\"steam\",\"id\":\"400\"}}")));
            rig.transport.reply("tower", "session", NativeApiFixtures.ok(NativeApiFixtures.IDLE));
            ConsoleSnapshot snapshot = rig.repository.refresh(
                    Collections.singletonList(NativeApiFixtures.nativeHost("tower", "Tower", true)));
            return GameDetailModel.of(snapshot, "tower", 11, LONG_TITLE, "Tower", true, true, true);
        } finally {
            rig.close();
        }
    }

    /** The page with the game rendered and laid out at the screen's size. */
    private GameDetailShellTest.Detail page(ActivityController<GameDetailShellTest.Detail> controller, float fontScale) throws Exception {
        GameDetailShellTest.Detail page = controller.get();
        org.robolectric.util.ReflectionHelpers.setField(page, "covers", new CoverLoaders(page, "test-device", 200));
        ComputerDetails computer = new ComputerDetails();
        computer.uuid = "tower";
        computer.name = "Tower";
        page.render(game(), computer);
        ShadowLooper.idleMainLooper(300, TimeUnit.MILLISECONDS);
        layOut(page);
        assertEquals(fontScale, page.getResources().getConfiguration().fontScale, 0.001f);
        return page;
    }

    private static void layOut(GameDetailShellTest.Detail page) {
        View root = page.getWindow().getDecorView();
        int width = page.getResources().getDisplayMetrics().widthPixels;
        int height = page.getResources().getDisplayMetrics().heightPixels;
        root.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY));
        root.layout(0, 0, width, height);
    }

    private ActivityController<GameDetailShellTest.Detail> open(float fontScale) {
        RuntimeEnvironment.setFontScale(fontScale);
        Intent intent = new Intent(context, GameDetailShellTest.Detail.class)
                .putExtra(GameDetailActivity.EXTRA_HOST_UUID, "tower")
                .putExtra(GameDetailActivity.EXTRA_APP_ID, 11)
                .putExtra(GameDetailActivity.EXTRA_TITLE, LONG_TITLE)
                .putExtra(GameDetailActivity.EXTRA_HOST_NAME, "Tower");
        return Robolectric.buildActivity(GameDetailShellTest.Detail.class, intent).setup().visible();
    }

    private static int bottomOnScreen(View view) {
        int[] at = new int[2];
        view.getLocationInWindow(at);
        return at[1] + view.getHeight();
    }

    private void assertPlayOnTheFirstScreen(GameDetailShellTest.Detail page) {
        View play = page.findViewById(R.id.hero_play);
        View scroller = page.findViewById(R.id.detail_scroll);
        assertEquals("nothing is scrolled", 0, scroller.getScrollY());
        assertTrue(play.getHeight() > 0);
        assertTrue("Play ends at " + bottomOnScreen(play) + " px, the page's view at " + bottomOnScreen(scroller) + " px",
                bottomOnScreen(play) <= bottomOnScreen(scroller));
    }

    @Test
    @Config(qualifiers = "es-w320dp-h640dp-port-xhdpi")
    public void narrowOfflinePhoneKeepsTheWakeLabelAndTheCheck() {
        assertOfflineActionsFit();
    }

    @Test
    @Config(qualifiers = "es-w640dp-h320dp-land-xhdpi")
    public void shortOfflineLandscapeKeepsTheWakeLabelAndTheCheck() {
        assertOfflineActionsFit();
    }

    @Test
    @Config(qualifiers = "es-w960dp-h540dp-land-television-xhdpi")
    public void offlineTelevisionKeepsBothActionsFocusableAtLargeText() {
        assertOfflineActionsFit();
    }

    private void assertOfflineActionsFit() {
        try (ActivityController<GameDetailShellTest.Detail> controller = open(1.5f)) {
            GameDetailShellTest.Detail page = controller.get();
            page.covers = new CoverLoaders(page, "test-device", 200);
            ComputerDetails pc = NativeApiFixtures.nativeHost("tower", "Tower", false);
            pc.macAddress = "aa:bb:cc:dd:ee:ff";
            HostFeed feed = ReflectionHelpers.getField(page, "feed");
            feed.update(pc);
            page.render(GameDetailModel.of(ConsoleSnapshot.empty(), pc.uuid, 11, LONG_TITLE,
                    pc.name, false, false, false), pc);
            layOut(page);
            TextView play = page.findViewById(R.id.hero_play);
            assertEquals(page.getString(R.string.console_wake_and_play), play.getText().toString());
            for (int id : new int[] {R.id.hero_play, R.id.detail_check, R.id.detail_favourite, R.id.detail_options}) {
                TextView action = page.findViewById(id);
                assertTrue(action.isShown() && action.isFocusable() && action.isEnabled());
                assertTrue(action.getLeft() >= 0 && action.getRight() <= ((View) action.getParent()).getWidth());
                assertTrue("an icon alone still has its name", action.length() > 0 || action.getContentDescription().length() > 0);
                if (action.length() == 0) continue;
                int lastLine = action.getLineCount() - 1;
                assertTrue(lastLine >= 0);
                assertEquals(0, action.getLayout().getEllipsisCount(lastLine));
                assertEquals(action.getText().length(), action.getLayout().getLineEnd(lastLine));
            }
            View check = page.findViewById(R.id.detail_check);
            assertEquals(page.getString(R.string.files_refresh), check.getContentDescription().toString());
            assertTrue("beside Play or under it, never on it", check.getLeft() >= play.getRight() || check.getTop() >= play.getBottom());
            // A remote reaches it from Play and comes back. Its first key ends touch mode, in which nothing but text takes the focus.
            com.limelight.ui.TvScreensPreviewTest.leaveTouchMode(page);
            boolean under = check.getTop() >= play.getBottom();
            assertEquals(check, play.focusSearch(under ? View.FOCUS_DOWN : View.FOCUS_RIGHT));
            assertEquals(play, check.focusSearch(under ? View.FOCUS_UP : View.FOCUS_LEFT));
            assertTrue(page.findViewById(R.id.detail_profile).isFocusable());
        }
    }

    /**
     * A phone 360 dp across held sideways leaves 336 dp under its status bar. The title takes two lines and the text is
     * at the largest size Android's slider had for years (1.3): Play still shows without scrolling.
     */
    @Test
    @Config(qualifiers = "w740dp-h336dp-land-xhdpi")
    public void sidewaysOnAShortPhonePlayShowsUnderATwoLineTitleInLargeText() throws Exception {
        ActivityController<GameDetailShellTest.Detail> controller = open(1.3f);
        try {
            GameDetailShellTest.Detail page = page(controller, 1.3f);
            TextView title = page.findViewById(R.id.hero_title);
            assertEquals("the title is long enough to wrap", 2, title.getLineCount());
            assertEquals("and is whole", 0, title.getLayout().getEllipsisCount(1));
            assertEquals("the store stands over it", "Steam", ((TextView) page.findViewById(R.id.stage_status)).getText().toString());
            assertPlayOnTheFirstScreen(page);
        } finally {
            controller.pause().stop().destroy();
        }
    }

    @Test
    @Config(qualifiers = "w740dp-h336dp-land-xhdpi")
    public void sidewaysOnAShortPhonePlayShowsAtTheUsualTextSize() throws Exception {
        ActivityController<GameDetailShellTest.Detail> controller = open(1f);
        try {
            assertPlayOnTheFirstScreen(page(controller, 1f));
        } finally {
            controller.pause().stop().destroy();
        }
    }

    /** Held upright the title stands over the art's foot under the frame's way back, and Play and its quiet actions fill the row. */
    @Test
    @Config(qualifiers = "w360dp-h640dp-port-xhdpi")
    public void uprightTheTitleClearsTheWayBackAndPlayIsOnTheFirstScreen() throws Exception {
        ActivityController<GameDetailShellTest.Detail> controller = open(1.3f);
        try {
            GameDetailShellTest.Detail page = page(controller, 1.3f);
            TextView title = page.findViewById(R.id.hero_title);
            View play = page.findViewById(R.id.hero_play);
            assertTrue("the way back clears the title",
                    bottomOnScreen(title) - title.getHeight() >= bottomOnScreen(page.findViewById(R.id.shell_back)));
            assertEquals("the title is whole", 0, title.getLayout().getEllipsisCount(title.getLineCount() - 1));
            assertTrue(play instanceof com.limelight.ui.GlassButton);
            View row = (View) play.getParent();
            View last = page.findViewById(R.id.detail_options);
            assertEquals("the row is as wide as the page's content", row.getWidth(), last.getRight());
            assertEquals(row.getWidth(), page.findViewById(R.id.detail_rows).getWidth());
            assertTrue("Play has the most of it", play.getWidth() > last.getWidth());
            assertPlayOnTheFirstScreen(page);
        } finally {
            controller.pause().stop().destroy();
        }
    }

    /** Art that comes late, or none at all, never moves what the finger is about to press. */
    @Test
    @Config(qualifiers = "w412dp-h915dp-port-xhdpi")
    public void artThatComesLateMovesNothing() throws Exception {
        Bitmap wide = Bitmap.createBitmap(640, 360, Bitmap.Config.ARGB_8888);
        Bitmap portrait = Bitmap.createBitmap(120, 180, Bitmap.Config.ARGB_8888);
        try (ActivityController<GameDetailShellTest.Detail> controller = open(1f)) {
            GameDetailShellTest.Detail page = page(controller, 1f);
            GameStage stage = page.findViewById(R.id.detail_stage);
            int play = bottomOnScreen(page.findViewById(R.id.hero_play)), rows = bottomOnScreen(page.findViewById(R.id.detail_rows));
            for (Bitmap[] art : new Bitmap[][] {{null, portrait}, {wide, null}, {null, null}}) {
                stage.art().show("art:" + java.util.Arrays.toString(art), art[0], art[1], LONG_TITLE, false);
                stage.showCover(art[0] == null);
                layOut(page);
                assertEquals(play, bottomOnScreen(page.findViewById(R.id.hero_play)));
                assertEquals(rows, bottomOnScreen(page.findViewById(R.id.detail_rows)));
            }
        }
    }

    /**
     * The page handles a turn itself (the manifest says so) and is laid out from the window's size: turned on its side, a
     * phone's page is laid out again.
     */
    @Test
    @Config(qualifiers = "w320dp-h560dp-port-xhdpi")
    public void turnedOnItsSideThePageIsLaidOutAgain() throws Exception {
        android.content.pm.ActivityInfo info = new android.content.pm.ActivityInfo();
        info.name = GameDetailShellTest.Detail.class.getName();
        info.packageName = context.getPackageName();
        info.configChanges = android.content.pm.ActivityInfo.CONFIG_ORIENTATION | android.content.pm.ActivityInfo.CONFIG_SCREEN_SIZE
                | android.content.pm.ActivityInfo.CONFIG_SMALLEST_SCREEN_SIZE | android.content.pm.ActivityInfo.CONFIG_SCREEN_LAYOUT;
        org.robolectric.Shadows.shadowOf(context.getPackageManager()).addOrUpdateActivity(info);
        ActivityController<GameDetailShellTest.Detail> controller = open(1f);
        try {
            GameDetailShellTest.Detail page = page(controller, 1f);
            assertEquals(android.content.res.Configuration.ORIENTATION_PORTRAIT,
                    (int) org.robolectric.util.ReflectionHelpers.getField(page, "laidOutFor"));
            // Under 600 dp wide it is a phone's form on its side as well: no change of form lays it out again.
            RuntimeEnvironment.setQualifiers("+w560dp-h320dp-land");
            assertEquals(com.limelight.ui.GlassForm.PHONE, com.limelight.ui.GlassForm.of(RuntimeEnvironment.getApplication()));
            // Play waits for the PC to wake: laying the page out again would end that, so the turn waits for it.
            org.robolectric.util.ReflectionHelpers.setField(page, "playWhenReady", true);
            controller.configurationChange(RuntimeEnvironment.getApplication().getResources().getConfiguration());
            ShadowLooper.idleMainLooper(300, TimeUnit.MILLISECONDS);
            assertEquals("the wait holds the page as it is", android.content.res.Configuration.ORIENTATION_PORTRAIT,
                    (int) org.robolectric.util.ReflectionHelpers.getField(page, "laidOutFor"));
            assertTrue("and still runs", (boolean) org.robolectric.util.ReflectionHelpers.getField(page, "playWhenReady"));
            org.robolectric.util.ReflectionHelpers.callInstanceMethod(page, "cancelWake");
            ShadowLooper.idleMainLooper(300, TimeUnit.MILLISECONDS);
            assertEquals("it asked to be laid out for the side", android.content.res.Configuration.ORIENTATION_LANDSCAPE,
                    (int) org.robolectric.util.ReflectionHelpers.getField(page, "laidOutFor"));
        } finally {
            controller.pause().stop().destroy();
        }
    }

    private static int dimensionPixelSizeAttr(Context themed, int styleRes, int attr) {
        TypedArray a = themed.obtainStyledAttributes(styleRes, new int[] {attr});
        try {
            return a.getDimensionPixelSize(0, -1);
        } finally {
            a.recycle();
        }
    }

    private static float dimensionAttr(Context themed, int styleRes, int attr) {
        TypedArray a = themed.obtainStyledAttributes(styleRes, new int[] {attr});
        try {
            return a.getDimension(0, -1f);
        } finally {
            a.recycle();
        }
    }

    private static void assertDetailTitleLineHeight(GameDetailShellTest.Detail page) {
        TextView title = page.findViewById(R.id.hero_title);
        assertNotNull(title);
        float textSize = title.getTextSize();
        int lineHeight = title.getLineHeight();
        assertTrue("the title's lineHeight " + lineHeight + " must clear textSize " + textSize + " * 1.15",
                lineHeight >= textSize * 1.15f);
        assertTrue("long title should wrap onto at least two lines", title.getLineCount() >= 2);
        int baselineStep = title.getLayout().getLineBaseline(1) - title.getLayout().getLineBaseline(0);
        assertTrue("wrapped title baseline step " + baselineStep + " must clear textSize " + textSize + " * 1.15",
                baselineStep >= textSize * 1.15f);
    }

    private static void assertStyleLineHeights(Context themed, int[] styles) {
        for (int styleRes : styles) {
            String name = themed.getResources().getResourceEntryName(styleRes);
            float textSize = dimensionAttr(themed, styleRes, android.R.attr.textSize);
            int androidLineHeight = dimensionPixelSizeAttr(themed, styleRes, android.R.attr.lineHeight);
            int compatLineHeight = dimensionPixelSizeAttr(themed, styleRes, androidx.appcompat.R.attr.lineHeight);
            assertTrue(name + " textSize must resolve", textSize > 0f);
            assertTrue(name + " android:lineHeight must resolve", androidLineHeight > 0);
            assertEquals(name + " android:lineHeight must match compat lineHeight", compatLineHeight, androidLineHeight);
            assertTrue(name + " lineHeight " + androidLineHeight + " must clear textSize " + textSize + " * 1.15",
                    androidLineHeight >= textSize * 1.15f);
        }
    }

    /** Regression (nightjar#319): a phone's title wraps with breathing room rather than inheriting LabelLarge's 20sp line height. */
    @Test
    @Config(qualifiers = "w360dp-h640dp-port-xhdpi")
    public void portraitDetailTitleResolvesNonOverlappingLineHeight() throws Exception {
        ActivityController<GameDetailShellTest.Detail> controller = open(1f);
        try {
            GameDetailShellTest.Detail page = page(controller, 1f);
            assertDetailTitleLineHeight(page);
        } finally {
            controller.pause().stop().destroy();
        }
    }

    /** Regression (nightjar#319): a wide window's title wraps with room between its lines rather than inheriting LabelLarge's 20sp. */
    @Test
    @Config(qualifiers = "w740dp-h336dp-land-xhdpi")
    public void landscapeDetailTitleResolvesNonOverlappingLineHeight() throws Exception {
        ActivityController<GameDetailShellTest.Detail> controller = open(1f);
        try {
            GameDetailShellTest.Detail page = page(controller, 1f);
            assertEquals("it has one of its own", View.VISIBLE, page.findViewById(R.id.detail_back).getVisibility());
            assertNull("a wide window goes back with its own Back", page.findViewById(R.id.shell_back));
            assertDetailTitleLineHeight(page);
        } finally {
            controller.pause().stop().destroy();
        }
    }

    /** Regression (nightjar#319): a TV's title wraps with room between its lines. */
    @Test
    @Config(qualifiers = "w960dp-h540dp-land-television-xhdpi")
    public void tvDetailTitleResolvesNonOverlappingLineHeight() throws Exception {
        ActivityController<GameDetailShellTest.Detail> controller = open(1f);
        try {
            GameDetailShellTest.Detail page = page(controller, 1f);
            assertNull("a remote has a key for the way back", page.findViewById(R.id.shell_back));
            assertDetailTitleLineHeight(page);
        } finally {
            controller.pause().stop().destroy();
        }
    }

    /** Regression (nightjar#319): TextAppearance.Nightjar.Glass.Hero and all Nightjar text styles set android:lineHeight for API 28+. */
    @Test
    public void heroAndNightjarTextStylesResolveMatchingAndroidLineHeight() {
        Context themed = new ContextThemeWrapper(context, R.style.AppTheme);
        int heroLineHeight = dimensionPixelSizeAttr(themed, R.style.TextAppearance_Nightjar_Glass_Hero, android.R.attr.lineHeight);
        int expectedHeroLineHeight = Math.round(TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_SP, 46f, themed.getResources().getDisplayMetrics()));
        assertEquals("Hero android:lineHeight resolves 46sp", expectedHeroLineHeight, heroLineHeight);

        assertStyleLineHeights(themed, new int[] {
                R.style.TextAppearance_Nightjar_Glass_Section,
                R.style.TextAppearance_Nightjar_Glass_Tab,
                R.style.TextAppearance_Nightjar_Glass_Capsule,
                R.style.TextAppearance_Nightjar_Glass_Play,
                R.style.TextAppearance_Nightjar_Glass_Hero,
                R.style.TextAppearance_Nightjar_Glass_SheetTitle,
                R.style.TextAppearance_Nightjar_Display,
                R.style.TextAppearance_Nightjar_ScreenTitle,
                R.style.TextAppearance_Nightjar_Title,
                R.style.TextAppearance_Nightjar_Body,
                R.style.TextAppearance_Nightjar_Supporting,
                R.style.TextAppearance_Nightjar_Label,
                R.style.TextAppearance_Nightjar_Caption,
                R.style.TextAppearance_Nightjar_CardChip,
                R.style.TextAppearance_Nightjar_CardChip_Compact,
                R.style.TextAppearance_Nightjar_CardChip_Small,
                R.style.TextAppearance_Nightjar_TileCount,
                R.style.TextAppearance_Nightjar_Stage_Phone,
                R.style.TextAppearance_Nightjar_RowName,
                R.style.TextAppearance_Nightjar_TileName,
                R.style.TextAppearance_Nightjar_Tile,
                R.style.TextAppearance_Nightjar_StreamMenuTitle,
                R.style.TextAppearance_Nightjar_TileDetail,
        });
    }

    /** Regression (nightjar#319): TV text style overrides also resolve matching android:lineHeight values. */
    @Test
    @Config(qualifiers = "television")
    public void televisionTextStylesResolveMatchingAndroidLineHeight() {
        Context themed = new ContextThemeWrapper(context, R.style.DarkTheme);
        assertStyleLineHeights(themed, new int[] {
                R.style.TextAppearance_Nightjar_ScreenTitle,
                R.style.TextAppearance_Nightjar_Title,
                R.style.TextAppearance_Nightjar_Body,
                R.style.TextAppearance_Nightjar_Supporting,
                R.style.TextAppearance_Nightjar_Label,
                R.style.TextAppearance_Nightjar_Caption,
                R.style.TextAppearance_Nightjar_Tile,
                R.style.TextAppearance_Nightjar_TileDetail,
                R.style.TextAppearance_Nightjar_StreamMenuTitle,
                R.style.TextAppearance_Nightjar_Display,
        });
    }
}
