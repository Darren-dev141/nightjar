/** Tests {@link MicrophoneHandBack}: when Settings offers it, what the press does, and that a wanted microphone is asked for again. */
package com.limelight.binding.audio;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.Manifest;
import android.app.Activity;
import android.app.Application;
import android.content.Context;
import android.content.ContextWrapper;
import android.media.AudioDeviceInfo;
import android.media.AudioManager;
import android.preference.PreferenceManager;

import com.limelight.binding.video.DecoderBenchmark;
import com.limelight.mic.MicOnlyService;
import com.limelight.preferences.PreferenceConfiguration;
import com.limelight.workstation.WorkSessionController;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.shadow.api.Shadow;
import org.robolectric.shadows.AudioDeviceInfoBuilder;
import org.robolectric.shadows.ShadowActivity;
import org.robolectric.shadows.ShadowAppTask;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Set;

/** nightjar#441: only the person's press gives the microphone permission back, and never under something running. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class)
public class MicrophoneHandBackTest {
    private final List<String> givenBack = new ArrayList<>();
    /** The app's one task. Its Android type can't be named: the test sources have an ActivityManager of their own. */
    private final Object screens = ReflectionHelpers.callStaticMethod(ShadowAppTask.class, "newInstance");
    private Application real;
    private Context app;

    @Before
    public void setUp() {
        nothingRuns();
        real = RuntimeEnvironment.getApplication();
        shadowOf(real).grantPermissions(Manifest.permission.RECORD_AUDIO);
        app = new ContextWrapper(real) {
            @Override public void revokeSelfPermissionOnKill(String permission) {
                givenBack.add(permission);
            }
        };
        ReflectionHelpers.callInstanceMethod(Shadow.<Object>extract(real.getSystemService(Context.ACTIVITY_SERVICE)),
                "setAppTasks", ReflectionHelpers.ClassParameter.from(List.class, List.of(screens)));
        connect(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_BLE_HEADSET);
        forwarding(false);
    }

    @After
    public void tearDown() {
        nothingRuns();
    }

    /** Also forgets what other tests in this process left open. */
    public static void nothingRuns() {
        ReflectionHelpers.<Set<?>>getStaticField(DecoderBenchmark.class, "streams").clear();
        openWork().clear();
        micOnly(false);
    }

    private static Map<Object, Object> openWork() {
        return ReflectionHelpers.getStaticField(WorkSessionController.class, "ACTIVE_BY_STATE");
    }

    private void connect(int... types) {
        List<AudioDeviceInfo> devices = new ArrayList<>();
        for (int type : types) devices.add(AudioDeviceInfoBuilder.newBuilder().setType(type).build());
        shadowOf((AudioManager) real.getSystemService(Context.AUDIO_SERVICE)).setOutputDevices(devices);
    }

    private void forwarding(boolean on) {
        PreferenceManager.getDefaultSharedPreferences(real).edit()
                .putBoolean(PreferenceConfiguration.ENABLE_MIC_PREF_STRING, on).commit();
    }

    private static void micOnly(boolean running) {
        ReflectionHelpers.setStaticField(MicOnlyService.class, "running", running);
    }

    private boolean closed() {
        return Shadow.<ShadowAppTask>extract(screens).isFinishedAndRemoved();
    }

    private void takenByAndroid() {
        shadowOf(real).denyPermissions(Manifest.permission.RECORD_AUDIO);
    }

    /** What a screen coming to the front asks Android for. */
    private static ShadowActivity.PermissionsRequest resume(Activity screen) {
        MicrophoneHandBack.resumed(screen);
        return shadowOf(screen).getLastRequestedPermission();
    }

    @Test
    public void offeredWithLeAudioEarbudsWhileForwardingIsOff() {
        assertTrue(MicrophoneHandBack.offered(app));
        forwarding(true);
        assertFalse("forwarding needs it", MicrophoneHandBack.offered(app));
        forwarding(false);
        takenByAndroid();
        assertFalse("nothing to give back", MicrophoneHandBack.offered(app));
    }

    @Test
    public void notOfferedWithoutLeAudioEarbuds() {
        connect(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_BLUETOOTH_A2DP);
        assertFalse("classic Bluetooth", MicrophoneHandBack.offered(app));
        connect(AudioDeviceInfo.TYPE_BLE_SPEAKER);
        assertFalse("a speaker has no microphone channel", MicrophoneHandBack.offered(app));
    }

    @Test
    @Config(sdk = 32)
    public void notOfferedBeforeAndroid13() {
        assertFalse(MicrophoneHandBack.offered(app));
        assertFalse(MicrophoneHandBack.press(app));
        assertTrue(givenBack.isEmpty());
    }

    @Test
    public void thePressGivesItBackAndClosesTheScreens() {
        assertTrue(MicrophoneHandBack.press(app));
        assertEquals(List.of(Manifest.permission.RECORD_AUDIO), givenBack);
        assertTrue(closed());
    }

    @Test
    public void nothingHappensUnderAStream() {
        DecoderBenchmark.setStreamActive(this, true);
        refused();
    }

    @Test
    public void nothingHappensUnderMicrophoneOnly() {
        micOnly(true);
        refused();
    }

    @Test
    public void nothingHappensUnderWorkstation() {
        // WorkSessionAgentTakeoverTest covers that a real session counts.
        openWork().put(null, null);
        refused();
    }

    private void refused() {
        assertFalse(MicrophoneHandBack.offered(app));
        assertFalse(MicrophoneHandBack.press(app));
        assertTrue(givenBack.isEmpty());
        assertFalse(closed());
    }

    @Test
    public void forwardingTurnedOnAfterThePressIsAskedForOnce() {
        MicrophoneHandBack.press(app);
        forwarding(true);
        takenByAndroid();
        Activity screen = Robolectric.setupActivity(Activity.class);
        assertArrayEquals(new String[] {Manifest.permission.RECORD_AUDIO}, resume(screen).requestedPermissions);
        assertTrue("no refusal yet", MicrophoneHandBack.isAsking());

        // The answer was no: the next screen neither asks nor holds the switch.
        Activity next = Robolectric.setupActivity(Activity.class);
        assertNull(resume(next));
        assertFalse(MicrophoneHandBack.isAsking());
    }

    @Test
    public void withoutAPressAWithdrawnPermissionIsNotAskedFor() {
        forwarding(true);
        takenByAndroid();
        assertNull(resume(Robolectric.setupActivity(Activity.class)));
        assertFalse(MicrophoneHandBack.isAsking());
    }

    @Test
    public void withForwardingStillOffNothingIsAskedAndThePressIsForgotten() {
        MicrophoneHandBack.press(app);
        takenByAndroid();
        assertNull(resume(Robolectric.setupActivity(Activity.class)));

        // Allowed again for forwarding, then withdrawn in Android's settings: that is a refusal.
        forwarding(true);
        assertNull(resume(Robolectric.setupActivity(Activity.class)));
        assertFalse(MicrophoneHandBack.isAsking());
    }

    @Test
    public void aScreenOpenedBeforeAndroidTookItKeepsThePressInMind() {
        MicrophoneHandBack.press(app);
        assertNull(resume(Robolectric.setupActivity(Activity.class)));
        forwarding(true);
        takenByAndroid();
        assertArrayEquals(new String[] {Manifest.permission.RECORD_AUDIO},
                resume(Robolectric.setupActivity(Activity.class)).requestedPermissions);
    }
}
