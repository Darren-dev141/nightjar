/**
 * Which GameSir controllers get rumble over their vendor interface: the one Nightjar knows, and the models a person felt
 * vibrate in Controller test (nightjar#320).
 */
package com.limelight.binding.input.haptics;

import android.content.Context;
import android.content.SharedPreferences;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbManager;

import java.util.Collections;
import java.util.HashSet;
import java.util.Locale;
import java.util.Set;

/**
 * The answers to "Did the controller vibrate?", by vendor and product number. Only a yes is kept, on this device alone:
 * it is not part of a backup, so no other device ever sends the command to a controller nobody tried there.
 */
public final class GameSirRumbleChoice {
    static final String PREFS = "GameSirRumble";
    private static final String FELT = "felt";

    private GameSirRumbleChoice() {}

    /** "3537:1161", as in USB lists and in the log. */
    public static String key(int vendorId, int productId) {
        return String.format(Locale.ROOT, "%04x:%04x", vendorId, productId);
    }

    private static SharedPreferences prefs(Context context) {
        return context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    /** Whether a person felt this model vibrate and has not taken it back. */
    public static boolean isFelt(Context context, int vendorId, int productId) {
        return vendorId == GameSirHidRumbleSink.VENDOR_ID
                && prefs(context).getStringSet(FELT, Collections.emptySet()).contains(key(vendorId, productId));
    }

    public static void setFelt(Context context, int vendorId, int productId, boolean felt) {
        Set<String> all = new HashSet<>(prefs(context).getStringSet(FELT, Collections.emptySet()));
        if (felt) all.add(key(vendorId, productId));
        else all.remove(key(vendorId, productId));
        prefs(context).edit().putStringSet(FELT, all).apply();
    }

    /** Whether this model rumbles without being asked about again. */
    public static boolean supports(Context context, int vendorId, int productId) {
        return GameSirHidRumbleSink.matchesIds(vendorId, productId) || isFelt(context, vendorId, productId);
    }

    public static boolean supports(Context context, UsbDevice device) {
        return device != null && supports(context, device.getVendorId(), device.getProductId());
    }

    /** Opens the rumble interface of a supported controller; {@code null} for every other one, which is left alone. */
    public static GameSirHidRumbleSink open(Context context, UsbManager usbManager, UsbDevice device) {
        if (!supports(context, device)) return null;
        return GameSirHidRumbleSink.matches(device) ? GameSirHidRumbleSink.open(usbManager, device)
                : GameSirHidRumbleSink.openTried(usbManager, device);
    }
}
