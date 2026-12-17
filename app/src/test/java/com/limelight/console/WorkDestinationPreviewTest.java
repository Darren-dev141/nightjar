/** Opt-in whole-screen captures of Work reached through the actual Home and PC library controls. */
package com.limelight.console;

import static com.limelight.console.HomeDestinationsTest.capabilities;
import static com.limelight.console.WorkDestinationTest.INTERRUPTED;
import static com.limelight.console.WorkDestinationTest.SAVED_WORKSPACE;
import static com.limelight.console.WorkDestinationTest.destinationsOf;
import static com.limelight.console.WorkDestinationTest.showHostsOnHome;
import static com.limelight.nativeapi.NativeApiFixtures.nativeHost;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.app.Application;
import android.content.Context;
import android.content.Intent;
import android.graphics.Rect;
import android.preference.PreferenceManager;
import android.util.DisplayMetrics;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.TextView;

import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;

import com.limelight.AppView;
import com.limelight.AppViewLifecycleTest.Library;
import com.limelight.PcViewLifecycleTest;
import com.limelight.R;
import com.limelight.nativeapi.KnownCapabilities;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.ui.AppTheme;
import com.limelight.ui.Motion;
import com.limelight.ui.ScreenShots;
import com.limelight.workstation.WorkspaceBindings;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;
import org.robolectric.util.ReflectionHelpers;

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicReference;

@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, application = Application.class, shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class WorkDestinationPreviewTest extends HomeShellCase {
    private static final String PHONE = "w393dp-h851dp-port";
    private static final String HANDHELD = "w960dp-h540dp-land";
    private final List<String> invalidated = new ArrayList<>();
    private File directory;

    @Before public void captures() {
        directory = ScreenShots.directory("work");
    }

    @After public void resetWork() {
        KnownCapabilities.clear();
        RuntimeEnvironment.setFontScale(1f);
        context.getSharedPreferences("home_destinations", Context.MODE_PRIVATE).edit().clear().commit();
    }

    private void capture(Activity screen, String name) throws IOException {
        DisplayMetrics size = screen.getResources().getDisplayMetrics();
        ScreenShots.capture(screen, size.widthPixels, size.heightPixels, new File(directory, name + ".png"));
    }

    private HomeDestinations open(HomeShellTest.Home screen, ComputerDetails... pcs) throws Exception {
        for (ComputerDetails pc : pcs) capabilities(pc, true, true);
        showHostsOnHome(screen, temporary.newFolder(), invalidated, pcs);
        screen.findViewById(R.id.home_work).performClick();
        HomeDestinations destinations = destinationsOf(screen);
        assertTrue(destinations.showingWork());
        assertTrue(screen.findViewById(R.id.home_work_status).isShown());
        assertEquals(screen.getString(R.string.ws_no_active_session),
                destinations.workView().sessionStatusView().getText().toString());
        assertNull(nextStarted(screen));
        return destinations;
    }

    private void guidance(String name, float scale, boolean landscape) throws Exception {
        RuntimeEnvironment.setFontScale(scale);
        try (var controller = home()) {
            HomeShellTest.Home screen = controller.get();
            WorkDestinationView view = open(screen, nativeHost("studio", "Studio PC", true)).workView();
            if (landscape) {
                // In reverse landscape the camera inset is on the right.
                ViewCompat.dispatchApplyWindowInsets(screen.getWindow().getDecorView(), new WindowInsetsCompat.Builder()
                        .setInsets(WindowInsetsCompat.Type.systemBars(), Insets.of(0, 0, 96, 32)).build());
            }
            capture(screen, name);
            if (scale >= 2f) {
                View last = view.pcsButton();
                last.requestRectangleOnScreen(new Rect(0, 0, last.getWidth(), last.getHeight()), true);
                capture(screen, name + "-actions");
                Rect visible = new Rect();
                assertTrue(last.getGlobalVisibleRect(visible));
                assertTrue(visible.height() >= last.getHeight());
            }
            view.refreshButton().performClick();
            assertEquals(List.of("studio"), invalidated);
            assertTrue(screen.findViewById(R.id.home_work_status).isShown());
            assertNull(nextStarted(screen));
        }
    }

    @Test @Config(qualifiers = PHONE + "-night-xhdpi")
    public void phoneNight() throws Exception {
        guidance("phone-night", 1f, false);
    }

    @Test @Config(qualifiers = PHONE + "-notnight-xhdpi")
    public void phoneDay() throws Exception {
        guidance("phone-day", 1f, false);
    }

    @Test @Config(qualifiers = PHONE + "-night-xhdpi")
    public void phoneHighContrast() throws Exception {
        PreferenceManager.getDefaultSharedPreferences(context).edit().putBoolean(AppTheme.HIGH_CONTRAST, true).commit();
        guidance("phone-high-contrast", 1.3f, false);
    }

    @Test @Config(qualifiers = "de-" + PHONE + "-night-xhdpi")
    public void phoneGerman() throws Exception {
        guidance("phone-de-large", 2f, false);
    }

    @Test @Config(qualifiers = "de-w851dp-h393dp-land-night-xhdpi")
    public void phoneReverseInsets() throws Exception {
        guidance("phone-landscape-de-large", 2f, true);
    }

    @Test @Config(qualifiers = "ja-" + HANDHELD + "-night-xhdpi")
    public void handheldJapanese() throws Exception {
        PreferenceManager.getDefaultSharedPreferences(context).edit()
                .putString(AppTheme.THEME, AppTheme.THEME_OLED_BLACK)
                .putString(Motion.REDUCE_MOTION, Motion.REDUCE).commit();
        guidance("handheld-ja-oled", 1f, false);
    }

    @Test @Config(qualifiers = "w412dp-h915dp-port-night-xhdpi")
    public void switchToAnotherOnlinePc() throws Exception {
        PreferenceManager.getDefaultSharedPreferences(context).edit()
                .putString(Motion.REDUCE_MOTION, Motion.REDUCE).putBoolean("checkbox_quick_resume", true).commit();
        ComputerDetails studio = nativeHost("studio", "Studio PC", true);
        ComputerDetails gaming = nativeHost("gaming", "Gaming PC", true);
        gaming.runningGameId = 7;
        gaming.runningGameUuid = "g7";
        context.getSharedPreferences("home_destinations", Context.MODE_PRIVATE).edit()
                .putBoolean(gaming.uuid, true).commit();
        Intent switched;
        try (var controller = home()) {
            HomeShellTest.Home screen = controller.get();
            WorkDestinationView work = open(screen, studio, gaming).workView();
            assertEquals(studio.name, work.titleView().getText().toString());
            capture(screen, "phone-multiple-pcs");
            work.pcsButton().performClick();
            capture(screen, "phone-switcher");
            HostSheet sheet = screen.findViewById(R.id.host_sheet);
            assertTrue(sheet.isOpen());
            ViewGroup rows = sheet.findViewById(R.id.host_sheet_rows);
            assertEquals(2, rows.getChildCount());
            for (int i = 0; i < rows.getChildCount(); i++) {
                View row = rows.getChildAt(i);
                TextView name = row.findViewById(R.id.host_row_name);
                if (gaming.name.contentEquals(name.getText())) {
                    row.performClick();
                    break;
                }
            }
            assertFalse(sheet.isOpen());
            switched = nextStarted(screen);
            assertNotNull(switched);
            assertEquals(AppView.class.getName(), switched.getComponent().getClassName());
            assertEquals(gaming.uuid, switched.getStringExtra(AppView.UUID_EXTRA));
            assertTrue(screen.woken.isEmpty());
        }
        try (var controller = Robolectric.buildActivity(Library.class, switched.setClass(context, Library.class))
                .setup().visible()) {
            Library screen = controller.get();
            ReflectionHelpers.setField(screen, "computer", gaming);
            ReflectionHelpers.setField(screen, "managerBinder", WorkDestinationTest.trackingBinder(invalidated, gaming));
            Object chrome = ReflectionHelpers.getField(screen, "viewChrome");
            ReflectionHelpers.callInstanceMethod(chrome, "updateDestinations");
            assertTrue(destinationsOf(chrome).showingWork());
            assertEquals(gaming.name, destinationsOf(chrome).workView().titleView().getText().toString());
            capture(screen, "phone-switched-library");
            HomeDestinations library = destinationsOf(chrome);
            library.setBindingFactory((activity, handle) ->
                    WorkspaceBindings.fake(activity, handle, action -> SAVED_WORKSPACE));
            library.workspaceChanged(gaming.uuid, 82);
            capture(screen, "phone-fixture-workspace");
            WorkDestinationTest.panelButton(library.workView(), R.string.ws_rename).performClick();
            capture(screen, "phone-fixture-rename");
            WorkDestinationTest.panelButton(library.workView(), R.string.ws_cancel).performClick();
            assertNull(nextStarted(screen));
        }
    }

    @Test @Config(qualifiers = HANDHELD + "-night-xhdpi")
    public void handheldLivePanelFixture() throws Exception {
        try (var controller = home()) {
            HomeShellTest.Home screen = controller.get();
            ComputerDetails pc = nativeHost("studio", "Studio PC", true);
            HomeDestinations destinations = open(screen, pc);
            capture(screen, "handheld");
            // Only the bridge is a fixture. The binding, action dispatch and UI are the shipping code.
            AtomicReference<String> projection = new AtomicReference<>(SAVED_WORKSPACE);
            destinations.setBindingFactory((activity, handle) ->
                    WorkspaceBindings.fake(activity, handle, action -> projection.get()));
            destinations.workspaceChanged(pc.uuid, 41);
            capture(screen, "handheld-fixture-workspace");
            projection.set(INTERRUPTED);
            WorkDestinationTest.panelButton(destinations.workView(), R.string.ws_refresh).performClick();
            capture(screen, "handheld-fixture-interrupted");
            projection.set(SAVED_WORKSPACE);
            WorkDestinationTest.panelButton(destinations.workView(), R.string.ws_retry).performClick();
            WorkDestinationTest.panelButton(destinations.workView(), R.string.ws_restore).performClick();
            capture(screen, "handheld-fixture-confirm");
            WorkDestinationTest.panelButton(destinations.workView(), R.string.ws_cancel).performClick();
            projection.set(null);
            WorkDestinationTest.panelButton(destinations.workView(), R.string.ws_refresh).performClick();
            assertTrue(screen.findViewById(R.id.home_work_status).isShown());
            capture(screen, "handheld-fixture-lost");
        }
    }

    @Test @Config(qualifiers = HANDHELD + "-television-night-xhdpi")
    public void tvHighContrastFocus() throws Exception {
        PreferenceManager.getDefaultSharedPreferences(context).edit().putBoolean(AppTheme.HIGH_CONTRAST, true).commit();
        try (var controller = home()) {
            HomeShellTest.Home screen = controller.get();
            WorkDestinationView view = open(screen, nativeHost("studio", "Studio PC", true)).workView();
            ScreenShots.fit(screen, 1920, 1080);
            assertTrue(view.detailsButton().requestFocusFromTouch());
            capture(screen, "tv-high-contrast-focus");
            WorkDestinationTest.press(screen, KeyEvent.KEYCODE_DPAD_DOWN);
            assertTrue(view.refreshButton().hasFocus());
            capture(screen, "tv-high-contrast-refresh");
        }
    }

    @Test @Config(qualifiers = HANDHELD + "-television-night-xhdpi")
    public void tvDpadAndRevocation() throws Exception {
        try (var controller = home()) {
            HomeShellTest.Home screen = controller.get();
            ComputerDetails pc = nativeHost("studio", "Studio PC", true);
            HomeDestinations destinations = open(screen, pc);
            ScreenShots.fit(screen, 1920, 1080);
            assertTrue(screen.findViewById(R.id.home_work).requestFocusFromTouch());
            WorkDestinationTest.press(screen, KeyEvent.KEYCODE_DPAD_DOWN);
            assertTrue(destinations.workView().detailsButton().hasFocus());
            capture(screen, "tv-details-focus");
            WorkDestinationTest.press(screen, KeyEvent.KEYCODE_DPAD_DOWN);
            assertTrue(destinations.workView().refreshButton().hasFocus());
            capture(screen, "tv-refresh-focus");
            capabilities(pc, false, true);
            assertTrue(screen.findViewById(R.id.home_pc).hasFocus());
            capture(screen, "tv-revoked");
            capabilities(pc, true, true);
            assertTrue(destinations.showingWork());
            capture(screen, "tv-recovered");
            AtomicReference<String> projection = new AtomicReference<>(SAVED_WORKSPACE);
            destinations.setBindingFactory((activity, handle) ->
                    WorkspaceBindings.fake(activity, handle, action -> projection.get()));
            destinations.workspaceChanged(pc.uuid, 47);
            View refresh = WorkDestinationTest.panelButton(destinations.workView(), R.string.ws_refresh);
            assertTrue(refresh.requestFocus());
            capture(screen, "tv-fixture-workspace");
            View restore = WorkDestinationTest.panelButton(destinations.workView(), R.string.ws_restore);
            Rect available = new Rect();
            assertTrue(restore.getGlobalVisibleRect(available));
            assertEquals(restore.getHeight(), available.height());
            projection.set(INTERRUPTED);
            refresh.performClick();
            capture(screen, "tv-fixture-retry");
            assertTrue(WorkDestinationTest.panelButton(destinations.workView(), R.string.ws_retry).hasFocus());
            destinations.workspaceChanged(pc.uuid, 0);
            assertTrue(destinations.workView().gamesButton().requestFocus());
            WorkDestinationTest.press(screen, KeyEvent.KEYCODE_DPAD_CENTER);
            capture(screen, "tv-games-focus");
            assertTrue(screen.findViewById(R.id.home_games).hasFocus());
        }
    }
}
