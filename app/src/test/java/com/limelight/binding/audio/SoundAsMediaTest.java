/** Tests "Play sound as media": all three places that tell Android what the stream's sound is, with the switch and without. */
package com.limelight.binding.audio;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;
import android.media.AudioAttributes;
import android.media.AudioDeviceInfo;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioTrack;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.shadows.AudioDeviceInfoBuilder;
import org.robolectric.shadows.ShadowAudioManager;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.List;

/** nightjar#441: Android opens LE Audio earbuds' microphone for game sound, never for media. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class,
        shadows = {com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class, SoundAsMediaTest.NativeOutput.class,
                SoundAsMediaTest.Routes.class},
        instrumentedPackages = "com.limelight.nvstream.jni")
public class SoundAsMediaTest {
    private static final int FLAG_DEEP_BUFFER = 0x200;

    /** AAudio's native side, which only notes what it was asked for (aaudio_output_test.c has the rest). */
    @Implements(AndroidAudioRenderer.class)
    public static class NativeOutput {
        static final List<Boolean> media = new ArrayList<>();

        @Implementation
        protected static long nativeOpenAudio(int sampleRate, int channels, int channelMask, long concealer,
                                              int preferredDeviceId, boolean placed, boolean asMedia) {
            media.add(asMedia);
            return 0;
        }
    }

    /** A device that plays games on its speaker and media on the earbuds. */
    @Implements(AudioManager.class)
    public static class Routes extends ShadowAudioManager {
        @Implementation(minSdk = 33)
        @Override
        protected List<AudioDeviceInfo> getAudioDevicesForAttributes(AudioAttributes attributes) {
            return List.of(AudioDeviceInfoBuilder.newBuilder().setType(attributes.getUsage() == AudioAttributes.USAGE_MEDIA
                    ? AudioDeviceInfo.TYPE_BLE_HEADSET : AudioDeviceInfo.TYPE_BUILTIN_SPEAKER).build());
        }
    }

    private final Context app = RuntimeEnvironment.getApplication();

    @Before
    public void forget() {
        NativeOutput.media.clear();
    }

    private AndroidAudioRenderer renderer(boolean asMedia) {
        return new AndroidAudioRenderer(app, false, null, "auto", asMedia);
    }

    @Test
    public void lowLatencySoundIsOpenedAsAsked() {
        renderer(false).openNativeStream(0);
        renderer(true).openNativeStream(0);
        assertEquals(List.of(false, true), NativeOutput.media);
    }

    @Test
    public void everyTrackPlaysAsAsked() {
        for (int channels : new int[] {AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.CHANNEL_OUT_5POINT1}) {
            for (boolean lowLatency : new boolean[] {false, true}) {
                assertEquals(AudioAttributes.USAGE_GAME, renderer(false)
                        .createAudioTrack(channels, 48000, 19200, lowLatency).getAudioAttributes().getUsage());
                assertEquals(AudioAttributes.USAGE_MEDIA, renderer(true)
                        .createAudioTrack(channels, 48000, 19200, lowLatency).getAudioAttributes().getUsage());
            }
        }
    }

    /** What Android itself made of a new track's attributes. */
    private static boolean savesPower(AudioTrack track) {
        AudioAttributes used = ReflectionHelpers.getField(track, "mAttributes");
        return (ReflectionHelpers.<Integer>callInstanceMethod(used, "getAllFlags") & FLAG_DEEP_BUFFER) != 0;
    }

    @Test
    @Config(sdk = {28, 33})
    public void aLongBufferPlayedAsMediaDoesNotGoToThePowerSavingOutput() {
        int halfASecond = 48000 * 2 * 2 / 2;
        AudioTrack plainMedia = new AudioTrack.Builder()
                .setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build())
                .setAudioFormat(new AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(48000)
                        .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build())
                .setBufferSizeInBytes(halfASecond).build();
        assertTrue("Android's rule this is about", savesPower(plainMedia));
        assertFalse(savesPower(renderer(true)
                .createAudioTrack(AudioFormat.CHANNEL_OUT_STEREO, 48000, halfASecond, false)));
        assertFalse(savesPower(renderer(true)
                .createAudioTrack(AudioFormat.CHANNEL_OUT_5POINT1, 48000, halfASecond * 3, false)));
    }

    @Test
    public void spatialSoundAsksAndroidAboutTheSoundThatPlays() {
        int kinds = SpatialSound.SPEAKERS | SpatialSound.HEADPHONES;
        assertEquals(SpatialSound.SPEAKERS, new SpatialSound(app, "auto", false).refresh() & kinds);
        assertEquals(SpatialSound.HEADPHONES, new SpatialSound(app, "auto", true).refresh() & kinds);
    }

    @Test
    public void theProblemReportNamesTheSwitchOnlyWhileItIsOn() {
        assertFalse(renderer(false).outputDetails().contains("asMedia"));
        assertTrue(renderer(true).outputDetails().contains(", asMedia=true, "));
    }
}
