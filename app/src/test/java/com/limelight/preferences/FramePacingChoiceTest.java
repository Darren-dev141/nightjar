package com.limelight.preferences;

import android.app.Application;
import android.content.SharedPreferences;
import android.preference.PreferenceManager;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import static org.junit.Assert.*;

/**
 * Frame pacing reads and writes its five choices (ultra, latency, balanced, cap-fps, smoothness), and the
 * lower refresh row reads and writes its two switches.
 */
@RunWith(org.robolectric.RobolectricTestRunner.class)
@Config(sdk = 28, qualifiers = "en", application = Application.class)
public class FramePacingChoiceTest {
    private static final String[] PACINGS = {"ultra", "latency", "balanced", "cap-fps", "smoothness", "something-old"};

    private SharedPreferences prefs;

    @Before
    public void clear() {
        prefs = PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication());
        prefs.edit().clear().commit();
    }

    private static String streamed(String pacing) {
        PreferenceConfiguration config = new PreferenceConfiguration();
        config.setFramePacing(pacing);
        int value = config.framePacing;
        if (config.ultraLowLatency) {
            assertEquals("the stream runs it as Low latency", PreferenceConfiguration.FRAME_PACING_MIN_LATENCY, value);
            return "ultra";
        }
        if (value == PreferenceConfiguration.FRAME_PACING_BALANCED) return "balanced";
        if (value == PreferenceConfiguration.FRAME_PACING_CAP_FPS) return "cap-fps";
        if (value == PreferenceConfiguration.FRAME_PACING_MAX_SMOOTHNESS) return "smoothness";
        return "latency";
    }

    @Test
    public void everyStoredValueReadsAsItsChoice() {
        for (String pacing : PACINGS) {
            prefs.edit().clear().putString("frame_pacing", pacing).commit();
            String choice = FramePacingChoice.read(prefs);
            assertEquals(pacing, streamed(pacing), choice);

            SharedPreferences.Editor editor = prefs.edit();
            FramePacingChoice.save(editor, choice);
            editor.commit();
            assertEquals(pacing, choice, FramePacingChoice.read(prefs));
        }
    }

    @Test
    public void eachChoiceWritesItsKey() {
        for (String choice : FramePacingChoice.VALUES) {
            prefs.edit().clear().putString("frame_pacing", "smoothness").commit();
            SharedPreferences.Editor editor = prefs.edit();
            FramePacingChoice.save(editor, choice);
            editor.commit();
            assertEquals(choice, choice, FramePacingChoice.read(prefs));
        }
        // An unknown value writes nothing.
        SharedPreferences.Editor editor = prefs.edit();
        FramePacingChoice.save(editor, "nonsense");
        editor.commit();
        assertEquals("smoothness", FramePacingChoice.read(prefs));
    }

    @Test
    public void absentKeysReadAsLowestLatency() {
        assertEquals(PreferenceConfiguration.DEFAULT_FRAME_PACING, FramePacingChoice.read(prefs));
    }

    @Test
    public void streamValuesReadAsTheirChoice() {
        PreferenceConfiguration config = new PreferenceConfiguration();
        config.framePacing = PreferenceConfiguration.FRAME_PACING_BALANCED;
        assertEquals("balanced", FramePacingChoice.of(config));
        config.framePacing = PreferenceConfiguration.FRAME_PACING_CAP_FPS;
        assertEquals("cap-fps", FramePacingChoice.of(config));
        config.framePacing = PreferenceConfiguration.FRAME_PACING_MAX_SMOOTHNESS;
        assertEquals("smoothness", FramePacingChoice.of(config));
        config.framePacing = PreferenceConfiguration.FRAME_PACING_MIN_LATENCY;
        assertEquals("latency", FramePacingChoice.of(config));
        config.ultraLowLatency = true;
        assertEquals("ultra", FramePacingChoice.of(config));
    }

    /** 8.1.2 reads any pacing it doesn't know as Low latency, but in a layer refuses the whole of it. */
    @Test
    public void anOlderVersionReadsUltraLowLatencyAsLowestLatency() {
        assertEquals(PreferenceConfiguration.FRAME_PACING_MIN_LATENCY, PreferenceConfiguration.framePacingValue("ultra"));
        HostStreamProfile own = new HostStreamProfile();
        own.bitrate = 20_000;
        own.pacing = FramePacingChoice.ULTRA;
        String stored = own.serialize();
        assertTrue(stored, stored.contains(";pacing=latency;pacing_ultra=true"));
        assertFalse(stored, stored.contains("pacing=ultra"));
        // The extra key alone, or beside another pacing an older version wrote since, says nothing.
        assertNull(HostStreamProfile.deserialize("v2;pacing_ultra=true").pacing);
        assertEquals("smoothness", HostStreamProfile.deserialize("v2;pacing=smoothness;pacing_ultra=true").pacing);
        assertEquals("latency", HostStreamProfile.deserialize("v2;pacing=latency;pacing_ultra=false").pacing);
        assertEquals("ultra", HostStreamProfile.deserialize("v2;pacing=ultra").pacing);
    }

    @Test
    public void aLayerOverrulesUltraLowLatencyAndVariableRefreshRateReplacesIt() {
        PreferenceConfiguration config = new PreferenceConfiguration();
        config.setBaseFramePacing("ultra");
        config.vrrRequested = true;
        config.applyVrrAvailability(true);
        assertFalse("Variable refresh rate paces the stream", config.ultraLowLatency);
        config.applyVrrAvailability(false);
        assertTrue(config.ultraLowLatency);
        assertEquals("ultra", FramePacingChoice.of(config));
        for (String other : new String[] {"latency", "balanced", "cap-fps", "smoothness"}) {
            config.setFramePacing("ultra");
            HostStreamProfile own = new HostStreamProfile();
            own.pacing = other;
            own.applyTo(config);
            assertFalse(other, config.ultraLowLatency);
            assertEquals(other, FramePacingChoice.of(config));
        }
    }

    @Test
    public void ultraLowLatencyLeavesOutTheReleaseMethodsThatWait() {
        PreferenceConfiguration config = new PreferenceConfiguration();
        for (int mode = PreferenceConfiguration.LOW_LATENCY_RELEASE_STANDARD;
             mode <= PreferenceConfiguration.LOW_LATENCY_RELEASE_IMMEDIATE; mode++) {
            config.lowLatencyReleaseMode = mode;
            config.setFramePacing("latency");
            assertEquals(mode, config.releaseMode());
            config.setFramePacing("ultra");
            assertEquals(mode == PreferenceConfiguration.LOW_LATENCY_RELEASE_IMMEDIATE ? mode :
                    PreferenceConfiguration.LOW_LATENCY_RELEASE_STANDARD, config.releaseMode());
        }
    }

    @Test
    public void aLayersChoiceRoundTripsAndApplies() {
        for (String choice : FramePacingChoice.VALUES) {
            HostStreamProfile own = new HostStreamProfile();
            FramePacingChoice.save(own, choice);
            HostStreamProfile read = HostStreamProfile.deserialize(own.serialize());
            assertTrue(choice, read.has(HostStreamProfile.Field.PACING));
            assertEquals(choice + ": one value", 1, read.count());
            PreferenceConfiguration config = new PreferenceConfiguration();
            config.framePacing = PreferenceConfiguration.FRAME_PACING_MAX_SMOOTHNESS;
            read.applyTo(config);
            assertEquals(choice, choice, FramePacingChoice.of(config));

            HostStreamProfile taken = new HostStreamProfile();
            taken.take(HostStreamProfile.Field.PACING, read);
            assertEquals(choice, own.serialize(), taken.serialize());
        }
        HostStreamProfile own = new HostStreamProfile();
        FramePacingChoice.save(own, "balanced");
        FramePacingChoice.save(own, null);
        assertTrue("the main settings' again", own.isEmpty());
    }

    @Test
    public void retiredCompanionKeysInLegacyProfilesAreIgnoredCleanly() {
        assertTrue(HostStreamProfile.deserialize("v2;host_times=true").isEmpty());
        assertTrue(HostStreamProfile.deserialize("v2;newest=false").isEmpty());
        assertEquals("balanced", HostStreamProfile.deserialize("v2;pacing=balanced;newest=false").pacing);
        assertEquals("latency", HostStreamProfile.deserialize("v2;pacing=latency;host_times=true").pacing);
    }

    @Test
    public void lowerRefreshReadsBothSwitchesAsOneChoice() {
        boolean[] both = {false, true};
        for (boolean reduce : both) {
            for (boolean content : both) {
                prefs.edit().clear().putBoolean("checkbox_reduce_refresh_rate", reduce)
                        .putBoolean("checkbox_content_rate_frame_rate", content).commit();
                int choice = LowerRefreshChoice.read(prefs);
                assertEquals(!reduce ? LowerRefreshChoice.OFF : content ? LowerRefreshChoice.MATCHED : LowerRefreshChoice.ON, choice);
                SharedPreferences.Editor editor = prefs.edit();
                LowerRefreshChoice.save(editor, choice);
                editor.commit();
                // Off keeps the matched choice for when the lower refresh comes back, as the hidden switch did.
                assertEquals(reduce, prefs.getBoolean("checkbox_reduce_refresh_rate", false));
                assertEquals(content, prefs.getBoolean("checkbox_content_rate_frame_rate", false));
            }
        }
        for (int i = 0; i < LowerRefreshChoice.VALUES.length; i++) {
            assertEquals(i, LowerRefreshChoice.ofValue(LowerRefreshChoice.VALUES[i]));
            SharedPreferences.Editor editor = prefs.edit();
            LowerRefreshChoice.save(editor, i);
            editor.commit();
            assertEquals(i, LowerRefreshChoice.read(prefs));
        }
        assertEquals(LowerRefreshChoice.OFF, LowerRefreshChoice.ofValue("unknown"));
        prefs.edit().clear().commit();
        assertEquals(LowerRefreshChoice.OFF, LowerRefreshChoice.read(prefs));
    }
}
