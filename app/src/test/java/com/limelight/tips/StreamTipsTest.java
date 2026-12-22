package com.limelight.tips;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;
import android.net.IpPrefix;
import android.net.RouteInfo;
import android.os.Looper;
import android.preference.PreferenceManager;
import android.view.View;
import android.view.ViewGroup;
import android.widget.TextView;

import com.limelight.PcViewLifecycleTest;
import com.limelight.R;
import com.limelight.console.HomeShellTest;
import com.limelight.preferences.HostStreamProfile;
import com.limelight.preferences.PreferenceConfiguration;
import com.limelight.preferences.TipSettings;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;
import org.robolectric.util.ReflectionHelpers.ClassParameter;

import java.net.InetAddress;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

/** Stream tips on this device: the file, the place's marks, the one setting a tip writes and takes back, and the card. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 28, qualifiers = "en", application = Application.class,
        shadows = PcViewLifecycleTest.NoNativeMoonBridge.class, instrumentedPackages = "com.limelight.nvstream.jni")
public class StreamTipsTest {
    private static final String PC = "pc-1";
    private Context context;
    private long now;

    @Before
    public void setUp() {
        context = RuntimeEnvironment.getApplication();
        clear();
    }

    @After
    public void clear() {
        PreferenceManager.getDefaultSharedPreferences(context).edit().clear().commit();
        HostStreamProfile.reset(context, PC);
        TipBook.delete(context);
        StreamTips.setDone(null);
        StreamTips.ended(false);
    }

    /** The contract's four streams and the tip they lead to: 40 instead of 20 Mbps. */
    private TipCalls.Tip tipOnShow() throws Exception {
        JSONArray calls = TipCallsTest.contract().getJSONArray("calls");
        for (int i = 0; ; i++) {
            JSONObject request = calls.getJSONObject(i).getJSONObject("request");
            now = request.getLong("now");
            if ("show".equals(request.getString("do"))) {
                return TipBook.show(context, TipCallsTest.here(request.getJSONObject("here")), now);
            }
            assertTrue(TipBook.add(context, request.getJSONObject("record"),
                    new TipBook.LastPc(PC, Collections.singletonList("hevc"), false), now));
        }
    }

    private Integer ownBitrate() {
        HostStreamProfile own = HostStreamProfile.load(context, PC);
        return own == null ? null : own.bitrate;
    }

    @Test
    public void undoPutsBackNoValueWhereThereWasNone() throws Exception {
        TipCalls.Tip tip = tipOnShow();
        StreamTips.Result result = StreamTips.take(context, tip, now);
        assertEquals(StreamTips.Taken.DONE, result.taken);
        assertEquals(40_000, (int) ownBitrate());
        assertTrue(StreamTips.undo(context, result.undo, now));
        assertNull("the PC follows the main settings again", HostStreamProfile.load(context, PC));
        assertNull(TipBook.replaced(context));
    }

    @Test
    public void undoPutsBackTheValueThatStoodThereAndLeavesTheOthers() throws Exception {
        HostStreamProfile own = new HostStreamProfile();
        own.bitrate = 20_500;
        own.hdr = true;
        own.save(context, PC);
        StreamTips.Result result = StreamTips.take(context, tipOnShow(), now);
        assertEquals(40_000, (int) ownBitrate());
        // Kept in the file: a missed promise finds it days later.
        assertTrue(StreamTips.undo(context, TipSettings.Undo.of(TipBook.replaced(context)), now));
        assertEquals(20_500, (int) ownBitrate());
        assertEquals(true, HostStreamProfile.load(context, PC).hdr);
        assertNotNull(result.undo);
    }

    @Test
    public void aLaterChangeByHandOutlivesTheUndo() throws Exception {
        StreamTips.Result result = StreamTips.take(context, tipOnShow(), now);
        HostStreamProfile own = HostStreamProfile.load(context, PC);
        own.bitrate = 33_000;
        own.save(context, PC);
        assertTrue(StreamTips.undo(context, result.undo, now));
        assertEquals(33_000, (int) ownBitrate());
    }

    @Test
    public void everyKindOfChangeReachesItsOwnValue() {
        for (Object[] change : new Object[][] {{"codec", "av1", "v2;codec=FORCE_AV1"}, {"frame_rate", 90, "v2;refresh=9000"},
                {"pacing", "capped", "v2;pacing=cap-fps"}, {"hdr", false, "v2;hdr=false"}}) {
            TipSettings.Undo undo = TipSettings.apply(context, PC, new TipCalls.Change((String) change[0], null, change[1]));
            assertNotNull(undo);
            assertEquals(change[2], context.getSharedPreferences("HostStreamProfiles", Context.MODE_PRIVATE).getString(PC, null));
            assertTrue(TipSettings.restore(context, undo));
        }
        assertNull("a newer version's change", TipSettings.apply(context, PC, new TipCalls.Change("sound", 1, 2)));
        assertNull(HostStreamProfile.load(context, PC));
    }

    @Test
    public void anAnswerThatNoLongerCountsWritesNothing() throws Exception {
        TipCalls.Tip tip = tipOnShow();
        assertTrue(TipBook.answer(context, tip.id, TipCalls.NOT_NOW, now));
        assertEquals(StreamTips.Taken.GONE, StreamTips.take(context, tip, now).taken);
        assertNull(HostStreamProfile.load(context, PC));
    }

    @Test
    public void turningTheSettingOffDeletesTheFileAndKeepsItAway() throws Exception {
        TipCalls.Tip tip = tipOnShow();
        assertTrue(TipBook.file(context).exists());
        assertTrue("not where Android's backup looks", TipBook.file(context).getParentFile().equals(context.getNoBackupFilesDir()));
        PreferenceManager.getDefaultSharedPreferences(context).edit().putBoolean(TipBook.SETTING, false).commit();
        assertFalse("a stream that ended after it", TipBook.add(context, new JSONObject(), null, now));
        assertFalse(TipBook.file(context).exists());
        assertNull(TipBook.lastPc(context));
        assertEquals(StreamTips.Taken.GONE, StreamTips.take(context, tip, now).taken);
        assertFalse(TipBook.file(context).exists());
    }

    @Test
    public void onlyTheComparedSettingsChangeTheirMark() {
        String before = TipSettings.mark(PreferenceConfiguration.readPreferences(context));
        assertEquals(before, TipSettings.mark(PreferenceConfiguration.readPreferences(context)));
        PreferenceManager.getDefaultSharedPreferences(context).edit().putBoolean("checkbox_enable_mic", true).commit();
        assertEquals(before, TipSettings.mark(PreferenceConfiguration.readPreferences(context)));
        PreferenceManager.getDefaultSharedPreferences(context).edit().putString("video_format", "forceav1").commit();
        assertNotEquals(before, TipSettings.mark(PreferenceConfiguration.readPreferences(context)));
    }

    private static RouteInfo route(String prefix, int length, String gateway) throws Exception {
        IpPrefix destination = ReflectionHelpers.callConstructor(IpPrefix.class,
                ClassParameter.from(InetAddress.class, InetAddress.getByName(prefix)), ClassParameter.from(int.class, length));
        return ReflectionHelpers.callConstructor(RouteInfo.class, ClassParameter.from(IpPrefix.class, destination),
                ClassParameter.from(InetAddress.class, InetAddress.getByName(gateway == null ? "0.0.0.0" : gateway)),
                ClassParameter.from(String.class, "wlan0"));
    }

    private static TipPlace.Candidate wifi(boolean vpn, List<RouteInfo> routes) {
        return new TipPlace.Candidate(true, vpn, true, false, false, false, routes);
    }

    @Test
    public void theSameNetworkHasTheSameMarkAndNoAddressInIt() throws Exception {
        InetAddress pc = InetAddress.getByName("192.0.2.20");
        RouteInfo local = route("192.0.2.0", 24, null), router = route("0.0.0.0", 0, "192.0.2.1");
        TipPlace.Way home = TipPlace.way(Collections.singletonList(wifi(false, Arrays.asList(local, router))), pc);
        assertEquals("wifi", home.link);
        assertEquals("the order of the routes says nothing", home,
                TipPlace.way(Collections.singletonList(wifi(false, Arrays.asList(router, local))), pc));
        assertEquals("another PC there", home, TipPlace.way(Collections.singletonList(wifi(false,
                Arrays.asList(local, router))), InetAddress.getByName("192.0.2.30")));
        assertNotEquals("another router", home, TipPlace.way(Collections.singletonList(wifi(false,
                Arrays.asList(route("198.51.100.0", 24, null), route("0.0.0.0", 0, "198.51.100.1")))), pc));

        TipPlace.Candidate tunnel = new TipPlace.Candidate(true, true, true, false, false, false,
                Collections.singletonList(route("192.0.2.0", 24, null)));
        TipPlace.Candidate away = new TipPlace.Candidate(false, false, true, false, false, false,
                Arrays.asList(route("198.51.100.0", 24, null), route("0.0.0.0", 0, "198.51.100.1")));
        assertNotEquals("the same PC over a VPN", home, TipPlace.way(Arrays.asList(away, tunnel), pc));

        String place = TipPlace.json(PC, home, "external:Living room TV", "c2.vendor.hevc.decoder").toString();
        for (String secret : new String[] {"192.0.2", "Living", "vendor"}) assertFalse(place, place.contains(secret));
        assertNull("no way to it", TipPlace.way(Collections.emptyList(), pc));
    }

    @Test
    public void theWordsAreThePlayersWithTheRightValues() throws Exception {
        TipCalls.Tip tip = tipOnShow();
        TipText text = new TipText(context);
        assertEquals("Your Wi-Fi carries 60 Mbps without loss. You use 20 Mbps.", text.sentence(tip));
        assertEquals("Try 40 Mbps", text.change(tip));
        assertEquals("Not now", text.leave(tip));
        String why = text.why(new StreamTips.Shown(tip, "Tower"));
        assertTrue(why, why.startsWith("20 Mbps · Streams: 4 · 120 min\nDecoded in 5 ms\nPictures lost in 0 % of the seconds"));
        assertTrue(why, why.contains("streams from Tower."));
    }

    private static String text(View card, int id) {
        return ((TextView) card.findViewById(id)).getText().toString();
    }

    private View cardAfterAChange(HomeShellTest.Home home, TipSettings.Undo undo) throws Exception {
        StreamTips.setDone(new StreamTips.Done(new TipCalls.Arg(new JSONObject().put("is", "codec").put("value", "hevc")),
                "Tower", undo));
        TipCard card = home.findViewById(R.id.stream_tip_card);
        card.resume();
        Shadows.shadowOf(Looper.getMainLooper()).idle();
        return card;
    }

    @Test
    public void homeSaysWhatWasSetUntilItIsClosed() throws Exception {
        TipSettings.Undo undo = TipSettings.apply(context, PC, new TipCalls.Change("codec", "av1", "hevc"));
        ActivityController<HomeShellTest.Home> controller = Robolectric.buildActivity(HomeShellTest.Home.class).setup().visible();
        try {
            HomeShellTest.Home home = controller.get();
            assertEquals("nothing to say", View.GONE, home.findViewById(R.id.stream_tip_card).getVisibility());
            View card = cardAfterAChange(home, undo);
            assertEquals(View.VISIBLE, card.getVisibility());
            assertEquals("HEVC is set for Tower from the next stream.", text(card, R.id.stream_tip_sentence));
            assertEquals("Undo", text(card, R.id.stream_tip_main));
            assertEquals(View.GONE, card.findViewById(R.id.stream_tip_why).getVisibility());
            card.findViewById(R.id.stream_tip_leave).performClick();
            assertEquals(View.GONE, card.getVisibility());
            assertNull(StreamTips.done());
            StreamTips.ended(true);
            assertEquals("not after a stream that failed", View.GONE, cardAfterAChange(home, undo).getVisibility());
        } finally {
            controller.pause().stop().destroy();
        }
    }

    @Test
    @Config(qualifiers = "w960dp-h540dp-land-television-xhdpi")
    public void onATvTheShelvesMakeRoomForTheCard() throws Exception {
        ActivityController<HomeShellTest.Home> controller = Robolectric.buildActivity(HomeShellTest.Home.class).setup().visible();
        try {
            HomeShellTest.Home home = controller.get();
            Shadows.shadowOf(Looper.getMainLooper()).idle();
            ViewGroup.MarginLayoutParams list =
                    (ViewGroup.MarginLayoutParams) home.findViewById(R.id.console_list).getLayoutParams();
            int before = list.topMargin;
            View card = cardAfterAChange(home, null);
            assertTrue(card.getHeight() > 0 && list.topMargin >= before + card.getHeight());
            assertEquals("a way back has no undo", View.GONE, card.findViewById(R.id.stream_tip_main).getVisibility());
            assertTrue(card.findViewById(R.id.stream_tip_leave).isFocusable());
            card.findViewById(R.id.stream_tip_leave).performClick();
            Shadows.shadowOf(Looper.getMainLooper()).idle();
            assertEquals(before, list.topMargin);
        } finally {
            controller.pause().stop().destroy();
        }
    }
}
