package com.limelight;

import android.app.Application;
import android.content.pm.PackageManager;
import android.media.MediaFormat;
import android.view.Display;

import com.limelight.binding.video.MediaCodecDecoderRenderer;
import com.limelight.binding.video.MediaCodecHelper;
import com.limelight.nvstream.ConnectionContext;
import com.limelight.nvstream.NvConnection;
import com.limelight.nvstream.StreamConfiguration;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.HostCapabilities;
import com.limelight.nvstream.http.NvApp;
import com.limelight.nvstream.http.TestHosts;
import com.limelight.nvstream.jni.MoonBridge;
import com.limelight.preferences.PreferenceConfiguration;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.shadows.ShadowDisplay;
import org.robolectric.shadows.ShadowDisplayManager;
import org.robolectric.shadows.ShadowLooper;
import org.robolectric.shadows.ShadowToast;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.concurrent.TimeUnit;

import static org.junit.Assert.*;

/**
 * A stream started on a foldable's cover screen, with the sizes a Galaxy Z Fold reports, against PCs of
 * every generation: what each one is asked for when the device opens and closes. The order of events is
 * tested in {@code nightjar_policy::screen_change}; here it is what reaches the PC and the player.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 30, application = Application.class, shadows = GameScreenChangeTest.HostBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni", qualifiers = "w1972dp-h1248dp-land-mdpi")
public class GameScreenChangeTest {
    private static final int[] COVER = {1972, 1248}, INNER = {2448, 1848};
    // Sizes of neither screen, which the display passes through on the way.
    private static final int[][] PASSING = {{746, 1446}, {494, 1490}, {2018, 1090}};
    private static final int RECONFIGURE = MoonBridge.CONTROL_MESSAGE_RECONFIGURE;
    private static final int SCREEN_CHANGE = MoonBridge.CONTROL_MESSAGE_SCREEN_CHANGE;
    private static final int APPLIED = 0, REFUSED = 5, UNVERIFIED = 12;
    // nightjar_policy::screen_change::ANSWER_MS
    private static final int ANSWER_MS = 20_000;
    private static final int FIRST = 0, OTHER = 1, NONE = MoonBridge.SCREEN_CHANGE_NO_PANEL;

    private Renderer renderer;

    @Before public void coverScreenInUse() {
        HostBridge.announced.clear();
        HostBridge.video.clear();
        HostBridge.screens.clear();
        HostBridge.sends = true;
        ShadowToast.reset();
        Shadows.shadowOf(RuntimeEnvironment.getApplication().getPackageManager())
                .setSystemFeature(PackageManager.FEATURE_SENSOR_HINGE_ANGLE, true);
        display(COVER);
    }

    @Test
    public void thePcFollowsOnlyOnceThePictureIsShownInBothDirections() {
        Game game = stream(offering(), RECONFIGURE, SCREEN_CHANGE);
        fold(game, INNER);
        assertEquals("one size for the whole fold", 1, HostBridge.video.size());
        assertArrayEquals(new int[] {2448, 1848, 60000}, HostBridge.video.get(0));
        assertTrue("no frame of it was shown", HostBridge.screens.isEmpty());
        show(COVER);
        assertTrue("a frame of the size before", HostBridge.screens.isEmpty());
        show(INNER);
        assertSent(0, 1, OTHER, 2448, 1848);
        show(INNER);
        assertEquals(1, HostBridge.screens.size());
        game.screenChange(1, APPLIED, OTHER);
        after(10_000);

        fold(game, COVER);
        assertArrayEquals(new int[] {1972, 1248, 60000}, HostBridge.video.get(1));
        show(COVER);
        assertSent(1, 2, FIRST, 1972, 1248);
        game.screenChange(2, APPLIED, FIRST);
        after(10_000);
        assertEquals("the answer asks for no picture", 2, HostBridge.video.size());
        assertEquals(2, HostBridge.screens.size());
        assertEquals(0, ShadowToast.shownToastCount());
    }

    @Test
    public void aFoldBackTakesTheUnansweredRequestBackFirst() {
        Game game = stream(offering(), RECONFIGURE, SCREEN_CHANGE);
        fold(game, INNER);
        show(INNER);
        display(COVER);
        changed(game);
        assertSent(1, 2, NONE, 0, 0);
        after(2_000);
        game.screenChange(1, APPLIED, OTHER);
        ShadowLooper.idleMainLooper();
        show(COVER);
        assertSent(2, 3, FIRST, 1972, 1248);
        game.screenChange(3, APPLIED, FIRST);
        after(10_000);
        assertEquals(3, HostBridge.screens.size());
        assertEquals(0, ShadowToast.shownToastCount());
    }

    /** Every PC that does not take part hears nothing new, whatever it announces, and the picture still follows. */
    @Test
    public void aPcWithoutTheOfferHearsNothingNew() {
        for (String server : new String[] {"sunshine", "apollo", "vibepollo", "gamestream", "butterpollo", "rubylight",
                "rubylight-30"}) {
            HostBridge.video.clear();
            display(COVER);
            Game game = stream(TestHosts.fixture(server + "-serverinfo.xml"), RECONFIGURE, SCREEN_CHANGE);
            assertFalse(server, game.conn.askedForScreenChange());
            assertPictureOnly(server, game);
        }
    }

    @Test
    public void anOfferWithoutBothMessagesLeavesThePcAlone() {
        assertPictureOnly("no 0x555E", stream(offering(), RECONFIGURE));
        HostBridge.video.clear();
        display(COVER);
        Game game = stream(offering(), SCREEN_CHANGE);
        assertTrue(game.conn.askedForScreenChange());
        fold(game, INNER);
        show(INNER);
        after(10_000);
        assertTrue("no 0x5532", HostBridge.video.isEmpty() && HostBridge.screens.isEmpty());
        assertEquals(0, ShadowToast.shownToastCount());
    }

    @Test
    public void aRefusalIsSaidOnceAndTheNextFoldAsksAgain() {
        Game game = stream(offering(), RECONFIGURE, SCREEN_CHANGE);
        fold(game, INNER);
        show(INNER);
        game.screenChange(1, REFUSED, FIRST);
        ShadowLooper.idleMainLooper();
        assertEquals(game.getString(R.string.screen_change_scaled), ShadowToast.getTextOfLatestToast());
        after(10_000);
        assertEquals("not tried again on the same screen", 1, HostBridge.screens.size());

        // Back on the screen whose size the PC still has: the picture alone.
        fold(game, COVER);
        show(COVER);
        assertEquals(1, HostBridge.screens.size());
        fold(game, INNER);
        show(INNER);
        assertSent(1, 2, OTHER, 2448, 1848);
        game.screenChange(2, REFUSED, FIRST);
        after(10_000);
        assertEquals(1, ShadowToast.shownToastCount());
        assertEquals(3, HostBridge.video.size());
    }

    @Test
    public void withConnectionWarningsHiddenARefusalIsOnlyInTheStatusLine() {
        Game game = stream(offering(), RECONFIGURE, SCREEN_CHANGE);
        game.prefConfig.disableWarnings = true;
        fold(game, INNER);
        show(INNER);
        game.screenChange(1, REFUSED, FIRST);
        ShadowLooper.idleMainLooper();
        assertEquals(0, ShadowToast.shownToastCount());
        assertTrue(game.messages.notes().contains(game.getString(R.string.screen_change_scaled)));
    }

    @Test
    public void aSilentPcIsAskedOnceInThisStream() {
        Game game = stream(offering(), RECONFIGURE, SCREEN_CHANGE);
        fold(game, INNER);
        show(INNER);
        after(ANSWER_MS - 100);
        assertEquals(1, HostBridge.screens.size());
        after(200);
        assertSent(1, 2, NONE, 0, 0);
        assertStopped(game, 2);
    }

    @Test
    public void aPcThatLostItsDisplayOrAMessageNotSentEndsItToo() {
        Game game = stream(offering(), RECONFIGURE, SCREEN_CHANGE);
        fold(game, INNER);
        show(INNER);
        game.screenChange(1, UNVERIFIED, NONE);
        ShadowLooper.idleMainLooper();
        assertStopped(game, 1);

        coverScreenInUse();
        game = stream(offering(), RECONFIGURE, SCREEN_CHANGE);
        HostBridge.sends = false;
        fold(game, INNER);
        show(INNER);
        assertStopped(game, 1);
    }

    @Test
    public void aStreamInAWindowOrInTheBackgroundAsksNothingUntilItIsBack() {
        Game game = stream(offering(), RECONFIGURE, SCREEN_CHANGE);
        game.foreground = false;
        fold(game, INNER);
        show(INNER);
        assertTrue(HostBridge.screens.isEmpty());
        Shadows.shadowOf(game).setInMultiWindowMode(true);
        game.foreground = true;
        changed(game);
        after(1_000);
        show(INNER);
        assertTrue(HostBridge.screens.isEmpty());
        Shadows.shadowOf(game).setInMultiWindowMode(false);
        changed(game);
        after(1_000);
        show(INNER);
        assertSent(0, 1, OTHER, 2448, 1848);
    }

    /** Until a frame of the new screen's shape is shown for certain, the PC keeps its display. */
    @Test
    public void aPictureNeverShownIsNotReported() {
        Game game = stream(offering(), RECONFIGURE, SCREEN_CHANGE);
        fold(game, INNER);
        after(3_000);
        show(INNER);
        assertTrue(HostBridge.screens.isEmpty());
        assertEquals(1, ShadowToast.shownToastCount());
    }

    @Test
    public void theEndOfTheStreamEndsItInEveryState() {
        for (int state = 0; state < 3; state++) {
            coverScreenInUse();
            Game game = stream(offering(), RECONFIGURE, SCREEN_CHANGE);
            if (state > 0) fold(game, INNER);
            else display(INNER);
            changed(game);
            if (state > 1) show(INNER);
            int sent = HostBridge.screens.size();
            game.videoOutput.screens.stop();
            game.connected = false;
            game.screenChange(1, REFUSED, FIRST);
            after(10_000);
            show(INNER);
            game.videoOutput.screens.look();
            assertEquals(sent, HostBridge.screens.size());
            assertEquals(0, ShadowToast.shownToastCount());
        }
    }

    /** Only a stream at Screen size with a fixed orientation on the device's own two screens names the other one. */
    @Test
    public void onlyAStreamAtTheScreensOwnSizeNamesTheOtherScreen() {
        Game game = stream(offering(), RECONFIGURE, SCREEN_CHANGE);
        assertArrayEquals(INNER, game.videoOutput.screens.otherScreenAtLaunch());
        game.prefConfig.resolutionFollowsScreen = false;
        assertNull("a fixed resolution of the same size", game.videoOutput.screens.otherScreenAtLaunch());
        game.prefConfig.resolutionFollowsScreen = true;
        game.streamOrientation = com.limelight.ui.StreamOrientation.ROTATE;
        assertNull(game.videoOutput.screens.otherScreenAtLaunch());
        game.streamOrientation = com.limelight.ui.StreamOrientation.AUTO;
        game.prefConfig.dualScreen = true;
        assertNull(game.videoOutput.screens.otherScreenAtLaunch());
        game.prefConfig.dualScreen = false;
        game.videoOutput.launchWidth = 1280;
        assertNull(game.videoOutput.screens.otherScreenAtLaunch());
        game.videoOutput.launchWidth = COVER[0];
        assertArrayEquals(INNER, game.videoOutput.screens.otherScreenAtLaunch());
        Shadows.shadowOf(RuntimeEnvironment.getApplication().getPackageManager())
                .setSystemFeature(PackageManager.FEATURE_SENSOR_HINGE_ANGLE, false);
        assertNull("no foldable", game.videoOutput.screens.otherScreenAtLaunch());
    }

    private static void assertSent(int index, int sequence, int panel, int width, int height) {
        assertEquals(index + 1, HostBridge.screens.size());
        assertArrayEquals(new int[] {sequence, panel, width, height}, HostBridge.screens.get(index));
    }

    private void assertPictureOnly(String host, Game game) {
        fold(game, INNER);
        show(INNER);
        after(10_000);
        assertEquals(host, 1, HostBridge.video.size());
        assertArrayEquals(host, new int[] {2448, 1848, 60000}, HostBridge.video.get(0));
        assertTrue(host, HostBridge.screens.isEmpty());
        assertEquals(host, 0, ShadowToast.shownToastCount());
    }

    // Said once, and only the picture follows from here on.
    private void assertStopped(Game game, int sent) {
        assertEquals(sent, HostBridge.screens.size());
        assertEquals(1, ShadowToast.shownToastCount());
        int pictures = HostBridge.video.size();
        fold(game, COVER);
        show(COVER);
        after(10_000);
        assertEquals(pictures + 1, HostBridge.video.size());
        assertEquals(sent, HostBridge.screens.size());
        assertEquals(1, ShadowToast.shownToastCount());
    }

    private static HostCapabilities offering() {
        return TestHosts.caps(TestHosts.serverInfo("rubylight-30-serverinfo.xml")
                .replace("</root>", "<ScreenChangeVersion>1</ScreenChangeVersion></root>"));
    }

    // A connected stream that started on the cover screen, with these control messages announced.
    private Game stream(HostCapabilities host, Integer... announced) {
        HostBridge.announced.clear();
        HostBridge.announced.addAll(java.util.Arrays.asList(announced));
        Game game = Robolectric.buildActivity(Game.class).get();
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
        prefs.fps = 60;
        prefs.width = COVER[0];
        prefs.height = COVER[1];
        prefs.resolutionFollowsScreen = true;
        // Hide connection warnings, on by default, keeps the notice to the overlay's status line.
        prefs.disableWarnings = false;
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
        game.prefConfig = prefs;
        game.decoderRenderer = renderer = new Renderer(game, prefs);
        game.nativeResolutionStream = true;
        game.app = new NvApp("Game", 42, false);
        game.videoOutput.launchWidth = COVER[0];
        game.videoOutput.launchHeight = COVER[1];
        game.videoOutput.launchPanel = COVER[0] + "x" + COVER[1];
        game.streamFps = 60;
        game.foreground = true;
        game.connected = true;
        StreamConfiguration config = new StreamConfiguration.Builder().setApp(game.app)
                .setResolution(COVER[0], COVER[1]).setRefreshRate(60).setLaunchRefreshRate(60).setVirtualDisplay(true, 100)
                .setOtherScreen(game.videoOutput.screens.otherScreenAtLaunch()).build();
        assertArrayEquals(INNER, config.getOtherScreen());
        game.conn = new NvConnection(game, new ComputerDetails.AddressTuple("127.0.0.1", 47989), 0, "id", config, null, null);
        ConnectionContext context = ReflectionHelpers.getField(game.conn, "context");
        context.hostCaps = host;
        context.negotiatedWidth = COVER[0];
        context.negotiatedHeight = COVER[1];
        game.videoOutput.startReconfigureTracking();
        after(1_000);
        assertTrue(HostBridge.video.isEmpty());
        return game;
    }

    // The device opens or closes: a burst of sizes, then the other screen for good.
    private static void fold(Game game, int[] to) {
        for (int[] size : PASSING) {
            display(size);
            changed(game);
            after(60);
        }
        display(to);
        changed(game);
        after(1_000);
    }

    // What Android's display and configuration callbacks lead to.
    private static void changed(Game game) {
        game.videoOutput.screens.look();
        game.videoOutput.scheduleReconfigureCheck();
    }

    private static void after(int ms) {
        ShadowLooper.idleMainLooper(ms, TimeUnit.MILLISECONDS);
    }

    // The codec reports a drawn frame of this size.
    private void show(int[] size) {
        if (renderer.shown != null) renderer.shown.onFrameShown(size[0], size[1]);
        ShadowLooper.idleMainLooper();
    }

    private static void display(int[] size) {
        int id = ShadowDisplay.getDefaultDisplay().getDisplayId();
        boolean landscape = size[0] >= size[1];
        ShadowDisplayManager.changeDisplay(id, "w" + size[0] + "dp-h" + size[1] + "dp-" + (landscape ? "land" : "port") + "-mdpi");
        int mode = ShadowDisplay.getDefaultDisplay().getMode().getModeId();
        ShadowDisplayManager.setSupportedModes(id, mode(mode, size), mode(mode + 1, COVER), mode(mode + 2, INNER));
    }

    private static Display.Mode mode(int id, int[] size) {
        return ReflectionHelpers.callConstructor(Display.Mode.class,
                ReflectionHelpers.ClassParameter.from(int.class, id),
                ReflectionHelpers.ClassParameter.from(int.class, size[0]),
                ReflectionHelpers.ClassParameter.from(int.class, size[1]),
                ReflectionHelpers.ClassParameter.from(float.class, 60f));
    }

    private static class Renderer extends MediaCodecDecoderRenderer {
        private ShownFrameListener shown;

        Renderer(Game activity, PreferenceConfiguration prefs) {
            super(activity, prefs, null, 0, false, false, "", null);
            ReflectionHelpers.setField(this, "configuredFormat", MediaFormat.createVideoFormat("video/avc", COVER[0], COVER[1]));
        }

        @Override public int[] getStreamSize() {
            return COVER.clone();
        }

        @Override public int[] getReconfigureLimits() {
            return new int[] {4096, 4096, 2, 2};
        }

        @Override public boolean prepareForReconfigure(int width, int height) {
            return true;
        }

        @Override public void watchShownFrames(ShownFrameListener listener) {
            shown = listener;
        }
    }

    @Implements(value = MoonBridge.class, isInAndroidSdk = false)
    public static class HostBridge {
        static final Set<Integer> announced = new HashSet<>();
        static final List<int[]> video = new ArrayList<>(), screens = new ArrayList<>();
        static boolean sends;

        @Implementation protected static void __staticInitializer__() { }

        @Implementation public static boolean hostSupportsControlMessage(int messageType) {
            return announced.contains(messageType);
        }

        @Implementation public static boolean requestReconfigure(int width, int height, int fpsMillihz) {
            video.add(new int[] {width, height, fpsMillihz});
            return true;
        }

        @Implementation public static boolean sendScreenChange(int sequence, int panel, int width, int height) {
            screens.add(new int[] {sequence, panel, width, height});
            return sends;
        }
    }
}
