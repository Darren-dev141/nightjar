/** Deterministic in-memory {@link WorkSessionBridge} for workstation JVM tests. */
package com.limelight.workstation;

import androidx.annotation.NonNull;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

/** Records every native-transport call without touching TLS or hardware. */
class WorkTestBridge implements WorkSessionBridge {
    boolean attachResult = true;
    boolean connected;
    int attachCount;
    int detachCount;
    int releaseInputCount;
    String attachedTicket;
    byte[] attachedCert;
    final List<PresentationMode> presentationModes = new ArrayList<>();
    final List<String> calls = new ArrayList<>();
    final List<int[]> keys = new ArrayList<>();
    final List<float[]> pointers = new ArrayList<>();
    final List<float[]> styluses = new ArrayList<>();
    int lastPointerAction;
    int lastPointerSurface;
    int lastStylusAction;
    int lastStylusSurface;
    int lastStylusButtons;
    boolean lastStylusEraser;
    List<Surface> surfaces = Collections.emptyList();

    @Override
    public boolean attach(@NonNull String ticket, @NonNull byte[] hostCertDer) {
        attachCount++;
        calls.add("attach");
        if (!attachResult) return false;
        attachedTicket = ticket;
        attachedCert = Arrays.copyOf(hostCertDer, hostCertDer.length);
        connected = true;
        return true;
    }

    @Override
    public void detach() {
        detachCount++;
        calls.add("detach");
        connected = false;
        attachedTicket = null;
    }

    @NonNull
    @Override
    public List<Surface> pollSurfaces() {
        calls.add("pollSurfaces");
        return surfaces;
    }

    @Override
    public void sendKey(int action, int androidKeyCode, int hidCode, int metaState,
                        long eventTimeMs) {
        calls.add("sendKey");
        keys.add(new int[]{action, androidKeyCode, hidCode, metaState});
    }

    @Override
    public void sendPointer(int action, int surfaceId, float x, float y, int buttons,
                            float pressure) {
        calls.add("sendPointer");
        lastPointerAction = action;
        lastPointerSurface = surfaceId;
        pointers.add(new float[]{action, surfaceId, x, y, buttons, pressure});
    }

    @Override
    public void sendStylus(int action, int surfaceId, float x, float y, float pressure,
                           float tiltRadians, float orientationRadians, int buttons,
                           boolean eraser) {
        calls.add("sendStylus");
        lastStylusAction = action;
        lastStylusSurface = surfaceId;
        lastStylusButtons = buttons;
        lastStylusEraser = eraser;
        styluses.add(new float[]{action, surfaceId, x, y, pressure, tiltRadians,
                orientationRadians, buttons, eraser ? 1f : 0f});
    }

    @Override
    public void releaseInput() {
        releaseInputCount++;
        calls.add("releaseInput");
    }

    @Override
    public void setPresentationMode(@NonNull PresentationMode mode) {
        calls.add("setPresentationMode");
        presentationModes.add(mode);
    }

    @Override
    public boolean isConnected() {
        return connected;
    }

    void forgetAttached() {
        connected = false;
        attachedTicket = null;
    }
}
