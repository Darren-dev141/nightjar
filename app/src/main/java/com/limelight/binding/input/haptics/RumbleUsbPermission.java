package com.limelight.binding.input.haptics;

import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbManager;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;

import com.limelight.LimeLog;
import com.limelight.binding.input.driver.WiredXboxReturn;
import com.limelight.binding.input.driver.WiredXboxRumble;
import com.limelight.preferences.PreferenceConfiguration;

import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;

/**
 * Android's question about USB access for a controller whose motors need it ({@link UsbRumbleCompanion}). It is asked on
 * Nightjar's own pages, once per plugging in, so it doesn't come up over the start of a stream; the companion finds the
 * access there. The same goes for a wired Xbox controller Nightjar runs during a stream ({@link WiredXboxRumble}).
 * Main thread only.
 */
public final class RumbleUsbPermission {
    /** The device names already asked about; a controller that is plugged in again gets a new one. */
    private static final Set<String> asked = new HashSet<>();

    private final Context app;
    private BroadcastReceiver attached;
    private static final long LISTED_WITHIN_MS = 1500;
    private final Handler later = new Handler(Looper.getMainLooper());
    private final Runnable askLater = this::askOnce;

    public RumbleUsbPermission(Context context) {
        app = context.getApplicationContext();
    }

    /** The page is in front: asks now, and for a controller plugged in while it stays there. */
    @android.annotation.SuppressLint("UnspecifiedRegisterReceiverFlag")
    public void resume() {
        if (attached != null) return;
        attached = new BroadcastReceiver() {
            @Override public void onReceive(Context context, Intent intent) {
                askOnce();
                // Whether Android can make a wired Xbox controller vibrate shows once it lists the controller.
                later.removeCallbacks(askLater);
                later.postDelayed(askLater, LISTED_WITHIN_MS);
            }
        };
        // Only Android itself sends this. ContextCompat would ask for a permission of its own before Android 13.
        IntentFilter filter = new IntentFilter(UsbManager.ACTION_USB_DEVICE_ATTACHED);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            app.registerReceiver(attached, filter, Context.RECEIVER_NOT_EXPORTED);
        } else {
            app.registerReceiver(attached, filter);
        }
        askOnce();
    }

    public void pause() {
        if (attached == null) return;
        later.removeCallbacks(askLater);
        app.unregisterReceiver(attached);
        attached = null;
    }

    private void askOnce() {
        UsbManager usb = (UsbManager) app.getSystemService(Context.USB_SERVICE);
        if (usb == null) return;
        Map<String, UsbDevice> waiting = new HashMap<>();
        Set<String> present = new HashSet<>();
        try {
            for (UsbDevice device : usb.getDeviceList().values()) {
                WiredXboxReturn.lookAfter(app, device);
                if (!GameSirRumbleChoice.supports(app, device) && !runsWiredXbox(device) && !takesKishiFrames(device)) continue;
                present.add(device.getDeviceName());
                if (!usb.hasPermission(device)) waiting.put(device.getDeviceName(), device);
            }
        } catch (RuntimeException e) {
            LimeLog.warning("USB devices could not be listed for rumble: " + e.getMessage());
            return;
        }
        asked.retainAll(present);
        waiting.keySet().removeAll(asked);
        if (waiting.isEmpty() || PreferenceConfiguration.readPreferences(app).disableRumble) return;
        for (UsbDevice device : waiting.values()) ask(app, usb, device);
    }

    /** A Razer Kishi whose motors are on USB interface 4 ({@link UsbWaveformCompanion} hears the answer at the stream). */
    private static boolean takesKishiFrames(UsbDevice device) {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                && WaveformBackendRegistry.KishiFrameHapticProfile.matches(device);
    }

    /** Asks for access to {@code device} on one of Nightjar's pages, which don't ask again until it is plugged in anew. */
    public static void ask(Context app, UsbManager usb, UsbDevice device) {
        asked.add(device.getDeviceName());
        request(app, usb, device);
    }

    /** The person let Nightjar run this wired Xbox controller during a stream, which needs the same access. */
    private boolean runsWiredXbox(UsbDevice device) {
        return WiredXboxRumble.answer(app, device) == WiredXboxRumble.Answer.YES
                && WiredXboxRumble.applies(app, device, PreferenceConfiguration.readPreferences(app));
    }

    /** Asks for access to {@code device}; a running {@link UsbRumbleCompanion} hears the answer. */
    static void request(Context app, UsbManager usb, UsbDevice device) {
        int flags = PendingIntent.FLAG_UPDATE_CURRENT;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            flags |= PendingIntent.FLAG_MUTABLE;
        }
        Intent intent = new Intent(UsbRumbleCompanion.ACTION_RUMBLE_USB_PERMISSION);
        intent.setPackage(app.getPackageName());
        PendingIntent answer = PendingIntent.getBroadcast(app, device.getDeviceId(), intent, flags);
        try {
            usb.requestPermission(device, answer);
        } catch (RuntimeException e) {
            LimeLog.warning("Rumble companion USB permission request failed: " + e.getMessage());
        }
    }

    static void resetForTests() {
        asked.clear();
    }
}
