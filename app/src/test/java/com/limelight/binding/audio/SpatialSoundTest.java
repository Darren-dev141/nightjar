package com.limelight.binding.audio;

import android.app.Application;
import android.media.AudioAttributes;
import android.media.AudioDeviceInfo;
import android.media.AudioFormat;
import android.media.Spatializer;

import com.limelight.R;
import com.limelight.nvstream.http.HostCapabilities;
import com.limelight.nvstream.http.TestHosts;
import com.limelight.nvstream.jni.MoonBridge;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import static com.limelight.binding.audio.SpatialSound.*;
import static org.junit.Assert.*;

/** {@link SpatialSound}: what Android's answers make of a stream, and that no answer breaks one. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class SpatialSoundTest {
    private static final MoonBridge.AudioConfiguration STEREO = new MoonBridge.AudioConfiguration(2, 0x3);
    private static final HostCapabilities RUBYLIGHT = SpatialSoundFakes.rubylight();
    private static final HostCapabilities SUNSHINE = TestHosts.fixture("sunshine-serverinfo.xml");

    private int device;

    private SpatialSound planned(int device, HostCapabilities host, int channels, int mask) {
        this.device = device;
        SpatialSound sound = new SpatialSound(() -> this.device);
        MoonBridge.AudioConfiguration asked = sound.plan(STEREO, host);
        assertEquals(channels, asked.channelCount);
        assertEquals(mask, asked.channelMask);
        return sound;
    }

    @Test public void aDeviceThatRendersGetsTheChannelsOnAnyHost() {
        SpatialSound sound = planned(HEADPHONES | RENDERS, SUNSHINE, 8, 0x63F);
        assertEquals(BY_DEVICE, sound.by());
        assertNull("Sunshine has no such switch", sound.headphoneSurround());
        assertEquals(STATE_DEVICE, sound.state(false, null));
        // The same headphones unplugged: the speakers play on and nothing is claimed.
        device = SPEAKERS;
        sound.refresh();
        assertEquals(STATE_NOT_HERE, sound.state(false, null));
        assertNull(sound.follow(false, true));
    }

    @Test public void otherHeadphonesGetThePcsRendering() {
        SpatialSound sound = planned(HEADPHONES, RUBYLIGHT, 2, 0x3);
        assertEquals(BY_PC, sound.by());
        assertEquals(Boolean.TRUE, sound.headphoneSurround());
        assertEquals("before the PC answers", STATE_PC, sound.state((com.limelight.nativeapi.NativeAudio.Setting) null));
        assertEquals("switched off in the menu", STATE_NEXT_STREAM, sound.state(false, null));
        assertEquals(STATE_NEXT_STREAM, sound.state(true, com.limelight.nativeapi.NativeAudio.NEXT_STREAM));
        // A new stream changes nothing about the PC's stereo output, so none is promised.
        assertEquals(STATE_NOT_HERE, sound.state(true, "stereo_endpoint"));
        device = SPEAKERS;
        sound.refresh();
        assertEquals(Boolean.FALSE, sound.follow(true, true));
        sound.followed();
        assertNull("switched on again in the menu", sound.follow(true, true));
        assertEquals(STATE_NOT_HERE, sound.state(true, null));
        // Headphones Android renders for don't get the PC's rendering on top, now or later.
        device = HEADPHONES;
        sound.refresh();
        assertEquals(Boolean.TRUE, sound.follow(false, true));
        sound.followed();
        device = HEADPHONES | RENDERS;
        sound.refresh();
        assertEquals(Boolean.FALSE, sound.follow(true, true));
        assertEquals(STATE_NEXT_STREAM, sound.state(true, null));
        // This device's own rendering keeps the PC's off, even where the PC has it on for every stream.
        assertEquals(Boolean.FALSE, planned(HEADPHONES | RENDERS, RUBYLIGHT, 8, 0x63F).headphoneSurround());
    }

    @Test public void heightChannelsNeedBothSides() {
        planned(HEADPHONES | RENDERS | HEIGHT, RUBYLIGHT, 12, 0xF63F);
        planned(HEADPHONES | RENDERS | HEIGHT, SUNSHINE, 8, 0x63F);
        planned(HEADPHONES | RENDERS, RUBYLIGHT, 8, 0x63F);
    }

    @Test public void withoutAnyoneToPlaceItTheChosenChannelsStay() {
        for (int answer : new int[] {0, SPEAKERS, HEADPHONES}) {
            this.device = answer;
            SpatialSound sound = new SpatialSound(() -> this.device);
            assertSame(STEREO, sound.plan(STEREO, SUNSHINE));
            assertEquals(BY_NOBODY, sound.by());
            assertNull(sound.headphoneSurround());
        }
    }

    @Test public void everyStateHasAText() {
        android.content.res.Resources resources = RuntimeEnvironment.getApplication().getResources();
        assertNull(SpatialSound.text(resources, STATE_OFF));
        java.util.Set<String> texts = new java.util.HashSet<>();
        for (int state = STATE_DEVICE; state <= STATE_NEXT_STREAM; state++) texts.add(SpatialSound.text(resources, state));
        assertFalse(texts.contains(null));
        assertEquals(5, texts.size());
        assertEquals(resources.getString(R.string.spatial_sound_pc), SpatialSound.text(resources, STATE_PC));
    }

    @Test public void theOutputInUseIsHeadphonesBeforeSpeakers() {
        int speaker = AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, buds = AudioDeviceInfo.TYPE_BLUETOOTH_A2DP;
        assertArrayEquals(new int[] {buds}, SpatialSound.byPreference(new int[] {speaker, buds}));
        assertArrayEquals(new int[] {speaker}, SpatialSound.byPreference(new int[] {speaker, AudioDeviceInfo.TYPE_USB_DEVICE}));
        assertEquals(HEADPHONES, SpatialSound.kind(26));
        assertEquals(SPEAKERS, SpatialSound.kind(AudioDeviceInfo.TYPE_HDMI));
        assertEquals("a USB DAC may drive either", 0, SpatialSound.kind(AudioDeviceInfo.TYPE_USB_DEVICE));
    }

    @Test public void eachRefusalOfTheSystemMeansItDoesNotRender() {
        int multichannel = Spatializer.SPATIALIZER_IMMERSIVE_LEVEL_MULTICHANNEL;
        java.util.function.IntPredicate surround = mask -> mask == AudioFormat.CHANNEL_OUT_7POINT1_SURROUND;
        assertEquals(RENDERS, Rendering.bits(multichannel, true, true, surround, false));
        assertEquals(RENDERS | HEIGHT, Rendering.bits(multichannel, true, true, mask -> true, false));
        assertEquals(RENDERS | HEAD_TRACKING, Rendering.bits(multichannel, true, true, surround, true));
        assertEquals(0, Rendering.bits(Spatializer.SPATIALIZER_IMMERSIVE_LEVEL_NONE, true, true, surround, true));
        assertEquals(0, Rendering.bits(multichannel, false, true, surround, true));
        assertEquals("switched off in Android's settings", 0, Rendering.bits(multichannel, true, false, surround, true));
        assertEquals(0, Rendering.bits(multichannel, true, true, mask -> false, true));
    }

    @Test @Config(sdk = 29) public void anOlderAndroidIsAskedNothingItDoesNotKnow() {
        SpatialSound sound = new SpatialSound(RuntimeEnvironment.getApplication(), "auto", false);
        assertEquals(0, sound.refresh() & (RENDERS | HEIGHT | HEAD_TRACKING));
    }

    @Test public void thePcsStereoIsMarkedAsPlacedAndOtherSoundIsNot() {
        AudioAttributes placed = AudioOutputSupport.createPcmTrack(AudioFormat.CHANNEL_OUT_STEREO, 48000, 4096,
                false, false, true, false).getAudioAttributes();
        assertTrue(placed.isContentSpatialized());
        assertEquals(AudioAttributes.SPATIALIZATION_BEHAVIOR_NEVER, placed.getSpatializationBehavior());
        assertEquals(AudioAttributes.USAGE_GAME, placed.getUsage());
        AudioAttributes plain = AudioOutputSupport.createPcmTrack(AudioFormat.CHANNEL_OUT_STEREO, 48000, 4096,
                false, false, false, false).getAudioAttributes();
        assertFalse(plain.isContentSpatialized());
        assertEquals(AudioOutputSupport.pcmAttributes(false, false, false), plain);
    }
}
