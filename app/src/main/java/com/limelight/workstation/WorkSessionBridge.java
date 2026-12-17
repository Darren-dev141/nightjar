/** Transport boundary between the Work session controller and the native TLS Work channel. */
package com.limelight.workstation;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.limelight.nativeapi.NativeWorkstation;

import java.util.Collections;
import java.util.List;

/**
 * Abstraction over the native TLS Work session handle. Java owns the typed native-API lifecycle
 * (status, tickets, refusals and explicit operations); this bridge only carries the opaque
 * attachment ticket and input/surface transport that the Rust {@code work_session} layer will
 * expose through JNI. Implementations must never log, persist or include the ticket in
 * {@link #toString()}. The controller is the sole caller and gates every operation on the live
 * host capability and attachment state.
 */
public interface WorkSessionBridge {
    /** The kind of surface the workstation published to this device. */
    enum SurfaceKind {
        /** A full workstation display that may be mapped to an external panel. */
        DISPLAY,
        /** One workstation application window. */
        APPLICATION
    }

    /** How this device currently presents the attached workstation. */
    enum PresentationMode {
        WINDOW,
        FULLSCREEN,
        EXTERNAL
    }

    // Pointer and stylus action codes shared with the native transport. They are stable wire
    // values so the JNI binding can translate them 1:1 without another mapping table.
    int INPUT_DOWN = 0;
    int INPUT_MOVE = 1;
    int INPUT_UP = 2;
    int INPUT_CANCEL = 3;
    int INPUT_HOVER_MOVE = 4;
    int INPUT_BUTTON_PRESS = 5;
    int INPUT_BUTTON_RELEASE = 6;

    /** One surface published by the attached Work session. */
    final class Surface {
        public static final long NO_APP = 0L;
        public static final long NO_DISPLAY = 0L;

        public final long surfaceId;
        @NonNull public final SurfaceKind kind;
        public final long appId;
        public final long displayId;
        public final int width;
        public final int height;
        public final boolean focused;

        public Surface(long surfaceId, @NonNull SurfaceKind kind, long appId, long displayId,
                       int width, int height, boolean focused) {
            if (kind == null) throw new IllegalArgumentException("kind");
            this.surfaceId = surfaceId;
            this.kind = kind;
            this.appId = appId;
            this.displayId = displayId;
            this.width = Math.max(0, width);
            this.height = Math.max(0, height);
            this.focused = focused;
        }

        public boolean isApplication() {
            return kind == SurfaceKind.APPLICATION;
        }

        public boolean isDisplay() {
            return kind == SurfaceKind.DISPLAY;
        }

        @Override
        public String toString() {
            return "WorkSessionBridge.Surface{id=" + surfaceId + ",kind=" + kind
                    + ",width=" + width + ",height=" + height + ",focused=" + focused + "}";
        }
    }

    /**
     * Attaches the TLS Work transport with an opaque ticket and the pinned host certificate DER.
     * Returns false when the transport is unavailable or the host refused the attachment.
     */
    boolean attach(@NonNull String ticket, @NonNull byte[] hostCertDer);

    /**
     * Attaches with the full host-issued ticket (token, generation, role, scope and Work TLS
     * port), which the native {@code work_session} handle needs. Bridges that only need the token
     * fall back to {@link #attach(String, byte[])}.
     */
    default boolean attach(@NonNull NativeWorkstation.AttachmentTicket ticket,
                           @NonNull byte[] hostCertDer) {
        if (ticket == null || ticket.token == null || ticket.token.isEmpty()) return false;
        return attach(ticket.token, hostCertDer == null ? new byte[0] : hostCertDer);
    }

    /** Detaches the TLS Work transport and releases all remote input state. */
    void detach();

    /** Polls the surfaces published by the currently attached session without blocking. */
    @NonNull
    List<Surface> pollSurfaces();

    /**
     * Sends one keyboard event. {@code hidCode} carries the USB HID usage page 0x07 in bits
     * 16-23 and the usage id in bits 0-7, or 0 when no HID translation exists.
     */
    void sendKey(int action, int androidKeyCode, int hidCode, int metaState, long eventTimeMs);

    /** Sends one pointer event in surface-scoped client coordinates. */
    void sendPointer(int action, int surfaceId, float x, float y, int buttons, float pressure);

    /** Sends one stylus event in surface-scoped client coordinates with tilt and orientation. */
    void sendStylus(int action, int surfaceId, float x, float y, float pressure,
                    float tiltRadians, float orientationRadians, int buttons, boolean eraser);

    /** Releases every held remote key, button, pointer and stylus state immediately. */
    void releaseInput();

    /** Selects how the attached session should present its surfaces on this device. */
    void setPresentationMode(@NonNull PresentationMode mode);

    /** True while the TLS Work transport is attached. */
    boolean isConnected();

    /**
     * Placeholder bridge used until the JNI-backed native session is bound. It never claims a
     * connection and never silently falls back to GameStream.
     */
    WorkSessionBridge UNBOUND = new WorkSessionBridge() {
        @Override
        public boolean attach(@NonNull String ticket, @NonNull byte[] hostCertDer) {
            return false;
        }

        @Override
        public void detach() {
        }

        @NonNull
        @Override
        public List<Surface> pollSurfaces() {
            return Collections.emptyList();
        }

        @Override
        public void sendKey(int action, int androidKeyCode, int hidCode, int metaState,
                            long eventTimeMs) {
        }

        @Override
        public void sendPointer(int action, int surfaceId, float x, float y, int buttons,
                                float pressure) {
        }

        @Override
        public void sendStylus(int action, int surfaceId, float x, float y, float pressure,
                               float tiltRadians, float orientationRadians, int buttons,
                               boolean eraser) {
        }

        @Override
        public void releaseInput() {
        }

        @Override
        public void setPresentationMode(@NonNull PresentationMode mode) {
        }

        @Override
        public boolean isConnected() {
            return false;
        }
    };

    /** One granted incoming host clipboard item. Contents are never logged. */
    final class ClipboardText {
        public final long revision;
        @NonNull public final String text;

        public ClipboardText(long revision, @NonNull String text) {
            if (text == null) throw new IllegalArgumentException("text");
            this.revision = revision;
            this.text = text;
        }

        @Override
        public String toString() {
            return "ClipboardText{revision=" + revision + "}";
        }
    }

    /** Drains the next encoded Work video access unit, or null when none is queued. */
    @Nullable
    default WorkVideoDecoder.Frame pollVideoFrame() {
        return null;
    }

    /** Drains the next 5 ms stereo 48 kHz PCM block, or null when none is queued. */
    @Nullable
    default short[] pollAudioBlock() {
        return null;
    }

    /** Polls the latest granted incoming host clipboard text, or null when none is pending. */
    @Nullable
    default ClipboardText pollClipboard() {
        return null;
    }

    /** Sends local clipboard text to the host when the clipboard write grant is live. */
    default boolean copyClipboardText(@NonNull String text) {
        return false;
    }

    /** Sends one typed Work channel control operation (begin/stop audio/clipboard, keyframe). */
    default boolean controlChannel(@NonNull String opJson) {
        return false;
    }

    /** Last non-blocking poll event name reported by the native session, if any. */
    @Nullable
    default String lastPollEvent() {
        return null;
    }

    /** Last channel service associated with {@link #lastPollEvent()}, if any. */
    @Nullable
    default String lastPollService() {
        return null;
    }

    /** One authenticated host WebAuthn message: a sanitized CTAP2 request or a host cancel. */
    final class WebAuthnMessage {
        public enum Kind { REQUEST, CANCEL }

        @NonNull public final Kind kind;
        @Nullable public final String rpId;
        public final int timeoutMs;
        @Nullable public final String reason;
        private final byte[] ceremonyId;
        private final byte[] cbor;

        private WebAuthnMessage(@NonNull Kind kind, @NonNull byte[] ceremonyId,
                                @Nullable String rpId, int timeoutMs, @Nullable byte[] cbor,
                                @Nullable String reason) {
            this.kind = kind;
            this.ceremonyId = ceremonyId.clone();
            this.rpId = rpId;
            this.timeoutMs = timeoutMs;
            this.cbor = cbor == null ? new byte[0] : cbor.clone();
            this.reason = reason;
        }

        /** Host -> Nightjar sanitized CTAP2 command bytes (0x01/0x02 plus CBOR map). */
        public static WebAuthnMessage request(@NonNull byte[] ceremonyId, @NonNull String rpId,
                                              int timeoutMs, @NonNull byte[] cbor) {
            return new WebAuthnMessage(Kind.REQUEST, ceremonyId, rpId, timeoutMs, cbor, null);
        }

        /** Host cancel for the exact ceremony id. */
        public static WebAuthnMessage cancel(@NonNull byte[] ceremonyId, @Nullable String reason) {
            return new WebAuthnMessage(Kind.CANCEL, ceremonyId, null, 0, null, reason);
        }

        public byte[] ceremonyId() { return ceremonyId.clone(); }

        public byte[] cbor() { return cbor.clone(); }

        @Override
        public String toString() {
            return "WebAuthnMessage{kind=" + kind + ",rpId=" + rpId
                    + ",timeoutMs=" + timeoutMs + ",cborLen=" + cbor.length + "}";
        }
    }

    /** Polls one pending host WebAuthn request or host cancel, or null when idle. */
    @Nullable
    default WebAuthnMessage pollWebAuthn() {
        return null;
    }

    /** Sends the clean CTAP2 response (status byte plus CBOR) for the exact ceremony id. */
    default boolean respondWebAuthn(@NonNull byte[] ceremonyId, @NonNull byte[] cborResponse) {
        return false;
    }

    /** Sends an explicit {@code RWWA::Cancel} for the exact ceremony id. */
    default boolean cancelWebAuthn(@NonNull byte[] ceremonyId) {
        return false;
    }

    /** Returns the surface with {@code surfaceId}, or null when it is not published. */
    @Nullable
    static Surface findSurface(@Nullable List<Surface> surfaces, long surfaceId) {
        if (surfaces == null) return null;
        for (Surface surface : surfaces) {
            if (surface != null && surface.surfaceId == surfaceId) return surface;
        }
        return null;
    }
}
