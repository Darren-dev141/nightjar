/** Lifecycle and projection controller for one Nightjar Work session on Android. */
package com.limelight.workstation;

import android.app.Activity;
import android.content.Context;
import android.os.Handler;
import android.os.Looper;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.limelight.nativeapi.NativeApiClient;
import com.limelight.nativeapi.NativeApiException;
import com.limelight.nativeapi.NativeWorkstation;
import com.limelight.nvstream.jni.Json;

import java.util.Collections;
import java.util.List;
import java.util.Objects;
import java.util.concurrent.Executor;
import java.util.concurrent.Executors;

/**
 * Owns the explicit Work destination lifecycle: it projects {@link NativeWorkstation.Status}
 * into a {@link WorkHostState} only when the host advertises {@code workstation.control.v1},
 * forwards explicit user intents with monotonic request ids and structured refusal feedback,
 * attaches the {@link WorkSessionBridge} on a {@link NativeWorkstation.SessionReply} ticket, and
 * releases input immediately on disconnect, revocation, focus loss or transport error. Restoring
 * or refreshing the destination only reads status; it never starts a session or a stream and
 * never falls back to GameStream.
 */
public final class WorkSessionController implements WorkHostState.Listener {
    /** UI callbacks used by the controller to keep the Work destination truthful. */
    public interface Host {
        /** Binds or clears the live Work state on the destination view. */
        void bindWorkState(@Nullable WorkHostState state);

        /** The currently bound toolbar, when the destination view is attached. */
        @Nullable default WorkToolbar toolbar() { return null; }

        /** The currently bound window/display switcher, when attached. */
        @Nullable default WorkWindowSwitcher windowSwitcher() { return null; }

        /** Context used for freeform-window launches; null in headless tests. */
        @Nullable default Context context() { return null; }

        /** Plain-language PC name shown in the security-key confirmation banner. */
        @Nullable default String hostName() { return null; }

        /** A typed refusal from {@code POST /workstation/session}. */
        default void onWorkRefusal(@NonNull String action, @NonNull NativeWorkstation.Refused refusal) { }

        /** A transport or host error from a workstation route. */
        default void onWorkError(@NonNull String action, @NonNull NativeApiException error) { }
    }

    private static final long POLL_INTERVAL_MS = 16;
    private static final int MAX_VIDEO_FRAMES_PER_POLL = 4;
    private static final int MAX_AUDIO_BLOCKS_PER_POLL = 8;

    private final WorkHostState state;
    private final WorkSessionBridge bridge;
    private final WorkInputRouter inputRouter;
    private final WorkVideoDecoder videoDecoder;
    private final WorkAudioPlayer audioPlayer;
    private final WorkClipboardBridge clipboardBridge;
    private final WorkWebAuthnBridge webAuthnBridge;
    private final Host host;
    @Nullable private final byte[] hostCertDer;
    @Nullable private final WorkPresentation presentation;
    private final boolean autoPoll;
    @Nullable private final Handler pollHandler;

    private boolean projected;
    @Nullable private String attachedTicket;
    @Nullable private String suppressedTicket;
    private long attachedRevision;
    @Nullable private String attachedPhase;
    @Nullable private String pendingAction = "";
    @Nullable private NativeWorkstation.Refused reportedRefusal;
    @Nullable private WorkSessionBridge.PresentationMode presentationMode =
            WorkSessionBridge.PresentationMode.WINDOW;
    private List<WorkSessionBridge.Surface> surfaces = Collections.emptyList();
    @Nullable private Runnable pollTask;
    private boolean playbackRequested;
    private boolean clipboardRequested;
    private boolean lastClipboardRead;
    private boolean lastClipboardWrite;
    private boolean lastGrantedPlayback;
    private boolean lastGrantedClipboardRead;
    private boolean lastGrantedClipboardWrite;
    private boolean playbackHostStopped;
    private boolean clipboardHostStopped;
    private boolean webAuthnRequested;
    private boolean lastGrantedWebAuthn;
    private boolean webAuthnHostStopped;

    /** Uses a daemon worker and delivers UI callbacks on the Android main thread. */
    public WorkSessionController(@NonNull NativeApiClient client,
                                 @NonNull WorkSessionBridge bridge,
                                 @Nullable byte[] hostCertDer,
                                 @NonNull Host host) {
        this(client, bridge, hostCertDer, host, defaultWorker(), mainThreadExecutor(),
                true, null, null, null, null);
    }

    /** Test/preview constructor with explicit executors. */
    public WorkSessionController(@NonNull NativeApiClient client,
                                 @NonNull WorkSessionBridge bridge,
                                 @Nullable byte[] hostCertDer,
                                 @NonNull Host host,
                                 @NonNull Executor worker,
                                 @NonNull Executor main) {
        this(client, bridge, hostCertDer, host, worker, main, false, null, null, null, null);
    }

    /** Test/preview constructor with explicit media seams and no automatic poll timer. */
    WorkSessionController(@NonNull NativeApiClient client,
                          @NonNull WorkSessionBridge bridge,
                          @Nullable byte[] hostCertDer,
                          @NonNull Host host,
                          @NonNull Executor worker,
                          @NonNull Executor main,
                          @Nullable WorkVideoDecoder videoDecoder,
                          @Nullable WorkAudioPlayer audioPlayer,
                          @Nullable WorkClipboardBridge clipboardBridge) {
        this(client, bridge, hostCertDer, host, worker, main, false,
                videoDecoder, audioPlayer, clipboardBridge, null);
    }

    /** Test/preview constructor with an injectable WebAuthn bridge seam. */
    WorkSessionController(@NonNull NativeApiClient client,
                          @NonNull WorkSessionBridge bridge,
                          @Nullable byte[] hostCertDer,
                          @NonNull Host host,
                          @NonNull Executor worker,
                          @NonNull Executor main,
                          @Nullable WorkVideoDecoder videoDecoder,
                          @Nullable WorkAudioPlayer audioPlayer,
                          @Nullable WorkClipboardBridge clipboardBridge,
                          @Nullable WorkWebAuthnBridge webAuthnBridge) {
        this(client, bridge, hostCertDer, host, worker, main, false,
                videoDecoder, audioPlayer, clipboardBridge, webAuthnBridge);
    }

    private WorkSessionController(@NonNull NativeApiClient client,
                                  @NonNull WorkSessionBridge bridge,
                                  @Nullable byte[] hostCertDer,
                                  @NonNull Host host,
                                  @NonNull Executor worker,
                                  @NonNull Executor main,
                                  boolean autoPoll,
                                  @Nullable WorkVideoDecoder videoDecoder,
                                  @Nullable WorkAudioPlayer audioPlayer,
                                  @Nullable WorkClipboardBridge clipboardBridge,
                                  @Nullable WorkWebAuthnBridge webAuthnBridge) {
        if (client == null) throw new IllegalArgumentException("client");
        if (bridge == null) throw new IllegalArgumentException("bridge");
        if (host == null) throw new IllegalArgumentException("host");
        if (worker == null) throw new IllegalArgumentException("worker");
        if (main == null) throw new IllegalArgumentException("main");
        this.bridge = bridge;
        this.host = host;
        this.hostCertDer = hostCertDer;
        Context context = host.context();
        this.state = new WorkHostState(client, worker, main);
        this.videoDecoder = videoDecoder != null ? videoDecoder
                : new WorkVideoDecoder(this::requestKeyframe);
        this.audioPlayer = audioPlayer != null ? audioPlayer : new WorkAudioPlayer();
        this.clipboardBridge = clipboardBridge != null ? clipboardBridge
                : new WorkClipboardBridge(context, this::sendLocalClipboardText);
        this.clipboardBridge.setListener(this::sendLocalClipboardText);
        this.webAuthnBridge = webAuthnBridge != null ? webAuthnBridge
                : new WorkWebAuthnBridge(bridge,
                        new WorkWebAuthnBridge.AndroidAuthenticator(context), host.hostName());
        this.state.setWebAuthnBridge(this.webAuthnBridge);
        this.inputRouter = new WorkInputRouter(bridge, () -> {
            if (!state.isInputReleased()) state.releaseLocalInput();
            onLocalInputReleased();
        });
        this.presentation = context instanceof Activity
                ? new WorkPresentation((Activity) context) : null;
        if (presentation != null) {
            presentation.setInputRouter(inputRouter);
            presentation.setSurfaceListener(new WorkPresentation.SurfaceListener() {
                @Override
                public void onSurfaceAvailable(@NonNull WorkHostState.Display display,
                                               @NonNull android.view.Surface surface) {
                    WorkSessionController.this.videoDecoder.setSurface(display.id, surface);
                }

                @Override
                public void onSurfaceDestroyed(@NonNull WorkHostState.Display display) {
                    WorkSessionController.this.videoDecoder.removeSurface(display.id);
                }
            });
        }
        Looper looper = autoPoll ? Looper.getMainLooper() : null;
        this.autoPoll = autoPoll && looper != null;
        this.pollHandler = this.autoPoll ? new Handler(looper) : null;
        this.state.addListener(this);
    }

    private static Executor defaultWorker() {
        return Executors.newSingleThreadExecutor(runnable -> {
            Thread thread = new Thread(runnable, "nightjar-work-session");
            thread.setDaemon(true);
            return thread;
        });
    }

    private static Executor mainThreadExecutor() {
        Looper looper = Looper.getMainLooper();
        if (looper == null) return Runnable::run;
        Handler handler = new Handler(looper);
        return handler::post;
    }

    public WorkHostState state() {
        return state;
    }

    /** Alias for {@link #state()}. */
    public WorkHostState hostState() {
        return state;
    }

    public WorkSessionBridge bridge() {
        return bridge;
    }

    /** True while the native TLS Work transport is attached. */
    public boolean isConnected() {
        return bridge.isConnected();
    }

    public WorkInputRouter inputRouter() {
        return inputRouter;
    }

    public WorkVideoDecoder videoDecoder() {
        return videoDecoder;
    }

    public WorkAudioPlayer audioPlayer() {
        return audioPlayer;
    }

    public WorkClipboardBridge clipboardBridge() {
        return clipboardBridge;
    }

    public WorkWebAuthnBridge webAuthnBridge() {
        return webAuthnBridge;
    }

    @Nullable
    public WorkPresentation presentation() {
        return presentation;
    }

    public boolean isPolling() {
        return pollTask != null;
    }

    public boolean isProjected() {
        return projected;
    }

    @Nullable
    public String attachedTicketToken() {
        return attachedTicket;
    }

    @NonNull
    public List<WorkSessionBridge.Surface> surfaces() {
        return surfaces;
    }

    public void setPresentationMode(@NonNull WorkSessionBridge.PresentationMode mode) {
        presentationMode = mode == null ? WorkSessionBridge.PresentationMode.WINDOW : mode;
        if (bridge.isConnected()) bridge.setPresentationMode(presentationMode);
    }

    // ------------------------------------------------------------------
    // Capability gate and read-only projection
    // ------------------------------------------------------------------

    /**
     * Refreshes the destination when the host advertises {@code workstation.control.v1}. When
     * not advertised, or when status refuses with 403/unavailable, the destination stays on the
     * unbound placeholder. Only status is read; nothing is started automatically.
     */
    public void refresh(boolean workstationControlAdvertised) {
        if (!workstationControlAdvertised) {
            disableProjection();
            return;
        }
        if (!projected) {
            projected = true;
            if (presentation != null) presentation.start();
            host.bindWorkState(state);
        }
        state.refreshStatus();
    }

    /** Reads the optional read-only routes once a controller is attached. */
    public void refreshOptionalState() {
        if (!projected || !state.hasAttachment()) return;
        state.refreshDisplays();
        state.refreshApps();
        state.refreshViewers();
        state.refreshPeripherals();
        state.refreshManage();
    }

    public void applyStatusJson(@NonNull Json.Obj status) {
        state.applyStatusJson(status);
    }

    public void applyDisplaysJson(@NonNull Json.Obj displays) {
        state.applyDisplaysJson(displays);
    }

    public void applyAppsJson(@NonNull Json.Obj apps) {
        state.applyAppsJson(apps);
    }

    public void applyViewersJson(@NonNull Json.Obj viewers) {
        state.applyViewersJson(viewers);
    }

    public void applyManageJson(@NonNull Json.Obj manage) {
        state.applyManageJson(manage);
    }

    public void applyBrowserJson(@NonNull Json.Obj browser) {
        state.applyBrowserJson(browser);
    }

    // ------------------------------------------------------------------
    // Explicit session intents
    // ------------------------------------------------------------------

    public void start() {
        act("start", state::start);
    }

    public void resume() {
        act("resume", state::resume);
    }

    public void watch() {
        act("watch", state::watch);
    }

    public void handoff() {
        act("handoff", state::handoff);
    }

    public void disconnect() {
        act("disconnect", state::disconnect);
    }

    public void restart(boolean confirmRestart) {
        act("restart", () -> state.restart(confirmRestart));
    }

    public void end(boolean confirmEnd) {
        act("end", () -> state.end(confirmEnd));
    }

    // ------------------------------------------------------------------
    // Viewers, displays, apps, manage and browser intents
    // ------------------------------------------------------------------

    public void refreshViewers() {
        act("viewers", state::refreshViewers);
    }

    public void inviteViewer(@NonNull String device) {
        act("invite viewer", () -> state.inviteViewer(device));
    }

    public void removeViewer(long visit) {
        act("remove viewer", () -> state.removeViewer(visit));
    }

    public void refreshDisplays() {
        act("displays", state::refreshDisplays);
    }

    public void applyDisplays(@NonNull List<WorkHostState.Display> displays) {
        act("apply displays", () -> state.applyDisplays(displays));
    }

    public void matchClientDisplay(int width, int height, int refreshMillihz, boolean hdr) {
        act("match display", () -> state.matchClientDisplay(width, height, refreshMillihz, hdr));
    }

    public void refreshApps() {
        act("apps", state::refreshApps);
    }

    public void launchApp(long appId) {
        act("launch app", () -> state.launchApp(appId));
    }

    public void closeAppWindow(long appId) {
        act("close window", () -> state.closeAppWindow(appId));
    }

    public void transferApp(long appId, long presentationId) {
        act("transfer app", () -> state.transferApp(appId, presentationId));
    }

    public void refreshManage() {
        act("manage", state::refreshManage);
    }

    public void refreshPeripherals() {
        act("peripherals", state::refreshPeripherals);
    }

    public void terminateProcess(int pid, long createdUnixMs) {
        act("terminate process", () -> state.terminateProcess(pid, createdUnixMs));
    }

    public void attachPeripheral(long peripheralId) {
        act("peripheral", () -> state.attachPeripheral(peripheralId));
    }

    public void detachPeripheral(long peripheralId) {
        act("peripheral", () -> state.detachPeripheral(peripheralId));
    }

    /** Opens the integrated terminal only when the caller's live terminal grant allows it. */
    public void openTerminal() {
        if (!state.grants().terminal) {
            NativeApiException denied = new NativeApiException(
                    NativeApiException.Kind.INVALID_ARGUMENT,
                    "The terminal grant is required for the integrated terminal.");
            host.onWorkError("terminal", denied);
            return;
        }
        act("terminal", state::openTerminal);
    }

    public void issueBrowserGrant(int seconds) {
        act("browser grant", () -> state.issueBrowserGrant(seconds));
    }

    public void revokeBrowserGrant(@NonNull String token) {
        act("browser grant", () -> state.revokeBrowserGrant(token));
    }

    public void clearIssuedBrowserGrant() {
        act("browser grant", state::clearIssuedBrowserGrant);
    }

    public void setPeripheralClassEnabled(@NonNull String peripheralClass, boolean enabled) {
        act("peripheral", () -> state.setPeripheralClassEnabled(peripheralClass, enabled));
    }

    // ------------------------------------------------------------------
    // Local presentation state and file consent intents
    // ------------------------------------------------------------------

    public void togglePinned(long appId) {
        act("pin", () -> state.togglePinned(appId));
    }

    public void setQualityMode(@NonNull WorkHostState.QualityMode mode) {
        act("quality", () -> state.setQualityMode(mode));
    }

    public void setResourceProfile(@NonNull WorkHostState.ResourceProfile profile) {
        act("profile", () -> state.setResourceProfile(profile));
    }

    public void setCustomLimits(int cpuPercent, int bandwidthKbps, int frameRateHz,
                                int gpuPercent) {
        act("limits", () -> state.setCustomLimits(cpuPercent, bandwidthKbps, frameRateHz,
                gpuPercent));
    }

    public void setClipboardReadEnabled(boolean on) {
        act("clipboard read", () -> state.setClipboardReadEnabled(on));
    }

    public void setClipboardWriteEnabled(boolean on) {
        act("clipboard write", () -> state.setClipboardWriteEnabled(on));
    }

    public void setNotificationsEnabled(boolean on) {
        act("notifications", () -> state.setNotificationsEnabled(on));
    }

    public void setRecording(boolean recording) {
        act("recording", () -> state.setRecording(recording));
    }

    public boolean acceptFileOffer(@NonNull String offerId, boolean consent) {
        if (!requireControl("file offer")) return false;
        suppressedTicket = null;
        pendingAction = "file offer";
        return state.acceptFileOffer(offerId, consent);
    }

    public boolean resumeTransfer(@NonNull String transferId, boolean freshConsent) {
        if (!requireControl("file transfer")) return false;
        suppressedTicket = null;
        pendingAction = "file transfer";
        return state.resumeTransfer(transferId, freshConsent);
    }

    public void cancelTransfer(@NonNull String transferId) {
        act("file transfer", () -> state.cancelTransfer(transferId));
    }

    // ------------------------------------------------------------------
    // Input and surface helpers
    // ------------------------------------------------------------------

    /** Clears held input and releases the remote side when the Activity loses focus. */
    public void onFocusLost() {
        inputRouter.onFocusLost();
        webAuthnBridge.onFocusLost();
    }

    /** Immediately releases every held remote key/button and marks local input released. */
    public void releaseLocalInput() {
        inputRouter.releaseAll();
    }

    /** Re-enables local input after the user explicitly takes control again. */
    public void takeInput() {
        if (state.isInputReleased()) state.takeLocalInput();
        else inputRouter.takeInput();
        playbackRequested = false;
        clipboardRequested = false;
        lastClipboardRead = false;
        lastClipboardWrite = false;
        playbackHostStopped = false;
        clipboardHostStopped = false;
        if (bridge.isConnected()) syncLiveMediaGrants();
    }

    /** Requests a fresh IDR from the host and decoder on decode errors or surface changes. */
    public void requestKeyframe() {
        if (!bridge.isConnected() || !state.hasAttachment()) return;
        bridge.controlChannel("{\"op\":\"request_keyframe\"}");
    }

    /** Blanks video, stops playback and clipboard sync, and stops polling on Activity pause. */
    public void onPause() {
        stopPollLoop();
        inputRouter.releaseHeldInput();
        webAuthnBridge.onBackground();
        clearLiveMediaOnLoss();
        if (presentation != null) {
            presentation.setBlanked(true);
            presentation.stop();
        }
    }

    /** Restarts presentation and the media poll loop without starting a new session. */
    public void onResume() {
        if (projected && presentation != null) presentation.start();
        if (bridge.isConnected() && attachedTicket != null) startPollLoop();
    }

    /**
     * Refreshes the published surfaces and drains queued video frames, audio blocks and remote
     * clipboard updates into the live media components.
     */
    @NonNull
    public List<WorkSessionBridge.Surface> pollSurfaces() {
        if (!bridge.isConnected()) {
            surfaces = Collections.emptyList();
            if (attachedTicket != null) {
                clearLiveMediaOnLoss();
                detachSession();
                inputRouter.releaseHeldInput();
                surfaceRefreshAfterDetach();
            }
            return surfaces;
        }
        List<WorkSessionBridge.Surface> polled = bridge.pollSurfaces();
        if (!bridge.isConnected()) {
            surfaces = Collections.emptyList();
            clearLiveMediaOnLoss();
            if (attachedTicket != null) {
                detachSession();
                inputRouter.releaseHeldInput();
                surfaceRefreshAfterDetach();
            }
            return surfaces;
        }
        surfaces = polled == null ? Collections.<WorkSessionBridge.Surface>emptyList()
                : Collections.unmodifiableList(polled);
        handlePollEvents();
        syncLiveMediaGrants();
        if (webAuthnRequested) {
            try {
                webAuthnBridge.poll();
            } catch (RuntimeException ignored) {
                // A failing poll never crashes the Work UI loop.
            }
        }
        drainLiveMedia();
        return surfaces;
    }

    /** Alias for {@link #pollSurfaces()} used by the live poll loop and tests. */
    public void pollLive() {
        pollSurfaces();
    }

    private void handlePollEvents() {
        String event = bridge.lastPollEvent();
        String service = bridge.lastPollService();
        if (event == null) return;
        if (("stopped".equals(event) || "refused".equals(event)) && "playback".equals(service)) {
            audioPlayer.clear();
            playbackRequested = false;
            playbackHostStopped = true;
        }
        if (("stopped".equals(event) || "refused".equals(event)) && "clipboard".equals(service)) {
            clipboardBridge.detach();
            clipboardRequested = false;
            clipboardHostStopped = true;
            lastClipboardRead = false;
            lastClipboardWrite = false;
        }
        if (("stopped".equals(event) || "refused".equals(event)) && "webauthn".equals(service)) {
            webAuthnBridge.onConnectionLost();
            webAuthnRequested = false;
            webAuthnHostStopped = true;
        }
    }

    private void syncLiveMediaGrants() {
        boolean attached = bridge.isConnected() && state.hasAttachment()
                && !state.isDetached() && !state.isBlocked() && !state.isEnded();
        boolean inputReleased = state.isInputReleased();
        boolean playback = attached && !inputReleased
                && state.grants().hasPeripheral("playback");
        if (playback != lastGrantedPlayback) {
            playbackHostStopped = false;
            lastGrantedPlayback = playback;
        }
        if (!playback) {
            audioPlayer.setPlaybackEnabled(false);
            if (playbackRequested && attached && !inputReleased) {
                bridge.controlChannel("{\"op\":\"stop_audio\",\"direction\":\"playback\"}");
            }
            playbackRequested = false;
        } else if (playbackHostStopped) {
            audioPlayer.setPlaybackEnabled(false);
            playbackRequested = false;
        } else {
            audioPlayer.setPlaybackEnabled(true);
            if (!playbackRequested) {
                bridge.controlChannel("{\"op\":\"begin_audio\",\"direction\":\"playback\"}");
                playbackRequested = true;
            }
        }
        boolean read = attached && !inputReleased && state.grants().clipboardRead
                && state.clipboardReadEnabled();
        boolean write = attached && !inputReleased && state.grants().clipboardWrite
                && state.clipboardWriteEnabled();
        if (read != lastGrantedClipboardRead || write != lastGrantedClipboardWrite) {
            clipboardHostStopped = false;
            lastGrantedClipboardRead = read;
            lastGrantedClipboardWrite = write;
        }
        if (!read && !write) {
            if (clipboardRequested && attached && !inputReleased) {
                bridge.controlChannel("{\"op\":\"stop_clipboard\"}");
            }
            clipboardBridge.detach();
            clipboardRequested = false;
            lastClipboardRead = false;
            lastClipboardWrite = false;
        } else if (clipboardHostStopped) {
            clipboardBridge.detach();
            clipboardRequested = false;
            lastClipboardRead = false;
            lastClipboardWrite = false;
        } else {
            if (clipboardRequested
                    && (read != lastClipboardRead || write != lastClipboardWrite)) {
                bridge.controlChannel("{\"op\":\"stop_clipboard\"}");
                clipboardRequested = false;
            }
            if (!clipboardRequested) {
                String op = "{\"op\":\"begin_clipboard\",\"read\":" + read
                        + ",\"write\":" + write + "}";
                bridge.controlChannel(op);
                clipboardRequested = true;
                lastClipboardRead = read;
                lastClipboardWrite = write;
            }
            clipboardBridge.updateGrants(read, write);
        }
        boolean securityKey = attached && !inputReleased && state.grants().control
                && state.grants().hasPeripheral(NativeWorkstation.PERIPHERAL_SECURITY_KEY)
                && state.supportsSecurityKeys() && state.securityKeyEnabled();
        if (securityKey != lastGrantedWebAuthn) {
            webAuthnHostStopped = false;
            lastGrantedWebAuthn = securityKey;
        }
        if (!securityKey) {
            if (webAuthnRequested && attached && !inputReleased) {
                bridge.controlChannel("{\"op\":\"stop_webauthn\"}");
            }
            webAuthnRequested = false;
            webAuthnBridge.setEnabled(false);
        } else if (webAuthnHostStopped) {
            webAuthnBridge.setEnabled(false);
        } else {
            webAuthnBridge.setEnabled(true);
            if (!webAuthnRequested) {
                boolean started = bridge.controlChannel("{\"op\":\"begin_webauthn\"}");
                if (started) webAuthnRequested = true;
            }
        }
        if (!attached) {
            if (videoDecoder.hasCodec() || !videoDecoder.isBlanked()) videoDecoder.clear();
            if (presentation != null) presentation.setBlanked(true);
        }
    }

    private void drainLiveMedia() {
        if (!bridge.isConnected()) return;
        for (int i = 0; i < MAX_VIDEO_FRAMES_PER_POLL; i++) {
            WorkVideoDecoder.Frame frame;
            try {
                frame = bridge.pollVideoFrame();
            } catch (RuntimeException failure) {
                break;
            }
            if (frame == null) break;
            videoDecoder.decode(frame);
        }
        for (int i = 0; i < MAX_AUDIO_BLOCKS_PER_POLL; i++) {
            short[] block;
            try {
                block = bridge.pollAudioBlock();
            } catch (RuntimeException failure) {
                break;
            }
            if (block == null) break;
            audioPlayer.playBlock(block);
            java.util.Arrays.fill(block, (short) 0);
        }
        WorkSessionBridge.ClipboardText incoming;
        try {
            incoming = bridge.pollClipboard();
        } catch (RuntimeException failure) {
            incoming = null;
        }
        if (incoming != null && state.grants().clipboardRead
                && state.clipboardReadEnabled() && !state.isInputReleased()) {
            clipboardBridge.applyRemote(incoming.revision, incoming.text);
        }
    }

    private void sendLocalClipboardText(@NonNull String text) {
        if (text == null || text.isEmpty()) return;
        if (!bridge.isConnected() || state.isInputReleased()) return;
        if (!state.grants().clipboardWrite || !state.clipboardWriteEnabled()) return;
        bridge.copyClipboardText(text);
    }

    private void onLocalInputReleased() {
        playbackRequested = false;
        clipboardRequested = false;
        lastClipboardRead = false;
        lastClipboardWrite = false;
        playbackHostStopped = false;
        clipboardHostStopped = false;
        webAuthnBridge.onBackground();
        audioPlayer.clear();
        clipboardBridge.detach();
    }

    private void clearLiveMediaOnLoss() {
        playbackRequested = false;
        clipboardRequested = false;
        lastClipboardRead = false;
        lastClipboardWrite = false;
        lastGrantedPlayback = false;
        lastGrantedClipboardRead = false;
        lastGrantedClipboardWrite = false;
        lastGrantedWebAuthn = false;
        playbackHostStopped = false;
        clipboardHostStopped = false;
        webAuthnBridge.onConnectionLost();
        audioPlayer.clear();
        videoDecoder.clear();
        clipboardBridge.detach();
        if (presentation != null) presentation.setBlanked(true);
    }

    private void startPollLoop() {
        if (!autoPoll || pollHandler == null || pollTask != null) return;
        Runnable task = new Runnable() {
            @Override
            public void run() {
                if (pollTask != this) return;
                if (!bridge.isConnected() || attachedTicket == null) {
                    pollTask = null;
                    return;
                }
                pollSurfaces();
                if (pollTask == this) pollHandler.postDelayed(this, POLL_INTERVAL_MS);
            }
        };
        pollTask = task;
        pollHandler.post(task);
    }

    private void stopPollLoop() {
        if (pollHandler != null && pollTask != null) {
            pollHandler.removeCallbacks(pollTask);
        }
        pollTask = null;
    }

    /**
     * Opens one published application surface in a freeform window where Android supports it,
     * otherwise opens the in-app {@link WorkWindowSwitcher}. Display surfaces are left to
     * {@link WorkPresentation}.
     */
    public boolean openSurface(@NonNull WorkSessionBridge.Surface surface) {
        if (surface == null || !surface.isApplication()) return false;
        Context context = host.context();
        WorkWindowSwitcher switcher = host.windowSwitcher();
        if (context != null) {
            return WorkFreeformLauncher.launchOrSwitch(context, surface.appId, null, switcher);
        }
        if (switcher != null) {
            switcher.show();
        }
        return false;
    }

    // ------------------------------------------------------------------
    // WorkHostState.Listener
    // ------------------------------------------------------------------

    @Override
    public void onWorkStateChanged(@NonNull WorkHostState changed) {
        if (changed != state) return;
        NativeWorkstation.Refused refusal = state.lastRefusal();
        if (refusal != null && refusal != reportedRefusal) {
            reportedRefusal = refusal;
            host.onWorkRefusal(pendingAction == null ? "session" : pendingAction, refusal);
            inputRouter.releaseHeldInput();
        }
        syncAttachment();
        syncInputReleased();
        if (bridge.isConnected()) syncLiveMediaGrants();
        if (presentation != null && projected) {
            presentation.start();
            presentation.updateVirtualDisplays(state.hasAttachment()
                    ? state.displays() : Collections.emptyList());
        }
        WorkToolbar toolbar = host.toolbar();
        if (toolbar != null) toolbar.render();
        WorkWindowSwitcher switcher = host.windowSwitcher();
        if (switcher != null) switcher.render();
    }

    @Override
    public void onWorkError(@NonNull String action, @NonNull NativeApiException error) {
        inputRouter.releaseHeldInput();
        if ("status".equals(action) && isStatusUnavailable(error)) {
            // The host advertised control but refuses status or is unavailable: keep the
            // unbound ws_cannot_start placeholder instead of presenting a hollow controller.
            disableProjection();
            host.onWorkError(action, error);
            return;
        }
        if (error.isUnreachable() || error.getKind() == NativeApiException.Kind.TLS
                || error.getKind() == NativeApiException.Kind.CERTIFICATE_MISMATCH
                || error.getHttpStatus() == 401 || error.getHttpStatus() == 403) {
            suppressCurrentTicket();
            detachSession();
            surfaceRefreshAfterDetach();
        }
        host.onWorkError(action, error);
    }

    private void syncAttachment() {
        NativeWorkstation.AttachmentTicket ticket = state.lastTicket();
        // Handoff releases control on the host and returns the retired visit as a 'released'
        // acknowledgement (just like Disconnect). It never grants an attachment: detach and
        // release local input instead of attaching the retired ticket.
        boolean releasedAck = ticket != null && ("released".equals(ticket.role)
                || "released".equals(state.phase()));
        boolean handoffOrDisconnect = "handoff".equals(pendingAction)
                || "disconnect".equals(pendingAction) || "end".equals(pendingAction);
        if (attachedTicket != null && revokedByStatus()) {
            suppressCurrentTicket();
            detachSession();
            inputRouter.releaseHeldInput();
            surfaceRefreshAfterDetach();
            return;
        }
        boolean suppressed = ticket != null && ticket.token != null
                && ticket.token.equals(suppressedTicket);
        // A successful handoff/disconnect/end already clears hasAttachment(); a refused one keeps
        // the active attachment, so handoffOrDisconnect must not detach it here.
        boolean hold = !suppressed && !releasedAck
                && state.hasAttachment() && ticket != null && ticket.token != null
                && !ticket.token.isEmpty();
        if (!hold) {
            if (attachedTicket != null || bridge.isConnected()) {
                detachSession();
                surfaceRefreshAfterDetach();
            } else if (releasedAck || handoffOrDisconnect) {
                // Ensure held local input is released even if the bridge never attached.
                inputRouter.releaseHeldInput();
            }
            return;
        }
        if (Objects.equals(attachedTicket, ticket.token)) return;
        byte[] cert = hostCertDer == null ? new byte[0] : hostCertDer;
        boolean attached;
        try {
            attached = bridge.attach(ticket, cert);
        } catch (RuntimeException failure) {
            attached = false;
        }
        if (!attached) {
            attachedTicket = null;
            suppressedTicket = ticket.token;
            inputRouter.releaseHeldInput();
            host.onWorkError("attach", new NativeApiException(
                    NativeApiException.Kind.UNAVAILABLE,
                    "Could not attach the Work session transport."));
            return;
        }
        attachedTicket = ticket.token;
        suppressedTicket = null;
        attachedRevision = state.revision();
        attachedPhase = state.phase();
        bridge.setPresentationMode(presentationMode);
        pollSurfaces();
        startPollLoop();
    }

    /**
     * A fresh status read reporting a blocked, detached or ended phase after attachment proves
     * the host revoked or ended this visit. The pre-attach "ended" status is ignored because a
     * start/resume ticket arrives before the next status read.
     */
    private boolean revokedByStatus() {
        if (!state.hasStatus()) return false;
        String phase = state.phase();
        boolean dead = "blocked".equals(phase) || "detached".equals(phase)
                || "ended".equals(phase);
        if (!dead) return false;
        return state.revision() != attachedRevision || !Objects.equals(attachedPhase, phase);
    }

    private void syncInputReleased() {
        if (state.isInputReleased() && !inputRouter.isInputReleased()) {
            inputRouter.releaseAll();
        } else if (!state.isInputReleased() && inputRouter.isInputReleased()) {
            inputRouter.takeInput();
        }
    }

    private void surfaceRefreshAfterDetach() {
        surfaces = Collections.emptyList();
        WorkWindowSwitcher switcher = host.windowSwitcher();
        if (switcher != null) switcher.render();
    }

    private void suppressCurrentTicket() {
        if (attachedTicket != null) {
            suppressedTicket = attachedTicket;
        } else if (state.lastTicket() != null && state.lastTicket().token != null) {
            suppressedTicket = state.lastTicket().token;
        }
    }

    private void detachSession() {
        stopPollLoop();
        clearLiveMediaOnLoss();
        webAuthnBridge.detach();
        webAuthnRequested = false;
        webAuthnHostStopped = false;
        if (attachedTicket != null || bridge.isConnected()) {
            inputRouter.clearHeldInput();
            bridge.releaseInput();
            bridge.detach();
        }
        attachedTicket = null;
        attachedPhase = null;
    }

    private void disableProjection() {
        detachSession();
        suppressedTicket = null;
        surfaces = Collections.emptyList();
        if (presentation != null) presentation.stop();
        if (projected) {
            projected = false;
            host.bindWorkState(null);
        }
    }

    private boolean requireControl(String action) {
        if (projected) return true;
        host.onWorkError(action, new NativeApiException(
                NativeApiException.Kind.INVALID_ARGUMENT,
                "Workstation control is not advertised or is unavailable on this host."));
        return false;
    }

    private void act(String action, Runnable call) {
        if (!requireControl(action)) return;
        pendingAction = action;
        // A new explicit intent may establish a fresh attachment; clear a stale suppression.
        suppressedTicket = null;
        call.run();
    }

    private static boolean isStatusUnavailable(@NonNull NativeApiException error) {
        if (error.getKind() == NativeApiException.Kind.UNAVAILABLE) return true;
        int status = error.getHttpStatus();
        if (status == 403) return true;
        String code = error.getCode();
        if (code == null) return false;
        return code.contains("forbidden") || code.contains("workstation_unavailable")
                || code.contains("workstation_not_available");
    }

    /** Detaches the transport, releases input and clears the bound destination. Idempotent. */
    public void release() {
        state.removeListener(this);
        inputRouter.releaseHeldInput();
        stopPollLoop();
        clearLiveMediaOnLoss();
        webAuthnBridge.detach();
        disableProjection();
        videoDecoder.release();
    }

    @Override
    public String toString() {
        return "WorkSessionController{projected=" + projected
                + ",attached=" + (attachedTicket != null) + "}";
    }
}
