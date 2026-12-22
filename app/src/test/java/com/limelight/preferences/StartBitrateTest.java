package com.limelight.preferences;

import android.app.Application;
import android.preference.PreferenceManager;

import com.limelight.nvstream.http.NvApp;
import com.limelight.nvstream.http.TestHosts;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import static com.limelight.preferences.StreamLayers.Source;
import static org.junit.Assert.*;

/** Where a bitrate kept in a stream goes, and what the next start then begins with. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class StartBitrateTest {
    private static final String PC = "pc";
    private final Application app = RuntimeEnvironment.getApplication();
    private final NvApp game = new NvApp("Game", 7, false);

    private PreferenceConfiguration next(StreamLayers.Network network) {
        return PreferenceConfiguration.readPreferences(app, PC, TestHosts.rubylight(), AppStreamSettings.profileUuid(game),
                AppStreamSettings.profileStableId(game), AppStreamSettings.profileId(game), network, null);
    }

    private static HostStreamProfile own(int kbps) {
        HostStreamProfile values = new HostStreamProfile();
        values.bitrate = kbps;
        values.refreshRateX100 = 9000;
        return values;
    }

    private void keepsIn(Source source) {
        PreferenceConfiguration before = next(StreamLayers.Network.WIFI);
        assertEquals(source, before.layers.source(HostStreamProfile.Field.BITRATE));
        assertTrue(StartBitrate.keepable(before, false));
        StartBitrate.keep(app, before, PC, game, 55_000);
        PreferenceConfiguration after = next(StreamLayers.Network.WIFI);
        assertEquals(55_000, after.bitrate);
        assertFalse(after.automaticBitrate);
        assertEquals("nothing else changed", before.fps, after.fps);
        assertEquals("and it stays where it was", source, after.layers.source(HostStreamProfile.Field.BITRATE));
    }

    @Test
    public void aKeptBitrateGoesWhereTheStreamsCameFrom() {
        keepsIn(Source.MAIN);
        String profile = StreamProfiles.create(app, "Travel", own(10_000));
        StreamProfiles.setActive(app, profile);
        keepsIn(Source.PROFILE);
        own(20_000).save(app, PC);
        keepsIn(Source.PC);
        AppStreamSettings.save(app, PC, game.getAppUuid(), 7, own(30_000));
        keepsIn(Source.GAME);
        AppStreamSettings.save(app, PC, game.getAppUuid(), 7, new HostStreamProfile());
        // A game started from Home on a native host is found under its library ID.
        game.setStableId("steam-42");
        AppStreamSettings.save(app, PC, "steam-42", 0, own(35_000));
        keepsIn(Source.GAME);
    }

    private static HostStreamProfile codec(PreferenceConfiguration.FormatOption codec) {
        HostStreamProfile values = new HostStreamProfile();
        values.codec = codec;
        return values;
    }

    /** Only one PC plays PyroWave: the bitrate set there must not reach the HEVC starts of all the others. */
    @Test
    public void aBitrateStaysWithTheLayerThatChosePyroWaveOrLeftIt() {
        int automatic = PreferenceConfiguration.readPreferences(app).bitrate;
        codec(PreferenceConfiguration.FormatOption.FORCE_PYROWAVE).save(app, PC);
        PreferenceConfiguration before = next(StreamLayers.Network.WIFI);
        assertTrue(StartBitrate.keepable(before, true));
        StartBitrate.keep(app, before, PC, game, 300_000);
        assertEquals(300_000, next(StreamLayers.Network.WIFI).bitrate);
        PreferenceConfiguration main = PreferenceConfiguration.readPreferences(app);
        assertEquals("a start on another PC stays as it was", automatic, main.bitrate);
        assertTrue(main.automaticBitrate);

        // A game that leaves PyroWave again keeps its bitrate too.
        AppStreamSettings.save(app, PC, game.getAppUuid(), 7, codec(PreferenceConfiguration.FormatOption.FORCE_HEVC));
        StartBitrate.keep(app, next(StreamLayers.Network.WIFI), PC, game, 30_000);
        assertEquals(30_000, next(StreamLayers.Network.WIFI).bitrate);
        assertEquals(Integer.valueOf(300_000), HostStreamProfile.load(app, PC).bitrate);
    }

    @Test
    public void aStartThatWouldNotTakeTheBitrateIsNoneToKeepItFor() {
        assertFalse("PyroWave's bitrate is no HEVC setting", StartBitrate.keepable(next(StreamLayers.Network.WIFI), true));
        PreferenceManager.getDefaultSharedPreferences(app).edit()
                .putString(PreferenceConfiguration.MOBILE_BITRATE_PREF_STRING, "10000").commit();
        assertFalse(StartBitrate.keepable(next(StreamLayers.Network.MOBILE), false));
        assertTrue(StartBitrate.keepable(next(StreamLayers.Network.WIFI), false));
    }
}
