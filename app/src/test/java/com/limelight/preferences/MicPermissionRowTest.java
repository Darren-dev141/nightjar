/** Tests the Sound section's "give the microphone permission back" row and the forwarding switch after its press. */
package com.limelight.preferences;

import static com.limelight.preferences.SettingsStructureTest.open;
import static com.limelight.preferences.SettingsStructureTest.settle;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.Manifest;
import android.app.Application;
import android.content.Context;
import android.media.AudioDeviceInfo;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.preference.Preference;
import android.preference.PreferenceManager;
import android.preference.TwoStatePreference;

import com.limelight.binding.audio.MicrophoneHandBackTest;
import com.limelight.binding.video.DecoderBenchmark;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.AudioDeviceInfoBuilder;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.List;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class MicPermissionRowTest {
    private static final List<String> givenBack = new ArrayList<>();

    /** Settings, without Android's own service behind the call and with the application's list of audio devices. */
    public static class Screen extends StreamSettings {
        @Override public Object getSystemService(String name) {
            return AUDIO_SERVICE.equals(name) ? getApplicationContext().getSystemService(name) : super.getSystemService(name);
        }

        @Override public void revokeSelfPermissionOnKill(String permission) {
            givenBack.add(permission);
        }
    }

    private Application app;

    @Before
    public void setUp() {
        app = RuntimeEnvironment.getApplication();
        givenBack.clear();
        MicrophoneHandBackTest.nothingRuns();
        shadowOf(app).grantPermissions(Manifest.permission.RECORD_AUDIO);
        AudioDeviceInfo earbuds = AudioDeviceInfoBuilder.newBuilder().setType(AudioDeviceInfo.TYPE_BLE_HEADSET).build();
        // Settings reads the channels too; Android always has these lists, the builder leaves them out.
        Object port = ReflectionHelpers.getField(earbuds, "mPort");
        ReflectionHelpers.setField(port, "mChannelMasks", new int[] {AudioFormat.CHANNEL_OUT_STEREO});
        ReflectionHelpers.setField(port, "mChannelIndexMasks", new int[0]);
        shadowOf((AudioManager) app.getSystemService(Context.AUDIO_SERVICE)).setOutputDevices(List.of(earbuds));
        forwarding(true);
    }

    @After
    public void tearDown() {
        MicrophoneHandBackTest.nothingRuns();
    }

    private void forwarding(boolean on) {
        PreferenceManager.getDefaultSharedPreferences(app).edit()
                .putBoolean(PreferenceConfiguration.ENABLE_MIC_PREF_STRING, on).commit();
    }

    private static Preference row(StreamSettings.SettingsFragment sound) {
        return sound.getPreferenceScreen().findPreference(SettingRules.MIC_HAND_BACK);
    }

    private static TwoStatePreference forwardingSwitch(StreamSettings.SettingsFragment sound) {
        return (TwoStatePreference) sound.findPreference(PreferenceConfiguration.ENABLE_MIC_PREF_STRING);
    }

    @Test
    public void switchingForwardingOffShowsTheRowAndItsPressGivesThePermissionBack() {
        try (ActivityController<Screen> controller = Robolectric.buildActivity(Screen.class).setup()) {
            StreamSettings.SettingsFragment sound = open(controller.get(), "audio");
            assertNull("forwarding is on", row(sound));
            forwardingSwitch(sound).setChecked(false);
            settle(controller.get());
            Preference row = row(sound);
            assertNotNull(row);
            assertFalse("not behind More", StreamSettings.foldsInSection(app, "audio", SettingRules.MIC_HAND_BACK));
            assertTrue("only the press does it", givenBack.isEmpty());
            row.getOnPreferenceClickListener().onPreferenceClick(row);
            assertEquals(List.of(Manifest.permission.RECORD_AUDIO), givenBack);
        }
    }

    @Test
    public void aStreamStartedMeanwhileTakesTheRowAway() {
        forwarding(false);
        try (ActivityController<Screen> controller = Robolectric.buildActivity(Screen.class).setup()) {
            StreamSettings.SettingsFragment sound = open(controller.get(), "audio");
            Preference row = row(sound);
            assertNotNull(row);
            DecoderBenchmark.setStreamActive(this, true);
            row.getOnPreferenceClickListener().onPreferenceClick(row);
            assertTrue(givenBack.isEmpty());
            assertNull(row(sound));
        }
    }

    @Test
    public void forwardingStaysOnWhileAndroidAsksAgainAndGoesOffAfterARefusal() {
        forwarding(false);
        try (ActivityController<Screen> controller = Robolectric.buildActivity(Screen.class).setup()) {
            Preference row = row(open(controller.get(), "audio"));
            row.getOnPreferenceClickListener().onPreferenceClick(row);
        }
        forwarding(true);
        shadowOf(app).denyPermissions(Manifest.permission.RECORD_AUDIO);
        try (ActivityController<Screen> controller = Robolectric.buildActivity(Screen.class).setup()) {
            StreamSettings.SettingsFragment sound = open(controller.get(), "audio");
            assertEquals(Manifest.permission.RECORD_AUDIO,
                    shadowOf(controller.get()).getLastRequestedPermission().requestedPermissions[0]);
            assertTrue("nobody refused yet", forwardingSwitch(sound).isChecked());
            controller.pause().resume();
            assertFalse("Android's question was answered with no", forwardingSwitch(sound).isChecked());
        }
    }
}
