package com.limelight.binding.audio;

import android.annotation.SuppressLint;
import android.content.Context;
import android.media.AudioAttributes;
import android.media.AudioDeviceCallback;
import android.media.AudioDeviceInfo;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.Spatializer;
import android.os.Build;
import android.os.Handler;

import androidx.annotation.RequiresApi;

import com.limelight.LimeLog;
import com.limelight.R;
import com.limelight.nativeapi.NativeAudio;
import com.limelight.nvstream.http.HostCapabilities;
import com.limelight.nvstream.jni.MoonBridge;
import com.limelight.nvstream.jni.NightjarPolicyJni;

import java.util.List;
import java.util.function.IntPredicate;
import java.util.function.IntSupplier;

/**
 * One stream's spatial sound: asks Android whether it places surround around the listener on the
 * output in use ({@link Spatializer}), and takes the shared rule's answer
 * ({@code nightjar_policy::spatial_sound}) to what the stream asks the PC for. Android does the
 * rendering and the head tracking itself, for 5.1 and more from a normal {@code AudioTrack}.
 */
public final class SpatialSound {
    /** The device's answer in bits, as protocol/android's spatial_sound.rs reads it. */
    static final int SPEAKERS = 1, HEADPHONES = 2, RENDERS = 4, HEIGHT = 8, HEAD_TRACKING = 16;

    public static final int BY_NOBODY = 0, BY_DEVICE = 1, BY_PC = 2;
    /** {@link #state}: the places of {@code State::ALL}. */
    public static final int STATE_OFF = 0, STATE_DEVICE = 1, STATE_DEVICE_HEAD_TRACKING = 2, STATE_PC = 3,
            STATE_NOT_HERE = 4, STATE_NEXT_STREAM = 5;

    private static final int PC_CHOSEN = 0x100, PC_ON = 0x200;

    private final IntSupplier device;
    private boolean pcSurround, pc714;
    // now: the device's answer when it was last asked; followed: the one the PC's rendering was last fitted to
    private int plan, channels, now, followed;
    // wrote: the PC's headphone surround was last switched by following the output; chosen: by the player, -1 not yet
    private boolean wrote;
    private int chosen = -1;

    public SpatialSound(Context context, String outputPreference) {
        this(() -> read(context, outputPreference));
    }

    /** With a device's answers of the test's choosing. */
    SpatialSound(IntSupplier device) {
        this.device = device;
    }

    /** Decides the stream before its launch; returns the channels to ask for. */
    public synchronized MoonBridge.AudioConfiguration plan(MoonBridge.AudioConfiguration chosen, HostCapabilities caps) {
        pcSurround = caps.has(HostCapabilities.Feature.HEADPHONE_SURROUND);
        pc714 = caps.has(HostCapabilities.Feature.SURROUND_714);
        int answer = refresh();
        followed = answer;
        plan = NightjarPolicyJni.spatialSoundPlan(true, answer, pcSurround, pc714);
        int asked = plan >> 4 & 0xF;
        channels = asked == 0 ? chosen.channelCount : asked;
        LimeLog.info("Spatial sound: " + describe(answer) + "; " + switch (by()) {
            case BY_DEVICE -> "this device renders " + channels + " channels";
            case BY_PC -> "the PC renders for headphones";
            default -> pcSurround ? "nobody, as on any stream" : "nobody, and the PC offers no headphone surround";
        });
        return switch (asked) {
            case 2 -> new MoonBridge.AudioConfiguration(2, 0x3);
            case 8 -> new MoonBridge.AudioConfiguration(8, 0x63F);
            case Surround714.CHANNELS -> new MoonBridge.AudioConfiguration(Surround714.CHANNELS, 0xF63F);
            default -> chosen;
        };
    }

    /** Asks the device again; the system answers through its services, so not on the UI thread. */
    public int refresh() {
        int answer = device.getAsInt();
        synchronized (this) {
            now = answer;
        }
        return answer;
    }

    public synchronized int by() {
        return plan & 3;
    }

    /** What the launch says about the PC's headphone surround; null leaves it to the PC. */
    public synchronized Boolean headphoneSurround() {
        return (plan & PC_CHOSEN) == 0 ? null : (Boolean) ((plan & PC_ON) != 0);
    }

    /** What the player reads now. {@code reason}: why the PC doesn't apply its headphone surround; null when it does. */
    synchronized int state(boolean pcOn, String reason) {
        return NightjarPolicyJni.spatialSoundState(true, channels, now, pcSurround, pc714, pcOn, reason);
    }

    /** What the player reads, from the PC's last word on its headphone surround; null before it answered. */
    public int state(NativeAudio.Setting surround) {
        return surround == null ? state(by() == BY_PC, null) : state(Boolean.TRUE.equals(surround.value), surround.reason);
    }

    /**
     * The PC's headphone surround to write after the output changed and {@link #refresh}; null leaves it. Asks again
     * until {@link #followed} says the PC took it.
     */
    public synchronized Boolean follow(boolean pcOn) {
        return asSwitch(NightjarPolicyJni.spatialSoundFollow(by(), followed, now, pcOn));
    }

    /** The PC's rendering fits the output now; {@code written}: it had to be switched for that. */
    public synchronized void followed(boolean written) {
        followed = now;
        wrote |= written;
    }

    /** The player switched the PC's headphone surround in the menu, and the PC took it. */
    public synchronized void chose(boolean on) {
        chosen = on ? 1 : 0;
        wrote = false;
    }

    /** The PC's headphone surround to write as the stream ends; null leaves it. */
    public synchronized Boolean putBack() {
        return asSwitch(NightjarPolicyJni.spatialSoundPutBack(wrote, chosen));
    }

    private static Boolean asSwitch(int value) {
        return value < 0 ? null : (Boolean) (value == 1);
    }

    /** Calls {@code changed} on {@code handler} when outputs come and go; run the result to stop. */
    public static Runnable watch(Context context, Handler handler, Runnable changed) {
        AudioManager manager = (AudioManager) context.getSystemService(Context.AUDIO_SERVICE);
        if (manager == null) return () -> { };
        // Android routes a moment after it lists a device, and lists several at once.
        Runnable later = () -> {
            handler.removeCallbacks(changed);
            handler.postDelayed(changed, 500);
        };
        AudioDeviceCallback callback = new AudioDeviceCallback() {
            @Override public void onAudioDevicesAdded(AudioDeviceInfo[] added) { later.run(); }
            @Override public void onAudioDevicesRemoved(AudioDeviceInfo[] removed) { later.run(); }
        };
        manager.registerAudioDeviceCallback(callback, handler);
        return () -> {
            manager.unregisterAudioDeviceCallback(callback);
            handler.removeCallbacks(changed);
        };
    }

    /** The menu's line for a {@link #state}; null for none. */
    public static String text(android.content.res.Resources resources, int state) {
        return switch (state) {
            case STATE_DEVICE -> resources.getString(R.string.spatial_sound_device);
            case STATE_DEVICE_HEAD_TRACKING -> resources.getString(R.string.spatial_sound_head_tracking);
            case STATE_PC -> resources.getString(R.string.spatial_sound_pc);
            case STATE_NOT_HERE -> resources.getString(R.string.spatial_sound_not_here);
            case STATE_NEXT_STREAM -> resources.getString(R.string.spatial_sound_next_stream);
            default -> null;
        };
    }

    static String describe(int answer) {
        String output = (answer & HEADPHONES) != 0 ? "headphones" : (answer & SPEAKERS) != 0 ? "speakers" : "unknown output";
        return output + ((answer & RENDERS) == 0 ? ", Android doesn't render surround here"
                : ", Android renders surround" + ((answer & HEIGHT) != 0 ? " with height" : "")
                + ((answer & HEAD_TRACKING) != 0 ? ", head tracking available" : ""));
    }

    private static int read(Context context, String outputPreference) {
        AudioManager manager = (AudioManager) context.getSystemService(Context.AUDIO_SERVICE);
        if (manager == null) return 0;
        try {
            AudioDeviceInfo chosen = AudioOutputSupport.findPreferredOutputDevice(context, outputPreference);
            int[] routed = routedTypes(manager);
            int type = chosen != null ? chosen.getType() : routed.length > 0 ? routed[0] : 0;
            int answer = kind(type);
            // The system answers for the output it would pick itself.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S_V2 && (chosen == null || contains(routed, chosen.getType()))) {
                answer |= Rendering.read(manager.getSpatializer());
            }
            return answer;
        } catch (RuntimeException e) {
            LimeLog.warning("Spatial sound: the audio output could not be read: " + e.getMessage());
            return 0;
        }
    }

    private static boolean contains(int[] types, int wanted) {
        for (int type : types) if (type == wanted) return true;
        return false;
    }

    /** Where Android plays a game's sound now: its own answer from Android 13, else what is attached, headphones first. */
    private static int[] routedTypes(AudioManager manager) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            List<AudioDeviceInfo> devices = manager.getAudioDevicesForAttributes(gameAttributes());
            if (!devices.isEmpty()) return devices.stream().mapToInt(AudioDeviceInfo::getType).toArray();
        }
        AudioDeviceInfo[] outputs = manager.getDevices(AudioManager.GET_DEVICES_OUTPUTS);
        int[] types = new int[outputs.length];
        for (int i = 0; i < outputs.length; i++) types[i] = outputs[i].getType();
        return byPreference(types);
    }

    /** Headphones before speakers, as Android routes; an output of no known kind counts only alone. */
    static int[] byPreference(int[] types) {
        for (int wanted : new int[] {HEADPHONES, SPEAKERS}) {
            for (int type : types) if (kind(type) == wanted) return new int[] {type};
        }
        return types;
    }

    /** Bluetooth's music profile doesn't tell a speaker from headphones; Android's own spatial sound takes it for headphones too. */
    static int kind(int type) {
        switch (type) {
            case AudioDeviceInfo.TYPE_WIRED_HEADSET:
            case AudioDeviceInfo.TYPE_WIRED_HEADPHONES:
            case AudioDeviceInfo.TYPE_BLUETOOTH_A2DP:
            case AudioDeviceInfo.TYPE_BLUETOOTH_SCO:
            case 22: // USB headset
            case 23: // hearing aid
            case 26: // BLE headset
                return HEADPHONES;
            case AudioDeviceInfo.TYPE_BUILTIN_EARPIECE:
            case AudioDeviceInfo.TYPE_BUILTIN_SPEAKER:
            case AudioDeviceInfo.TYPE_HDMI:
            case AudioDeviceInfo.TYPE_HDMI_ARC:
            case AudioDeviceInfo.TYPE_DOCK:
            case AudioDeviceInfo.TYPE_FM:
            case AudioDeviceInfo.TYPE_AUX_LINE:
            case AudioDeviceInfo.TYPE_IP:
            case 24: // the speaker at a safe volume
            case 27: // BLE speaker
            case 29: // HDMI eARC
            case 30: // BLE broadcast
            case 31: // analog dock
                return SPEAKERS;
            default: // USB and line outputs: a DAC may drive either.
                return 0;
        }
    }

    private static AudioAttributes gameAttributes() {
        return AudioOutputSupport.pcmAttributes(false, false);
    }

    /** Apart from the class above, which older Android versions load too. */
    @RequiresApi(Build.VERSION_CODES.S_V2)
    static final class Rendering {
        private Rendering() {
        }

        static int read(Spatializer spatializer) {
            return bits(spatializer.getImmersiveAudioLevel(), spatializer.isAvailable(), spatializer.isEnabled(),
                    mask -> places(spatializer, mask), tracks(spatializer));
        }

        /** The decision {@link #read} makes from the system's answers, kept apart so it is testable. */
        static int bits(int level, boolean available, boolean enabled, IntPredicate places, boolean tracks) {
            if (level == Spatializer.SPATIALIZER_IMMERSIVE_LEVEL_NONE || !available || !enabled
                    || !places.test(AudioFormat.CHANNEL_OUT_7POINT1_SURROUND)) {
                return 0;
            }
            return RENDERS | (places.test(Surround714.channelMask()) ? HEIGHT : 0) | (tracks ? HEAD_TRACKING : 0);
        }

        private static boolean places(Spatializer spatializer, int mask) {
            return spatializer.canBeSpatialized(gameAttributes(), new AudioFormat.Builder()
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(48000).setChannelMask(mask).build());
        }

        @SuppressLint("NewApi") // The check is the version's.
        private static boolean tracks(Spatializer spatializer) {
            return Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && spatializer.isHeadTrackerAvailable();
        }
    }
}
