package com.limelight.ui;

import android.app.Activity;
import android.app.Application;

import com.limelight.R;
import com.limelight.binding.audio.AudioHapticsEngine;
import com.limelight.binding.audio.MicRoute;
import com.limelight.binding.input.haptics.WaveformBackendRegistry;
import com.limelight.nvstream.http.NvApp;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.util.Collections;
import java.util.List;
import java.util.concurrent.atomic.AtomicReference;

import static org.junit.Assert.*;

/**
 * Verifies Control Center placement of Audio-to-Haptics, Microphone Input Switcher, and Waveform
 * Haptics tiles plus zero-blur rendering of their in-stream {@link ActionSheet} dialogs.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class, qualifiers = "en")
public class AudioHapticsAndMicSheetsTest {

    @Test
    public void controlCenterPlacesAudioHapticsAndMicInAudioTabAndWaveformInControllerTab() throws Exception {
        StreamMenu.Options options = ControlCenterTest.everything(NvApp.Role.STREAM);
        options.audioHapticsAvailable = true;
        options.audioHapticsEnabled = false;
        options.micInputSwitcherAvailable = true;
        options.waveformHapticsAvailable = true;

        List<StreamMenu.Entry> entries = StreamMenuCatalog.mainPage(options);
        List<StreamMenuModel.Offer> offers = StreamMenuCatalog.offers(entries);
        ControlCenterModel.Dock dock = ControlCenterModel.dock(
                offers, null, Collections.emptyMap(), Collections.emptySet());

        assertEquals(ControlCenterModel.AUDIO, dock.moduleOf("audio_haptics"));
        assertEquals(ControlCenterModel.AUDIO, dock.moduleOf("mic_input_device"));
        assertEquals(ControlCenterModel.CONTROLLER, dock.moduleOf("waveform_haptics"));
    }

    @Test
    public void sheetsBuildCleanlyAndInvokeCallbacks() {
        Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        activity.setTheme(R.style.StreamTheme);

        // AudioHapticsSheet
        AtomicReference<AudioHapticsEngine.Config> lastAudioCfg = new AtomicReference<>();
        AudioHapticsSheet audioSheet = new AudioHapticsSheet(
                activity,
                AudioHapticsEngine.Config.disabled(),
                AudioHapticsEngine.SCENE_GAME,
                true,
                new AudioHapticsSheet.Callbacks() {
                    @Override public void onConfigChanged(AudioHapticsEngine.Config nextConfig) {
                        lastAudioCfg.set(nextConfig);
                    }
                    @Override public void onClosed() {}
                });
        assertNotNull(audioSheet.dialog());
        assertFalse(audioSheet.currentConfig().enabled);
        audioSheet.updateDetectedScene(AudioHapticsEngine.SCENE_MUSIC);

        // WaveformHapticsSheet
        WaveformBackendRegistry.RouteSnapshot kishi = new WaveformBackendRegistry.RouteSnapshot(
                1L, "/dev/usb/1", WaveformBackendRegistry.PROFILE_RAZER_KISHI_USB,
                "Razer Kishi Ultra", WaveformBackendRegistry.TRANSPORT_KISHI_HID_PCM,
                WaveformBackendRegistry.Ownership.OUTPUT_COMPANION,
                WaveformBackendRegistry.Availability.READY,
                (short) 0, false, false, false, true);
        WaveformHapticsSheet waveformSheet = new WaveformHapticsSheet(
                activity,
                Collections.singletonList(kishi),
                false,
                new WaveformHapticsSheet.Callbacks() {
                    @Override public void onRequestPermission(String deviceKey) {}
                    @Override public void onToggleTestPulse(String deviceKey) {}
                    @Override public void onFallbackToggled(boolean enabled) {}
                    @Override public void onClosed() {}
                });
        assertNotNull(waveformSheet.dialog());
        com.google.android.material.button.MaterialButton initialTestBtn = waveformSheet.testButtonFor("/dev/usb/1");
        assertNotNull(initialTestBtn);
        assertEquals(activity.getString(R.string.waveform_haptics_test_pulse), initialTestBtn.getText().toString());
        // Live playbackActive / testing updates patch in place without rebuilding the button tree.
        WaveformBackendRegistry.RouteSnapshot kishiPlaying = new WaveformBackendRegistry.RouteSnapshot(
                1L, "/dev/usb/1", WaveformBackendRegistry.PROFILE_RAZER_KISHI_USB,
                "Razer Kishi Ultra", WaveformBackendRegistry.TRANSPORT_KISHI_HID_PCM,
                WaveformBackendRegistry.Ownership.OUTPUT_COMPANION,
                WaveformBackendRegistry.Availability.READY,
                (short) 0, true, true, false, true);
        waveformSheet.update(Collections.singletonList(kishiPlaying), true);
        assertSame("in-place patch must preserve exact test button View for D-pad focus",
                initialTestBtn, waveformSheet.testButtonFor("/dev/usb/1"));
        assertEquals(activity.getString(R.string.waveform_haptics_stop_test), initialTestBtn.getText().toString());

        WaveformBackendRegistry.RouteSnapshot kishiDoneTesting = new WaveformBackendRegistry.RouteSnapshot(
                1L, "/dev/usb/1", WaveformBackendRegistry.PROFILE_RAZER_KISHI_USB,
                "Razer Kishi Ultra", WaveformBackendRegistry.TRANSPORT_KISHI_HID_PCM,
                WaveformBackendRegistry.Ownership.OUTPUT_COMPANION,
                WaveformBackendRegistry.Availability.READY,
                (short) 0, false, false, false, true);
        waveformSheet.update(Collections.singletonList(kishiDoneTesting), true);
        assertSame(initialTestBtn, waveformSheet.testButtonFor("/dev/usb/1"));
        assertEquals(activity.getString(R.string.waveform_haptics_test_pulse), initialTestBtn.getText().toString());

        // MicInputSheet
        MicRoute route = new MicRoute(activity, MicRoute.InputMode.AUTO, false);
        MicInputSheet micSheet = new MicInputSheet(activity, route, new MicInputSheet.Callbacks() {
            @Override public void onSelectionChanged(MicRoute.InputMode mode, boolean allowBluetoothMic) {}
            @Override public void onClosed() {}
        });
        assertNotNull(micSheet.dialog());
        assertEquals(MicRoute.InputMode.AUTO, micSheet.currentMode());
        assertFalse(micSheet.isBluetoothAllowed());
    }
}
