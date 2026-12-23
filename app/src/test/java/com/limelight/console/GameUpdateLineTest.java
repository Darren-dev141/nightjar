package com.limelight.console;

import static com.limelight.nativeapi.NativeApiFixtures.library;
import static com.limelight.nativeapi.NativeApiFixtures.nativeHost;
import static com.limelight.nativeapi.NativeApiFixtures.ok;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;
import android.content.Intent;
import android.os.Build;
import android.preference.PreferenceManager;
import android.view.View;
import android.widget.TextView;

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
import org.robolectric.util.ReflectionHelpers;

import java.util.Collections;
import java.util.HashSet;

/** What a game's card and page say about the update its store still has to finish, and who is offered Update now. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 28, application = Application.class, shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class GameUpdateLineTest {
    private static final String UPDATING = "{\"state\":\"updating\",\"bytes_total\":1000,\"bytes_done\":400}";
    private static final String WAITING = "{\"state\":\"waiting\"}";

    @Rule public TemporaryFolder temporary = new TemporaryFolder();

    private Context context;
    private ConsoleRig rig;

    @Before
    public void setUp() throws Exception {
        context = RuntimeEnvironment.getApplication();
        PreferenceManager.getDefaultSharedPreferences(context).edit().clear().commit();
        GlPreferences gl = GlPreferences.readPreferences(context);
        gl.savedFingerprint = Build.FINGERPRINT;
        gl.glRenderer = "Test renderer";
        gl.writePreferences();
        rig = new ConsoleRig(temporary.newFolder());
    }

    @After
    public void tearDown() {
        rig.close();
        PreferenceManager.getDefaultSharedPreferences(context).edit().clear().commit();
    }

    private ConsoleSnapshot portal(String update, boolean running, boolean takesRequest, boolean online) throws Exception {
        // A repository keeps what a PC can do for a while: each case starts with a fresh one.
        rig.close();
        rig = new ConsoleRig(temporary.newFolder());
        rig.transport.reply("tower", "capabilities", ok("{\"api_version\":1,\"features\":[\"library\""
                + (takesRequest ? ",\"library.updates\"" : "") + "],"
                + "\"permissions\":{\"list\":true,\"view\":true,\"launch\":true}}"));
        rig.transport.reply("tower", "library", ok(library("t1",
                "{\"install_id\":\"t-portal\",\"app_id\":11,\"title\":\"Portal\",\"installed\":true,\"running\":" + running
                        + ",\"store\":{\"source\":\"steam\",\"id\":\"400\",\"name\":\"Steam\"}"
                        + (update == null ? "" : ",\"update\":" + update) + "}")));
        rig.transport.reply("tower", "session", ok(NativeApiFixtures.IDLE));
        return rig.repository.refresh(Collections.singletonList(nativeHost("tower", "Tower", online)));
    }

    private static GameDetailModel page(ConsoleSnapshot snapshot, boolean online) {
        return GameDetailModel.of(snapshot, "tower", 11, "Portal", "Tower", online, true, true);
    }

    private HomeModel.GameCard card(ConsoleSnapshot snapshot) {
        return HomeModel.of(snapshot, new HashSet<>(Collections.singletonList("tower"))).allGames.get(0);
    }

    @Test
    public void aCardSaysWhatItsStoreStillHasToDo() throws Exception {
        assertEquals("Updating, 40%", ShelfAdapter.CardHolder.availabilityOf(context,
                card(portal(UPDATING, false, true, true))).toString());
        assertEquals("Update waiting", ShelfAdapter.CardHolder.availabilityOf(context,
                card(portal(WAITING, false, true, true))).toString());
        assertEquals("Update paused, 40%", ShelfAdapter.CardHolder.availabilityOf(context,
                card(portal(UPDATING.replace("updating", "paused"), false, true, true))).toString());
        assertNull(ShelfAdapter.CardHolder.availabilityOf(context, card(portal(null, false, true, true))));
    }

    @Test
    public void updateNowIsOfferedForAnIdleGameOnAPcThatTakesIt() throws Exception {
        GameDetailModel waiting = page(portal(WAITING, false, true, true), true);
        assertTrue(waiting.offersUpdate());
        assertTrue("Play stays as it is", waiting.canStart());
        assertFalse("the store is at it", page(portal(UPDATING, false, true, true), true).offersUpdate());
        assertFalse("an older PC", page(portal(WAITING, false, false, true), true).offersUpdate());
        GameDetailModel running = page(portal(WAITING, true, true, true), true);
        assertNull(running.update());
        assertFalse(running.offersUpdate());
        assertNull("a saved list is old news", page(portal(WAITING, false, true, false), false).update());
    }

    @Test
    public void thePageShowsTheLineAndTheButton() throws Exception {
        Intent intent = new Intent(context, GameDetailShellTest.Detail.class)
                .putExtra(GameDetailActivity.EXTRA_HOST_UUID, "tower")
                .putExtra(GameDetailActivity.EXTRA_APP_ID, 11)
                .putExtra(GameDetailActivity.EXTRA_TITLE, "Portal")
                .putExtra(GameDetailActivity.EXTRA_HOST_NAME, "Tower");
        ActivityController<GameDetailShellTest.Detail> controller =
                Robolectric.buildActivity(GameDetailShellTest.Detail.class, intent).setup().visible();
        try {
            GameDetailShellTest.Detail page = controller.get();
            ReflectionHelpers.setField(page, "covers", new CoverLoaders(page, "test-device", 200));
            View update = page.findViewById(R.id.detail_update);
            assertEquals("nothing is known yet", View.GONE, update.getVisibility());
            ComputerDetails tower = nativeHost("tower", "Tower", true);
            page.render(page(portal(WAITING, false, true, true), true), tower);
            TextView note = page.findViewById(R.id.hero_line);
            assertEquals(View.VISIBLE, note.getVisibility());
            assertEquals("Update waiting", note.getText().toString());
            assertEquals(View.VISIBLE, update.getVisibility());
            assertTrue(page.findViewById(R.id.hero_play).isEnabled());

            tower.permission = ComputerDetails.PERMISSION_VIEW;
            page.render(page(portal(WAITING, false, true, true), true), tower);
            assertEquals("a device that may not start games", View.GONE, update.getVisibility());

            tower.permission = -1;
            page.render(page(portal(UPDATING, false, true, true), true), tower);
            assertEquals("Updating, 40%", note.getText().toString());
            assertEquals(View.GONE, update.getVisibility());

            page.render(page(portal(null, false, true, true), true), tower);
            assertFalse("nothing to wait for: " + note.getText(),
                    note.isShown() && note.getText().toString().contains("Updat"));
        } finally {
            controller.pause().stop().destroy();
        }
    }
}
