/** JNI binding of one live mutual-TLS 1.3 Work session ({@code protocol/android/src/work_session.rs}). */
package com.limelight.workstation;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.limelight.nativeapi.HostEndpoint;
import com.limelight.nativeapi.NativeWorkstation;
import com.limelight.nvstream.http.HostCapabilities;
import com.limelight.nvstream.jni.Json;
import com.limelight.nvstream.jni.NightjarJni;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * {@link WorkSessionBridge} backed by the Rust {@code work_session} handle slab. Every session is
 * referenced from Java by its opaque monotonic {@code i64} handle; the attachment token is passed
 * to the native open call only and is never stored, logged or included in {@link #toString()}.
 * Native replies are JSON envelopes ({@code {"ok": ...}} or {@code {"error": ...}}); malformed or
 * refused replies fail closed without claiming a connection.
 *
 * <p>Attaching as controller with workspace support makes the native session register its
 * workspace panel; the resulting handle is exposed through {@link #workspaceHandle()} and
 * {@link #setWorkspaceListener(WorkspaceListener)} for {@link WorkspaceBinding}.
 */
public final class JniWorkSessionBridge implements WorkSessionBridge {
    /** Injectable native boundary so JVM tests can exercise every JSON path without libnightjar_core. */
    public interface NativeBridge {
        String open(String address, int httpPort, int httpsPort, int workPort,
                    String serverCertificatePem, String uniqueId,
                    byte[] clientCertificateDer, byte[] clientPrivateKeyPkcs8,
                    String attachmentToken, long generation, String role, String scope,
                    boolean workspacesOffered);

        String close(long handle, String reason);

        String surfaces(long handle);

        String applySnapshot(long handle, String snapshotJson);

        String focusSurface(long handle, long windowId, long incarnation);

        String sendKey(long handle, int hidCode, boolean down);

        String sendPointer(long handle, long windowId, long incarnation, int viewWidth,
                           int viewHeight, float x, float y, int actionCode, int button);

        String releaseInput(long handle);

        String poll(long handle);

        String controlChannel(long handle, String opJson);

        String peekVideoFrame(long handle);

        String drainVideoFrame(long handle, byte[] out);

        String drainAudioBlock(long handle, short[] out);

        String pollClipboard(long handle);

        String copyClipboardText(long handle, String text);

        String pollWebAuthn(long handle);

        String respondWebAuthn(long handle, byte[] ceremonyId, byte[] cborResponse);

        String cancelWebAuthn(long handle, byte[] ceremonyId);
    }

    /** Notified on the calling thread whenever the native workspace panel handle appears or drops. */
    public interface WorkspaceListener {
        void onWorkspaceHandleChanged(long handle);
    }

    private static final String CLOSE_DISCONNECT = "disconnect";
    private static final String CLOSE_CONNECTION_LOST = "connection_lost";

    private static final NativeBridge NIGHTJAR = new NativeBridge() {
        @Override
        public String open(String address, int httpPort, int httpsPort, int workPort,
                           String serverCertificatePem, String uniqueId,
                           byte[] clientCertificateDer, byte[] clientPrivateKeyPkcs8,
                           String attachmentToken, long generation, String role, String scope,
                           boolean workspacesOffered) {
            return NightjarJni.workSessionOpen(address, httpPort, httpsPort, workPort,
                    serverCertificatePem, uniqueId, clientCertificateDer,
                    clientPrivateKeyPkcs8, attachmentToken, generation, role, scope,
                    workspacesOffered);
        }

        @Override
        public String close(long handle, String reason) {
            return NightjarJni.workSessionClose(handle, reason);
        }

        @Override
        public String surfaces(long handle) {
            return NightjarJni.workSessionSurfaces(handle);
        }

        @Override
        public String applySnapshot(long handle, String snapshotJson) {
            return NightjarJni.workSessionApplySnapshot(handle, snapshotJson);
        }

        @Override
        public String focusSurface(long handle, long windowId, long incarnation) {
            return NightjarJni.workSessionFocusSurface(handle, windowId, incarnation);
        }

        @Override
        public String sendKey(long handle, int hidCode, boolean down) {
            return NightjarJni.workSessionSendKey(handle, hidCode, down);
        }

        @Override
        public String sendPointer(long handle, long windowId, long incarnation, int viewWidth,
                                  int viewHeight, float x, float y, int actionCode, int button) {
            return NightjarJni.workSessionSendPointer(handle, windowId, incarnation, viewWidth,
                    viewHeight, x, y, actionCode, button);
        }

        @Override
        public String releaseInput(long handle) {
            return NightjarJni.workSessionReleaseInput(handle);
        }

        @Override
        public String poll(long handle) {
            return NightjarJni.workSessionPoll(handle);
        }

        @Override
        public String controlChannel(long handle, String opJson) {
            return NightjarJni.workSessionControlChannel(handle, opJson);
        }

        @Override
        public String peekVideoFrame(long handle) {
            return NightjarJni.workSessionPeekVideoFrame(handle);
        }

        @Override
        public String drainVideoFrame(long handle, byte[] out) {
            return NightjarJni.workSessionDrainVideoFrame(handle, out);
        }

        @Override
        public String drainAudioBlock(long handle, short[] out) {
            return NightjarJni.workSessionDrainAudioBlock(handle, out);
        }

        @Override
        public String pollClipboard(long handle) {
            return NightjarJni.workSessionPollClipboard(handle);
        }

        @Override
        public String copyClipboardText(long handle, String text) {
            return NightjarJni.workSessionCopyClipboardText(handle, text);
        }

        @Override
        public String pollWebAuthn(long handle) {
            return NightjarJni.workSessionPollWebAuthn(handle);
        }

        @Override
        public String respondWebAuthn(long handle, byte[] ceremonyId, byte[] cborResponse) {
            return NightjarJni.workSessionRespondWebAuthn(handle, ceremonyId, cborResponse);
        }

        @Override
        public String cancelWebAuthn(long handle, byte[] ceremonyId) {
            return NightjarJni.workSessionCancelWebAuthn(handle, ceremonyId);
        }
    };

    private final HostEndpoint endpoint;
    private final boolean workspacesOffered;
    private final NativeBridge nativeBridge;
    private final Object lock = new Object();

    private volatile long handle;
    private volatile long workspaceHandle;
    private volatile boolean connected;
    private volatile WorkspaceListener workspaceListener;
    private PresentationMode presentationMode = PresentationMode.WINDOW;
    private List<Surface> surfaces = Collections.emptyList();
    private final Map<Long, Long> incarnations = new HashMap<>();
    @Nullable private byte[] videoBuffer;
    private final short[] audioBuffer = new short[WorkAudioPlayer.MAX_BLOCK_SAMPLES];
    @Nullable private volatile String lastEvent;
    @Nullable private volatile String lastService;

    /** Uses {@code nightjar_core}'s JNI work-session exports. */
    public JniWorkSessionBridge(@NonNull HostEndpoint endpoint, boolean workspacesOffered) {
        this(endpoint, workspacesOffered, NIGHTJAR);
    }

    /** Test/preview constructor with an injectable native boundary. */
    public JniWorkSessionBridge(@NonNull HostEndpoint endpoint, boolean workspacesOffered,
                                @NonNull NativeBridge nativeBridge) {
        if (endpoint == null) throw new IllegalArgumentException("endpoint");
        if (nativeBridge == null) throw new IllegalArgumentException("nativeBridge");
        this.endpoint = endpoint;
        this.workspacesOffered = workspacesOffered;
        this.nativeBridge = nativeBridge;
    }

    /** True when the host's caps offer {@code workstation.control.v1} and {@code nightjar_core} is loaded. */
    public static boolean isAvailable(@Nullable HostCapabilities caps) {
        return caps != null && caps.has(HostCapabilities.Feature.WORKSTATION_CONTROL)
                && NightjarJni.isAvailable();
    }

    /** Observes workspace panel handle transitions reported by open, poll and surface snapshots. */
    public void setWorkspaceListener(@Nullable WorkspaceListener listener) {
        workspaceListener = listener;
        long current = workspaceHandle;
        if (listener != null && current != 0) listener.onWorkspaceHandleChanged(current);
    }

    /** The native session handle, or 0 when detached. */
    public long sessionHandle() {
        return handle;
    }

    /** The native workspace panel handle for this session, or 0 when none is registered. */
    public long workspaceHandle() {
        return workspaceHandle;
    }

    @Override
    public boolean attach(@NonNull NativeWorkstation.AttachmentTicket ticket,
                          @NonNull byte[] hostCertDer) {
        if (ticket == null || ticket.token == null || ticket.token.isEmpty()) return false;
        if (ticket.workAlpn != null && !NativeWorkstation.WORK_ALPN.equals(ticket.workAlpn)) {
            return false;
        }
        if (ticket.workPort <= 0) return false;
        if (endpoint.address == null || endpoint.serverCertificatePem == null
                || endpoint.clientCertificateDer == null
                || endpoint.clientPrivateKeyPkcs8 == null) {
            return false;
        }
        String reply;
        try {
            reply = nativeBridge.open(endpoint.address, endpoint.httpPort, endpoint.httpsPort,
                    ticket.workPort, endpoint.serverCertificatePem,
                    endpoint.uniqueId == null ? "" : endpoint.uniqueId,
                    endpoint.clientCertificateDer, endpoint.clientPrivateKeyPkcs8,
                    ticket.token, ticket.generation,
                    ticket.role == null ? "control" : ticket.role,
                    ticket.scope == null ? "1" : ticket.scope, workspacesOffered);
        } catch (LinkageError | RuntimeException unavailable) {
            return false;
        }
        Json.Obj opened = okObject(parse(reply));
        if (opened == null) return false;
        long newHandle;
        long newWorkspace;
        try {
            newHandle = opened.getLong("handle");
            newWorkspace = opened.optLong("workspace_handle", 0L);
        } catch (Json.SyntaxException invalid) {
            return false;
        }
        if (newHandle <= 0) return false;
        long notify = -1;
        synchronized (lock) {
            if (this.handle != 0) closeLocked(CLOSE_DISCONNECT);
            this.handle = newHandle;
            connected = true;
            surfaces = Collections.emptyList();
            incarnations.clear();
            lastEvent = null;
            lastService = null;
            if (newWorkspace != workspaceHandle) {
                workspaceHandle = newWorkspace;
                notify = newWorkspace;
            }
        }
        if (notify >= 0) notifyWorkspace(notify);
        return true;
    }

    /**
     * A bare token lacks the generation, role, scope and Work TLS port carried by the host's
     * ticket, so it cannot open a native session; the controller always passes the full ticket.
     */
    @Override
    public boolean attach(@NonNull String ticket, @NonNull byte[] hostCertDer) {
        return false;
    }

    @Override
    public void detach() {
        boolean notify = false;
        synchronized (lock) {
            if (handle != 0) closeLocked(CLOSE_DISCONNECT);
            connected = false;
            surfaces = Collections.emptyList();
            incarnations.clear();
            lastEvent = null;
            lastService = null;
            if (workspaceHandle != 0) {
                workspaceHandle = 0;
                notify = true;
            }
        }
        if (notify) notifyWorkspace(0);
    }

    @NonNull
    @Override
    public List<Surface> pollSurfaces() {
        long current = currentHandle();
        if (current == 0) return Collections.emptyList();
        long notify = -1;
        boolean lost = false;
        try {
            Json.Obj poll = okObject(parse(nativeBridge.poll(current)));
            if (poll != null) {
                lastEvent = poll.optString("event", "none");
                lastService = poll.has("service") && !poll.isNull("service")
                        ? poll.optString("service", "") : null;
                if ("connection_lost".equals(poll.optString("event", ""))) {
                    synchronized (lock) {
                        if (handle == current) {
                            closeLocked(CLOSE_CONNECTION_LOST);
                            connected = false;
                            surfaces = Collections.emptyList();
                            incarnations.clear();
                            if (workspaceHandle != 0) {
                                workspaceHandle = 0;
                                notify = 0;
                            }
                        }
                    }
                    lost = true;
                } else if (poll.has("workspace_handle")) {
                    long nextWorkspace = poll.optLong("workspace_handle", workspaceHandle);
                    synchronized (lock) {
                        if (handle == current && nextWorkspace != workspaceHandle) {
                            workspaceHandle = nextWorkspace;
                            notify = nextWorkspace;
                        }
                    }
                }
            }
        } catch (LinkageError | RuntimeException pollFailed) {
            // A missing tick or crashed poll must not tear down a live session; the surfaces
            // read below still reports whether the handle is closed.
            lastEvent = null;
            lastService = null;
        }
        if (lost) {
            if (notify >= 0) notifyWorkspace(notify);
            return Collections.emptyList();
        }
        if (notify >= 0) notifyWorkspace(notify);
        String reply;
        try {
            reply = nativeBridge.surfaces(current);
        } catch (LinkageError | RuntimeException unavailable) {
            return cachedSurfaces();
        }
        Json.Obj snapshot = okObject(parse(reply));
        if (snapshot == null) {
            // The native slab only refuses surfaces for an unknown or closed handle.
            long notifyGone = -1;
            synchronized (lock) {
                if (handle == current) {
                    handle = 0;
                    connected = false;
                    surfaces = Collections.emptyList();
                    incarnations.clear();
                    if (workspaceHandle != 0) {
                        workspaceHandle = 0;
                        notifyGone = 0;
                    }
                }
            }
            if (notifyGone >= 0) notifyWorkspace(notifyGone);
            return Collections.emptyList();
        }
        applySnapshot(current, snapshot);
        return cachedSurfaces();
    }

    @Override
    public void sendKey(int action, int androidKeyCode, int hidCode, int metaState,
                        long eventTimeMs) {
        if (action != INPUT_DOWN && action != INPUT_UP) return;
        int page = (hidCode >>> 16) & 0xFF;
        int usage = hidCode & 0xFF;
        if (usage == 0 || (page != 0 && page != 0x07)) return;
        long current = currentHandle();
        if (current == 0) return;
        try {
            nativeBridge.sendKey(current, usage, action == INPUT_DOWN);
        } catch (LinkageError | RuntimeException unavailable) {
            // Input is best-effort and never crashes the UI thread.
        }
    }

    @Override
    public void sendPointer(int action, int surfaceId, float x, float y, int buttons,
                            float pressure) {
        sendPointerEvent(action, surfaceId, x, y, buttons, false);
    }

    @Override
    public void sendStylus(int action, int surfaceId, float x, float y, float pressure,
                           float tiltRadians, float orientationRadians, int buttons,
                           boolean eraser) {
        sendPointerEvent(action, surfaceId, x, y, buttons, eraser);
    }

    @Override
    public void releaseInput() {
        long current = currentHandle();
        if (current == 0) return;
        try {
            nativeBridge.releaseInput(current);
        } catch (LinkageError | RuntimeException unavailable) {
            // Releasing input is best-effort; detach also releases on the native side.
        }
    }

    @Override
    public void setPresentationMode(@NonNull PresentationMode mode) {
        presentationMode = mode == null ? PresentationMode.WINDOW : mode;
    }

    @Override
    public boolean isConnected() {
        return connected && handle != 0;
    }

    /** Applies a host {@code SurfaceSnapshot} JSON update to the native controller. */
    public boolean applySnapshotJson(@NonNull String snapshotJson) {
        long current = currentHandle();
        if (current == 0) return false;
        try {
            Json.Obj snapshot = okObject(parse(nativeBridge.applySnapshot(current, snapshotJson)));
            if (snapshot == null) return false;
            applySnapshot(current, snapshot);
            return true;
        } catch (LinkageError | RuntimeException unavailable) {
            return false;
        }
    }

    /** Routes surface focus through the native controller. */
    public boolean focusSurface(long windowId, long incarnation) {
        long current = currentHandle();
        if (current == 0) return false;
        try {
            Json.Obj snapshot = okObject(
                    parse(nativeBridge.focusSurface(current, windowId, incarnation)));
            if (snapshot == null) return false;
            applySnapshot(current, snapshot);
            return true;
        } catch (LinkageError | RuntimeException unavailable) {
            return false;
        }
    }

    /** Sends one typed channel lifecycle command over the live Work session. */
    @Override
    public boolean controlChannel(@NonNull String opJson) {
        long current = currentHandle();
        if (current == 0) return false;
        try {
            Json.Obj snapshot = okObject(parse(nativeBridge.controlChannel(current, opJson)));
            if (snapshot == null) return false;
            applySnapshot(current, snapshot);
            return true;
        } catch (LinkageError | RuntimeException unavailable) {
            return false;
        }
    }

    @Override
    @Nullable
    public WorkVideoDecoder.Frame pollVideoFrame() {
        long current = currentHandle();
        if (current == 0) return null;
        try {
            Json.Obj peekRoot = parse(nativeBridge.peekVideoFrame(current));
            if (peekRoot == null || !peekRoot.has("ok")) return null;
            Json.Obj peek = peekRoot.optObject("ok");
            if (peek == null) return null;
            int length = peek.optInt("length", 0);
            if (length <= 0 || length > WorkVideoDecoder.MAX_FRAME_BYTES) return null;
            if (videoBuffer == null || videoBuffer.length < length) {
                videoBuffer = new byte[length];
            }
            Json.Obj drainRoot = parse(nativeBridge.drainVideoFrame(current, videoBuffer));
            if (drainRoot == null || !drainRoot.has("ok")) return null;
            Json.Obj meta = drainRoot.optObject("ok");
            if (meta == null) return null;
            int drainedLength = meta.optInt("length", 0);
            if (drainedLength <= 0 || drainedLength > videoBuffer.length) return null;
            long window = meta.getUnsignedLong("window");
            long incarnation = meta.getUnsignedLong("incarnation");
            String codec = meta.optString("codec", "");
            int width = meta.optInt("width", 0);
            int height = meta.optInt("height", 0);
            if (codec.isEmpty() || width <= 0 || height <= 0) return null;
            return new WorkVideoDecoder.Frame(window, incarnation, codec, width, height,
                    meta.optLong("timestamp_us", 0L), meta.optBoolean("idr", false),
                    meta.optLong("revision", 0L), meta.optInt("frame_number", 0),
                    videoBuffer, 0, drainedLength);
        } catch (LinkageError | RuntimeException unavailable) {
            return null;
        }
    }

    @Override
    @Nullable
    public short[] pollAudioBlock() {
        long current = currentHandle();
        if (current == 0) return null;
        try {
            Json.Obj reply = parse(nativeBridge.drainAudioBlock(current, audioBuffer));
            if (reply == null || !reply.has("ok")) return null;
            Object raw = reply.raw("ok");
            if (!(raw instanceof Number)) return null;
            int count = ((Number) raw).intValue();
            if (count <= 0 || count > audioBuffer.length) return null;
            short[] copy = Arrays.copyOf(audioBuffer, count);
            Arrays.fill(audioBuffer, 0, count, (short) 0);
            return copy;
        } catch (LinkageError | RuntimeException unavailable) {
            Arrays.fill(audioBuffer, (short) 0);
            return null;
        }
    }

    @Override
    @Nullable
    public ClipboardText pollClipboard() {
        long current = currentHandle();
        if (current == 0) return null;
        try {
            Json.Obj reply = parse(nativeBridge.pollClipboard(current));
            if (reply == null || !reply.has("ok")) return null;
            Json.Obj item = reply.optObject("ok");
            if (item == null) return null;
            long revision = item.getUnsignedLong("revision");
            String text = item.optString("text", "");
            if (revision <= 0 || text.isEmpty()) return null;
            return new ClipboardText(revision, text);
        } catch (LinkageError | RuntimeException unavailable) {
            return null;
        }
    }

    @Override
    public boolean copyClipboardText(@NonNull String text) {
        if (text == null || text.isEmpty()) return false;
        long current = currentHandle();
        if (current == 0) return false;
        try {
            Json.Obj reply = parse(nativeBridge.copyClipboardText(current, text));
            return isOk(reply);
        } catch (LinkageError | RuntimeException unavailable) {
            return false;
        }
    }

    @Override
    @Nullable
    public WorkSessionBridge.WebAuthnMessage pollWebAuthn() {
        long current = currentHandle();
        if (current == 0) return null;
        try {
            Json.Obj reply = parse(nativeBridge.pollWebAuthn(current));
            if (reply == null || !reply.has("ok")) return null;
            Json.Obj item = reply.optObject("ok");
            if (item == null) return null;
            String event = item.optString("event", "");
            byte[] ceremonyId = decodeBase64(item.optString("ceremony_id", ""));
            if (ceremonyId == null || ceremonyId.length != 16) return null;
            if ("cancel".equals(event)) {
                return WorkSessionBridge.WebAuthnMessage.cancel(
                        ceremonyId, item.optString("reason", ""));
            }
            if (!"request".equals(event)) return null;
            String rpId = item.optString("rp_id", "");
            int timeoutMs = item.optInt("timeout_ms", 0);
            byte[] cbor = decodeBase64(item.optString("cbor_b64", ""));
            if (rpId.isEmpty() || timeoutMs <= 0 || cbor == null || cbor.length == 0) {
                return null;
            }
            return WorkSessionBridge.WebAuthnMessage.request(
                    ceremonyId, rpId, timeoutMs, cbor);
        } catch (LinkageError | RuntimeException unavailable) {
            return null;
        }
    }

    @Override
    public boolean respondWebAuthn(@NonNull byte[] ceremonyId, @NonNull byte[] cborResponse) {
        if (ceremonyId == null || cborResponse == null) return false;
        long current = currentHandle();
        if (current == 0) return false;
        try {
            Json.Obj reply = parse(nativeBridge.respondWebAuthn(
                    current, ceremonyId, cborResponse));
            return isOk(reply);
        } catch (LinkageError | RuntimeException unavailable) {
            return false;
        }
    }

    @Override
    public boolean cancelWebAuthn(@NonNull byte[] ceremonyId) {
        if (ceremonyId == null) return false;
        long current = currentHandle();
        if (current == 0) return false;
        try {
            Json.Obj reply = parse(nativeBridge.cancelWebAuthn(current, ceremonyId));
            return isOk(reply);
        } catch (LinkageError | RuntimeException unavailable) {
            return false;
        }
    }

    @Nullable
    private static byte[] decodeBase64(@Nullable String text) {
        if (text == null || text.isEmpty()) return null;
        byte[] out = new byte[(text.length() * 3) / 4];
        int acc = 0;
        int bits = 0;
        int written = 0;
        int padding = 0;
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            int value;
            if (c >= 'A' && c <= 'Z') value = c - 'A';
            else if (c >= 'a' && c <= 'z') value = c - 'a' + 26;
            else if (c >= '0' && c <= '9') value = c - '0' + 52;
            else if (c == '+') value = 62;
            else if (c == '/') value = 63;
            else if (c == '=') {
                padding++;
                continue;
            } else if (c == ' ' || c == '\t' || c == '\r' || c == '\n') {
                continue;
            } else {
                return null;
            }
            if (padding > 0) return null;
            acc = (acc << 6) | value;
            bits += 6;
            if (bits >= 8) {
                bits -= 8;
                if (written >= out.length) return null;
                out[written++] = (byte) ((acc >> bits) & 0xFF);
            }
        }
        if (bits >= 6) return null;
        if (written != out.length) return Arrays.copyOf(out, written);
        return out;
    }

    @Override
    @Nullable
    public String lastPollEvent() {
        return lastEvent;
    }

    @Override
    @Nullable
    public String lastPollService() {
        return lastService;
    }

    @Override
    public String toString() {
        return "JniWorkSessionBridge{connected=" + isConnected()
                + ",workspaceHandle=" + workspaceHandle + "}";
    }

    // ------------------------------------------------------------------
    // Native event translation
    // ------------------------------------------------------------------

    private void sendPointerEvent(int action, int surfaceId, float x, float y, int buttons,
                                  boolean eraser) {
        int actionCode = pointerActionCode(action);
        if (actionCode < 0) return;
        long current;
        long windowId = Integer.toUnsignedLong(surfaceId);
        long incarnation;
        int viewWidth;
        int viewHeight;
        synchronized (lock) {
            if (!connected || handle == 0) return;
            current = handle;
            Long known = incarnations.get(windowId);
            if (known == null) known = incarnations.get((long) surfaceId);
            if (known == null) return;
            incarnation = known;
            Surface target = null;
            for (Surface surface : surfaces) {
                if (surface.surfaceId == windowId || surface.surfaceId == surfaceId) {
                    target = surface;
                    break;
                }
            }
            if (target == null || target.width <= 0 || target.height <= 0) return;
            viewWidth = target.width;
            viewHeight = target.height;
            windowId = target.surfaceId;
        }
        int button = eraser ? 2 : pointerButton(actionCode, buttons);
        try {
            nativeBridge.sendPointer(current, windowId, incarnation, viewWidth, viewHeight,
                    x, y, actionCode, button);
        } catch (LinkageError | RuntimeException unavailable) {
            // Pointer input is best-effort and never crashes the UI thread.
        }
    }

    /** Maps the shared Java action codes to the native pointer action codes (0 move, 1 down, 2 up). */
    static int pointerActionCode(int action) {
        switch (action) {
            case INPUT_MOVE:
            case INPUT_HOVER_MOVE:
                return 0;
            case INPUT_DOWN:
            case INPUT_BUTTON_PRESS:
                return 1;
            case INPUT_UP:
            case INPUT_CANCEL:
            case INPUT_BUTTON_RELEASE:
                return 2;
            default:
                return -1;
        }
    }

    private static int pointerButton(int actionCode, int buttons) {
        if (actionCode == 0) return 0;
        if (buttons != 0) {
            int index = Integer.numberOfTrailingZeros(buttons);
            return Math.max(1, Math.min(5, index + 1));
        }
        return 1;
    }

    // ------------------------------------------------------------------
    // JSON projection and workspace handle plumbing
    // ------------------------------------------------------------------

    private long currentHandle() {
        return connected ? handle : 0;
    }

    private void closeLocked(String reason) {
        long current = handle;
        handle = 0;
        if (current == 0) return;
        try {
            nativeBridge.close(current, reason);
        } catch (LinkageError | RuntimeException unavailable) {
            // The handle is dropped locally even when the native library is gone.
        }
    }

    private void applySnapshot(long current, Json.Obj snapshot) {
        Map<Long, Long> parsedIncarnations = new HashMap<>();
        List<Surface> parsedSurfaces = parseSurfaces(snapshot, parsedIncarnations);
        long notify = -1;
        synchronized (lock) {
            if (handle != current || !connected) return;
            surfaces = Collections.unmodifiableList(parsedSurfaces);
            incarnations.clear();
            incarnations.putAll(parsedIncarnations);
            if (snapshot.has("workspace_handle")) {
                long nextWorkspace = snapshot.optLong("workspace_handle", workspaceHandle);
                if (nextWorkspace != workspaceHandle) {
                    workspaceHandle = nextWorkspace;
                    notify = nextWorkspace;
                }
            }
        }
        if (notify >= 0) notifyWorkspace(notify);
    }

    @NonNull
    private List<Surface> cachedSurfaces() {
        synchronized (lock) {
            return surfaces;
        }
    }

    private void notifyWorkspace(long handle) {
        WorkspaceListener listener = workspaceListener;
        if (listener != null) listener.onWorkspaceHandleChanged(handle);
    }

    private static List<Surface> parseSurfaces(Json.Obj snapshot, Map<Long, Long> incarnations) {
        Json.Arr arr = snapshot.optArray("surfaces");
        if (arr == null) return Collections.emptyList();
        List<Surface> parsed = new ArrayList<>(arr.length());
        for (int i = 0; i < arr.length(); i++) {
            Json.Obj item = arr.optObject(i);
            if (item == null) continue;
            long window;
            long incarnation;
            try {
                window = item.getUnsignedLong("window");
                incarnation = item.getUnsignedLong("incarnation");
            } catch (Json.SyntaxException invalid) {
                continue;
            }
            SurfaceKind kind = "monitor".equals(item.optString("kind", "application"))
                    ? SurfaceKind.DISPLAY : SurfaceKind.APPLICATION;
            int width = item.optInt("width", 0);
            int height = item.optInt("height", 0);
            boolean focused = item.optBoolean("focused", false);
            parsed.add(new Surface(window, kind,
                    kind == SurfaceKind.APPLICATION ? window : Surface.NO_APP,
                    kind == SurfaceKind.DISPLAY ? window : Surface.NO_DISPLAY,
                    width, height, focused));
            incarnations.put(window, incarnation);
        }
        return parsed;
    }

    @Nullable
    private static Json.Obj parse(@Nullable String reply) {
        if (reply == null) return null;
        try {
            return Json.parseObject(reply);
        } catch (RuntimeException invalid) {
            return null;
        }
    }

    private static boolean isOk(@Nullable Json.Obj reply) {
        return reply != null && reply.has("ok") && reply.raw("ok") != null;
    }

    @Nullable
    private static Json.Obj okObject(@Nullable Json.Obj reply) {
        return isOk(reply) ? reply.optObject("ok") : null;
    }
}
