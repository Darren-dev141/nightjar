/** The PCs page on a TV with a real selection, the remote's keys and a running game's cached cover. */
package com.limelight;

import static com.limelight.PcViewTestSupport.pc;
import static com.limelight.nvstream.http.ComputerDetails.State.OFFLINE;
import static com.limelight.nvstream.http.ComputerDetails.State.ONLINE;
import static com.limelight.nvstream.http.PairingManager.PairState.NOT_PAIRED;
import static com.limelight.nvstream.http.PairingManager.PairState.PAIRED;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.graphics.Rect;
import android.preference.PreferenceManager;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.GridView;
import android.widget.ImageView;
import android.widget.TextView;

import com.limelight.PcViewLifecycleTest.Library;
import com.limelight.grid.TvPcTilesTest;
import com.limelight.grid.assets.DiskAssetLoader;
import com.limelight.nvstream.http.NvApp;
import com.limelight.nvstream.http.TestHosts;
import com.limelight.tips.TipCard;
import com.limelight.tips.TipCardTestSupport;
import com.limelight.ui.AppTheme;
import com.limelight.ui.FastTravel;
import com.limelight.ui.InputSource;
import com.limelight.ui.Motion;
import com.limelight.ui.TvScreensPreviewTest;

import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.concurrent.CountDownLatch;

@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, application = Application.class, qualifiers = "de-w960dp-h540dp-land-television-night-xhdpi",
        shadows = PcViewLifecycleTest.NoNativeMoonBridge.class, instrumentedPackages = "com.limelight.nvstream.jni")
public class PcViewTvLayoutTest {
    private final PcViewTestSupport support = new PcViewTestSupport();

    @After public void restore() {
        TvPcTilesTest.inlineCoverLoads(false);
        InputSource.remember(null);
        RuntimeEnvironment.setFontScale(1f);
    }

    private static Rect bounds(View view) {
        Rect r = new Rect();
        assertTrue(view + " has no visible bounds", view.getGlobalVisibleRect(r));
        return r;
    }

    // getGlobalVisibleRect clips a child to its ancestors, hiding precisely the overflow we need to detect.
    private static Rect inCard(ViewGroup card, View child) {
        Rect r = new Rect(0, 0, child.getWidth(), child.getHeight());
        card.offsetDescendantRectToMyCoords(child, r);
        return r;
    }

    /** The selected card stands whole between what is over it and the keys' line, and every word on it is readable. */
    private static void preview(Library screen, String name) throws Exception {
        TvScreensPreviewTest.settle(screen);
        GridView grid = screen.findViewById(R.id.fragmentView);
        FastTravel.settle(grid);
        TvScreensPreviewTest.previewIfRequested(screen, "pcs-" + name);
        TextView hint = screen.findViewById(R.id.pc_options_hint);
        ViewGroup card = (ViewGroup) grid.getSelectedView();
        assertNotNull(card);
        Rect at = bounds(card);
        assertEquals(name + ": the whole card is on the page", card.getHeight(), at.height());
        // The title leaves with the whole head, the stream tip's place included.
        View head = screen.findViewById(R.id.pc_head);
        if (head.isShown() && head.getTranslationY() == 0f) assertTrue(name + ": the title is clear of the ring", bounds(screen.findViewById(R.id.pc_title)).bottom < at.top);
        int keys = bounds(hint).bottom - hint.getPaddingBottom() - hint.getLayout().getHeight();
        assertTrue(name + ": the keys are clear of the ring, " + at.bottom + " and " + keys, at.bottom < keys);
        assertTrue(name + ": a remote action is visible", hint.length() > 0);
        Rect inside = new Rect(0, 0, card.getWidth(), card.getHeight());
        Rect art = inCard(card, card.findViewById(R.id.grid_cover_frame));
        for (int id : new int[] {R.id.grid_text, R.id.grid_status, R.id.grid_update}) {
            TextView label = card.findViewById(id);
            if (label.getVisibility() != View.VISIBLE) continue;
            Rect words = inCard(card, label);
            assertTrue(name + ": " + label.getText() + " at " + words + " in " + inside, inside.contains(words));
            assertTrue(name + ": words clear of the picture", words.left >= art.right);
            assertTrue(name + ": " + label.getText() + " needs " + label.getLayout().getHeight() + "px, has " + label.getHeight(),
                    label.getLayout().getHeight() <= label.getHeight());
        }
        assertTrue(name + ": the actions are on the card", inside.contains(inCard(card, card.findViewById(R.id.grid_actions))));
        for (int id : new int[] {R.id.grid_resume, R.id.grid_action}) {
            View button = card.findViewById(id);
            if (!button.isShown()) continue;
            Rect whole = bounds(button);
            assertTrue(name + ": the button is whole on the page", whole.width() == button.getWidth() && whole.height() == button.getHeight());
        }
    }

    @Test public void singlePcFollowsLateWindowInsets() throws Exception {
        InputSource.remember(InputSource.REMOTE);
        try (var controller = support.emptyScreen(new CountDownLatch(0))) {
            Library screen = controller.get();
            TvScreensPreviewTest.leaveTouchMode(screen);
            support.report(pc("first", "Wohnzimmer", ONLINE, PAIRED));
            GridView grid = screen.findViewById(R.id.fragmentView);
            preview(screen, "single");
            int original = grid.getHeight();
            screen.layOutInFrame(0, screen.getResources().getDimensionPixelSize(R.dimen.shell_top_height), 0, 96);
            preview(screen, "insets");
            assertEquals(original - 96, grid.getHeight());
        }
    }

    @Test public void aPairedAndAnUnpairedComputer() throws Exception {
        InputSource.remember(InputSource.REMOTE);
        try (var controller = support.emptyScreen(new CountDownLatch(0))) {
            Library screen = controller.get();
            TvScreensPreviewTest.leaveTouchMode(screen);
            support.report(pc("first", "Wohnzimmer", ONLINE, PAIRED));
            support.report(pc("second", "Workstation-Notebook", ONLINE, NOT_PAIRED));
            GridView grid = screen.findViewById(R.id.fragmentView);
            preview(screen, "pair");
            assertEquals(0, grid.getSelectedItemPosition());
            TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_RIGHT);
            preview(screen, "second");
            assertEquals(1, grid.getSelectedItemPosition());
            TextView hint = screen.findViewById(R.id.pc_options_hint);
            assertTrue(hint.getText().toString().contains(screen.getString(R.string.pcview_menu_pair_pc)));
            org.robolectric.shadows.ShadowView card = org.robolectric.Shadows.shadowOf(grid.getSelectedView());
            card.clearWasInvalidated();
            TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_RIGHT);
            // Seen on a TV: only the button was drawn again, and the ring stayed around the whole card.
            assertTrue("the card draws its ring again, now around More", card.wasInvalidated());
            preview(screen, "options");
            assertFalse(hint.getText().toString().contains(screen.getString(R.string.pcview_menu_pair_pc)));
            assertTrue(hint.getText().toString().contains(screen.getString(R.string.console_hint_options)));
            TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_RIGHT);
            TvScreensPreviewTest.settle(screen);
            assertTrue(screen.findViewById(R.id.manuallyAddPc).hasFocus());
            assertEquals(View.INVISIBLE, hint.getVisibility());
            TvScreensPreviewTest.previewIfRequested(screen, "pcs-add");
            TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_DOWN);
            TvScreensPreviewTest.settle(screen);
            assertTrue(grid.hasFocus());
            assertEquals(View.VISIBLE, hint.getVisibility());
        }
    }

    /** Between Add PC and the PCs, in both directions; the rows start under it, and it goes without leaving a gap. */
    private void theKeysPassAStreamTip() throws Exception {
        InputSource.remember(InputSource.REMOTE);
        try (var controller = support.emptyScreen(new CountDownLatch(0))) {
            Library screen = controller.get();
            TvScreensPreviewTest.leaveTouchMode(screen);
            support.report(pc("first", "Wohnzimmer", ONLINE, PAIRED));
            support.report(pc("second", "Studio", ONLINE, PAIRED));
            idle();
            GridView grid = screen.findViewById(R.id.fragmentView);
            grid.requestFocus();
            grid.setSelection(0);
            idle();
            int before = bounds(grid.getChildAt(0)).top;
            TipCard tip = screen.findViewById(R.id.stream_tip_card);
            TipCardTestSupport.say(tip, "Wohnzimmer");
            idle();
            assertTrue("the page's head has the card", tip.getHeight() > 0 && bounds(tip).height() == tip.getHeight());
            assertTrue(bounds(tip) + " over " + bounds(grid.getChildAt(0)), bounds(tip).bottom <= bounds(grid.getChildAt(0)).top);
            assertTrue("under the title", bounds(screen.findViewById(R.id.pc_title)).bottom <= bounds(tip).top);

            View add = screen.findViewById(R.id.manuallyAddPc);
            assertTrue("the selection stayed", grid.hasFocus());
            TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_UP);
            assertTrue("Up from the first row", tip.hasFocus());
            TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_UP);
            assertTrue("Up from the card", add.isFocused());
            TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_DOWN);
            assertTrue("Down from Add PC", tip.hasFocus());
            for (int lines = 0; lines < 3 && tip.hasFocus(); lines++) TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_DOWN);
            assertTrue("Down from the card", grid.hasFocus());

            TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_UP);
            tip.findViewById(R.id.stream_tip_leave).performClick();
            idle();
            assertEquals(View.GONE, tip.getVisibility());
            assertTrue("the PCs have the focus of the button that went", grid.hasFocus());
            assertEquals(before, bounds(grid.getChildAt(0)).top);
        }
    }

    private static void idle() {
        org.robolectric.shadows.ShadowLooper.idleMainLooper(600, java.util.concurrent.TimeUnit.MILLISECONDS);
    }

    @Test public void onATvTheKeysPassAStreamTip() throws Exception {
        theKeysPassAStreamTip();
    }

    @Test @Config(qualifiers = "de-w411dp-h891dp-port-notnight-xhdpi")
    public void onAPhoneTheKeysPassAStreamTip() throws Exception {
        theKeysPassAStreamTip();
    }

    @Test @Config(qualifiers = "de-w800dp-h400dp-land-notnight-xhdpi")
    public void onAHandheldTheKeysPassAStreamTip() throws Exception {
        theKeysPassAStreamTip();
    }

    @Test @Config(qualifiers = "en-w1280dp-h720dp-land-television-notnight-hdpi")
    public void secondRow() throws Exception {
        InputSource.remember(InputSource.REMOTE);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit()
                .putString(AppTheme.THEME, AppTheme.THEME_OLED_BLACK).commit();
        try (var controller = support.emptyScreen(new CountDownLatch(0))) {
            Library screen = controller.get();
            TvScreensPreviewTest.leaveTouchMode(screen);
            for (int i = 1; i <= 6; i++) support.report(pc("pc" + i, "Studio " + i, ONLINE, PAIRED));
            GridView grid = screen.findViewById(R.id.fragmentView);
            preview(screen, "row-one");
            assertEquals(0, grid.getSelectedItemPosition());
            TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_DOWN);
            preview(screen, "row-two");
            assertEquals(grid.getNumColumns(), grid.getSelectedItemPosition());
            TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_UP);
            TvScreensPreviewTest.settle(screen);
            assertEquals(0, grid.getSelectedItemPosition());
        }
    }

    @Test public void runningGame() throws Exception {
        runningGame("Studio", "");
    }

    @Test public void runningGameAtLargestScale() throws Exception {
        RuntimeEnvironment.setFontScale(2f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit()
                .putString(AppTheme.UI_SCALE, "150").commit();
        runningGame("Studio", "-large");
    }

    @Test public void largeTextWithLongPcNameAndUpdate() throws Exception {
        RuntimeEnvironment.setFontScale(2f);
        runningGame("Wohnzimmer-Workstation XL", "-long-name");
    }

    @Test public void enlargedTextWithLongPcNameAndUpdate() throws Exception {
        RuntimeEnvironment.setFontScale(1.5f);
        runningGame("Wohnzimmer-Workstation XL", "-enlarged");
    }

    private void runningGame(String pcName, String suffix) throws Exception {
        InputSource.remember(InputSource.REMOTE);
        TvPcTilesTest.inlineCoverLoads(true);
        try (var controller = support.emptyScreen(new CountDownLatch(0))) {
            Library screen = controller.get();
            TvScreensPreviewTest.leaveTouchMode(screen);
            var game = new NvApp("Racing Game – Championship Edition", 2, false);
            var file = new DiskAssetLoader(screen).getFile("studio", game.getAssetCacheKey());
            Files.createDirectories(file.getParentFile().toPath());
            try (var art = screen.getAssets().open("demo/art/2.jpg")) {
                Files.copy(art, file.toPath(), StandardCopyOption.REPLACE_EXISTING);
            }
            var host = pc("studio", pcName, ONLINE, PAIRED);
            host.runningGameId = game.getAppId();
            support.report(host);
            screen.findComputer("studio").runningGame = game;
            screen.pcGridAdapter.notifyDataSetChanged();
            GridView grid = screen.findViewById(R.id.fragmentView);
            TvScreensPreviewTest.settle(screen);
            ImageView image = grid.getSelectedView().findViewById(R.id.grid_backdrop);
            assertNotNull(image.getDrawable());
            preview(screen, "running" + suffix);
            TextView playing = grid.getSelectedView().findViewById(R.id.grid_status);
            assertEquals(game.getAppName(), playing.getText().toString());
            assertEquals("a single PC stands at the page's start", grid.getPaddingLeft(), grid.getSelectedView().getLeft());
            if (!suffix.isEmpty()) {
                screen.getSharedPreferences("host_update_state", 0).edit().putString("latest_version", "2.5.11").apply();
                screen.findComputer("studio").details.caps = TestHosts.caps("<root><RustHostVersion>2.5.10</RustHostVersion></root>");
                screen.pcGridAdapter.notifyDataSetChanged();
                preview(screen, "update" + suffix);
                TextView update = grid.getSelectedView().findViewById(R.id.grid_update);
                assertEquals(View.VISIBLE, update.getVisibility());
                assertTrue(update.getText().toString().contains("2.5.11"));
                assertTrue(grid.getSelectedView().getContentDescription().toString().contains("2.5.11"));
                return;
            }
            var special = new NvApp("Racing Game – World Championship Collector’s Edition (Director’s Cut)", 2, false);
            screen.findComputer("studio").runningGame = special;
            screen.pcGridAdapter.notifyDataSetChanged();
            preview(screen, "long-title");
            assertEquals(special.getAppName(), ((TextView) grid.getSelectedView().findViewById(R.id.grid_status)).getText().toString());
            screen.findComputer("studio").runningGame = game;
            support.report(pc("second", "Notebook", ONLINE, PAIRED));
            support.report(pc("third", "Workstation-Notebook", ONLINE, NOT_PAIRED));
            support.report(pc("fourth", "Büro", OFFLINE, PAIRED));
            preview(screen, "mixed");
            TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_RIGHT);
            TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_RIGHT);
            preview(screen, "mixed-unpaired");
        }
    }

    @Test public void oversizedText() throws Exception {
        stress("large", 2f, "100", false);
    }

    @Test public void largeUi() throws Exception {
        stress("big-ui", 1f, "150", false);
    }

    @Test public void largeUiAndText() throws Exception {
        stress("combined", 2f, "150", false);
    }

    @Test @Config(qualifiers = "ja-w960dp-h540dp-land-television-night-xhdpi")
    public void japanese() throws Exception {
        stress("ja", 1.3f, "100", true);
    }

    private void stress(String name, float scale, String ui, boolean hc) throws Exception {
        InputSource.remember(InputSource.PAD);
        RuntimeEnvironment.setFontScale(scale);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit()
                .putBoolean(AppTheme.HIGH_CONTRAST, hc).putString(AppTheme.UI_SCALE, ui)
                .putString(Motion.REDUCE_MOTION, Motion.REDUCE).commit();
        try (var controller = support.emptyScreen(new CountDownLatch(0))) {
            Library screen = controller.get();
            TvScreensPreviewTest.leaveTouchMode(screen);
            support.report(pc("first", hc ? "リビングルーム" : "Wohnzimmer", ONLINE, NOT_PAIRED));
            support.report(pc("second", hc ? "ゲーム用パソコン" : "Workstation-Notebook", ONLINE, NOT_PAIRED));
            preview(screen, name);
            if (scale == 2f && "150".equals(ui)) {
                TvScreensPreviewTest.key(screen, KeyEvent.KEYCODE_DPAD_DOWN);
                preview(screen, "combined-second");
            }
        }
    }
}
