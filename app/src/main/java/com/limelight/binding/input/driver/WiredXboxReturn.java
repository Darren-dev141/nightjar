/** Sees to it that Android runs a wired Xbox controller again after Nightjar ran it for its vibration. */
package com.limelight.binding.input.driver;

import android.content.Context;
import android.content.SharedPreferences;
import android.hardware.usb.UsbConstants;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbDeviceConnection;
import android.hardware.usb.UsbEndpoint;
import android.hardware.usb.UsbInterface;
import android.hardware.usb.UsbManager;
import android.os.Handler;
import android.os.Looper;
import android.widget.Toast;

import com.limelight.LimeLog;
import com.limelight.R;
import com.limelight.binding.usb.UsbForwarding;
import com.limelight.utils.UiHelper;

import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Android attaches its own driver again when an app releases a USB interface (UsbDeviceConnection.releaseInterface, read
 * in AOSP 10 to 16). It doesn't when the app was killed: the kernel then only frees the interface (usbdev_release), and
 * the controller stays dead until it is plugged in again. So this looks after a stream and when Nightjar opens, lets go
 * once more by hand if needed, and if even that doesn't help, tells the person and leaves the model to Android.
 */
public final class WiredXboxReturn {
    private static final long BACK_WITHIN_MS = 5000, LOOK_EVERY_MS = 200, LET_GO_WITHIN_MS = 5000;
    private static final Set<String> watched = ConcurrentHashMap.newKeySet();
    /**
     * The controllers Nightjar runs or hasn't seen back with Android yet: the model by the USB device's name, which
     * changes when it is plugged in again.
     */
    static final String PREFS = "WiredXboxReturn";

    private WiredXboxReturn() {}

    /** Nightjar takes {@code device}, and {@link UsbDriverService#isRunning} says so already. */
    static void taken(Context app, UsbDevice device) {
        SharedPreferences.Editor held = prefs(app).edit();
        UsbManager usb = (UsbManager) app.getSystemService(Context.USB_SERVICE);
        Map<String, UsbDevice> attached = usb.getDeviceList();
        for (String name : prefs(app).getAll().keySet()) {
            if (!attached.containsKey(name)) held.remove(name);
        }
        synchronized (watched) {
            held.putString(device.getDeviceName(), WiredXboxRumble.key(device)).apply();
        }
    }

    /** Whether Android may not run {@code device} because Nightjar did last. */
    static boolean isHeld(Context app, UsbDevice device) {
        return WiredXboxRumble.key(device).equals(prefs(app).getString(device.getDeviceName(), null));
    }

    /** One of Nightjar's pages opens: a controller that an earlier run of the app still had when it ended gets back too. */
    public static void lookAfter(Context app, UsbDevice device) {
        if (isHeld(app, device) && !UsbDriverService.isRunning(device)) watch(app, device);
    }

    private static SharedPreferences prefs(Context app) {
        return app.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    /** Nightjar lets go of {@code device}. */
    static void watch(Context app, UsbDevice device) {
        watch(app, device, BACK_WITHIN_MS);
    }

    static void watch(Context app, UsbDevice device, long withinMs) {
        if (!watched.add(device.getDeviceName())) return;
        new Thread(() -> {
            try {
                AbstractController.awaitUsbWorker(device.getDeviceName(), LET_GO_WITHIN_MS);
                if (!comesBack(app, device, withinMs)
                        && !comesBack(app, device, letGoByHand(app, device) ? withinMs : 0)) {
                    new Handler(Looper.getMainLooper()).post(() -> leaveToAndroid(app, device));
                }
                synchronized (watched) {
                    if (!UsbDriverService.isRunning(device)) prefs(app).edit().remove(device.getDeviceName()).apply();
                }
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            } catch (RuntimeException e) {
                LimeLog.warning("Controller rumble: could not look after the controller: " + e.getMessage());
            } finally {
                watched.remove(device.getDeviceName());
            }
        }, "Wired Xbox return").start();
    }

    private static boolean comesBack(Context app, UsbDevice device, long withinMs) throws InterruptedException {
        for (long waited = 0; waited <= withinMs; waited += LOOK_EVERY_MS) {
            if (settled(app, device, waited)) return true;
            Thread.sleep(LOOK_EVERY_MS);
        }
        return false;
    }

    /** Android has it, or there is nothing to wait for: unplugged, forwarded, or taken by a stream or Controller test. */
    private static boolean settled(Context app, UsbDevice device, long waitedMs) {
        UsbManager usb = (UsbManager) app.getSystemService(Context.USB_SERVICE);
        if (usb == null) return true;
        Map<String, UsbDevice> attached = usb.getDeviceList();
        if (!attached.containsKey(device.getDeviceName()) || isElsewhere(device)) return true;
        // One that stayed dead must not pass for its twin, and Android doesn't say which entry is which controller.
        int toList = 0;
        for (UsbDevice other : attached.values()) {
            if (WiredXboxRumble.key(other).equals(WiredXboxRumble.key(device)) && !isElsewhere(other)) toList++;
        }
        if (WiredXboxRumble.listed(device).size() < toList) return false;
        LimeLog.info("Controller rumble: Android runs wired Xbox controller " + WiredXboxRumble.key(device)
                + " again, seen after " + waitedMs + " ms");
        return true;
    }

    private static boolean isElsewhere(UsbDevice device) {
        return UsbForwarding.isForwardingDevice(device) || UsbDriverService.isRunning(device);
    }

    /** False if that wasn't possible, as without USB access. */
    private static boolean letGoByHand(Context app, UsbDevice device) throws InterruptedException {
        UsbManager usb = (UsbManager) app.getSystemService(Context.USB_SERVICE);
        return usb.hasPermission(device) && AbstractController.runOnUsbWorkerOf(device.getDeviceName(), () -> {
            // A stream that took it just now starts its driver behind this.
            if (UsbDriverService.isRunning(device)) return;
            LimeLog.info("Controller rumble: letting go of wired Xbox controller " + WiredXboxRumble.key(device) + " once more");
            UsbDeviceConnection connection = usb.openDevice(device);
            if (connection == null) return;
            for (int i = 0; i < device.getInterfaceCount(); i++) {
                UsbInterface part = device.getInterface(i);
                if (!connection.claimInterface(part, true)) continue;
                if (i == 0) stopMotors(device, part, connection);
                connection.releaseInterface(part);
            }
            connection.close();
        }, LET_GO_WITHIN_MS);
    }

    /** They may still run if Nightjar was closed in the middle of a rumble: the controller holds the last level it got. */
    private static void stopMotors(UsbDevice device, UsbInterface part, UsbDeviceConnection connection) {
        short off = 0;
        byte[] stop = XboxOneController.canClaimDevice(device)
                ? XboxOneController.createRumblePacket((byte) 1, off, off, off, off)
                : Xbox360Controller.createRumblePacket(off, off);
        for (int i = 0; i < part.getEndpointCount(); i++) {
            UsbEndpoint endpoint = part.getEndpoint(i);
            if (endpoint.getDirection() != UsbConstants.USB_DIR_OUT) continue;
            connection.bulkTransfer(endpoint, stop, stop.length, 100);
            return;
        }
    }

    private static void leaveToAndroid(Context app, UsbDevice device) {
        LimeLog.warning("Controller rumble: Android didn't take wired Xbox controller " + WiredXboxRumble.key(device) + " back");
        Context texts = UiHelper.localeContext(app);
        Toast.makeText(app, texts.getString(R.string.wired_xbox_rumble_not_returned), Toast.LENGTH_LONG).show();
        // The answer is for the model, so it would take the vibration from a second controller that works.
        UsbManager usb = (UsbManager) app.getSystemService(Context.USB_SERVICE);
        for (UsbDevice other : usb.getDeviceList().values()) {
            if (!other.getDeviceName().equals(device.getDeviceName())
                    && WiredXboxRumble.key(other).equals(WiredXboxRumble.key(device))) return;
        }
        WiredXboxRumble.remember(app, device, false);
        // A toast of its own: Android 12 and later cut one after two lines.
        Toast.makeText(app, texts.getString(R.string.wired_xbox_rumble_left_to_android,
                texts.getString(R.string.controller_test_title)), Toast.LENGTH_LONG).show();
    }
}
