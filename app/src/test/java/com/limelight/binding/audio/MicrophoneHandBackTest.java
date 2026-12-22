package com.limelight.binding.audio;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.Manifest;
import android.app.Application;
import android.content.Context;
import android.content.ContextWrapper;
import android.preference.PreferenceManager;

import com.limelight.binding.video.DecoderBenchmark;
import com.limelight.preferences.PreferenceConfiguration;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;

import java.util.ArrayList;
import java.util.Collection;
import java.util.List;

/** nightjar#441: with LE Audio and forwarding off, the app keeps no microphone permission. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class)
public class MicrophoneHandBackTest {
    private final List<String> handedBack = new ArrayList<>();
    private Context app;

    @Before
    public void setUp() {
        Application real = RuntimeEnvironment.getApplication();
        Shadows.shadowOf(real).grantPermissions(Manifest.permission.RECORD_AUDIO);
        app = new ContextWrapper(real) {
            @Override public void revokeSelfPermissionsOnKill(Collection<String> permissions) {
                handedBack.addAll(permissions);
            }
        };
        forwarding(false);
    }

    @After
    public void tearDown() {
        DecoderBenchmark.setStreamActive(this, false);
    }

    private void forwarding(boolean on) {
        PreferenceManager.getDefaultSharedPreferences(app).edit()
                .putBoolean(PreferenceConfiguration.ENABLE_MIC_PREF_STRING, on).commit();
    }

    @Test
    public void withForwardingOffThePermissionGoesBack() {
        MicrophoneHandBack.whenUnused(app);
        assertEquals(List.of(Manifest.permission.RECORD_AUDIO), handedBack);
    }

    @Test
    public void withForwardingOnItStays() {
        forwarding(true);
        MicrophoneHandBack.whenUnused(app);
        assertTrue(handedBack.isEmpty());
    }

    @Test
    public void aPermissionTheAppDoesNotHaveIsLeftAlone() {
        Shadows.shadowOf((Application) RuntimeEnvironment.getApplication()).denyPermissions(Manifest.permission.RECORD_AUDIO);
        MicrophoneHandBack.whenUnused(app);
        assertTrue(handedBack.isEmpty());
    }

    @Test
    @Config(sdk = 30)
    public void beforeAndroid13ItStays() {
        MicrophoneHandBack.whenUnused(app);
        assertTrue(handedBack.isEmpty());
    }

    @Test
    public void onlyLeAudioAndNoRunningStreamCount() {
        assertTrue(MicRoute.leAudio(new int[] {2, MicRoute.TYPE_BLE_HEADSET}));
        assertFalse("speaker and classic Bluetooth", MicRoute.leAudio(new int[] {2, 8}));
        MicrophoneHandBack.whenLeft(app);
        assertTrue("no LE Audio device here", handedBack.isEmpty());
        DecoderBenchmark.setStreamActive(this, true);
        MicrophoneHandBack.whenLeft(app);
        assertTrue(handedBack.isEmpty());
    }
}
