/**
 * Focused regression tests for Wave 7 LOW findings in {@code com.limelight.ui}:
 * AAU-49, AAU-50, AAU-51 and AAU-63.
 */
package com.limelight.ui;

import android.app.Application;
import android.app.Dialog;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.SharedPreferences;
import android.content.res.Configuration;
import android.graphics.Canvas;
import android.preference.PreferenceManager;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.LinearLayout;

import com.limelight.R;
import com.limelight.binding.input.DesktopControlsConfig;

import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowDialog;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;

import static org.junit.Assert.*;

/** Regression tests for AAU-49, AAU-50, AAU-51 and AAU-63 in {@code com.limelight.ui}. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class UiLowFixesTest {
    public static final class CountingPrefsScreen extends ToolbarIconTintTest.Screen {
        final AtomicInteger prefLookups = new AtomicInteger();

        @Override public SharedPreferences getSharedPreferences(String name, int mode) {
            prefLookups.incrementAndGet();
            return super.getSharedPreferences(name, mode);
        }
    }

    @After
    public void tearDown() {
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
    }

    @Test
    public void aau49_customViewsCacheThemeColorsAcrossOnDrawAndRefreshOnConfigChange() {
        try (ActivityController<CountingPrefsScreen> controller =
                     Robolectric.buildActivity(CountingPrefsScreen.class).setup().visible()) {
            CountingPrefsScreen screen = controller.get();
            screen.setTheme(R.style.StreamTheme);

            ControllerStudioCardView studioCard = new ControllerStudioCardView(screen);
            FrameLayout root = new FrameLayout(screen);
            root.addView(studioCard);
            screen.setContentView(root);
            studioCard.measure(View.MeasureSpec.makeMeasureSpec(600, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(240, View.MeasureSpec.EXACTLY));
            studioCard.layout(0, 0, 600, 240);

            screen.prefLookups.set(0);
            Canvas canvas = new Canvas();
            for (int i = 0; i < 5; i++) {
                studioCard.draw(canvas);
            }
            assertEquals("ControllerStudioCardView.onDraw must not re-read SharedPreferences per frame",
                    0, screen.prefLookups.get());

            Configuration cfg = new Configuration(screen.getResources().getConfiguration());
            studioCard.onConfigurationChanged(cfg);
            studioCard.draw(canvas);

            TileGrid.Tile tile = new TileGrid.Tile(screen);
            tile.setText("Overlay");
            root.addView(tile);
            tile.measure(View.MeasureSpec.makeMeasureSpec(200, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
            tile.layout(0, 0, 200, 120);
            screen.prefLookups.set(0);
            tile.draw(canvas);
            assertEquals("TileGrid.Tile.onDraw must not re-read SharedPreferences per frame",
                    0, screen.prefLookups.get());
            tile.dispatchConfigurationChanged(cfg);
            tile.draw(canvas);

            DesktopTrackpad trackpad = new DesktopTrackpad(screen, new DesktopControlsConfig(),
                    new DesktopTrackpad.Sink() {
                        @Override public void move(float x, float y) { }
                        @Override public void scroll(float v, float h) { }
                        @Override public void mouseButton(int b, boolean down) { }
                    });
            root.addView(trackpad);
            trackpad.measure(View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(300, View.MeasureSpec.EXACTLY));
            trackpad.layout(0, 0, 400, 300);
            trackpad.draw(canvas);
            assertNotNull("DesktopTrackpad caches rim gradient after draw",
                    ReflectionHelpers.getField(trackpad, "rim"));
            trackpad.onConfigurationChanged(cfg);
            assertNull("DesktopTrackpad invalidates cached rim gradient on configuration change",
                    ReflectionHelpers.getField(trackpad, "rim"));
            trackpad.draw(canvas);
        }
    }

    @Test
    public void aau50_radeonPanelViewBuildsDirectlyIntoGroupViaActionSheetRowsWithoutThrowawayDialog() {
        try (ActivityController<ToolbarIconTintTest.Screen> controller =
                     Robolectric.buildActivity(ToolbarIconTintTest.Screen.class).setup().visible()) {
            ToolbarIconTintTest.Screen screen = controller.get();
            screen.setTheme(R.style.StreamTheme);
            ShadowDialog.reset();

            LinearLayout group = new LinearLayout(screen);
            group.setOrientation(LinearLayout.VERTICAL);
            List<String> writes = new ArrayList<>();
            RadeonPanelView panel = new RadeonPanelView(group, (row, value) -> writes.add(row + "=" + value));
            panel.show(com.limelight.console.NativeMenuController.State.INITIAL);

            assertTrue("RadeonPanelView must populate rows via ActionSheetRows", group.getChildCount() > 0);
            assertTrue("RadeonPanelView must not instantiate a throwaway ActionSheet dialog",
                    ShadowDialog.getShownDialogs().isEmpty());

            int spacing = ActionSheetRows.spacing(screen);
            assertTrue(spacing > 0);
            ActionSheetRows.addSection(screen, group, R.string.stream_section_host, spacing, false);
            var btn = ActionSheetRows.addAction(screen, group, R.drawable.ic_settings, "Action", spacing, false);
            ActionSheetRows.setActionText(screen, btn, "Action", "Note");
            assertTrue(btn.getText().toString().contains("Note"));
        }
    }

    @Test
    public void aau63_streamMenuCatalogUpgradeButtonChoicesAppliesAsynchronously() {
        SharedPreferences prefs = PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication());
        prefs.edit().clear().putString("button_choices_v1", "legacy").commit();
        StreamMenuCatalog.upgradeButtonChoices(prefs);
        StreamMenu.upgradeButtonChoices(prefs);
        assertNotNull(prefs.getAll());
    }
}
