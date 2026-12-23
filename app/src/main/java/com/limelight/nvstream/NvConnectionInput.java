/**
 * Input forwarding helpers for {@link NvConnection}: each event goes out at once, buttons, keys, wheel and text
 * one after another ({@link NvConnection#inputLock}), and mouse buttons by {@link MouseButtonOwnership}.
 */
package com.limelight.nvstream;

import com.limelight.nvstream.input.MouseButtonPacket;
import com.limelight.nvstream.jni.MoonBridge;

import java.nio.charset.StandardCharsets;

final class NvConnectionInput {
    private NvConnectionInput() {
    }

    static void sendMouseMove(NvConnection c, short dx, short dy) {
        if (!c.canSendInput()) return;
        MoonBridge.sendMouseMove(dx, dy);
    }

    static void sendMousePosition(NvConnection c, short x, short y, short rw, short rh) {
        if (!c.canSendInput()) return;
        MoonBridge.sendMousePosition(x, y, rw, rh);
    }

    static void sendMouseMoveAsMousePosition(
            NvConnection c, short dx, short dy, short rw, short rh) {
        if (!c.canSendInput()) return;
        MoonBridge.sendMouseMoveAsMousePosition(dx, dy, rw, rh);
    }

    static void sendOwnedMouseButton(NvConnection c, byte button, boolean down, int source) {
        boolean allowed = c.canSendInput();
        if (down && !allowed) {
            return;
        }
        synchronized (c.inputLock) {
            boolean nowAllowed = c.canSendInput();
            if (down && !nowAllowed) return;
            synchronized (c.mouseButtonOwnership) {
                int transition = c.mouseButtonOwnership.update(button, down, source);
                if (nowAllowed && transition != 0) {
                    MoonBridge.sendMouseButton(
                            transition > 0
                                    ? MouseButtonPacket.PRESS_EVENT
                                    : MouseButtonPacket.RELEASE_EVENT,
                            button);
                }
            }
        }
    }

    static void sendControllerInput(
            NvConnection c,
            short controllerNumber,
            short activeGamepadMask,
            int buttonFlags,
            byte leftTrigger,
            byte rightTrigger,
            short leftStickX,
            short leftStickY,
            short rightStickX,
            short rightStickY) {
        if (!c.canSendControllerInput()) return;
        MoonBridge.sendMultiControllerInput(
                controllerNumber,
                activeGamepadMask,
                buttonFlags,
                leftTrigger,
                rightTrigger,
                leftStickX,
                leftStickY,
                rightStickX,
                rightStickY);
    }

    static void sendKeyboardInput(
            NvConnection c, short keyMap, byte keyDirection, byte modifier, byte flags) {
        if (!c.canSendInput()) return;
        synchronized (c.inputLock) {
            if (c.canSendInput()) {
                MoonBridge.sendKeyboardInput(keyMap, keyDirection, modifier, flags);
            }
        }
    }

    static void sendMouseHighResScroll(NvConnection c, short scrollAmount) {
        if (!c.canSendInput()) return;
        synchronized (c.inputLock) {
            if (c.canSendInput()) MoonBridge.sendMouseHighResScroll(scrollAmount);
        }
    }

    static void sendMouseHighResHScroll(NvConnection c, short scrollAmount) {
        if (!c.canSendInput()) return;
        synchronized (c.inputLock) {
            if (c.canSendInput()) MoonBridge.sendMouseHighResHScroll(scrollAmount);
        }
    }

    static void sendUtf8Text(NvConnection c, String text) {
        if (!c.canSendInput()) return;
        synchronized (c.inputLock) {
            if (c.canSendInput()) {
                MoonBridge.sendUtf8Text(text.getBytes(StandardCharsets.UTF_8));
            }
        }
    }
}
