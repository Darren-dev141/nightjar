/** Live state and typed native-API operations for one Nightjar Work destination. */
package com.limelight.workstation;

import android.os.Handler;
import android.os.Looper;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.limelight.nativeapi.NativeApiClient;
import com.limelight.nativeapi.NativeApiException;
import com.limelight.nativeapi.NativeWorkstation;
import com.limelight.nvstream.jni.Json;

import java.math.BigInteger;
import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.Executor;
import java.util.concurrent.Executors;

/**
 * Holds the current Workstation Mode projection and runs the seven
 * {@code /api/native/v1/workstation/*} routes through {@link NativeApiClient}. Every mutation is
 * explicit; merely restoring or binding the Work destination never starts a workstation or a
 * stream. Attachment tokens stay in memory only and are never logged or included in
 * {@link #toString()}.
 */
public final class WorkHostState {
    /** Receives state changes and operation errors on the configured callback executor. */
    public interface Listener {
        void onWorkStateChanged(@NonNull WorkHostState state);
        default void onWorkError(@NonNull String action, @NonNull NativeApiException error) { }
    }

    /** One controller or viewer member as reported by the host. */
    public static final class Member {
        public final String role;
        public final String device;
        public final long sinceUnixMs;
        public final long visit;

        Member(String role, String device, long sinceUnixMs, long visit) {
            this.role = role == null ? "unknown" : role;
            this.device = device == null ? "" : device;
            this.sinceUnixMs = sinceUnixMs;
            this.visit = visit;
        }
    }

    /** This device's live effective Work grants, exactly as the host reports them. */
    public static final class Grants {
        public final String role;
        public final boolean wan;
        public final boolean control;
        public final boolean terminal;
        public final boolean clipboardRead;
        public final boolean clipboardWrite;
        public final boolean filesRead;
        public final boolean filesWrite;
        public final boolean notifications;
        public final boolean approvalRequired;
        public final Set<String> peripherals;

        static final Grants NONE = new Grants(null, false, false, false, false, false,
                false, false, false, false, Collections.<String>emptySet());

        Grants(String role, boolean wan, boolean control, boolean terminal,
               boolean clipboardRead, boolean clipboardWrite, boolean filesRead,
               boolean filesWrite, boolean notifications, boolean approvalRequired,
               Set<String> peripherals) {
            this.role = role == null ? "unknown" : role;
            this.wan = wan;
            this.control = control;
            this.terminal = terminal;
            this.clipboardRead = clipboardRead;
            this.clipboardWrite = clipboardWrite;
            this.filesRead = filesRead;
            this.filesWrite = filesWrite;
            this.notifications = notifications;
            this.approvalRequired = approvalRequired;
            this.peripherals = Collections.unmodifiableSet(new LinkedHashSet<>(peripherals));
        }

        public boolean hasPeripheral(String peripheralClass) {
            return peripheralClass != null && peripherals.contains(peripheralClass);
        }

        /** True only when this caller holds control and the explicit security-key grant. */
        public boolean hasSecurityKey() {
            return control && hasPeripheral(NativeWorkstation.PERIPHERAL_SECURITY_KEY);
        }
    }

    /** Scoped rates only; never identifiers or content. */
    public static final class Telemetry {
        public final int videoRateMillihz;
        public final int bitrateKbps;
        public final long sampleAgeMs;

        Telemetry(int videoRateMillihz, int bitrateKbps, long sampleAgeMs) {
            this.videoRateMillihz = videoRateMillihz;
            this.bitrateKbps = bitrateKbps;
            this.sampleAgeMs = sampleAgeMs;
        }
    }

    /** One viewer visit with the identifier needed for an exact removal. */
    public static final class Viewer {
        public final long visit;
        public final String role;
        public final String device;
        public final long sinceUnixMs;

        Viewer(long visit, String role, String device, long sinceUnixMs) {
            this.visit = visit;
            this.role = role == null ? "viewer" : role;
            this.device = device == null ? "" : device;
            this.sinceUnixMs = sinceUnixMs;
        }
    }

    /** One workstation display in virtual desktop coordinates. */
    public static final class Display {
        public final long id;
        public final int x;
        public final int y;
        public final int width;
        public final int height;
        public final int scalePct;
        public final String orientation;
        public final boolean primary;

        public Display(long id, int x, int y, int width, int height, int scalePct,
                       String orientation, boolean primary) {
            this.id = id;
            this.x = x;
            this.y = y;
            this.width = width;
            this.height = height;
            this.scalePct = scalePct;
            this.orientation = orientation == null ? "landscape" : orientation;
            this.primary = primary;
        }

        public Display withScale(int nextScalePct) {
            return new Display(id, x, y, width, height, Math.max(25, Math.min(400, nextScalePct)),
                    orientation, primary);
        }

        public Display rotated() {
            String next;
            switch (orientation) {
                case "landscape": next = "portrait"; break;
                case "portrait": next = "landscape_flipped"; break;
                case "landscape_flipped": next = "portrait_flipped"; break;
                default: next = "landscape"; break;
            }
            int w = width;
            int h = height;
            if ((next.startsWith("portrait") && w > h) || (next.startsWith("landscape") && h > w)) {
                w = height;
                h = width;
            }
            return new Display(id, x, y, w, h, scalePct, next, primary);
        }

        public boolean isPortrait() {
            return orientation.startsWith("portrait");
        }
    }

    /** One workstation application state; no titles or PIDs travel on this route. */
    public static final class App {
        public final long appId;
        public final String state;
        @Nullable public final Long presentation;

        App(long appId, String state, @Nullable Long presentation) {
            this.appId = appId;
            this.state = state == null ? "unknown" : state;
            this.presentation = presentation;
        }
    }

    /** One workstation-scoped process with the PID and creation time verified on actions. */
    public static final class Process {
        public final int pid;
        public final long createdUnixMs;
        public final String kind;

        Process(int pid, long createdUnixMs, String kind) {
            this.pid = pid;
            this.createdUnixMs = createdUnixMs;
            this.kind = kind == null ? "unknown" : kind;
        }
    }

    /** One known peripheral and whether the workstation currently has it attached. */
    public static final class Peripheral {
        public final long id;
        public final String peripheralClass;
        public final boolean attached;

        Peripheral(long id, String peripheralClass, boolean attached) {
            this.id = id;
            this.peripheralClass = peripheralClass == null ? "unknown" : peripheralClass;
            this.attached = attached;
        }
    }

    /** The terminal app opened by the separate terminal grant. */
    public static final class Terminal {
        public final long appId;
        public final long sinceUnixMs;

        Terminal(long appId, long sinceUnixMs) {
            this.appId = appId;
            this.sinceUnixMs = sinceUnixMs;
        }
    }

    /** One live browser attach grant without its secret token. */
    public static final class BrowserGrant {
        public final long expiresUnixMs;
        @Nullable public final Long lastUsedUnixMs;

        BrowserGrant(long expiresUnixMs, @Nullable Long lastUsedUnixMs) {
            this.expiresUnixMs = expiresUnixMs;
            this.lastUsedUnixMs = lastUsedUnixMs;
        }
    }

    /** The newly issued browser attach token; answered exactly once and never logged. */
    public static final class IssuedBrowserGrant {
        public final String token;
        public final long expiresUnixMs;

        IssuedBrowserGrant(String token, long expiresUnixMs) {
            this.token = token;
            this.expiresUnixMs = expiresUnixMs;
        }

        @Override
        public String toString() {
            return "IssuedBrowserGrant{expiresUnixMs=" + expiresUnixMs + "}";
        }
    }

    /** One offered file from the paired file channel; consent is required per entry. */
    public static final class FileOffer {
        public final String id;
        public final String name;
        public final String direction;
        public final long sizeBytes;
        public final boolean requiresConsent;

        public FileOffer(String id, String name, String direction, long sizeBytes,
                         boolean requiresConsent) {
            this.id = id == null ? "" : id;
            this.name = name == null ? "" : name;
            this.direction = direction == null ? "incoming" : direction;
            this.sizeBytes = sizeBytes;
            this.requiresConsent = requiresConsent;
        }
    }

    /** One active or resumable file transfer; resume always needs fresh consent. */
    public static final class FileTransfer {
        public final String id;
        public final String name;
        public final String direction;
        public final long bytesDone;
        public final long totalBytes;
        public final String state;
        public final boolean resumable;

        public FileTransfer(String id, String name, String direction, long bytesDone,
                            long totalBytes, String state, boolean resumable) {
            this.id = id == null ? "" : id;
            this.name = name == null ? "" : name;
            this.direction = direction == null ? "incoming" : direction;
            this.bytesDone = bytesDone;
            this.totalBytes = totalBytes;
            this.state = state == null ? "active" : state;
            this.resumable = resumable;
        }

        public boolean isActive() { return "active".equals(state); }
        public boolean isResumable() { return resumable || "resumable".equals(state); }
        public boolean isCancelled() { return "cancelled".equals(state); }
    }

    /** Read-only summary of one shared folder or mounted drive. */
    public static final class MountSummary {
        public final String name;
        public final String path;
        public final String access;

        public MountSummary(String name, String path, String access) {
            this.name = name == null ? "" : name;
            this.path = path == null ? "" : path;
            this.access = access == null ? "read" : access;
        }
    }

    /** Workstation image-quality presets. Lossless desktop is reported with a compatibility badge. */
    public enum QualityMode {
        TEXT_FULL_CHROMA("Text / full chroma"),
        DRAWING_3D("Drawing / 3D"),
        VIDEO("Video"),
        CREATIVE_COLOR("Creative color"),
        LOSSLESS_DESKTOP("Lossless desktop");

        public final String label;

        QualityMode(String label) { this.label = label; }
    }

    /** Workstation resource profiles. Balanced is the default. */
    public enum ResourceProfile {
        BALANCED("Balanced"),
        PROTECT_LOCAL_GAMING("Protect local gaming"),
        WORKSTATION_PRIORITY("Workstation priority"),
        CUSTOM("Custom");

        public final String label;

        ResourceProfile(String label) { this.label = label; }
    }

    private interface Call<T> {
        T call() throws NativeApiException;
    }

    private final NativeApiClient client;
    private final Executor worker;
    private final Executor main;
    private final List<Listener> listeners = new CopyOnWriteArrayList<>();

    private final Set<Long> pinnedApps = new LinkedHashSet<>();
    private final Map<String, Boolean> peripheralClassEnabled = new LinkedHashMap<>();

    private boolean hasStatus;
    private long revision;
    private long generation;
    private String phase = "ended";
    private boolean ready;
    @Nullable private Member controller;
    private List<Member> viewers = Collections.emptyList();
    private Grants grants = Grants.NONE;
    private int displayCount;
    private int appCount;
    private int peripheralsAttached;
    @Nullable private Telemetry telemetry;

    @Nullable private String attachmentToken;
    @Nullable private String role;
    @Nullable private NativeWorkstation.AttachmentTicket lastTicket;
    @Nullable private NativeWorkstation.Refused lastRefusal;
    @Nullable private String lastMessage;
    @Nullable private String lastError;
    private long requestId;

    private long displaysRevision;
    private List<Display> displays = Collections.emptyList();
    private long appsRevision;
    private List<App> apps = Collections.emptyList();
    private List<Process> processes = Collections.emptyList();
    private List<Peripheral> peripherals = Collections.emptyList();
    @Nullable private Terminal terminal;
    private List<BrowserGrant> browserGrants = Collections.emptyList();
    @Nullable private IssuedBrowserGrant issuedBrowserGrant;

    private boolean useClipboardRead = true;
    private boolean useClipboardWrite = true;
    private boolean useNotifications = true;
    private boolean securityKeyCapability;
    private boolean recording;
    private boolean inputReleased;
    @Nullable private WorkWebAuthnBridge webAuthnBridge;

    private QualityMode qualityMode = QualityMode.TEXT_FULL_CHROMA;
    private ResourceProfile resourceProfile = ResourceProfile.BALANCED;
    private int customCpuLimitPercent = 50;
    private int customBandwidthLimitKbps = 45000;
    private int customFrameRateLimitHz = 60;
    private int customGpuLimitPercent = 50;

    private List<FileOffer> fileOffers = Collections.emptyList();
    private List<MountSummary> mounts = Collections.emptyList();
    private List<FileTransfer> transfers = Collections.emptyList();

    /** Uses a daemon background worker and delivers callbacks on the Android main thread. */
    public WorkHostState(@NonNull NativeApiClient client) {
        this(client, Executors.newSingleThreadExecutor(runnable -> {
            Thread thread = new Thread(runnable, "nightjar-workstation");
            thread.setDaemon(true);
            return thread;
        }), mainThreadExecutor());
    }

    /** Test/preview constructor with explicit executors. */
    public WorkHostState(@NonNull NativeApiClient client, @NonNull Executor worker,
                         @NonNull Executor main) {
        if (client == null) throw new IllegalArgumentException("client");
        if (worker == null) throw new IllegalArgumentException("worker");
        if (main == null) throw new IllegalArgumentException("main");
        this.client = client;
        this.worker = worker;
        this.main = main;
    }

    private static Executor mainThreadExecutor() {
        Looper looper = Looper.getMainLooper();
        if (looper == null) return Runnable::run;
        Handler handler = new Handler(looper);
        return handler::post;
    }

    public void setListener(@Nullable Listener listener) {
        listeners.clear();
        if (listener != null) listeners.add(listener);
    }

    public void addListener(@NonNull Listener listener) {
        if (listener != null) listeners.add(listener);
    }

    public void removeListener(@NonNull Listener listener) {
        listeners.remove(listener);
    }

    // ------------------------------------------------------------------
    // Read-only projection
    // ------------------------------------------------------------------

    public boolean hasStatus() { return hasStatus; }
    public long revision() { return revision; }
    public long generation() { return generation; }
    public String phase() { return phase; }
    public boolean isReady() { return ready; }
    public boolean isActive() { return "active".equals(phase); }
    public boolean isDetached() { return "detached".equals(phase); }
    public boolean isBlocked() { return "blocked".equals(phase); }
    public boolean isEnded() { return !hasStatus || "ended".equals(phase); }
    @Nullable public Member controller() { return controller; }
    public List<Member> viewers() { return viewers; }
    public Grants grants() { return grants; }
    public int displayCount() { return displayCount; }
    public int appCount() { return appCount; }
    public int peripheralsAttached() { return peripheralsAttached; }
    @Nullable public Telemetry telemetry() { return telemetry; }
    public String role() { return role == null ? grants.role : role; }
    public boolean hasAttachment() { return attachmentToken != null && !attachmentToken.isEmpty(); }
    @Nullable public NativeWorkstation.AttachmentTicket lastTicket() { return lastTicket; }
    @Nullable public NativeWorkstation.Refused lastRefusal() { return lastRefusal; }
    @Nullable public String lastMessage() { return lastMessage; }
    @Nullable public String lastError() { return lastError; }

    public List<Display> displays() { return displays; }
    public long displaysRevision() { return displaysRevision; }
    public List<App> apps() { return apps; }
    public long appsRevision() { return appsRevision; }
    public List<Process> processes() { return processes; }
    public List<Peripheral> peripherals() { return peripherals; }
    @Nullable public Terminal terminal() { return terminal; }
    public List<BrowserGrant> browserGrants() { return browserGrants; }
    @Nullable public IssuedBrowserGrant issuedBrowserGrant() { return issuedBrowserGrant; }

    public List<FileOffer> fileOffers() { return fileOffers; }
    public List<MountSummary> mounts() { return mounts; }
    public List<FileTransfer> transfers() { return transfers; }

    public boolean isPinned(long appId) { return pinnedApps.contains(appId); }
    public Set<Long> pinnedApps() { return Collections.unmodifiableSet(pinnedApps); }
    public QualityMode qualityMode() { return qualityMode; }
    public ResourceProfile resourceProfile() { return resourceProfile; }
    public int customCpuLimitPercent() { return customCpuLimitPercent; }
    public int customBandwidthLimitKbps() { return customBandwidthLimitKbps; }
    public int customFrameRateLimitHz() { return customFrameRateLimitHz; }
    public int customGpuLimitPercent() { return customGpuLimitPercent; }
    public boolean isRecording() { return recording; }
    public boolean isInputReleased() { return inputReleased; }

    public boolean clipboardReadEnabled() { return grants.clipboardRead && useClipboardRead; }
    public boolean clipboardWriteEnabled() { return grants.clipboardWrite && useClipboardWrite; }
    public boolean notificationsEnabled() { return grants.notifications && useNotifications; }

    /** Additive host capability; false on older hosts or until the host verifies isolation. */
    public boolean supportsSecurityKeys() { return securityKeyCapability; }

    public boolean securityKeyEnabled() {
        return supportsSecurityKeys() && grants.control
                && isPeripheralClassEnabled(NativeWorkstation.PERIPHERAL_SECURITY_KEY);
    }

    /** Optional controller-owned security-key bridge projected to the Work destination views. */
    @Nullable public WorkWebAuthnBridge webAuthnBridge() { return webAuthnBridge; }

    void setWebAuthnBridge(@Nullable WorkWebAuthnBridge bridge) { webAuthnBridge = bridge; }

    public boolean isPeripheralClassEnabled(String peripheralClass) {
        if (!grants.hasPeripheral(peripheralClass)) return false;
        Boolean local = peripheralClassEnabled.get(peripheralClass);
        return local == null || local;
    }

    public int audienceCount() {
        return viewers.size();
    }

    public boolean isSharing() {
        return !viewers.isEmpty();
    }

    // ------------------------------------------------------------------
    // Local presentation state
    // ------------------------------------------------------------------

    public void togglePinned(long appId) {
        if (!pinnedApps.remove(appId)) pinnedApps.add(appId);
        notifyChanged();
    }

    public void setQualityMode(@NonNull QualityMode mode) {
        qualityMode = mode == null ? QualityMode.TEXT_FULL_CHROMA : mode;
        notifyChanged();
    }

    public void setResourceProfile(@NonNull ResourceProfile profile) {
        resourceProfile = profile == null ? ResourceProfile.BALANCED : profile;
        notifyChanged();
    }

    public void setCustomLimits(int cpuPercent, int bandwidthKbps, int frameRateHz, int gpuPercent) {
        customCpuLimitPercent = clamp(cpuPercent, 5, 100);
        customBandwidthLimitKbps = Math.max(1000, bandwidthKbps);
        customFrameRateLimitHz = clamp(frameRateHz, 15, 240);
        customGpuLimitPercent = clamp(gpuPercent, 5, 100);
        notifyChanged();
    }

    public void setClipboardReadEnabled(boolean on) {
        if (!grants.clipboardRead && on) {
            failLocal("clipboard read", "Clipboard read is not granted on the host.");
            return;
        }
        useClipboardRead = on;
        notifyChanged();
    }

    public void setClipboardWriteEnabled(boolean on) {
        if (!grants.clipboardWrite && on) {
            failLocal("clipboard write", "Clipboard write is not granted on the host.");
            return;
        }
        useClipboardWrite = on;
        notifyChanged();
    }

    public void setNotificationsEnabled(boolean on) {
        if (!grants.notifications && on) {
            failLocal("notifications", "Notifications are not granted on the host.");
            return;
        }
        useNotifications = on;
        notifyChanged();
    }

    public void setRecording(boolean recording) {
        this.recording = recording;
        notifyChanged();
    }

    public void releaseLocalInput() {
        inputReleased = true;
        lastMessage = "Local input released.";
        notifyChanged();
    }

    public void takeLocalInput() {
        inputReleased = false;
        notifyChanged();
    }

    public void setFileOffers(List<FileOffer> offers) {
        fileOffers = Collections.unmodifiableList(new ArrayList<>(
                offers == null ? Collections.<FileOffer>emptyList() : offers));
        notifyChanged();
    }

    public void addFileOffer(FileOffer offer) {
        if (offer == null) return;
        List<FileOffer> next = new ArrayList<>(fileOffers);
        next.add(offer);
        fileOffers = Collections.unmodifiableList(next);
        notifyChanged();
    }

    public void setMounts(List<MountSummary> mounts) {
        this.mounts = Collections.unmodifiableList(new ArrayList<>(
                mounts == null ? Collections.<MountSummary>emptyList() : mounts));
        notifyChanged();
    }

    public void setTransfers(List<FileTransfer> transfers) {
        this.transfers = Collections.unmodifiableList(new ArrayList<>(
                transfers == null ? Collections.<FileTransfer>emptyList() : transfers));
        notifyChanged();
    }

    public void addTransfer(FileTransfer transfer) {
        if (transfer == null) return;
        List<FileTransfer> next = new ArrayList<>(transfers);
        next.add(transfer);
        transfers = Collections.unmodifiableList(next);
        notifyChanged();
    }

    /** Accepts an offered file only after explicit consent; otherwise nothing changes. */
    public boolean acceptFileOffer(String offerId, boolean consent) {
        if (!consent) {
            failLocal("file offer", "Consent is required before accepting a file offer.");
            return false;
        }
        List<FileOffer> next = new ArrayList<>();
        FileOffer accepted = null;
        for (FileOffer offer : fileOffers) {
            if (offer.id.equals(offerId)) accepted = offer;
            else next.add(offer);
        }
        if (accepted == null) {
            failLocal("file offer", "That file offer is no longer available.");
            return false;
        }
        fileOffers = Collections.unmodifiableList(next);
        List<FileTransfer> transfersNext = new ArrayList<>(transfers);
        transfersNext.add(new FileTransfer(accepted.id, accepted.name, accepted.direction, 0,
                accepted.sizeBytes, "active", false));
        transfers = Collections.unmodifiableList(transfersNext);
        lastMessage = "Accepted " + accepted.name;
        notifyChanged();
        return true;
    }

    /** Resumes a transfer only after fresh consent on this attachment. */
    public boolean resumeTransfer(String transferId, boolean freshConsent) {
        if (!freshConsent) {
            failLocal("file transfer", "Fresh consent is required before resuming a transfer.");
            return false;
        }
        boolean changed = false;
        List<FileTransfer> next = new ArrayList<>();
        for (FileTransfer transfer : transfers) {
            if (transfer.id.equals(transferId) && transfer.isResumable()) {
                next.add(new FileTransfer(transfer.id, transfer.name, transfer.direction,
                        transfer.bytesDone, transfer.totalBytes, "active", false));
                changed = true;
            } else {
                next.add(transfer);
            }
        }
        if (!changed) {
            failLocal("file transfer", "That transfer cannot be resumed.");
            return false;
        }
        transfers = Collections.unmodifiableList(next);
        lastMessage = "Transfer resumed.";
        notifyChanged();
        return true;
    }

    public void cancelTransfer(String transferId) {
        List<FileTransfer> next = new ArrayList<>();
        for (FileTransfer transfer : transfers) {
            if (transfer.id.equals(transferId) && !transfer.isCancelled()) {
                next.add(new FileTransfer(transfer.id, transfer.name, transfer.direction,
                        transfer.bytesDone, transfer.totalBytes, "cancelled", false));
            } else {
                next.add(transfer);
            }
        }
        transfers = Collections.unmodifiableList(next);
        notifyChanged();
    }

    public void clearIssuedBrowserGrant() {
        issuedBrowserGrant = null;
        notifyChanged();
    }

    /** Applies a status projection received elsewhere without contacting the host. */
    public void applyStatusJson(@NonNull Json.Obj status) {
        applyStatus(status);
        notifyChanged();
    }

    /** Applies a viewer listing received elsewhere without contacting the host. */
    public void applyViewersJson(@NonNull Json.Obj viewersJson) {
        parseViewers(viewersJson);
        notifyChanged();
    }

    /** Applies a display listing received elsewhere without contacting the host. */
    public void applyDisplaysJson(@NonNull Json.Obj displaysJson) {
        parseDisplays(displaysJson);
        notifyChanged();
    }

    /** Applies an application listing received elsewhere without contacting the host. */
    public void applyAppsJson(@NonNull Json.Obj appsJson) {
        parseApps(appsJson);
        notifyChanged();
    }

    /** Applies a manage listing received elsewhere without contacting the host. */
    public void applyManageJson(@NonNull Json.Obj manageJson) {
        parseManage(manageJson);
        notifyChanged();
    }

    /** Applies a browser grant listing received elsewhere without contacting the host. */
    public void applyBrowserJson(@NonNull Json.Obj browserJson) {
        parseBrowser(browserJson);
        notifyChanged();
    }

    // ------------------------------------------------------------------
    // Status and lifetime routes
    // ------------------------------------------------------------------

    /** GET /workstation/status. Read-only; never starts a workstation or stream. */
    public void refreshStatus() {
        run("status", client::workstationStatusJson, json -> {
            applyStatus(json);
            notifyChanged();
        });
    }

    /** POST /workstation/session start. Explicit user action only. */
    public void start() {
        final long request = nextRequestId();
        final long gen = generation != 0 ? generation : 1;
        run("start", () -> client.workstationSession(
                NativeWorkstation.SessionRequest.start(gen, request)),
                reply -> applySessionReply(reply, "start"));
    }

    /** POST /workstation/session resume, restoring the detached workstation. */
    public void resume() {
        final long request = nextRequestId();
        final long gen = generation != 0 ? generation : 1;
        final long expectedGen = generation;
        final long expectedRevision = revision;
        run("resume", () -> client.workstationSession(
                NativeWorkstation.SessionRequest.resume(gen, request, expectedGen, expectedRevision)),
                reply -> applySessionReply(reply, "resume"));
    }

    /** POST /workstation/session watch, joining the shared presentation as a viewer. */
    public void watch() {
        final long request = nextRequestId();
        final long gen = generation != 0 ? generation : 1;
        final long expectedGen = generation;
        final long expectedRevision = revision;
        run("watch", () -> client.workstationSession(
                NativeWorkstation.SessionRequest.watch(gen, request, expectedGen, expectedRevision)),
                reply -> applySessionReply(reply, "watch"));
    }

    /** POST /workstation/session handoff, releasing control while work and viewers stay. */
    public void handoff() {
        final String attachment = attachmentToken;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("handoff", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        final long gen = generation != 0 ? generation : 1;
        run("handoff", () -> client.workstationSession(NativeWorkstation.SessionRequest.handoff(
                attachment, gen, request, generation, revision)),
                reply -> applySessionReply(reply, "handoff"));
    }

    /** POST /workstation/session disconnect: ends this visit; work keeps running. */
    public void disconnect() {
        final String attachment = attachmentToken;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("disconnect", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        final long gen = generation != 0 ? generation : 1;
        run("disconnect", () -> client.workstationSession(NativeWorkstation.SessionRequest.disconnect(
                attachment, gen, request, generation, revision)),
                reply -> applySessionReply(reply, "disconnect"));
    }

    /** POST /workstation/session restart; requires the explicit confirmation flag. Never reboots the PC. */
    public void restart(boolean confirmRestart) {
        final String attachment = attachmentToken;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("restart", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        final long gen = generation != 0 ? generation : 1;
        run("restart", () -> client.workstationSession(NativeWorkstation.SessionRequest.restart(
                attachment, gen, request, generation, revision, confirmRestart)),
                reply -> applySessionReply(reply, "restart"));
    }

    /** POST /workstation/session end; requires the explicit sign-out confirmation flag. */
    public void end(boolean confirmEnd) {
        final String attachment = attachmentToken;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("end", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        final long gen = generation != 0 ? generation : 1;
        run("end", () -> client.workstationSession(NativeWorkstation.SessionRequest.end(
                attachment, gen, request, generation, revision, confirmEnd)),
                reply -> applySessionReply(reply, "end"));
    }

    // ------------------------------------------------------------------
    // Viewers, displays, apps, manage and browser routes
    // ------------------------------------------------------------------

    public void refreshViewers() {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("viewers", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        run("viewers", () -> client.workstationViewers(
                NativeWorkstation.OperationRequest.viewersList(attachment, gen, request)),
                json -> {
                    parseViewers(json);
                    notifyChanged();
                });
    }

    public void inviteViewer(@NonNull String device) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("invite viewer", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        final Json.Obj body = envelope(attachment, gen, request,
                Json.obj().put("op", "invite").put("device", device));
        run("invite viewer", () -> client.workstationRoute("viewers", body), json -> {
            parseViewers(json);
            lastMessage = "Viewer invited.";
            notifyChanged();
        });
    }

    public void removeViewer(long visit) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("remove viewer", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        final Json.Obj body = envelope(attachment, gen, request,
                Json.obj().put("op", "remove").put("viewer", unsigned(visit)));
        run("remove viewer", () -> client.workstationRoute("viewers", body), json -> {
            parseViewers(json);
            lastMessage = "Viewer removed.";
            notifyChanged();
        });
    }

    public void refreshDisplays() {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("displays", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        run("displays", () -> client.workstationDisplays(
                NativeWorkstation.OperationRequest.displaysGet(attachment, gen, request)),
                json -> {
                    parseDisplays(json);
                    notifyChanged();
                });
    }

    public void applyDisplays(@NonNull List<Display> next) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("apply displays", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        Json.Arr array = Json.arr();
        for (Display display : next) {
            array.add(Json.obj()
                    .put("id", unsigned(display.id))
                    .put("x", display.x)
                    .put("y", display.y)
                    .put("width", display.width)
                    .put("height", display.height)
                    .put("scale_pct", display.scalePct)
                    .put("orientation", display.orientation)
                    .put("primary", display.primary));
        }
        Json.Obj body = envelope(attachment, gen, request, Json.obj()
                .put("op", "apply")
                .put("expected_revision", unsigned(displaysRevision))
                .put("displays", array));
        run("apply displays", () -> client.workstationRoute("displays", body), json -> {
            parseDisplays(json);
            lastMessage = "Display layout applied.";
            notifyChanged();
        });
    }

    public void matchClientDisplay(int width, int height, int refreshMillihz, boolean hdr) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("match display", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        Json.Obj body = envelope(attachment, gen, request, Json.obj()
                .put("op", "match_client")
                .put("preferred", Json.obj()
                        .put("width", width)
                        .put("height", height)
                        .put("refresh_millihz", refreshMillihz)
                        .put("hdr", hdr)));
        run("match display", () -> client.workstationRoute("displays", body), json -> {
            parseDisplays(json);
            lastMessage = "Matched the client display.";
            notifyChanged();
        });
    }

    public void refreshApps() {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("apps", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        run("apps", () -> client.workstationApps(
                NativeWorkstation.OperationRequest.appsList(attachment, gen, request)),
                json -> {
                    parseApps(json);
                    notifyChanged();
                });
    }

    public void launchApp(long appId) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("launch app", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        run("launch app", () -> client.workstationApps(
                NativeWorkstation.OperationRequest.appsLaunch(attachment, gen, request, appId)),
                json -> {
                    parseApps(json);
                    lastMessage = "Launch requested for app " + appId + ".";
                    notifyChanged();
                });
    }

    public void closeAppWindow(long appId) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("close window", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        run("close window", () -> client.workstationApps(
                NativeWorkstation.OperationRequest.appsCloseWindow(attachment, gen, request, appId)),
                json -> {
                    parseApps(json);
                    lastMessage = "Window closed for app " + appId + ".";
                    notifyChanged();
                });
    }

    public void transferApp(long appId, long presentation) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("transfer app", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        Json.Obj body = envelope(attachment, gen, request, Json.obj()
                .put("op", "transfer")
                .put("app_id", unsigned(appId))
                .put("presentation", unsigned(presentation)));
        run("transfer app", () -> client.workstationRoute("apps", body), json -> {
            parseApps(json);
            lastMessage = "Transfer requested for app " + appId + ".";
            notifyChanged();
        });
    }

    public void refreshManage() {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("manage", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        run("manage", () -> client.workstationManage(
                NativeWorkstation.OperationRequest.manageListProcesses(attachment, gen, request)),
                json -> {
                    parseManage(json);
                    notifyChanged();
                });
    }

    /** POST /workstation/manage list_peripherals; refreshes peripheral attachment state. */
    public void refreshPeripherals() {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("peripherals", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        final Json.Obj body = envelope(attachment, gen, request,
                Json.obj().put("op", "list_peripherals"));
        run("peripherals", () -> client.workstationRoute("manage", body), json -> {
            parseManage(json);
            notifyChanged();
        });
    }

    public void openTerminal() {
        if (!grants.terminal) {
            failLocal("terminal", "The terminal grant is required for the integrated terminal.");
            return;
        }
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("terminal", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        run("terminal", () -> client.workstationManage(
                NativeWorkstation.OperationRequest.manageOpenTerminal(attachment, gen, request)),
                json -> {
                    parseManage(json);
                    lastMessage = "Terminal opened in the workstation.";
                    notifyChanged();
                });
    }

    public void terminateProcess(int pid, long createdUnixMs) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("terminate process", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        Json.Obj body = envelope(attachment, gen, request, Json.obj()
                .put("op", "terminate_process")
                .put("pid", pid)
                .put("created_unix_ms", unsigned(createdUnixMs)));
        run("terminate process", () -> client.workstationRoute("manage", body), json -> {
            parseManage(json);
            lastMessage = "Process " + pid + " terminated.";
            notifyChanged();
        });
    }

    public void attachPeripheral(long peripheralId) {
        peripheralAction("attach_peripheral", peripheralId);
    }

    public void detachPeripheral(long peripheralId) {
        peripheralAction("detach_peripheral", peripheralId);
    }

    private void peripheralAction(String op, long peripheralId) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("peripheral", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        Json.Obj body = envelope(attachment, gen, request, Json.obj()
                .put("op", op)
                .put("peripheral", unsigned(peripheralId)));
        run("peripheral", () -> client.workstationRoute("manage", body), json -> {
            parseManage(json);
            lastMessage = "Peripheral updated.";
            notifyChanged();
        });
    }

    /** Toggles one granted peripheral class by attaching or detaching its known devices. */
    public void setPeripheralClassEnabled(@NonNull String peripheralClass, boolean enabled) {
        if (!grants.hasPeripheral(peripheralClass)) {
            failLocal("peripheral", "The " + peripheralClass + " peripheral class is not granted.");
            return;
        }
        peripheralClassEnabled.put(peripheralClass, enabled);
        boolean found = false;
        for (Peripheral peripheral : peripherals) {
            if (!peripheral.peripheralClass.equals(peripheralClass)) continue;
            found = true;
            if (enabled && !peripheral.attached) attachPeripheral(peripheral.id);
            else if (!enabled && peripheral.attached) detachPeripheral(peripheral.id);
        }
        if (!found) notifyChanged();
    }

    public void issueBrowserGrant(int seconds) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("browser grant", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        run("browser grant", () -> client.workstationBrowser(
                NativeWorkstation.OperationRequest.browserIssue(attachment, gen, request, seconds)),
                json -> {
                    parseBrowser(json);
                    lastMessage = "Browser attach grant issued.";
                    notifyChanged();
                });
    }

    public void revokeBrowserGrant(@NonNull String token) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("browser grant", "Connect to the workstation first.");
            return;
        }
        final long request = nextRequestId();
        run("browser grant", () -> client.workstationBrowser(
                NativeWorkstation.OperationRequest.browserRevoke(attachment, gen, request, token)),
                json -> {
                    parseBrowser(json);
                    lastMessage = "Browser attach grant revoked.";
                    notifyChanged();
                });
    }

    // ------------------------------------------------------------------
    // Parsing and dispatch
    // ------------------------------------------------------------------

    private <T> void run(String action, Call<T> call, java.util.function.Consumer<T> onSuccess) {
        worker.execute(() -> {
            try {
                T result = call.call();
                main.execute(() -> {
                    lastError = null;
                    onSuccess.accept(result);
                });
            } catch (NativeApiException error) {
                main.execute(() -> reportError(action, error));
            } catch (RuntimeException error) {
                NativeApiException wrapped = new NativeApiException(
                        NativeApiException.Kind.MALFORMED,
                        error.getMessage() == null ? "Invalid workstation reply" : error.getMessage());
                main.execute(() -> reportError(action, wrapped));
            }
        });
    }

    private void reportError(String action, NativeApiException error) {
        lastError = error.getMessage() == null ? "Workstation action failed." : error.getMessage();
        lastMessage = null;
        notifyError(action, error);
        notifyChanged();
    }

    private void failLocal(String action, String message) {
        NativeApiException error = new NativeApiException(
                NativeApiException.Kind.INVALID_ARGUMENT, message);
        lastError = message;
        lastMessage = null;
        notifyError(action, error);
        notifyChanged();
    }

    private void notifyChanged() {
        for (Listener current : listeners) current.onWorkStateChanged(this);
    }

    private void notifyError(String action, NativeApiException error) {
        for (Listener current : listeners) current.onWorkError(action, error);
    }

    private synchronized long nextRequestId() {
        requestId++;
        return requestId;
    }

    private static Number unsigned(long bits) {
        if (bits >= 0) return bits;
        return BigInteger.valueOf(bits & Long.MAX_VALUE).setBit(Long.SIZE - 1);
    }

    private static Json.Obj envelope(String attachment, long generation, long requestId,
                                     Json.Obj operation) {
        Json.Obj root = Json.obj();
        if (attachment != null && !attachment.isEmpty()) {
            root.put("attachment", attachment);
        }
        root.put("generation", unsigned(generation))
                .put("request_id", unsigned(requestId))
                .put("operation", operation);
        return root;
    }

    private void applySessionReply(NativeWorkstation.SessionReply reply, String action) {
        if (reply.isTicket()) {
            lastTicket = reply.ticket;
            lastRefusal = null;
            role = reply.ticket.role;
            if ("disconnect".equals(action) || "handoff".equals(action) || "end".equals(action)) {
                attachmentToken = null;
            } else {
                attachmentToken = reply.ticket.token;
                generation = reply.ticket.generation;
            }
            if ("disconnect".equals(action)) {
                lastMessage = "Disconnected; work keeps running.";
            } else if ("handoff".equals(action)) {
                lastMessage = "Control handed off.";
            } else if ("end".equals(action)) {
                phase = "ended";
                lastMessage = "Workstation ended.";
            } else if ("restart".equals(action)) {
                lastMessage = "Workstation restarting its apps.";
            } else if ("resume".equals(action)) {
                lastMessage = "Resumed the workstation.";
            } else if ("watch".equals(action)) {
                lastMessage = "Watching the workstation.";
            } else {
                lastMessage = "Started the workstation.";
            }
        } else if (reply.isRefused()) {
            lastRefusal = reply.refused;
            lastError = reply.refused.message;
            lastMessage = null;
        }
        notifyChanged();
    }

    private void applyStatus(Json.Obj json) {
        hasStatus = true;
        if (json.has("revision")) revision = json.getUnsignedLong("revision");
        if (json.has("generation")) generation = json.getUnsignedLong("generation");
        phase = json.optString("phase", "unknown");
        ready = json.optBoolean("ready", false);
        controller = parseMember(json.optObject("controller"), 0);
        List<Member> nextViewers = new ArrayList<>();
        Json.Arr rawViewers = json.optArray("viewers");
        for (int i = 0; rawViewers != null && i < rawViewers.length(); i++) {
            Member member = parseMember(rawViewers.optObject(i), 0);
            if (member != null) nextViewers.add(member);
        }
        viewers = Collections.unmodifiableList(nextViewers);
        Json.Obj caller = json.optObject("caller");
        if (caller != null) {
            Set<String> peripheralGrants = new LinkedHashSet<>();
            Json.Arr rawPeripherals = caller.optArray("peripherals");
            for (int i = 0; rawPeripherals != null && i < rawPeripherals.length(); i++) {
                peripheralGrants.add(rawPeripherals.getString(i));
            }
            grants = new Grants(caller.optString("role", "unknown"),
                    caller.optBoolean("wan", false),
                    caller.optBoolean("control", false),
                    caller.optBoolean("terminal", false),
                    caller.optBoolean("clipboard_read", false),
                    caller.optBoolean("clipboard_write", false),
                    caller.optBoolean("files_read", false),
                    caller.optBoolean("files_write", false),
                    caller.optBoolean("notifications", false),
                    caller.optBoolean("approval_required", false),
                    peripheralGrants);
            if (role == null) role = grants.role;
        } else {
            grants = Grants.NONE;
        }
        displayCount = json.optInt("displays", displayCount);
        appCount = json.optInt("apps", appCount);
        peripheralsAttached = json.optInt("peripherals_attached", peripheralsAttached);
        Json.Obj capabilities = json.optObject("capabilities");
        securityKeyCapability = capabilities != null
                && capabilities.optBoolean("security_key", false);
        Json.Obj rawTelemetry = json.optObject("telemetry");
        telemetry = rawTelemetry == null ? null : new Telemetry(
                rawTelemetry.optInt("video_rate_millihz", 0),
                rawTelemetry.optInt("bitrate_kbps", 0),
                rawTelemetry.optLong("sample_age_ms", 0));
    }

    @Nullable
    private static Member parseMember(@Nullable Json.Obj json, long visit) {
        if (json == null) return null;
        return new Member(json.optString("role", "unknown"),
                json.optString("device", ""),
                json.optLong("since_unix_ms", 0), visit);
    }

    private void parseViewers(Json.Obj json) {
        if (json.has("revision")) revision = json.getUnsignedLong("revision");
        if (json.has("generation")) generation = json.getUnsignedLong("generation");
        List<Member> next = new ArrayList<>();
        Json.Arr raw = json.optArray("viewers");
        for (int i = 0; raw != null && i < raw.length(); i++) {
            Json.Obj item = raw.getObject(i);
            Member member = parseMember(item, item.has("visit") ? item.getUnsignedLong("visit") : 0);
            if (member != null) next.add(member);
        }
        viewers = Collections.unmodifiableList(next);
    }

    private void parseDisplays(Json.Obj json) {
        if (json.has("revision")) displaysRevision = json.getUnsignedLong("revision");
        if (json.has("generation")) generation = json.getUnsignedLong("generation");
        List<Display> next = new ArrayList<>();
        Json.Arr raw = json.optArray("displays");
        for (int i = 0; raw != null && i < raw.length(); i++) {
            Json.Obj item = raw.getObject(i);
            next.add(new Display(
                    item.getUnsignedLong("id"),
                    item.optInt("x", 0),
                    item.optInt("y", 0),
                    item.optInt("width", 0),
                    item.optInt("height", 0),
                    item.optInt("scale_pct", 100),
                    item.optString("orientation", "landscape"),
                    item.optBoolean("primary", false)));
        }
        displays = Collections.unmodifiableList(next);
        displayCount = displays.size();
    }

    private void parseApps(Json.Obj json) {
        if (json.has("revision")) appsRevision = json.getUnsignedLong("revision");
        if (json.has("generation")) generation = json.getUnsignedLong("generation");
        List<App> next = new ArrayList<>();
        Json.Arr raw = json.optArray("apps");
        for (int i = 0; raw != null && i < raw.length(); i++) {
            Json.Obj item = raw.getObject(i);
            Long presentation = item.has("presentation") && !item.isNull("presentation")
                    ? item.getUnsignedLong("presentation") : null;
            next.add(new App(item.getUnsignedLong("app_id"),
                    item.optString("state", "unknown"), presentation));
        }
        apps = Collections.unmodifiableList(next);
        appCount = apps.size();
    }

    private void parseManage(Json.Obj json) {
        if (json.has("revision")) revision = json.getUnsignedLong("revision");
        if (json.has("generation")) generation = json.getUnsignedLong("generation");
        List<Process> nextProcesses = new ArrayList<>();
        Json.Arr rawProcesses = json.optArray("processes");
        for (int i = 0; rawProcesses != null && i < rawProcesses.length(); i++) {
            Json.Obj item = rawProcesses.getObject(i);
            nextProcesses.add(new Process(item.getInt("pid"),
                    item.getUnsignedLong("created_unix_ms"),
                    item.optString("kind", "unknown")));
        }
        processes = Collections.unmodifiableList(nextProcesses);
        List<Peripheral> nextPeripherals = new ArrayList<>();
        Json.Arr rawPeripherals = json.optArray("peripherals");
        for (int i = 0; rawPeripherals != null && i < rawPeripherals.length(); i++) {
            Json.Obj item = rawPeripherals.getObject(i);
            nextPeripherals.add(new Peripheral(item.getUnsignedLong("id"),
                    item.optString("class", "unknown"),
                    item.optBoolean("attached", false)));
        }
        peripherals = Collections.unmodifiableList(nextPeripherals);
        Json.Obj rawTerminal = json.optObject("terminal");
        terminal = rawTerminal == null ? null : new Terminal(
                rawTerminal.getUnsignedLong("app_id"),
                rawTerminal.getUnsignedLong("since_unix_ms"));
        int attached = 0;
        for (Peripheral peripheral : peripherals) if (peripheral.attached) attached++;
        peripheralsAttached = attached;
    }

    private void parseBrowser(Json.Obj json) {
        if (json.has("revision")) revision = json.getUnsignedLong("revision");
        if (json.has("generation")) generation = json.getUnsignedLong("generation");
        List<BrowserGrant> next = new ArrayList<>();
        Json.Arr raw = json.optArray("grants");
        for (int i = 0; raw != null && i < raw.length(); i++) {
            Json.Obj item = raw.getObject(i);
            Long lastUsed = item.has("last_used_unix_ms") && !item.isNull("last_used_unix_ms")
                    ? item.getUnsignedLong("last_used_unix_ms") : null;
            next.add(new BrowserGrant(item.getUnsignedLong("expires_unix_ms"), lastUsed));
        }
        browserGrants = Collections.unmodifiableList(next);
        Json.Obj issued = json.optObject("issued");
        issuedBrowserGrant = issued == null ? null : new IssuedBrowserGrant(
                issued.getString("token"), issued.getUnsignedLong("expires_unix_ms"));
    }

    private static int clamp(int value, int min, int max) {
        return Math.max(min, Math.min(max, value));
    }

    @Override
    public String toString() {
        return "WorkHostState{phase=" + phase + ",ready=" + ready
                + ",hasAttachment=" + hasAttachment() + "}";
    }
}
