/** Tests the Sound section with real audio devices: "Play sound as media" for LE Audio earbuds, and the microphone switch. */
package com.limelight.preferences;

import static com.limelight.preferences.SettingsStructureTest.open;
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
import android.preference.PreferenceManager;
import android.preference.TwoStatePreference;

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

/** nightjar#441. The rule for all such rows is in SettingsHideTest. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class SoundAsMediaRowTest {
    private static final String KEY = PreferenceConfiguration.SOUND_AS_MEDIA_PREF_STRING;

    /** Settings with the application's list of audio devices. */
    public static class Screen extends StreamSettings {
        @Override public Object getSystemService(String name) {
            return AUDIO_SERVICE.equals(name) ? getApplicationContext().getSystemService(name) : super.getSystemService(name);
        }
    }

    private Application app;

    @Before
    public void setUp() {
        app = RuntimeEnvironment.getApplication();
    }

    @After
    public void clear() {
        PreferenceManager.getDefaultSharedPreferences(app).edit().clear().commit();
    }

    private void connect(int... types) {
        List<AudioDeviceInfo> devices = new ArrayList<>();
        for (int type : types) {
            AudioDeviceInfo device = AudioDeviceInfoBuilder.newBuilder().setType(type).build();
            // Settings reads the channels too; Android always has these lists, the builder leaves them out.
            Object port = ReflectionHelpers.getField(device, "mPort");
            ReflectionHelpers.setField(port, "mChannelMasks", new int[] {AudioFormat.CHANNEL_OUT_STEREO});
            ReflectionHelpers.setField(port, "mChannelIndexMasks", new int[0]);
            devices.add(device);
        }
        shadowOf((AudioManager) app.getSystemService(Context.AUDIO_SERVICE)).setOutputDevices(devices);
    }

    private TwoStatePreference shown(String key) {
        try (ActivityController<Screen> controller = Robolectric.buildActivity(Screen.class).setup()) {
            return (TwoStatePreference) open(controller.get(), "audio").getPreferenceScreen().findPreference(key);
        }
    }

    @Test
    public void onlyLeAudioEarbudsShowTheRowAndItIsOffAndNotBehindMore() {
        connect(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_BLUETOOTH_A2DP);
        assertNull("classic Bluetooth", shown(KEY));
        connect(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_BLE_SPEAKER);
        assertNull("a speaker has no microphone channel", shown(KEY));
        connect(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_BLE_HEADSET);
        TwoStatePreference row = shown(KEY);
        assertNotNull(row);
        assertFalse(row.isChecked());
        assertFalse(StreamSettings.foldsInSection(app, "audio", KEY));
    }

    @Test
    public void switchedOnItStaysInTheListWithoutTheEarbuds() {
        connect(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER);
        PreferenceManager.getDefaultSharedPreferences(app).edit().putBoolean(KEY, true).commit();
        assertTrue(shown(KEY).isChecked());
    }

    @Test
    public void theMicrophoneSwitchGoesOffWhenAndroidTookThePermission() {
        connect(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER);
        String mic = PreferenceConfiguration.ENABLE_MIC_PREF_STRING;
        PreferenceManager.getDefaultSharedPreferences(app).edit().putBoolean(mic, true).commit();
        shadowOf(app).grantPermissions(Manifest.permission.RECORD_AUDIO);
        assertTrue(shown(mic).isChecked());
        shadowOf(app).denyPermissions(Manifest.permission.RECORD_AUDIO);
        assertFalse(shown(mic).isChecked());
    }
}
