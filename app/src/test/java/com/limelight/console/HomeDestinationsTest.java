/** Per-PC Home navigation, including changes in the active host and its live capabilities. */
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

import android.Manifest;
import android.app.Application;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Looper;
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
import com.limelight.nativeapi.NativeApiTransport;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.PairingManager;
import com.limelight.nvstream.jni.Json;
import com.limelight.workstation.WorkSessionBridge;
import com.limelight.workstation.WorkSessionController;
import com.limelight.ui.TvScreensPreviewTest;
import com.limelight.workstation.WorkSubViews;
import com.limelight.workstation.WorkspaceBindings;

import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;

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
    private HostFeed show(HomeShellTest.Home screen, ComputerDetails... pcs) throws Exception {
        HostFeed feed = ReflectionHelpers.getField(screen, "feed");
        ReflectionHelpers.setField(feed, "binder", binder(renamed, removed));
        for (ComputerDetails pc : pcs) feed.update(pc);
        ConsoleRig rig = new ConsoleRig(temporary.newFolder());
        try {
            java.util.Set<String> online = new java.util.HashSet<>();
            for (ComputerDetails pc : pcs) {
                rig.transport.reply(pc.uuid, "library", ok(library("r", game("g", 1, "Orbit", null, false))));
                rig.transport.reply(pc.uuid, "session", ok(NativeApiFixtures.IDLE));
                if (pcs.length == 1 || pc.state == ComputerDetails.State.ONLINE) online.add(pc.uuid);
            }
            ConsoleSnapshot snapshot = rig.repository.refresh(java.util.Arrays.asList(pcs));
            HomeModel model = HomeModel.of(snapshot, online);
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
        assertEquals(offered, screen.findViewById(R.id.shell_work).isShown());
        assertEquals(work, screen.findViewById(R.id.home_work_area).isShown());
        assertEquals(work, screen.findViewById(R.id.home_work_status).isShown());
        assertEquals(!work, screen.findViewById(R.id.home_content).isShown());
        if (offered) {
            assertEquals(work, screen.findViewById(R.id.shell_work).isSelected());
            assertEquals(!work, screen.findViewById(R.id.shell_home).isSelected());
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
            View work = screen.findViewById(R.id.shell_work);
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
            screen.findViewById(R.id.shell_work).performClick();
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
            screen.findViewById(R.id.shell_work).performClick();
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

    /** Only Home can start a session: a library's own Work page said that this version of Nightjar can't. */
    @Test public void aPcLibrarysWorkTabOpensHomesWorkForThatPc() throws Exception {
        ComputerDetails pc = nativeHost("tower", "Tower", true);
        capabilities(pc, true, true);
        context.getSharedPreferences("home_destinations", Context.MODE_PRIVATE).edit().putBoolean(pc.uuid, true).commit();
        Intent intent = new Intent(context, Library.class)
                .putExtra(AppView.UUID_EXTRA, pc.uuid).putExtra(AppView.NAME_EXTRA, pc.name);
        try (ActivityController<Library> controller = Robolectric.buildActivity(Library.class, intent).setup().visible()) {
            Library screen = controller.get();
            ReflectionHelpers.setField(screen, "computer", pc);
            ReflectionHelpers.setField(screen, "managerBinder", binder(renamed, removed));
            ReflectionHelpers.callInstanceMethod(ReflectionHelpers.getField(screen, "viewChrome"), "updateWorkTab");
            assertTrue("a remembered Work leaves a library on its games", screen.findViewById(R.id.library_games_header).isShown());
            assertNull(screen.findViewById(R.id.home_work_area));
            assertTrue(screen.findViewById(R.id.shell_work).isShown());
            capabilities(pc, false, true);
            assertFalse("the PC offers it no more", screen.findViewById(R.id.shell_work).isShown());
            capabilities(pc, true, true);
            assertTrue(screen.findViewById(R.id.shell_work).isShown());
            assertNull(nextStarted(screen));

            screen.findViewById(R.id.shell_work).performClick();
            Intent opened = nextStarted(screen);
            assertEquals(ConsoleHomeActivity.class.getName(), opened.getComponent().getClassName());
            assertTrue(opened.getBooleanExtra(ConsoleHomeActivity.EXTRA_OPEN_WORK, false));
            assertEquals(pc.uuid, opened.getStringExtra(ConsoleHomeActivity.EXTRA_WORK_PC));
            assertTrue(screen.isFinishing());
        }
    }

    private static Intent workOf(Context context, ComputerDetails pc) {
        return new Intent(context, HomeShellTest.Home.class).putExtra(ConsoleHomeActivity.EXTRA_OPEN_WORK, true)
                .putExtra(ConsoleHomeActivity.EXTRA_WORK_PC, pc.uuid);
    }

    private static void checkWorkOf(HomeShellTest.Home screen, ComputerDetails pc) {
        assertTrue(screen.findViewById(R.id.home_work_area).isShown());
        assertEquals(pc.name, WorkDestinationTest.destinationsOf(screen).workView().titleView().getText().toString());
        assertEquals(pc.name, ((android.widget.TextView) screen.findViewById(R.id.home_pc_name)).getText().toString());
    }

    /** The first PC that answers has Work, too, and was left on it. */
    @Test public void workOpensOnThePcItWasAskedForAlsoAfterHomeIsRecreated() throws Exception {
        ComputerDetails first = nativeHost("tower", "Tower", true), asked = nativeHost("studio", "Studio", true);
        agentCapabilities(first, false, true, true);
        agentCapabilities(asked, false, true, true);
        context.getSharedPreferences("home_destinations", Context.MODE_PRIVATE).edit().putBoolean(first.uuid, true).commit();
        try (ActivityController<HomeShellTest.Home> controller =
                     Robolectric.buildActivity(HomeShellTest.Home.class, workOf(context, asked)).setup().visible()) {
            List<WorkSessionController> opened = new ArrayList<>();
            HomeDestinations pages = workPages(controller.get(), opened);
            WorkDestinationTest.showHostsOnHome(controller.get(), temporary.newFolder(), new ArrayList<>(), first, asked);
            checkWorkOf(controller.get(), asked);
            assertNull("Home still shows every PC's games", HomeHostFilter.chosen(context));
            assertEquals("no session of the other PC was made on the way", 1, opened.size());
            WorkSessionController session = pages.sessionController();
            session.start();
            assertTrue(session.isConnected());

            controller.recreate();
            HomeDestinations next = workPages(controller.get(), opened);
            WorkDestinationTest.showHostsOnHome(controller.get(), temporary.newFolder(), new ArrayList<>(), first, asked);
            checkWorkOf(controller.get(), asked);
            assertSame("the session goes on", session, next.sessionController());
        }
    }

    /** What a new Home hears first: every saved PC in turn, before any of them has answered. */
    private static void reportSaved(HomeShellTest.Home screen, ComputerDetails... pcs) {
        ComputerDetails[] saved = new ComputerDetails[pcs.length];
        for (int i = 0; i < pcs.length; i++) {
            saved[i] = new ComputerDetails(pcs[i]);
            saved[i].state = ComputerDetails.State.UNKNOWN;
            saved[i].pairState = null;
        }
        HostFeed feed = ReflectionHelpers.getField(screen, "feed");
        ReflectionHelpers.setField(feed, "binder", WorkDestinationTest.trackingBinder(new ArrayList<>(), saved));
        for (ComputerDetails pc : saved) feed.update(pc);
        assertTrue(feed.waiting());
    }

    @Test public void aNewHomeWaitsForThePcWorkWasAskedForAndKeepsItsSession() throws Exception {
        ComputerDetails first = nativeHost("tower", "Tower", true), asked = nativeHost("studio", "Studio", true);
        agentCapabilities(first, false, true, true);
        agentCapabilities(asked, false, true, true);
        context.getSharedPreferences("home_destinations", Context.MODE_PRIVATE).edit().putBoolean(first.uuid, true).commit();
        List<WorkSessionController> opened = new ArrayList<>();
        try (ActivityController<HomeShellTest.Home> controller =
                     Robolectric.buildActivity(HomeShellTest.Home.class, workOf(context, asked)).setup().visible()) {
            HomeDestinations pages = workPages(controller.get(), opened);
            reportSaved(controller.get(), first, asked);
            WorkDestinationTest.showHostsOnHome(controller.get(), temporary.newFolder(), new ArrayList<>(), first, asked);
            checkWorkOf(controller.get(), asked);
            WorkSessionController session = pages.sessionController();
            session.start();
            assertTrue(session.isConnected());

            controller.recreate();
            HomeDestinations next = workPages(controller.get(), opened);
            reportSaved(controller.get(), first, asked);
            assertTrue("it waits for its PC", session.isConnected());
            WorkDestinationTest.showHostsOnHome(controller.get(), temporary.newFolder(), new ArrayList<>(), first, asked);
            checkWorkOf(controller.get(), asked);
            assertSame(session, next.sessionController());
            assertTrue(session.isConnected());
            assertEquals("no session of the other PC was made on the way", 1, opened.size());
        }
    }

    /** Woken from its own page while Home was away, which still has it as off. */
    @Test public void workOpensOnAPcThatWasOffWhenHomeWasLastInFront() throws Exception {
        ComputerDetails first = nativeHost("tower", "Tower", true), asked = nativeHost("studio", "Studio", true);
        ComputerDetails off = new ComputerDetails(asked);
        off.state = ComputerDetails.State.OFFLINE;
        capabilities(first, true, true);
        capabilities(asked, true, true);
        try (ActivityController<HomeShellTest.Home> controller = home()) {
            HomeShellTest.Home screen = controller.get();
            HostFeed feed = WorkDestinationTest.showHostsOnHome(screen, temporary.newFolder(), new ArrayList<>(), first, off);
            controller.pause();
            ReflectionHelpers.setField(feed, "binder", WorkDestinationTest.trackingBinder(new ArrayList<>(), first, asked));
            controller.newIntent(workOf(context, asked));
            controller.resume();
            feed.update(first);
            WorkDestinationTest.showHostsOnHome(screen, temporary.newFolder(), new ArrayList<>(), first, asked);
            checkWorkOf(screen, asked);
        }
    }

    @Test public void aHomeThatShowedOnlyAnotherPcShowsTheOneWorkWasAskedFor() throws Exception {
        ComputerDetails first = nativeHost("tower", "Tower", true), asked = nativeHost("studio", "Studio", true);
        capabilities(first, true, true);
        capabilities(asked, true, true);
        HomeHostFilter.set(context, first.uuid);
        try (ActivityController<HomeShellTest.Home> controller =
                     Robolectric.buildActivity(HomeShellTest.Home.class, workOf(context, asked)).setup().visible()) {
            WorkDestinationTest.showHostsOnHome(controller.get(), temporary.newFolder(), new ArrayList<>(), first, asked);
            checkWorkOf(controller.get(), asked);
            assertEquals(asked.uuid, HomeHostFilter.chosen(context));
        }
    }

    /** Home was open on another PC's games. The PC asked for goes off right away and comes back later. */
    @Test public void anOpenHomeForgetsAnAskedPcThatGoesOffAlsoAfterShowingOnlyAnother() throws Exception {
        ComputerDetails first = nativeHost("tower", "Tower", true), asked = nativeHost("studio", "Studio", true);
        capabilities(first, true, true);
        capabilities(asked, true, true);
        HomeHostFilter.set(context, first.uuid);
        try (ActivityController<HomeShellTest.Home> controller = home()) {
            HomeShellTest.Home screen = controller.get();
            HostFeed feed = WorkDestinationTest.showHostsOnHome(screen, temporary.newFolder(), new ArrayList<>(), first, asked);
            controller.pause();
            controller.newIntent(workOf(context, asked));
            controller.resume();
            assertEquals(asked.uuid, HomeHostFilter.chosen(context));
            assertEquals("Home still knows whose Work it was asked for", asked.uuid,
                    ReflectionHelpers.getField(screen, "workPc"));
            ComputerDetails off = new ComputerDetails(asked);
            off.state = ComputerDetails.State.OFFLINE;
            feed.update(off);
            assertFalse(screen.findViewById(R.id.home_work_area).isShown());
            feed.update(asked);
            assertFalse(screen.findViewById(R.id.home_work_area).isShown());
        }
    }

    /** Off, it makes way for a PC that answers. Back again, it takes nobody away from what they do now. */
    @Test public void homeDoesNotJumpBackToAPcThatWasOff() throws Exception {
        ComputerDetails first = nativeHost("tower", "Tower", true), asked = nativeHost("studio", "Studio", true);
        capabilities(first, true, true);
        capabilities(asked, true, true);
        try (ActivityController<HomeShellTest.Home> controller =
                     Robolectric.buildActivity(HomeShellTest.Home.class, workOf(context, asked)).setup().visible()) {
            HomeShellTest.Home screen = controller.get();
            HostFeed feed = WorkDestinationTest.showHostsOnHome(screen, temporary.newFolder(), new ArrayList<>(), first, asked);
            checkWorkOf(screen, asked);
            ComputerDetails off = new ComputerDetails(asked);
            off.state = ComputerDetails.State.OFFLINE;
            feed.update(off);
            assertFalse(screen.findViewById(R.id.home_work_area).isShown());
            feed.update(asked);
            assertFalse(screen.findViewById(R.id.home_work_area).isShown());
            screen.findViewById(R.id.shell_work).performClick();
            assertEquals(first.name, WorkDestinationTest.destinationsOf(screen).workView().titleView().getText().toString());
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
            // The page takes the focus on what is laid out.
            TvScreensPreviewTest.leaveTouchMode(screen);
            TvScreensPreviewTest.settle(screen);
            View picker = screen.findViewById(R.id.home_pc);
            assertTrue(picker.requestFocus());
            assertTrue(screen.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_DOWN)));
            TvScreensPreviewTest.settle(screen);
            assertFalse("the page takes it from the frame", isInside(screen.findViewById(R.id.shell_top), screen.getWindow().getDecorView().findFocus()));
            View work = screen.findViewById(R.id.shell_work);
            assertTrue(work.requestFocus());
            work.performClick();
            check(screen, true, true);
            capabilities(pc, false, true);
            check(screen, false, false);
            assertTrue("focus stays in the bar, on the page that shows now", screen.findViewById(R.id.shell_home).hasFocus());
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
            screen.findViewById(R.id.shell_work).performClick();
            assertTrue(screen.findViewById(R.id.shell_work).isShown());
            assertTrue(screen.findViewById(R.id.home_work_area).isShown());
            assertFalse(screen.findViewById(R.id.home_content).isShown());
            assertTrue(screen.findViewById(R.id.shell_work).isSelected());
            assertFalse(screen.findViewById(R.id.shell_home).isSelected());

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
            screen.findViewById(R.id.shell_work).performClick();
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
            assertTrue(screen.findViewById(R.id.shell_work).isShown());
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

    @Test public void agentStatusRemainsVisibleWhenActionGrantsAreWithdrawn() throws Exception {
        ComputerDetails pc = nativeHost("agent-permissions", "Agent PC", true);
        for (boolean launch : new boolean[]{true, false}) {
            for (boolean control : new boolean[]{true, false}) {
                NativeApiFixtures.FakeTransport transport = new NativeApiFixtures.FakeTransport();
                transport.reply(pc.uuid, "capabilities", ok("{\"api_version\":1,"
                        + "\"host\":{\"name\":\"Agent PC\",\"version\":\"8.0.0\",\"unique_id\":\"" + pc.uuid + "\"},"
                        + "\"features\":[\"workstation.control.v1\",\"workstation_agent\"],"
                        + "\"permissions\":{\"list\":true,\"view\":true,\"launch\":" + launch
                        + ",\"host_control\":" + control + "}}"));
                new NativeApiClient(transport, HostEndpoint.of(pc, "unique", NativeApiFixtures.crypto())).capabilities();
                assertTrue("Read-only agent status remains eligible (launch=" + launch
                        + ", host_control=" + control + ")", HomeDestinations.agentOffered(pc));
                assertEquals("Agent action control requires both launch and host_control (launch="
                                + launch + ", host_control=" + control + ")",
                        launch && control, HomeDestinations.agentControlAllowed(pc));
            }
        }
    }

    @Test public void agentOfferedTracksWorkstationAgentCapabilityAndDisconnect() throws Exception {
        ComputerDetails pc = nativeHost("agent-pc", "Agent PC", true);
        NativeApiFixtures.FakeTransport withoutAgent = new NativeApiFixtures.FakeTransport();
        withoutAgent.reply(pc.uuid, "capabilities", ok("{\"api_version\":1,"
                + "\"host\":{\"name\":\"Agent PC\",\"version\":\"8.0.0\",\"unique_id\":\"" + pc.uuid + "\"},"
                + "\"features\":[\"library\",\"workstation.control.v1\"],"
                + "\"permissions\":{\"list\":true,\"view\":true,\"launch\":true,\"host_control\":true}}"));
        new NativeApiClient(withoutAgent, HostEndpoint.of(pc, "unique", NativeApiFixtures.crypto())).capabilities();
        assertFalse(HomeDestinations.agentOffered(pc));

        NativeApiFixtures.FakeTransport withAgent = new NativeApiFixtures.FakeTransport();
        withAgent.reply(pc.uuid, "capabilities", ok("{\"api_version\":1,"
                + "\"host\":{\"name\":\"Agent PC\",\"version\":\"8.0.0\",\"unique_id\":\"" + pc.uuid + "\"},"
                + "\"features\":[\"library\",\"workstation.control.v1\",\"workstation_agent\"],"
                + "\"permissions\":{\"list\":true,\"view\":true,\"launch\":true,\"host_control\":true}}"));
        new NativeApiClient(withAgent, HostEndpoint.of(pc, "unique", NativeApiFixtures.crypto())).capabilities();
        assertTrue(HomeDestinations.agentOffered(pc));

        KnownCapabilities.disconnected(pc.uuid);
        assertFalse(HomeDestinations.agentOffered(pc));
    }

    private static void agentCapabilities(ComputerDetails pc, boolean agentFeature,
                                          boolean launch, boolean hostControl) throws Exception {
        NativeApiFixtures.FakeTransport transport = new NativeApiFixtures.FakeTransport();
        transport.reply(pc.uuid, "capabilities", ok("{\"api_version\":1,"
                + "\"host\":{\"name\":\"" + pc.name + "\",\"version\":\"8.0.0\",\"unique_id\":\"" + pc.uuid + "\"},"
                + "\"features\":[\"library\",\"workstation.control.v1\""
                + (agentFeature ? ",\"workstation_agent\"" : "")
                + "],\"permissions\":{\"list\":true,\"view\":true,"
                + "\"launch\":" + launch + ",\"host_control\":" + hostControl + "}}"));
        new NativeApiClient(transport, HostEndpoint.of(pc, "unique", NativeApiFixtures.crypto())).capabilities();
    }

    @Test public void withdrawThenRegrantBeforeUiRefreshSkipsStaleQueuedApproveWhileFreshDispatches()
            throws Exception {
        ComputerDetails pc = nativeHost("agent-race-pc", "Agent Race PC", true);
        agentCapabilities(pc, true, true, true);

        final String statusActive = "{"
                + "\"revision\":7,\"generation\":2,\"phase\":\"active\",\"ready\":true,"
                + "\"caller\":{\"role\":\"control\",\"wan\":false,\"control\":true,\"terminal\":false,"
                + "\"clipboard_read\":false,\"clipboard_write\":false,\"files_read\":false,\"files_write\":false,"
                + "\"notifications\":true,\"approval_required\":false,\"peripherals\":[]},"
                + "\"displays\":1,\"apps\":1}";
        final String agentAwaiting = "{"
                + "\"available\":true,\"state\":\"awaiting_approval\",\"active\":false,\"paused\":false,"
                + "\"awaiting_approval\":true,\"killed\":false,\"pending_request_id\":\"req-1\","
                + "\"panic_hotkey\":\"Ctrl+Alt+Esc\",\"audit_tail\":[]}";
        final String agentActive = "{"
                + "\"available\":true,\"state\":\"active\",\"active\":true,\"paused\":false,"
                + "\"awaiting_approval\":false,\"killed\":false,\"panic_hotkey\":\"Ctrl+Alt+Esc\",\"audit_tail\":[]}";
        final String agentPaused = "{"
                + "\"available\":true,\"state\":\"paused\",\"active\":false,\"paused\":true,"
                + "\"awaiting_approval\":false,\"killed\":false,\"panic_hotkey\":\"Ctrl+Alt+Esc\",\"audit_tail\":[]}";

        final CountDownLatch[] pauseStarted = {new CountDownLatch(1)};
        final CountDownLatch[] allowPauseToFinish = {new CountDownLatch(1)};
        List<String> dispatchedActions = Collections.synchronizedList(new ArrayList<>());

        NativeApiTransport transport = (host, op, arg) -> {
            if ("workstation.status".equals(op)) return ok(statusActive);
            if ("workstation.agent".equals(op)) return ok(agentAwaiting);
            if ("workstation.agent.action".equals(op)) {
                String action = Json.parseObject(arg).getString("action");
                dispatchedActions.add(action);
                if ("pause".equals(action)) {
                    pauseStarted[0].countDown();
                    try {
                        assertTrue(allowPauseToFinish[0].await(5, TimeUnit.SECONDS));
                    } catch (InterruptedException e) {
                        Thread.currentThread().interrupt();
                        throw new AssertionError("Pause interrupted unexpectedly", e);
                    }
                    return ok(agentPaused);
                }
                return ok(agentActive);
            }
            throw new AssertionError("unexpected op " + op);
        };

        ExecutorService bgPoller = Executors.newSingleThreadExecutor();
        try (ActivityController<HomeShellTest.Home> activityController = home()) {
            HomeShellTest.Home screen = activityController.get();
            HomeDestinations pages = WorkDestinationTest.destinationsOf(screen);
            pages.setSessionFactory((act, target, host) -> new WorkSessionController(
                    new NativeApiClient(transport, HostEndpoint.of(target, "unique", NativeApiFixtures.crypto())),
                    WorkSessionBridge.UNBOUND, new byte[]{1, 2, 3}, host));
            show(screen, pc);
            screen.findViewById(R.id.shell_work).performClick();
            shadowOf(Looper.getMainLooper()).idle();

            WorkSessionController session = pages.sessionController();
            assertNotNull(session);
            assertTrue(session.canControlAgent());
            ExecutorService safetyWorker = ReflectionHelpers.getField(session, "agentSafetyWorker");
            AtomicLong localGen = ReflectionHelpers.getField(session, "agentAuthGeneration");
            long initialLocalGen = localGen.get();

            // Withdraw host_control, launch, and workstation_agent on a background thread and
            // immediately re-grant BEFORE the UI thread pumps either observer notification.
            boolean[][] cases = new boolean[][]{
                    // {agentFeature, launch, hostControl, pumpUiBeforeUnblockingPause}
                    {true, true, false, true},
                    {true, false, true, false},
                    {false, true, true, true},
            };
            for (boolean[] c : cases) {
                dispatchedActions.clear();
                pauseStarted[0] = new CountDownLatch(1);
                allowPauseToFinish[0] = new CountDownLatch(1);
                session.refreshAgentStatus();
                ExecutorService worker = ReflectionHelpers.getField(session, "worker");
                worker.submit(() -> { }).get(5, TimeUnit.SECONDS);
                shadowOf(Looper.getMainLooper()).idle();

                session.requestAgentPause();
                assertTrue("Pause must start executing on agentSafetyWorker",
                        pauseStarted[0].await(5, TimeUnit.SECONDS));
                session.requestAgentApprove();

                bgPoller.submit(() -> {
                    agentCapabilities(pc, c[0], c[1], c[2]);
                    agentCapabilities(pc, true, true, true);
                    return null;
                }).get(5, TimeUnit.SECONDS);

                if (c[3]) {
                    // Pumping both queued UI notifications sees only the re-granted listing and
                    // never increments WorkSessionController's local agentAuthGeneration.
                    shadowOf(Looper.getMainLooper()).idle();
                    assertEquals("UI thread saw only re-granted snapshot", initialLocalGen, localGen.get());
                }

                allowPauseToFinish[0].countDown();
                safetyWorker.submit(() -> { }).get(5, TimeUnit.SECONDS);
                shadowOf(Looper.getMainLooper()).idle();

                assertEquals("Pre-withdrawal Approve must NOT dispatch even after immediate re-grant",
                        List.of("pause"), dispatchedActions);

                // A fresh Approve queued AFTER the re-grant DOES dispatch once awaiting status is current.
                session.refreshAgentStatus();
                worker.submit(() -> { }).get(5, TimeUnit.SECONDS);
                shadowOf(Looper.getMainLooper()).idle();
                session.requestAgentApprove();
                safetyWorker.submit(() -> { }).get(5, TimeUnit.SECONDS);
                shadowOf(Looper.getMainLooper()).idle();
                assertEquals("Fresh Approve queued after re-grant must dispatch",
                        List.of("pause", "approve"), dispatchedActions);
            }
        } finally {
            allowPauseToFinish[0].countDown();
            bgPoller.shutdownNow();
        }
    }

    private static final NativeApiTransport WORKSTATION = workstation("", "");
    private static final NativeApiTransport WORKSTATION_WITH_MICROPHONE =
            workstation("\"microphone\"", "\"capabilities\":{\"microphone\":true},");

    private static NativeApiTransport workstation(String peripherals, String more) {
        return (host, op, arg) -> {
            if ("workstation.status".equals(op)) {
                return ok("{\"revision\":7,\"generation\":2,\"phase\":\"active\",\"ready\":true,"
                        + "\"caller\":{\"role\":\"control\",\"wan\":false,\"control\":true,\"terminal\":false,"
                        + "\"clipboard_read\":false,\"clipboard_write\":false,\"files_read\":false,\"files_write\":false,"
                        + "\"notifications\":true,\"approval_required\":false,\"peripherals\":[" + peripherals + "]},"
                        + more + "\"displays\":1,\"apps\":1}");
            }
            if ("workstation.session".equals(op)) {
                return ok("{\"result\":\"ticket\",\"request_id\":1,\"ticket\":{"
                        + "\"attachment_token\":\"opaque-attachment\",\"generation\":2,\"role\":\"control\","
                        + "\"scope\":\"e3f9c2a1b6d548e0\",\"work_alpn\":\"rubylight-work/1\",\"work_port\":47991}}");
            }
            throw new AssertionError("unexpected op " + op);
        };
    }

    private static HomeDestinations workPages(HomeShellTest.Home screen, List<WorkSessionController> opened) {
        return workPages(screen, opened, WORKSTATION);
    }

    /** The Work pages of this screen; each session they open is added to {@code opened}. */
    private static HomeDestinations workPages(HomeShellTest.Home screen, List<WorkSessionController> opened,
                                              NativeApiTransport workstation) {
        return workPages(screen, opened, workstation, WorkspaceBindings.sessionBridge());
    }

    private static HomeDestinations workPages(HomeShellTest.Home screen, List<WorkSessionController> opened,
                                              NativeApiTransport workstation, WorkSessionBridge bridge) {
        HomeDestinations pages = WorkDestinationTest.destinationsOf(screen);
        pages.setSessionFactory((act, target, host) -> {
            opened.add(new WorkSessionController(
                    new NativeApiClient(workstation, HostEndpoint.of(target, "unique", NativeApiFixtures.crypto())),
                    bridge, new byte[]{1, 2, 3}, host, Runnable::run, Runnable::run));
            return opened.get(opened.size() - 1);
        });
        return pages;
    }

    private WorkSessionController attachedSession(HomeShellTest.Home screen, ComputerDetails pc,
                                                  List<WorkSessionController> opened) throws Exception {
        return attachedSession(screen, pc, workPages(screen, opened));
    }

    private WorkSessionController attachedSession(HomeShellTest.Home screen, ComputerDetails pc,
                                                  HomeDestinations pages) throws Exception {
        show(screen, pc);
        screen.findViewById(R.id.shell_work).performClick();
        WorkSessionController session = pages.sessionController();
        assertNotNull(session);
        session.start();
        assertTrue(session.isConnected());
        return session;
    }

    /** Android asks in a screen of its own, which pauses Home until the answer. */
    @Test public void askingForTheMicrophoneKeepsTheWorkstationSession() throws Exception {
        String[] asked = {Manifest.permission.RECORD_AUDIO};
        ComputerDetails pc = nativeHost("work-pc", "Work PC", true);
        agentCapabilities(pc, false, true, true);
        for (boolean allowed : new boolean[] {true, false}) {
            shadowOf((Application) context).denyPermissions(asked);
            try (ActivityController<HomeShellTest.Home> controller = home()) {
                HomeDestinations pages = workPages(controller.get(), new ArrayList<>(), WORKSTATION_WITH_MICROPHONE);
                WorkSessionController session = attachedSession(controller.get(), pc, pages);
                HostFeed feed = ReflectionHelpers.getField(controller.get(), "feed");
                ReflectionHelpers.setField(feed, "binder", binder(renamed, removed, pc));
                session.state().setPeripheralClassEnabled("microphone", false);
                WorkSubViews controls = pages.workView().workSubViews();
                controls.selectTab(WorkSubViews.TAB_DEVICES);
                controls.peripheralSwitch("microphone").performClick();
                controller.pause();
                assertTrue("the session waits for the answer", session.isConnected());
                assertTrue(session.isPaused());

                if (allowed) shadowOf((Application) context).grantPermissions(asked);
                controller.get().onRequestPermissionsResult(WorkSubViews.REQUEST_MICROPHONE_PERMISSION, asked,
                        new int[] {allowed ? PackageManager.PERMISSION_GRANTED : PackageManager.PERMISSION_DENIED});
                controller.resume();
                assertSame(session, pages.sessionController());
                assertFalse(session.isPaused());
                assertEquals(allowed, session.state().isPeripheralClassEnabled("microphone"));

                controller.pause();
                assertFalse("leaving Home still ends it", session.isConnected());
                controller.resume();
            }
        }
    }

    /** The phone unfolds under Android's question: the new screen is in front for a moment, then waits under it too. */
    @Test public void aHomeRecreatedUnderTheMicrophoneQuestionKeepsTheWorkstationSession() throws Exception {
        String[] asked = {Manifest.permission.RECORD_AUDIO};
        shadowOf((Application) context).denyPermissions(asked);
        ComputerDetails pc = nativeHost("work-pc", "Work PC", true);
        agentCapabilities(pc, false, true, true);
        List<WorkSessionController> opened = new ArrayList<>();
        try (ActivityController<HomeShellTest.Home> controller = home()) {
            HomeDestinations pages = workPages(controller.get(), opened, WORKSTATION_WITH_MICROPHONE);
            WorkSessionController session = attachedSession(controller.get(), pc, pages);
            session.state().setPeripheralClassEnabled("microphone", false);
            WorkSubViews controls = pages.workView().workSubViews();
            controls.selectTab(WorkSubViews.TAB_DEVICES);
            controls.peripheralSwitch("microphone").performClick();
            controller.pause();
            controller.recreate();
            controller.pause();
            assertTrue("the session waits for the answer", session.isConnected());

            controller.get().onRequestPermissionsResult(WorkSubViews.REQUEST_MICROPHONE_PERMISSION, asked,
                    new int[] {PackageManager.PERMISSION_DENIED});
            controller.resume();
            pages = workPages(controller.get(), opened, WORKSTATION_WITH_MICROPHONE);
            show(controller.get(), pc);
            assertSame(session, pages.sessionController());
            assertFalse(session.isPaused());

            controller.pause();
            assertFalse("leaving Home still ends it", session.isConnected());
            controller.resume();
        }
    }

    /** Dark mode, another font or language and a phone that unfolds recreate Home. */
    @Test public void aWorkstationSessionGoesOnOverARecreatedHome() throws Exception {
        ComputerDetails pc = nativeHost("work-pc", "Work PC", true);
        agentCapabilities(pc, false, true, true);
        List<WorkSessionController> opened = new ArrayList<>();
        try (ActivityController<HomeShellTest.Home> controller = home()) {
            WorkSessionController session = attachedSession(controller.get(), pc, opened);
            controller.recreate();
            assertTrue("it waits for the new screen", session.isConnected());
            assertTrue("and shows, plays and records nothing meanwhile", session.isPaused());

            HomeDestinations pages = workPages(controller.get(), opened);
            show(controller.get(), pc);
            assertSame(session, pages.sessionController());
            assertEquals("no second one was opened", 1, opened.size());
            assertTrue(session.isConnected());
            assertFalse(session.isPaused());
            assertSame(session.state(), pages.workView().hostState());

            controller.pause();
            assertFalse("leaving Home still ends it", session.isConnected());
            controller.resume();
        }
    }

    /** Wi-Fi drops: Home counts the PC as offline and names no PC, until it is there again. */
    @Test public void aWorkstationSessionStaysWhileItsPcDoesNotAnswer() throws Exception {
        for (String end : new String[] {"the PC is back", "Games", "no longer offered", "unpaired"}) {
            ComputerDetails pc = nativeHost("work-pc", "Work PC", true);
            agentCapabilities(pc, false, true, true);
            List<WorkSessionController> opened = new ArrayList<>();
            try (ActivityController<HomeShellTest.Home> controller = home()) {
                HomeShellTest.Home screen = controller.get();
                HomeDestinations pages = workPages(screen, opened);
                WorkSessionController session = attachedSession(screen, pc, pages);
                pc.state = ComputerDetails.State.OFFLINE;
                HostFeed feed = show(screen, pc);
                NativeApiFixtures.FakeTransport away = new NativeApiFixtures.FakeTransport();
                away.unreachable(pc.uuid);
                try {
                    new NativeApiClient(away, HostEndpoint.of(pc, "unique", NativeApiFixtures.crypto())).capabilities();
                    org.junit.Assert.fail("expected the offline capability read to fail");
                } catch (NativeApiException expected) {
                    assertNull(KnownCapabilities.current(pc.uuid));
                }
                assertSame(end, session, pages.sessionController());
                assertTrue(end, session.isConnected());
                assertTrue(screen.findViewById(R.id.home_work_area).isShown());
                boolean back = end.equals("the PC is back");
                if (end.equals("Games")) {
                    screen.findViewById(R.id.shell_home).performClick();
                } else if (end.equals("unpaired")) {
                    KnownCapabilities.forget(pc.uuid);
                    feed.update(pc);
                } else {
                    pc.state = ComputerDetails.State.ONLINE;
                    show(screen, pc);
                    assertSame("its features are still to come", session, pages.sessionController());
                    if (back) agentCapabilities(pc, false, true, true);
                    else capabilities(pc, false, true);
                }
                assertEquals(end, back ? session : null, pages.sessionController());
                assertEquals(end, back, session.isConnected());
                assertEquals(1, opened.size());
            }
        }
    }

    /** The connection itself is lost too, and with two PCs Home names the other one by itself. */
    @Test public void workOffersToResumeUntilAnotherPcOrGamesIsChosen() throws Exception {
        for (String end : new String[] {"another PC", "Games", "the offer is over"}) {
            ComputerDetails pc = nativeHost("work-pc", "Work PC", true);
            ComputerDetails other = nativeHost("other-pc", "Other PC", true);
            agentCapabilities(pc, false, true, true);
            agentCapabilities(other, false, true, true);
            WorkSessionBridge bridge = WorkspaceBindings.resumableBridge();
            try (ActivityController<HomeShellTest.Home> controller = home()) {
                HomeShellTest.Home screen = controller.get();
                HomeDestinations pages = workPages(screen, new ArrayList<>(), WORKSTATION, bridge);
                WorkSessionController session = attachedSession(screen, pc, pages);
                WorkspaceBindings.dropConnection(session, bridge);
                assertFalse(session.state().hasAttachment());
                assertTrue(session.state().hasRetainedResumeState());
                pc.state = ComputerDetails.State.OFFLINE;
                show(screen, other, pc);
                assertSame(end, session, pages.sessionController());
                assertTrue(end, session.state().hasRetainedResumeState());
                assertEquals(pc.name, pages.workView().titleView().getText().toString());
                android.widget.TextView named = screen.findViewById(R.id.home_pc_name);
                assertEquals("the selector names the same PC", pc.name, named.getText().toString());
                pages.workView().pcsButton().performClick();
                HostCapsule capsule = ReflectionHelpers.getField(screen, "capsule");
                HostSheet choice = ReflectionHelpers.getField(capsule, "sheet");
                assertTrue("another PC can be chosen meanwhile", choice != null && choice.isOpen());
                choice.close();
                assertFalse("other pages show no Work of a PC that is offline", ShellPc.offersWork());
                pc.state = ComputerDetails.State.ONLINE;
                show(screen, other, pc);
                assertSame("back, and Home still names the other PC", session, pages.sessionController());
                assertTrue(ShellPc.offersWork());
                pc.state = ComputerDetails.State.OFFLINE;
                show(screen, other, pc);
                if (end.equals("Games")) {
                    pages.resume(true, false, null);
                    assertFalse(screen.findViewById(R.id.home_work_area).isShown());
                } else if (end.equals("the offer is over")) {
                    // The other PC remembers Work too, so the page stays and only its PC changes.
                    context.getSharedPreferences("home_destinations", 0).edit().putBoolean(other.uuid, true).apply();
                    session.state().discardRetainedResumeState();
                    pages.refresh();
                    assertEquals(other.name, pages.workView().titleView().getText().toString());
                } else {
                    HomeHostFilter.set(screen, other.uuid);
                    show(screen, other, pc);
                }
                assertFalse(end, session.state().hasRetainedResumeState());
                assertTrue(end, session != pages.sessionController());
                assertEquals(end, other.name, named.getText().toString());
            } finally {
                HomeHostFilter.set(context, null);
            }
        }
    }

    @Test public void aKeptWorkstationSessionEndsWhenNoScreenComesForIt() throws Exception {
        ComputerDetails pc = nativeHost("work-pc", "Work PC", true);
        ComputerDetails other = nativeHost("other-pc", "Other PC", true);
        agentCapabilities(pc, false, true, true);
        agentCapabilities(other, false, true, true);
        context.getSharedPreferences("home_destinations", Context.MODE_PRIVATE).edit()
                .putBoolean(other.uuid, true).commit();
        for (String end : new String[] {"the PC stays away", "another PC's Work", "Home left"}) {
            List<WorkSessionController> opened = new ArrayList<>();
            try (ActivityController<HomeShellTest.Home> controller = home()) {
                WorkSessionController session = attachedSession(controller.get(), pc, opened);
                controller.recreate();
                assertTrue(end, session.isConnected());
                if (end.equals("the PC stays away")) {
                    shadowOf(Looper.getMainLooper()).idleFor(KeptWorkSession.WAIT_MS + 1, TimeUnit.MILLISECONDS);
                } else if (end.equals("another PC's Work")) {
                    HomeDestinations pages = workPages(controller.get(), opened);
                    show(controller.get(), other);
                    assertSame(opened.get(1), pages.sessionController());
                } else {
                    controller.pause();
                }
                assertFalse(end, session.isConnected());
                if (end.equals("Home left")) controller.resume();
            }
        }
    }

    @Test public void acceptedEmergencyTakeoverCompletesAcrossOrdinaryHomeDestinationsTeardown()
            throws Exception {
        ComputerDetails pc = nativeHost("agent-takeover-pc", "Agent Takeover PC", true);
        agentCapabilities(pc, true, true, true);

        final String statusActive = "{"
                + "\"revision\":7,\"generation\":2,\"phase\":\"active\",\"ready\":true,"
                + "\"caller\":{\"role\":\"control\",\"wan\":false,\"control\":true,\"terminal\":false,"
                + "\"clipboard_read\":false,\"clipboard_write\":false,\"files_read\":false,\"files_write\":false,"
                + "\"notifications\":true,\"approval_required\":false,\"peripherals\":[]},"
                + "\"displays\":1,\"apps\":1}";
        final String agentActive = "{"
                + "\"available\":true,\"state\":\"active\",\"active\":true,\"paused\":false,"
                + "\"awaiting_approval\":false,\"killed\":false,\"panic_hotkey\":\"Ctrl+Alt+Esc\",\"audit_tail\":[]}";
        final String agentKilled = "{"
                + "\"available\":true,\"state\":\"killed\",\"active\":false,\"paused\":false,"
                + "\"awaiting_approval\":false,\"killed\":true,\"panic_hotkey\":\"Ctrl+Alt+Esc\",\"audit_tail\":[]}";

        CountDownLatch takeoverStarted = new CountDownLatch(1);
        CountDownLatch allowTakeoverToFinish = new CountDownLatch(1);
        CountDownLatch takeoverCompleted = new CountDownLatch(1);
        List<String> dispatchedActions = Collections.synchronizedList(new ArrayList<>());

        NativeApiTransport transport = (host, op, arg) -> {
            if ("workstation.status".equals(op)) return ok(statusActive);
            if ("workstation.agent".equals(op)) return ok(agentActive);
            if ("workstation.agent.action".equals(op)) {
                String action = Json.parseObject(arg).getString("action");
                dispatchedActions.add(action);
                takeoverStarted.countDown();
                try {
                    assertTrue(allowTakeoverToFinish.await(5, TimeUnit.SECONDS));
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                    throw new AssertionError("Emergency takeover must not be interrupted by teardown", e);
                }
                takeoverCompleted.countDown();
                return ok(agentKilled);
            }
            throw new AssertionError("unexpected op " + op);
        };

        try (ActivityController<HomeShellTest.Home> activityController = home()) {
            HomeShellTest.Home screen = activityController.get();
            HomeDestinations pages = WorkDestinationTest.destinationsOf(screen);
            pages.setSessionFactory((act, target, host) -> new WorkSessionController(
                    new NativeApiClient(transport, HostEndpoint.of(target, "unique", NativeApiFixtures.crypto())),
                    WorkSessionBridge.UNBOUND, new byte[]{1, 2, 3}, host));
            show(screen, pc);
            screen.findViewById(R.id.shell_work).performClick();
            shadowOf(Looper.getMainLooper()).idle();

            WorkSessionController session = pages.sessionController();
            assertNotNull(session);
            ExecutorService takeoverWorker = ReflectionHelpers.getField(session, "agentTakeoverWorker");

            session.requestAgentTakeOver();
            assertTrue("Takeover must start on dedicated takeover lane",
                    takeoverStarted.await(5, TimeUnit.SECONDS));

            // Ordinary controller teardown (switching back to Games) while permissions are still granted.
            screen.findViewById(R.id.shell_home).performClick();
            shadowOf(Looper.getMainLooper()).idle();
            assertNull("Switching to Games must release the active session controller",
                    pages.sessionController());

            allowTakeoverToFinish.countDown();
            assertTrue("Accepted emergency TAKEOVER must complete across ordinary teardown",
                    takeoverCompleted.await(5, TimeUnit.SECONDS));
            assertEquals(List.of("takeover"), dispatchedActions);
            assertTrue(takeoverWorker.awaitTermination(5, TimeUnit.SECONDS));
        } finally {
            allowTakeoverToFinish.countDown();
        }
    }

    /** Most starts never open Work, and a slow device felt the building of its page in every one. */
    @Test public void worksPageIsBuiltWhenItIsOpened() throws Exception {
        ComputerDetails pc = nativeHost("tower", "Tower", true);
        try (ActivityController<HomeShellTest.Home> controller = home()) {
            HomeShellTest.Home screen = controller.get();
            show(screen, pc);
            capabilities(pc, true, true);
            check(screen, true, false);
            HomeDestinations pages = ReflectionHelpers.getField(screen, "destinations");
            assertNull(ReflectionHelpers.getField(pages, "workPage"));

            screen.findViewById(R.id.shell_work).performClick();
            check(screen, true, true);
            assertEquals("Tower", pages.workView().titleView().getText().toString());
            screen.findViewById(R.id.shell_home).performClick();
            check(screen, true, false);
        }
    }
}
