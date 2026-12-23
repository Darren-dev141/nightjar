package com.limelight;

import android.app.Application;

import com.limelight.binding.video.MediaCodecDecoderRenderer;
import com.limelight.binding.video.MediaCodecHelper;
import com.limelight.binding.video.UpscalingPolicy;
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
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

import static org.junit.Assert.*;

/** Whether the PC evens out a game slower than the stream, as it is told when a stream starts and while it runs. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class,
        shadows = GameHostTimingRequestTest.RecordingMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class GameHostTimingRequestTest {
    private static final long AT_60_HZ = 16_666_666L, AT_120_HZ = 8_333_333L;

    @Implements(value = MoonBridge.class, isInAndroidSdk = false)
    public static class RecordingMoonBridge {
        static final List<String> sent = new ArrayList<>();
        static boolean arrives, supported;

        @Implementation protected static void __staticInitializer__() { }
        @Implementation protected static boolean hostSupportsControlMessage(int type) {
            return supported && type == MoonBridge.CONTROL_MESSAGE_HOST_TIMING;
        }
        @Implementation protected static boolean sendHostTimingRequest(boolean enabled, int framePacing, boolean leftToPc) {
            assertTrue(enabled);
            assertEquals(PreferenceConfiguration.FRAME_PACING_BALANCED, framePacing);
            sent.add(leftToPc ? "PC" : "not the PC");
            return arrives;
        }
    }

    private Game game;
    private MediaCodecDecoderRenderer renderer;

    @Before public void setUp() {
        RecordingMoonBridge.sent.clear();
        RecordingMoonBridge.arrives = RecordingMoonBridge.supported = true;
        ReflectionHelpers.setStaticField(MediaCodecHelper.class, "initialized", true);
        game = Robolectric.buildActivity(Game.class).get();
        ComputerDetails host = new ComputerDetails();
        host.caps = TestHosts.rubylight();
        assertTrue(host.caps.has(HostCapabilities.Feature.HOST_TIMING));
        NvConnection connection = new NvConnection(null, new ComputerDetails.AddressTuple("127.0.0.1", 47989), 47984,
                "test", new StreamConfiguration.Builder().build(), null, null);
        ReflectionHelpers.setField(connection, "hostDetails", host);
        ReflectionHelpers.setField(game, "conn", connection);
        PreferenceConfiguration prefs = new PreferenceConfiguration();
        prefs.upscalingMode = UpscalingPolicy.Mode.OFF;
        prefs.videoFormat = PreferenceConfiguration.FormatOption.AUTO;
        prefs.framePacing = PreferenceConfiguration.FRAME_PACING_BALANCED;
        ReflectionHelpers.setField(game, "prefConfig", prefs);
        renderer = new MediaCodecDecoderRenderer(game, prefs, null, 0, false, false, "", null);
        ReflectionHelpers.setField(renderer, "outputVsyncAvailable", true);
        ReflectionHelpers.setField(renderer, "sourceBeatEnabled", true);
        ReflectionHelpers.setField(renderer, "streamFrameRateMilliHz", 60_000);
        ReflectionHelpers.setField(renderer, "vsyncIntervalNs", AT_60_HZ);
        ReflectionHelpers.setField(game, "decoderRenderer", renderer);
        ReflectionHelpers.setField(game, "app", new NvApp("Game", 73, false));
    }

    private static void assertSent(String... sent) {
        assertEquals(Arrays.asList(sent), RecordingMoonBridge.sent);
    }

    @Test public void thePcIsToldAtTheStartAndThenOnlyWhatChanged() {
        game.streamConnection.requestHostTiming();
        assertSent("not the PC");
        game.streamConnection.tellSlowerGames();
        assertSent("not the PC");
        ReflectionHelpers.setField(renderer, "sourceBeatEnabled", false);
        game.streamConnection.tellSlowerGames();
        game.streamConnection.tellSlowerGames();
        assertSent("not the PC", "PC");
        ReflectionHelpers.setField(renderer, "vsyncIntervalNs", AT_120_HZ);
        game.streamConnection.tellSlowerGames();
        assertSent("not the PC", "PC", "not the PC");
        ReflectionHelpers.setField(renderer, "sourceBeatEnabled", true);
        game.streamConnection.tellSlowerGames();
        assertSent("not the PC", "PC", "not the PC");
    }

    @Test public void aNewConnectionIsToldAgainThoughNothingChanged() {
        game.streamConnection.requestHostTiming();
        game.streamConnection.requestHostTiming();
        assertSent("not the PC", "not the PC");
    }

    @Test public void whatDidNotGoOutIsSentAgain() {
        RecordingMoonBridge.arrives = false;
        game.streamConnection.requestHostTiming();
        RecordingMoonBridge.arrives = true;
        game.streamConnection.tellSlowerGames();
        game.streamConnection.tellSlowerGames();
        assertSent("not the PC", "not the PC");
    }

    @Test public void theCheckEverySecondTellsThePc() {
        game.connected = true;
        game.streamConnection.requestHostTiming();
        ReflectionHelpers.setField(renderer, "sourceBeatEnabled", false);
        game.adaptation.sampleStreamHealth.run();
        assertSent("not the PC", "PC");
    }

    @Test public void aPcThatDoesNotKnowTheMessageGetsNone() {
        RecordingMoonBridge.supported = false;
        game.streamConnection.requestHostTiming();
        game.streamConnection.tellSlowerGames();
        assertEquals(Collections.emptyList(), RecordingMoonBridge.sent);
    }
}
