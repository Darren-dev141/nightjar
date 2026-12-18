/** Per-PC Home navigation, including changes in the active host and its live capabilities. */
package com.limelight.console;

import static com.limelight.nativeapi.NativeApiFixtures.game;
import static com.limelight.nativeapi.NativeApiFixtures.library;
import static com.limelight.nativeapi.NativeApiFixtures.nativeHost;
import static com.limelight.nativeapi.NativeApiFixtures.ok;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;
import static org.robolectric.util.ReflectionHelpers.ClassParameter.from;

import android.app.Application;
import android.content.Context;
import android.content.Intent;
import android.view.KeyEvent;
import android.view.View;

import com.limelight.AppView;
import com.limelight.AppViewLifecycleTest.Library;
import com.limelight.PcViewLifecycleTest;
import com.limelight.R;
import com.limelight.nativeapi.ConsoleSnapshot;
import com.limelight.nativeapi.HostEndpoint;
import com.limelight.nativeapi.KnownCapabilities;
import com.limelight.nativeapi.NativeApiClient;
import com.limelight.nativeapi.NativeApiFixtures;
import com.limelight.nativeapi.NativeApiException;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.PairingManager;
import com.limelight.workstation.WorkspaceBindings;

import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import java.util.Collections;
import java.util.concurrent.atomic.AtomicInteger;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 28, application = Application.class, shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class HomeDestinationsTest extends HomeShellCase {
    @After public void clearHosts() {
        KnownCapabilities.clear();
    }

    static void capabilities(ComputerDetails pc, boolean work, boolean view) throws Exception {
        NativeApiFixtures.FakeTransport transport = new NativeApiFixtures.FakeTransport();
        transport.reply(pc.uuid, "capabilities", ok("{\"api_version\":1,"
                + "\"host\":{\"name\":\"Tower\",\"version\":\"8.0.0\",\"unique_id\":\"" + pc.uuid + "\"},"
                + "\"features\":[\"library\""
                + (work ? ",\"workstation.workspaces.v1\"" : "")
                + "],\"permissions\":{\"list\":true,\"view\":" + view + ",\"launch\":true,\"host_control\":true}}"));
        new NativeApiClient(transport, HostEndpoint.of(pc, "unique", NativeApiFixtures.crypto())).capabilities();
    }

    /** Publish the feed and snapshot to the same entry point as a completed Home refresh. */
    private HostFeed show(HomeShellTest.Home screen, ComputerDetails pc) throws Exception {
        HostFeed feed = ReflectionHelpers.getField(screen, "feed");
        ReflectionHelpers.setField(feed, "binder", binder(renamed, removed));
        feed.update(pc);
        ConsoleRig rig = new ConsoleRig(temporary.newFolder());
        try {
            rig.transport.reply(pc.uuid, "library", ok(library("r", game("g", 1, "Orbit", null, false))));
            rig.transport.reply(pc.uuid, "session", ok(NativeApiFixtures.IDLE));
            ConsoleSnapshot snapshot = rig.repository.refresh(Collections.singletonList(pc));
            HomeModel model = HomeModel.of(snapshot, Collections.singleton(pc.uuid));
            int generation = ReflectionHelpers.getField(screen, "generation");
            ReflectionHelpers.callInstanceMethod(screen, "show", from(int.class, generation),
                    from(ConsoleSnapshot.class, snapshot), from(HomeModel.class, model),
                    from(boolean.class, false), from(boolean.class, true));
        } finally {
            rig.close();
        }
        return feed;
    }

    private static void check(HomeShellTest.Home screen, boolean offered, boolean work) {
        assertEquals(offered, screen.findViewById(R.id.home_destinations).isShown());
        assertEquals(work, screen.findViewById(R.id.home_work_area).isShown());
        assertEquals(work, screen.findViewById(R.id.home_work_status).isShown());
        assertEquals(!work, screen.findViewById(R.id.home_content).isShown());
        if (offered) {
            assertEquals(work, screen.findViewById(R.id.home_work).isSelected());
            assertEquals(!work, screen.findViewById(R.id.home_games).isSelected());
        }
        assertNull(shadowOf(screen).getNextStartedActivity());
        assertTrue(screen.woken.isEmpty());
    }

    @Test public void withdrawalHidesWorkEvenWhenTheLibraryAndHostAreUnchanged() throws Exception {
        ComputerDetails pc = nativeHost("tower", "Tower", true);
        try (ActivityController<HomeShellTest.Home> controller = home()) {
            HomeShellTest.Home screen = controller.get();
            HostFeed feed = show(screen, pc);
            check(screen, false, false);
            capabilities(pc, false, true);
            check(screen, false, false);
            capabilities(pc, true, true);
            assertTrue(HomeDestinations.offered(pc));
            check(screen, true, false);
            View work = screen.findViewById(R.id.home_work);
            work.performClick();
            check(screen, true, true);
            capabilities(pc, true, false);
            work.performClick();
            check(screen, false, false);
            capabilities(pc, true, true);
            check(screen, true, true);
            KnownCapabilities.forget(pc.uuid);
            check(screen, false, false);
            capabilities(pc, true, true);
            pc.state = ComputerDetails.State.OFFLINE;
            feed.update(pc);
            check(screen, false, false);
            pc.state = ComputerDetails.State.ONLINE;
            pc.permission = ComputerDetails.PERMISSION_LAUNCH;
            feed.update(pc);
            check(screen, false, false);
            pc.permission = ComputerDetails.PERMISSION_VIEW;
            pc.pairState = PairingManager.PairState.NOT_PAIRED;
            feed.update(pc);
            check(screen, false, false);
        }
    }

    @Test public void explicitGamesWinsAtStartupWithoutReplacingTheRememberedChoice() throws Exception {
        ComputerDetails pc = nativeHost("tower", "Tower", true);
        ComputerDetails other = nativeHost("desk", "Desk", true);
        capabilities(pc, true, true);
        capabilities(other, true, true);
        try (ActivityController<HomeShellTest.Home> controller = home()) {
            HomeShellTest.Home screen = controller.get();
            show(screen, pc);
            screen.findViewById(R.id.home_work).performClick();
            check(screen, true, true);
            show(screen, other);
            check(screen, true, false);
        }
        Intent explicit = new Intent(context, HomeShellTest.Home.class).putExtra(ConsoleHomeActivity.EXTRA_OPEN_GAMES, true);
        try (ActivityController<HomeShellTest.Home> controller =
                     Robolectric.buildActivity(HomeShellTest.Home.class, explicit).setup().visible()) {
            show(controller.get(), pc);
            check(controller.get(), true, false);
        }
        try (ActivityController<HomeShellTest.Home> controller = home()) {
            HomeShellTest.Home screen = controller.get();
            show(screen, pc);
            check(screen, true, true);
            screen.findViewById(R.id.home_search).performClick();
            assertFalse(screen.findViewById(R.id.home_work_area).isShown());
            assertTrue(screen.findViewById(R.id.home_content).isShown());
        }
    }

    @Test public void changingToAnotherWorkPcRetiresTheOldPanelAndIgnoresItsLateWake() throws Exception {
        ComputerDetails pc = nativeHost("studio", "Studio PC", true);
        ComputerDetails other = nativeHost("desk", "Desk PC", true);
        capabilities(pc, true, true);
        capabilities(other, true, true);
        context.getSharedPreferences("home_destinations", Context.MODE_PRIVATE).edit()
                .putBoolean(other.uuid, true).commit();
        AtomicInteger calls = new AtomicInteger();
        try (ActivityController<HomeShellTest.Home> controller = home()) {
            HomeShellTest.Home screen = controller.get();
            show(screen, pc);
            screen.findViewById(R.id.home_work).performClick();
            HomeDestinations pages = WorkDestinationTest.destinationsOf(screen);
            pages.setBindingFactory((activity, handle) -> WorkspaceBindings.fake(activity, handle, action -> {
                calls.incrementAndGet();
                return WorkDestinationTest.SAVED_WORKSPACE;
            }));
            pages.workspaceChanged(pc.uuid, 41);
            View retired = WorkDestinationTest.panelButton(pages.workView(), R.string.ws_refresh);
            assertTrue(retired.requestFocusFromTouch());
            show(screen, other);
            check(screen, true, true);
            assertEquals(other.name, pages.workView().titleView().getText().toString());
            assertEquals(screen.getString(R.string.ws_no_active_session),
                    pages.workView().sessionStatusView().getText().toString());
            pages.workspaceChanged(pc.uuid, 41);
            retired.performClick();
            assertEquals(1, calls.get());
            pages.workspaceChanged(other.uuid, 42);
            assertEquals(2, calls.get());
            assertFalse(screen.findViewById(R.id.home_work_status).isShown());
            assertNull(nextStarted(screen));
        }
    }

    @Test public void aPcLibraryUsesHomesChoiceAndDropsItOnAFailedRefresh() throws Exception {
        ComputerDetails pc = nativeHost("tower", "Tower", true);
        capabilities(pc, true, true);
        try (ActivityController<HomeShellTest.Home> controller = home()) {
            show(controller.get(), pc);
            controller.get().findViewById(R.id.home_work).performClick();
            check(controller.get(), true, true);
        }
        Intent intent = new Intent(context, Library.class)
                .putExtra(AppView.UUID_EXTRA, pc.uuid).putExtra(AppView.NAME_EXTRA, pc.name);
        try (ActivityController<Library> controller = Robolectric.buildActivity(Library.class, intent).setup().visible()) {
            Library screen = controller.get();
            ReflectionHelpers.setField(screen, "computer", pc);
            ReflectionHelpers.setField(screen, "managerBinder", binder(renamed, removed));
            Object chrome = ReflectionHelpers.getField(screen, "viewChrome");
            ReflectionHelpers.callInstanceMethod(chrome, "updateDestinations");
            assertTrue(screen.findViewById(R.id.home_work_area).isShown());
            assertFalse(screen.findViewById(R.id.library_games_header).isShown());
            NativeApiFixtures.FakeTransport offline = new NativeApiFixtures.FakeTransport();
            offline.unreachable(pc.uuid);
            try {
                new NativeApiClient(offline, HostEndpoint.of(pc, "unique", NativeApiFixtures.crypto())).capabilities();
                org.junit.Assert.fail("expected the offline capability read to fail");
            } catch (NativeApiException expected) {
                assertTrue(expected.isUnreachable());
            }
            assertFalse(screen.findViewById(R.id.home_destinations).isShown());
            assertFalse(screen.findViewById(R.id.home_work_area).isShown());
            assertTrue(screen.findViewById(R.id.library_games_header).isShown());
            assertNull(shadowOf(screen).getNextStartedActivity());
        }
    }

    @Test public void aResponseInFlightAtDisconnectCannotRestoreWork() throws Exception {
        ComputerDetails pc = nativeHost("tower", "Tower", true);
        capabilities(pc, true, true);
        String cached = KnownCapabilities.of(pc.uuid);
        assertTrue(HomeDestinations.offered(pc));
        new NativeApiClient((host, op, args) -> {
            KnownCapabilities.disconnected(host.hostUuid);
            return ok(cached);
        }, HostEndpoint.of(pc, "unique", NativeApiFixtures.crypto())).capabilities();
        assertEquals(cached, KnownCapabilities.of(pc.uuid));
        assertFalse(HomeDestinations.offered(pc));
        capabilities(pc, true, true);
        assertTrue(HomeDestinations.offered(pc));
    }

    @Test @Config(qualifiers = "w960dp-h540dp-land-television-night-xhdpi")
    public void aControllerCanReachTheSelectedDestinationAndRecoverAfterRevocation() throws Exception {
        ComputerDetails pc = nativeHost("tower", "Tower", true);
        capabilities(pc, true, true);
        try (ActivityController<HomeShellTest.Home> controller = home()) {
            HomeShellTest.Home screen = controller.get();
            show(screen, pc);
            View header = screen.findViewById(R.id.home_pc);
            assertTrue(header.requestFocus());
            assertTrue(screen.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_DOWN)));
            assertTrue(screen.findViewById(R.id.home_games).hasFocus());
            View work = screen.findViewById(R.id.home_work);
            assertTrue(work.requestFocus());
            work.performClick();
            check(screen, true, true);
            capabilities(pc, false, true);
            check(screen, false, false);
            assertTrue(header.hasFocus());
        }
    }

    @Test public void controlOnlyIdleHostOffersWorkDestinationWithoutWorkspacesFeature() throws Exception {
        ComputerDetails pc = nativeHost("studio", "Studio PC", true);
        NativeApiFixtures.FakeTransport transport = new NativeApiFixtures.FakeTransport();
        transport.reply(pc.uuid, "capabilities", ok("{\"api_version\":1,"
                + "\"host\":{\"name\":\"Studio PC\",\"version\":\"8.0.0\",\"unique_id\":\"" + pc.uuid + "\"},"
                + "\"features\":[\"library\",\"workstation.control.v1\"],"
                + "\"permissions\":{\"list\":true,\"view\":true,\"launch\":true,\"host_control\":true}}"));
        new NativeApiClient(transport, HostEndpoint.of(pc, "unique", NativeApiFixtures.crypto())).capabilities();

        assertTrue(HomeDestinations.offered(pc));
        assertTrue(HomeDestinations.controlOffered(pc));
        assertFalse(HomeDestinations.workspacesOffered(pc));

        try (ActivityController<HomeShellTest.Home> controller = home()) {
            HomeShellTest.Home screen = controller.get();
            show(screen, pc);
            check(screen, true, false);
            screen.findViewById(R.id.home_work).performClick();
            assertTrue(screen.findViewById(R.id.home_destinations).isShown());
            assertTrue(screen.findViewById(R.id.home_work_area).isShown());
            assertFalse(screen.findViewById(R.id.home_content).isShown());
            assertTrue(screen.findViewById(R.id.home_work).isSelected());
            assertFalse(screen.findViewById(R.id.home_games).isSelected());

            // Withdrawing view permission hides the Work destination immediately.
            NativeApiFixtures.FakeTransport denied = new NativeApiFixtures.FakeTransport();
            denied.reply(pc.uuid, "capabilities", ok("{\"api_version\":1,"
                    + "\"host\":{\"name\":\"Studio PC\",\"version\":\"8.0.0\",\"unique_id\":\"" + pc.uuid + "\"},"
                    + "\"features\":[\"library\",\"workstation.control.v1\"],"
                    + "\"permissions\":{\"list\":true,\"view\":false,\"launch\":true,\"host_control\":true}}"));
            new NativeApiClient(denied, HostEndpoint.of(pc, "unique", NativeApiFixtures.crypto())).capabilities();
            assertFalse(HomeDestinations.offered(pc));
            check(screen, false, false);
        }
    }

    @Test public void withdrawingWorkspacesWhileControlRemainsClearsAttachedWorkspacePanel() throws Exception {
        ComputerDetails pc = nativeHost("studio2", "Studio PC 2", true);
        NativeApiFixtures.FakeTransport both = new NativeApiFixtures.FakeTransport();
        both.reply(pc.uuid, "capabilities", ok("{\"api_version\":1,"
                + "\"host\":{\"name\":\"Studio PC 2\",\"version\":\"8.0.0\",\"unique_id\":\"" + pc.uuid + "\"},"
                + "\"features\":[\"library\",\"workstation.workspaces.v1\",\"workstation.control.v1\"],"
                + "\"permissions\":{\"list\":true,\"view\":true,\"launch\":true,\"host_control\":true}}"));
        new NativeApiClient(both, HostEndpoint.of(pc, "unique", NativeApiFixtures.crypto())).capabilities();

        try (ActivityController<HomeShellTest.Home> controller = home()) {
            HomeShellTest.Home screen = controller.get();
            show(screen, pc);
            screen.findViewById(R.id.home_work).performClick();
            HomeDestinations pages = WorkDestinationTest.destinationsOf(screen);
            AtomicInteger calls = new AtomicInteger();
            pages.setBindingFactory((act, handle) -> WorkspaceBindings.fake(act, handle, action -> {
                calls.incrementAndGet();
                return WorkDestinationTest.SAVED_WORKSPACE;
            }));
            pages.workspaceChanged(pc.uuid, 77L);
            assertTrue(ReflectionHelpers.getField(pages.workView(), "attachedPanel") != null);
            assertEquals(1, calls.get());

            // Withdraw workstation.workspaces.v1 while keeping workstation.control.v1.
            NativeApiFixtures.FakeTransport controlOnly = new NativeApiFixtures.FakeTransport();
            controlOnly.reply(pc.uuid, "capabilities", ok("{\"api_version\":1,"
                    + "\"host\":{\"name\":\"Studio PC 2\",\"version\":\"8.0.0\",\"unique_id\":\"" + pc.uuid + "\"},"
                    + "\"features\":[\"library\",\"workstation.control.v1\"],"
                    + "\"permissions\":{\"list\":true,\"view\":true,\"launch\":true,\"host_control\":true}}"));
            new NativeApiClient(controlOnly, HostEndpoint.of(pc, "unique", NativeApiFixtures.crypto())).capabilities();

            // Work tab remains open for control, while the withdrawn WorkspacePanel is immediately cleared.
            assertTrue(screen.findViewById(R.id.home_destinations).isShown());
            assertTrue(screen.findViewById(R.id.home_work_area).isShown());
            assertNull(ReflectionHelpers.getField(pages.workView(), "attachedPanel"));
            assertNull(ReflectionHelpers.getField(pages, "binding"));

            // Subsequent workspaceChanged handle cannot reattach a withdrawn workspace panel.
            pages.workspaceChanged(pc.uuid, 78L);
            assertNull(ReflectionHelpers.getField(pages.workView(), "attachedPanel"));
            assertNull(ReflectionHelpers.getField(pages, "binding"));
            assertEquals(1, calls.get());
        }
    }
}
