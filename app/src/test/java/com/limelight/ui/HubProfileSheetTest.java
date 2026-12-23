/**
 * What a PC has set itself: {@link HubProfileSheet} lists it for all games and for each game by name, says what goes before what, and
 * promises no synced profiles, which no Nightjar sends.
 */
package com.limelight.ui;

import android.app.Activity;
import android.app.Application;
import android.view.View;
import android.view.ViewGroup;
import android.widget.TextView;

import com.google.android.material.button.MaterialButton;
import com.limelight.R;
import com.limelight.nativeapi.HubSyncController;
import com.limelight.nativeapi.NativeApiException;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.TestHosts;
import com.limelight.nvstream.jni.Json;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowDialog;
import org.robolectric.shadows.ShadowLooper;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

import static org.junit.Assert.*;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class HubProfileSheetTest {
    private static final String HOST_UUID = "hub-sheet-test-host";
    private static final String GAMES = "<?xml version=\"1.0\" encoding=\"utf-8\"?><root status_code=\"200\">"
            + "<App><IsHdrSupported>1</IsHdrSupported><AppTitle>Racing Game</AppTitle><ID>1042</ID></App>"
            + "<App><IsHdrSupported>1</IsHdrSupported><AppTitle>Adventure</AppTitle><ID>1043</ID></App></root>";

    @Before
    public void setUp() {
        HubSyncController.forget(RuntimeEnvironment.getApplication(), HOST_UUID);
    }

    @After
    public void tearDown() {
        HubSyncController.forget(RuntimeEnvironment.getApplication(), HOST_UUID);
    }

    /** A PC that answers every sync with {@code snapshot}, or refuses it. */
    public static void sync(String hostUuid, Json.Obj snapshot) {
        HubSyncController.syncOnce(RuntimeEnvironment.getApplication(), hostUuid, new HubSyncController.HubBackend() {
            @Override public Json.Obj fetchSnapshot(String ifNoneMatch, boolean allDevices) throws NativeApiException {
                if (snapshot == null) throw new NativeApiException(NativeApiException.Kind.API, "List apps", 403, "permission_required", null, 0L);
                return Json.obj().put("status", "ok").put("snapshot", snapshot);
            }
            @Override public Json.Obj putProfile(String id, String ifMatch, Json.Obj write) { return Json.obj(); }
            @Override public Json.Obj deleteProfile(String id, String ifMatch) { return Json.obj(); }
            @Override public Json.Obj fetchCoverToFile(int appId, String ifNoneMatch, java.io.File destFile) { return Json.obj(); }
            @Override public Json.Obj mergeThreeWay(Json.Obj base, Json.Obj local, Json.Obj remote) { return Json.obj(); }
            @Override public Json.Arr coversToFetch(Json.Arr remoteCovers, Json.Obj localEtags) { return Json.arr(); }
        }, Collections.emptyMap());
    }

    /** What the PC says it has set, as its {@code host_overrides_summary} has it: an id of 0 stands for every game on this device. */
    public static Json.Obj overrides(Object... idsAndSettings) {
        Json.Arr summary = Json.arr();
        for (int i = 0; i < idsAndSettings.length; i += 2) {
            Json.Arr keys = Json.arr();
            for (String key : ((String) idsAndSettings[i + 1]).split(" ")) keys.add(key);
            summary.add(Json.obj().put("app_id", (int) idsAndSettings[i]).put("source", "app").put("locked_keys", keys));
        }
        return Json.obj().put("snapshot_revision", 7L).put("host_overrides_summary", summary);
    }

    private static ComputerDetails pc() {
        ComputerDetails pc = new ComputerDetails();
        pc.uuid = HOST_UUID;
        pc.name = "Living Room PC";
        pc.caps = TestHosts.rubylight();
        pc.rawAppList = GAMES;
        return pc;
    }

    @Test
    public void listsWhatThePcHasSetForAllGamesAndForEachGame() {
        try (var controller = Robolectric.buildActivity(ToolbarIconTintTest.Screen.class).setup().visible()) {
            Activity activity = controller.get();
            // A game's settings for this device and for every device are two entries. A game the list doesn't have keeps its number.
            sync(HOST_UUID, overrides(1042, "hdr max_bitrate", 1042, "codec", 77, "gamepad", 1043, "hevc_mode", 0, "stream_preset"));
            assertTrue(HubProfileSheet.hasContent(activity, HOST_UUID));

            ActionSheet sheet = HubProfileSheet.buildSheet(activity, pc());
            sheet.show();
            ShadowLooper.idleMainLooper();
            assertEquals(activity.getString(R.string.hub_sync_sheet_title), sheet.heading().toString());
            assertEquals("Living Room PC", sheet.subtitle().getText().toString());
            List<String> rows = new ArrayList<>();
            List<MaterialButton> buttons = buttons(sheet.getWindow().getDecorView());
            for (MaterialButton button : buttons) rows.add(button.getText().toString());
            assertEquals(List.of(activity.getString(R.string.console_all_games_title) + "\nstream_preset", "Adventure\nhevc_mode",
                    activity.getString(R.string.host_details_running_app, 77) + "\ngamepad", "Racing Game\nhdr, max_bitrate, codec"), rows);

            buttons.get(3).performClick();
            ShadowLooper.idleMainLooper();
            TextView message = ShadowDialog.getLatestDialog().findViewById(android.R.id.message);
            assertEquals(activity.getString(R.string.hub_override_explain, "hdr, max_bitrate, codec"), message.getText().toString());
            sheet.dismiss();
        }
    }

    /** No Nightjar sends a profile. One a PC holds all the same is no reason for the sheet, and is not offered in it. */
    @Test
    public void aPcThatHasSetNothingHasNothingToOpen() {
        try (var controller = Robolectric.buildActivity(ToolbarIconTintTest.Screen.class).setup().visible()) {
            Activity activity = controller.get();
            assertFalse("never synced", HubProfileSheet.hasContent(activity, HOST_UUID));
            Json.Obj profile = Json.obj().put("id", "p1").put("name", "Couch 4K").put("stream", Json.obj().put("width", 3840).put("height", 2160));
            sync(HOST_UUID, overrides().put("profiles", Json.arr().add(profile)));
            assertFalse(HubProfileSheet.hasContent(activity, HOST_UUID));
            sync(HOST_UUID, overrides(0, "max_bitrate").put("profiles", Json.arr().add(profile)));
            assertTrue(HubProfileSheet.hasContent(activity, HOST_UUID));
            ActionSheet sheet = HubProfileSheet.buildSheet(activity, pc());
            sheet.show();
            assertFalse(containsText(sheet.getWindow().getDecorView(), "Couch 4K"));
            sheet.dismiss();
        }
    }

    /** A PC that stops this device from reading its list is not one that waits for this device's changes. */
    @Test
    public void aRefusedSyncSpeaksOfNoChangesToSave() {
        try (var controller = Robolectric.buildActivity(ToolbarIconTintTest.Screen.class).setup().visible()) {
            Activity activity = controller.get();
            sync(HOST_UUID, overrides(0, "max_bitrate"));
            sync(HOST_UUID, null);
            assertEquals(HubSyncController.SyncStatus.PERMISSION_DENIED, HubSyncController.stateFor(activity, HOST_UUID).status);
            ActionSheet sheet = HubProfileSheet.buildSheet(activity, pc());
            sheet.show();
            assertFalse(containsText(sheet.getWindow().getDecorView(), activity.getString(R.string.hub_sync_permission_denied)));
            assertTrue("what was read before stays", containsText(sheet.getWindow().getDecorView(), "max_bitrate"));
            sheet.dismiss();

            HubSyncController.queueProfilePut(activity, HOST_UUID, "couch", 0L, null, Json.obj().put("name", "Couch"), null);
            sync(HOST_UUID, null);
            sheet = HubProfileSheet.buildSheet(activity, pc());
            sheet.show();
            assertTrue(containsText(sheet.getWindow().getDecorView(), activity.getString(R.string.hub_sync_permission_denied)));
            sheet.dismiss();
        }
    }

    private static List<MaterialButton> buttons(View view) {
        List<MaterialButton> out = new ArrayList<>();
        if (view instanceof MaterialButton) {
            out.add((MaterialButton) view);
        } else if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) out.addAll(buttons(group.getChildAt(i)));
        }
        return out;
    }

    private static boolean containsText(View view, String needle) {
        if (view instanceof TextView && ((TextView) view).getText().toString().contains(needle)) return true;
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) {
                if (containsText(group.getChildAt(i), needle)) return true;
            }
        }
        return false;
    }
}
