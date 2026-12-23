/**
 * Wired Xbox controllers that Android runs but can't make vibrate: which ones they are, and whether the person wants
 * Nightjar to run them itself while a stream plays.
 */
package com.limelight.binding.input.driver;

import android.content.Context;
import android.content.SharedPreferences;
import android.hardware.usb.UsbConstants;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbManager;
import android.os.Build;
import android.os.VibratorManager;
import android.view.InputDevice;
import android.view.KeyEvent;

import com.limelight.LimeLog;
import com.limelight.binding.input.ControllerButtonMap;
import com.limelight.binding.input.haptics.GameSirRumbleChoice;
import com.limelight.binding.input.haptics.WaveformBackendRegistry;
import com.limelight.binding.usb.UsbForwarding;
import com.limelight.nvstream.jni.MoonBridge;
import com.limelight.preferences.PreferenceConfiguration;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.function.Predicate;

/**
 * Many Android kernels run wired Xbox controllers without their motors (xpad built without force feedback), so Android
 * reports no vibrator for them. {@link UsbDriverService} can run such a controller itself, as "Always use the USB driver"
 * does, but only during a stream and only after a yes, kept here by model. Everything Android's way has and ours doesn't
 * keeps a controller with Android: paddles, a Share or mapped button we don't read, sound over the same cable.
 */
public final class WiredXboxRumble {
    static final String PREFS = "WiredXboxRumble";

    /** What the person said about a model. */
    public enum Answer { UNASKED, YES, NO }

    /** Puts the question to the person; the stream does. Called on the main thread, perhaps more than once. */
    public interface Asker {
        void ask(UsbDevice device);
    }

    private WiredXboxRumble() {}

    private static String key(int vendorId, int productId) {
        return String.format(Locale.ROOT, "%04x:%04x", vendorId, productId);
    }

    static String key(UsbDevice device) {
        return key(device.getVendorId(), device.getProductId());
    }

    private static SharedPreferences prefs(Context context) {
        return context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    /** A wired Xbox controller one of our drivers can run. */
    static boolean isWiredXbox(UsbDevice device) {
        return XboxOneController.canClaimDevice(device) || Xbox360Controller.canClaimDevice(device);
    }

    public static Answer answer(Context context, UsbDevice device) {
        String key = key(device);
        SharedPreferences prefs = prefs(context);
        return !prefs.contains(key) ? Answer.UNASKED : prefs.getBoolean(key, false) ? Answer.YES : Answer.NO;
    }

    /** Keeps the answer for every controller of this model, on this device alone. */
    public static void remember(Context context, UsbDevice device, boolean yes) {
        prefs(context).edit().putBoolean(key(device), yes).apply();
        LimeLog.info("Controller rumble: wired Xbox controller " + key(device)
                + (yes ? " is run by Nightjar while a stream plays" : " stays with Android"));
    }

    /** Whether Android runs this controller without vibration and Nightjar could do it instead, with nothing lost. */
    public static boolean applies(Context context, UsbDevice device, PreferenceConfiguration config) {
        return couldVibrate(context, device, config)
                && !hasOtherWay(context, device)
                && keepsButtonsAndSound(context, device);
    }

    /** Whether Android runs this controller without vibration and one of our drivers would give it some. */
    private static boolean couldVibrate(Context context, UsbDevice device, PreferenceConfiguration config) {
        return device != null && config != null && config.usbDriver && !config.bindAllUsb
                && isWiredXbox(device)
                && !UsbForwarding.isForwardingDevice(device)
                && !(config.usbForwarding && UsbForwarding.isAutoForwarded(context, device))
                && androidCannotVibrate(device);
    }

    /** The answer was yes and it still applies. */
    public static boolean isWanted(Context context, UsbDevice device, PreferenceConfiguration config) {
        return answer(context, device) == Answer.YES && applies(context, device, config);
    }

    /** The attached controller behind {@code shown} that this is about, or null. */
    public static UsbDevice find(Context context, UsbManager usbManager, InputDevice shown,
                                 PreferenceConfiguration config) {
        return find(usbManager, shown, device -> applies(context, device, config));
    }

    /**
     * Whether only "Always use the USB driver" makes the controller behind {@code shown} vibrate: something of it would
     * get lost on our way, so the stream doesn't offer it, or its motors play sound effects alone.
     */
    public static boolean needsAlwaysUsb(Context context, UsbManager usbManager, InputDevice shown,
                                         PreferenceConfiguration config) {
        return find(usbManager, shown, device -> couldVibrate(context, device, config)
                && !applies(context, device, config) && !GameSirRumbleChoice.supports(context, device)) != null;
    }

    private static UsbDevice find(UsbManager usbManager, InputDevice shown, Predicate<UsbDevice> fits) {
        if (usbManager == null || shown == null) return null;
        try {
            for (UsbDevice device : usbManager.getDeviceList().values()) {
                if (device.getVendorId() == shown.getVendorId() && device.getProductId() == shown.getProductId()
                        && fits.test(device)) {
                    return device;
                }
            }
        } catch (RuntimeException e) {
            LimeLog.warning("USB devices could not be listed for rumble: " + e.getMessage());
        }
        return null;
    }

    /** Android's own entries for controllers of this model. */
    static List<InputDevice> listed(UsbDevice device) {
        List<InputDevice> listed = new ArrayList<>();
        for (int id : InputDevice.getDeviceIds()) {
            InputDevice input = InputDevice.getDevice(id);
            if (input != null && input.getVendorId() == device.getVendorId()
                    && input.getProductId() == device.getProductId()) {
                listed.add(input);
            }
        }
        return listed;
    }

    /** Android lists the controller, and no entry of it has a vibrator. */
    private static boolean androidCannotVibrate(UsbDevice device) {
        List<InputDevice> listed = listed(device);
        for (InputDevice input : listed) if (vibrates(input)) return false;
        return !listed.isEmpty();
    }

    private static boolean vibrates(InputDevice input) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            VibratorManager manager = input.getVibratorManager();
            if (manager.getVibratorIds().length > 0) return true;
        }
        return input.getVibrator().hasVibrator();
    }

    /** Its motors already have a way of their own beside Android's driver, which taking the controller would close. */
    private static boolean hasOtherWay(Context context, UsbDevice device) {
        return GameSirRumbleChoice.supports(context, device)
                || new WaveformBackendRegistry().match(
                        WaveformBackendRegistry.DeviceIdentity.fromUsbDevice(device)) != null;
    }

    /**
     * Nothing gets lost on our way: no paddles, no Share button only Android can read, no mapping only Android's way can
     * follow, no sound device to take over.
     */
    private static boolean keepsButtonsAndSound(Context context, UsbDevice device) {
        for (int i = 0; i < device.getInterfaceCount(); i++) {
            if (device.getInterface(i).getInterfaceClass() == UsbConstants.USB_CLASS_AUDIO) return false;
        }
        return !MoonBridge.guessControllerHasPaddles(device.getVendorId(), device.getProductId())
                && !losesShare(device)
                && ControllerButtonMap.load(context, ControllerButtonMap.deviceKey(
                        device.getVendorId(), device.getProductId(), null)).worksOverUsbReports();
    }

    private static boolean losesShare(UsbDevice device) {
        if (XboxOneController.shareFromEnd(device.getVendorId(), device.getProductId()) != 0) return false;
        for (InputDevice input : listed(device)) {
            if (input.hasKeys(KeyEvent.KEYCODE_MEDIA_RECORD)[0]) return true;
        }
        return false;
    }
}
