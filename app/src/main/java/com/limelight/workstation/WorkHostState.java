/** Live state and typed native-API operations for one Nightjar Work destination. */
package com.limelight.workstation;

import android.net.Uri;
import android.os.Handler;
import android.os.Looper;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.limelight.nativeapi.NativeApiClient;
import com.limelight.nativeapi.NativeApiException;
import com.limelight.nativeapi.NativeWorkstation;
import com.limelight.nvstream.jni.Json;

import java.io.File;
import java.math.BigInteger;
import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.Executor;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicLong;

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

    /**
     * Immutable identity binding async native-API calls, file staging, SAF picker results, and
     * presentation transitions to one exact local controller and attachment instance. Never
     * exposes secrets.
     */
    public static final class AttachmentIdentity {
        public final long instanceId;
        public final long epoch;
        public final long generation;
        public final long policyRevision;
        @NonNull public final String role;
        @NonNull public final String scope;

        public AttachmentIdentity(long instanceId, long epoch, long generation, long policyRevision,
                                  @Nullable String role, @Nullable String scope) {
            this.instanceId = instanceId;
            this.epoch = epoch;
            this.generation = generation;
            this.policyRevision = policyRevision;
            this.role = role == null ? "" : role;
            this.scope = scope == null ? "" : scope;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof AttachmentIdentity)) return false;
            AttachmentIdentity other = (AttachmentIdentity) o;
            return instanceId == other.instanceId
                    && epoch == other.epoch
                    && generation == other.generation
                    && role.equals(other.role)
                    && scope.equals(other.scope);
        }

        @Override
        public int hashCode() {
            return Objects.hash(instanceId, epoch, generation, role, scope);
        }

        @Override
        public String toString() {
            return "AttachmentIdentity{instanceId=" + instanceId + ",epoch=" + epoch
                    + ",generation=" + generation + ",role=" + role + ",scope=" + scope + "}";
        }
    }

    /** Optional seam allowing the controller/bridge to negotiate media after a host presentation switch. */
    public interface PresentationTransitionHandler {
        /** Outcome of initiating media negotiation for a host-accepted presentation switch. */
        enum Outcome {
            /** Transition committed immediately (no async video reply awaited). */
            COMMITTED,
            /** Async video bind negotiation started; completes upon verified video reply. */
            PENDING,
            /** Video negotiation could not start; caller must fail closed and reconcile Apps. */
            FAILED
        }

        @NonNull
        Outcome beginPresentationTransition(@NonNull AttachmentIdentity identity,
                                            @NonNull PresentationKind target);
    }

    private static final class PendingPresentationTransition {
        final AttachmentIdentity identity;
        final PresentationKind target;
        final boolean disconnectViewers;

        PendingPresentationTransition(@NonNull AttachmentIdentity identity,
                                      @NonNull PresentationKind target,
                                      boolean disconnectViewers) {
            this.identity = identity;
            this.target = target;
            this.disconnectViewers = disconnectViewers;
        }
    }

    /** Optional localized string resolver bound by Android UI views. */
    public interface TextProvider {
        @Nullable
        String resolve(@NonNull String key, @NonNull Object... args);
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
            // Rubylight 8.0 supports a single-panel DPI scale of 100-500%.
            return new Display(id, x, y, width, height, Math.max(100, Math.min(500, nextScalePct)),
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
        public final long shareId;
        public final long sourceId;
        public final long version;
        @Nullable public final String sha256;
        public final long offerRevision;

        public FileOffer(String id, String name, String direction, long sizeBytes,
                         boolean requiresConsent) {
            this(id, name, direction, sizeBytes, requiresConsent, 0L, 0L, 0L, null, 0L);
        }

        public FileOffer(String id, String name, String direction, long sizeBytes,
                         boolean requiresConsent, long shareId, long sourceId, long version,
                         @Nullable String sha256, long offerRevision) {
            this.id = id == null ? "" : id;
            this.name = name == null ? "" : name;
            this.direction = direction == null ? "incoming" : direction;
            this.sizeBytes = sizeBytes;
            this.requiresConsent = requiresConsent;
            this.shareId = shareId;
            this.sourceId = sourceId;
            this.version = version;
            this.sha256 = sha256;
            this.offerRevision = offerRevision;
        }

        public boolean isWireBacked() {
            return shareId != 0 && sourceId != 0 && version != 0
                    && sha256 != null && sha256.length() == 64;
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

    /** One location in the shared-folder browser trail. */
    public static final class BrowseCrumb {
        public final long shareId;
        @Nullable public final Long directoryEntryId;
        public final String name;

        BrowseCrumb(long shareId, @Nullable Long directoryEntryId, String name) {
            this.shareId = shareId;
            this.directoryEntryId = directoryEntryId;
            this.name = name == null ? "" : name;
        }
    }

    /** How the attached workstation is presented on this device. */
    public enum PresentationKind {
        APPS,
        FULL_DESKTOP
    }

    /** Controller-owned native file pump seam used by the Files view. */
    public interface FileTransferHandler {
        void startDownload(long shareId, @NonNull NativeWorkstation.FileEntrySummary entry,
                           long policyRevision, @Nullable Uri targetUri);

        void startUpload(@NonNull NativeWorkstation.PreparedUpload upload, @NonNull String name,
                         long size, @NonNull String sha256, @NonNull String stagingPath);

        void resumeTransfer(long transferId);

        void cancelTransfer(long transferId);

        default boolean startClipboardFileDownload(@NonNull FileOffer offer,
                                                   @Nullable Uri targetUri) {
            return false;
        }

        default boolean startClipboardFileUpload(@NonNull String name, long size,
                                                 @NonNull String sha256,
                                                 @NonNull String stagingPath) {
            return false;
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

    private static final AtomicLong NEXT_INSTANCE_ID = new AtomicLong(1L);

    private final long stateInstanceId = NEXT_INSTANCE_ID.getAndIncrement();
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

    @Nullable private volatile String attachmentToken;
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

    private NativeWorkstation.Capabilities capabilities = new NativeWorkstation.Capabilities(null);
    private boolean microphoneActive;
    private PresentationKind presentationKind = PresentationKind.APPS;
    private List<NativeWorkstation.ShareSummary> shares = Collections.emptyList();
    private List<NativeWorkstation.FileEntrySummary> directoryEntries = Collections.emptyList();
    @Nullable private Long currentShareId;
    @Nullable private String currentShareName;
    private boolean currentShareReadOnly;
    @Nullable private String nextDirectoryCursor;
    private long filesPolicyRevision;
    private final List<BrowseCrumb> browseTrail = new ArrayList<>();
    @Nullable private FileTransferHandler fileTransferHandler;
    @Nullable private PresentationTransitionHandler presentationTransitionHandler;
    @Nullable private TextProvider textProvider;
    private long attachmentEpoch;
    @Nullable private volatile AttachmentIdentity currentIdentity;
    private long browseEpoch;
    private boolean fileOperationInFlight;
    private boolean fullDesktopTransitionInFlight;
    private long presentationRollbackSeq;
    @Nullable private PendingPresentationTransition pendingPresentation;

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
    public NativeWorkstation.Capabilities capabilities() { return capabilities; }
    public List<NativeWorkstation.ShareSummary> shares() { return shares; }
    public List<NativeWorkstation.FileEntrySummary> directoryEntries() { return directoryEntries; }
    @Nullable public Long currentShareId() { return currentShareId; }
    @Nullable public String currentShareName() { return currentShareName; }
    public boolean currentShareReadOnly() { return currentShareReadOnly; }
    @Nullable public String nextDirectoryCursor() { return nextDirectoryCursor; }
    public long filesPolicyRevision() { return filesPolicyRevision; }
    public List<BrowseCrumb> browseTrail() {
        return Collections.unmodifiableList(browseTrail);
    }
    public boolean isMicrophoneActive() { return microphoneActive; }
    public PresentationKind presentationKind() { return presentationKind; }
    public boolean isPresentationTransitionPending() { return pendingPresentation != null; }
    @Nullable
    public PresentationKind pendingPresentationTarget() {
        return pendingPresentation == null ? null : pendingPresentation.target;
    }
    public void setFileTransferHandler(@Nullable FileTransferHandler handler) {
        fileTransferHandler = handler;
    }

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
    public boolean supportsSecurityKeys() {
        return capabilities.securityKey && securityKeyCapability;
    }
    public boolean supportsWheelInput() { return capabilities.wheelInput; }
    public boolean supportsPenInput() { return capabilities.penInput; }
    public boolean supportsClipboardImages() { return capabilities.clipboardImage; }
    public boolean supportsFilesDownload() { return capabilities.filesDownload; }
    public boolean supportsMultiApp() { return capabilities.multiApp; }
    public boolean supportsMicrophone() { return capabilities.microphone; }
    public boolean supportsDesktopPresentation() { return capabilities.desktopPresentation; }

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
            failLocal("clipboard read", text("ws_err_clipboard_read_denied",
                    "Clipboard read is not granted on the host."));
            return;
        }
        useClipboardRead = on;
        notifyChanged();
    }

    public void setClipboardWriteEnabled(boolean on) {
        if (!grants.clipboardWrite && on) {
            failLocal("clipboard write", text("ws_err_clipboard_write_denied",
                    "Clipboard write is not granted on the host."));
            return;
        }
        useClipboardWrite = on;
        notifyChanged();
    }

    public void setNotificationsEnabled(boolean on) {
        if (!grants.notifications && on) {
            failLocal("notifications", text("ws_err_notifications_denied",
                    "Notifications are not granted on the host."));
            return;
        }
        useNotifications = on;
        notifyChanged();
    }

    public void setRecording(boolean recording) {
        this.recording = recording;
        notifyChanged();
    }

    /** Reflects whether the isolated microphone capture thread is actively forwarding audio. */
    public void setMicrophoneActive(boolean active) {
        if (microphoneActive == active) return;
        microphoneActive = active;
        notifyChanged();
    }

    /** Installs the optional host/bridge presentation confirmation seam. */
    public void setPresentationTransitionHandler(@Nullable PresentationTransitionHandler handler) {
        this.presentationTransitionHandler = handler;
    }

    /** Installs the optional localized string provider used by Android UI surfaces. */
    public void setTextProvider(@Nullable TextProvider provider) {
        this.textProvider = provider;
    }

    /** Immutable identity for the live attachment, or null when detached. */
    @Nullable
    public AttachmentIdentity currentAttachmentIdentity() {
        return hasAttachment() ? currentIdentity : null;
    }

    /** True only when {@code expected} still matches the currently active attachment. */
    public boolean matchesAttachment(@Nullable AttachmentIdentity expected) {
        AttachmentIdentity live = currentIdentity;
        String token = attachmentToken;
        return expected != null && live != null && token != null && !token.isEmpty()
                && live.equals(expected);
    }

    /**
     * Immediately invalidates the active attachment identity and clears local attachment state on
     * definitive host revocation (ended/blocked/detached status, auth error, or transport drop).
     */
    public void revokeAttachment() {
        invalidateAttachmentState();
        attachmentToken = null;
        if (lastTicket != null && !"released".equals(lastTicket.role)) {
            lastTicket = null;
        }
        presentationKind = PresentationKind.APPS;
    }

    /** True while a file Stat/PrepareUpload or active wire transfer is in flight. */
    public boolean hasActiveFileTransfer() {
        if (fileOperationInFlight) return true;
        for (FileTransfer transfer : transfers) {
            if ("negotiating".equals(transfer.state)
                    || "active".equals(transfer.state)
                    || "uploading".equals(transfer.state)
                    || "downloading".equals(transfer.state)
                    || "finishing".equals(transfer.state)) {
                return true;
            }
        }
        return false;
    }

    /** Selects Apps or initiates host-confirmed Full Desktop presentation. */
    public void setPresentationKind(@NonNull PresentationKind kind) {
        PresentationKind next = kind == null ? PresentationKind.APPS : kind;
        if (presentationKind == next) return;
        if (next == PresentationKind.APPS) {
            switchPresentation(PresentationKind.APPS, false, Collections.<Long>emptyList(),
                    currentIdentity);
            return;
        }
        if (!canEnterFullDesktop()) return;
        if (!viewers.isEmpty()) {
            failLocal("presentation", text("ws_err_full_desktop_viewers_confirm",
                    "Disconnect viewers before switching to full desktop."));
            return;
        }
        switchPresentation(PresentationKind.FULL_DESKTOP, false, Collections.<Long>emptyList(),
                currentIdentity);
    }

    /** Captures a viewer identity key for audience-change detection during confirmation. */
    @NonNull
    public Set<String> captureViewerAudienceSnapshot() {
        Set<String> keys = new LinkedHashSet<>();
        for (Member viewer : viewers) {
            keys.add(viewerIdentityKey(viewer));
        }
        return Collections.unmodifiableSet(keys);
    }

    private static String viewerIdentityKey(Member member) {
        if (member.visit != 0) return "v:" + Long.toUnsignedString(member.visit);
        return "d:" + member.device + "@" + member.sinceUnixMs;
    }

    private boolean canEnterFullDesktop() {
        if (!capabilities.desktopPresentation) {
            failLocal("presentation", text("ws_err_full_desktop_not_advertised",
                    "This host does not advertise full desktop presentation."));
            return false;
        }
        if (!grants.control || "viewer".equals(role)) {
            failLocal("presentation", text("ws_err_full_desktop_controller_only",
                    "Only the workstation controller can switch to full desktop."));
            return false;
        }
        if (!hasAttachment() || currentIdentity == null) {
            failLocal("presentation", text("ws_err_connect_first",
                    "Connect to the workstation first."));
            return false;
        }
        return true;
    }

    /**
     * Atomically asks the host to disconnect active viewers and switch presentation to Full
     * Desktop via {@code POST /api/native/v1/workstation/session} ({@code switch_presentation}).
     */
    public void switchToFullDesktopDisconnectingViewers() {
        switchToFullDesktopDisconnectingViewers(captureViewerAudienceSnapshot(), currentIdentity);
    }

    /** Snapshot-bound Full Desktop transition disconnecting active viewers atomically on the host. */
    public void switchToFullDesktopDisconnectingViewers(@NonNull Set<String> confirmedAudience) {
        switchToFullDesktopDisconnectingViewers(confirmedAudience, currentIdentity);
    }

    /**
     * Identity-bound Full Desktop transition disconnecting active viewers atomically on the host.
     * Refuses cleanly if the dialog's captured {@code expectedIdentity} or viewer audience no
     * longer matches the live state.
     */
    public void switchToFullDesktopDisconnectingViewers(
            @NonNull Set<String> confirmedAudience,
            @Nullable AttachmentIdentity expectedIdentity) {
        if (expectedIdentity != null && !matchesAttachment(expectedIdentity)) {
            return;
        }
        if (presentationKind == PresentationKind.FULL_DESKTOP) return;
        if (!canEnterFullDesktop()) return;
        Set<String> liveAudience = captureViewerAudienceSnapshot();
        if (confirmedAudience == null || !liveAudience.equals(confirmedAudience)) {
            if (hasAttachment()) {
                refreshViewers();
            }
            failLocal("presentation", text("ws_err_full_desktop_audience_changed",
                    "Viewers changed before confirmation; review the updated audience and try again."));
            return;
        }
        switchPresentation(PresentationKind.FULL_DESKTOP, true, Collections.<Long>emptyList(),
                expectedIdentity != null ? expectedIdentity : currentIdentity);
    }

    /**
     * Identity-bound Full Desktop transition reauthorizing exact active viewer visit IDs
     * atomically on the host via {@code POST /api/native/v1/workstation/session}.
     */
    public void switchToFullDesktopReauthorizingViewers(
            @NonNull List<Long> viewerVisitIds,
            @Nullable AttachmentIdentity expectedIdentity) {
        if (expectedIdentity != null && !matchesAttachment(expectedIdentity)) {
            return;
        }
        if (presentationKind == PresentationKind.FULL_DESKTOP) return;
        if (!canEnterFullDesktop()) return;
        if (viewerVisitIds == null || viewerVisitIds.isEmpty()) {
            failLocal("presentation", text("ws_err_full_desktop_viewers_confirm",
                    "Disconnect viewers before switching to full desktop."));
            return;
        }
        Set<Long> unique = new LinkedHashSet<>();
        for (Long visit : viewerVisitIds) {
            if (visit == null || visit.longValue() == 0L || !unique.add(visit)) {
                failLocal("presentation", text("ws_err_full_desktop_refused",
                        "Host presentation could not switch to full desktop."));
                return;
            }
        }
        Set<Long> liveVisits = new LinkedHashSet<>();
        boolean missingVisitId = false;
        for (Member viewer : viewers) {
            if (viewer.visit == 0L) {
                missingVisitId = true;
                break;
            }
            liveVisits.add(viewer.visit);
        }
        if (missingVisitId || liveVisits.size() != viewers.size() || !liveVisits.equals(unique)) {
            if (hasAttachment()) {
                refreshViewers();
            }
            failLocal("presentation", text("ws_err_full_desktop_audience_changed",
                    "Viewers changed before confirmation; review the updated audience and try again."));
            return;
        }
        switchPresentation(PresentationKind.FULL_DESKTOP, false, new ArrayList<>(unique),
                expectedIdentity != null ? expectedIdentity : currentIdentity);
    }

    private void switchPresentation(@NonNull PresentationKind target,
                                    boolean disconnectViewers,
                                    @NonNull List<Long> reauthorizeViewers,
                                    @Nullable AttachmentIdentity expectedIdentity) {
        if (expectedIdentity == null || !matchesAttachment(expectedIdentity)) {
            return;
        }
        if (target == PresentationKind.FULL_DESKTOP) {
            if (!canEnterFullDesktop()) return;
        } else if (!hasAttachment() || currentIdentity == null) {
            failLocal("presentation", text("ws_err_connect_first",
                    "Connect to the workstation first."));
            return;
        }
        if (fullDesktopTransitionInFlight || pendingPresentation != null) {
            failLocal("presentation", text("ws_err_full_desktop_in_progress",
                    "Full desktop transition is already in progress."));
            return;
        }
        final AttachmentIdentity bound = currentIdentity;
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        final long expectedGen = generation;
        final long expectedRev = revision;
        final long request = nextRequestId();
        final String wireTarget = target == PresentationKind.FULL_DESKTOP
                ? NativeWorkstation.PRESENTATION_DESKTOP
                : NativeWorkstation.PRESENTATION_APPS;
        final List<Long> reauthCopy = reauthorizeViewers.isEmpty()
                ? Collections.<Long>emptyList()
                : Collections.unmodifiableList(new ArrayList<>(reauthorizeViewers));
        presentationRollbackSeq++;
        fullDesktopTransitionInFlight = true;
        runForAttachment("presentation", bound, () -> client.workstationSession(
                NativeWorkstation.SessionRequest.switchPresentation(
                        attachment, gen, request, expectedGen, expectedRev,
                        wireTarget, disconnectViewers, reauthCopy)), reply -> {
            if (reply.isRefused()) {
                fullDesktopTransitionInFlight = false;
                pendingPresentation = null;
                lastRefusal = reply.refused;
                lastError = reply.refused.message;
                lastMessage = null;
                if (target == PresentationKind.FULL_DESKTOP) {
                    presentationKind = PresentationKind.APPS;
                }
                notifyChanged();
                if ("revision_conflict".equals(reply.refused.reason)
                        || "confirm_required".equals(reply.refused.reason)) {
                    if (hasAttachment()) {
                        refreshViewers();
                    }
                }
                return;
            }
            if (!reply.isTicket() || reply.ticket == null) {
                fullDesktopTransitionInFlight = false;
                pendingPresentation = null;
                if (target == PresentationKind.FULL_DESKTOP) {
                    presentationKind = PresentationKind.APPS;
                }
                failLocal("presentation", text("ws_err_full_desktop_refused",
                        "Host presentation could not switch to full desktop."));
                return;
            }
            String confirmedScope = reply.ticket.scope;
            boolean matchesExpectedScope = target == PresentationKind.FULL_DESKTOP
                    ? NativeWorkstation.PRESENTATION_DESKTOP.equals(confirmedScope)
                    : NativeWorkstation.PRESENTATION_APPS.equals(confirmedScope);
            if (!matchesExpectedScope) {
                fullDesktopTransitionInFlight = false;
                pendingPresentation = null;
                if (target == PresentationKind.FULL_DESKTOP) {
                    presentationKind = PresentationKind.APPS;
                }
                failLocal("presentation", text("ws_err_full_desktop_refused",
                        "Host presentation could not switch to full desktop."));
                return;
            }
            if (target == PresentationKind.FULL_DESKTOP
                    && (!capabilities.desktopPresentation || !grants.control
                            || "viewer".equals(role))) {
                fullDesktopTransitionInFlight = false;
                pendingPresentation = null;
                presentationKind = PresentationKind.APPS;
                failLocal("presentation", text("ws_err_full_desktop_refused",
                        "Host presentation could not switch to full desktop."));
                return;
            }
            lastTicket = reply.ticket;
            attachmentToken = reply.ticket.token;
            generation = reply.ticket.generation;
            role = reply.ticket.role;
            lastRefusal = null;
            AttachmentIdentity updatedIdentity = new AttachmentIdentity(stateInstanceId,
                    attachmentEpoch, reply.ticket.generation, filesPolicyRevision,
                    reply.ticket.role, reply.ticket.scope);
            currentIdentity = updatedIdentity;
            if (target == PresentationKind.FULL_DESKTOP && disconnectViewers) {
                viewers = Collections.emptyList();
            }
            PendingPresentationTransition pending = new PendingPresentationTransition(
                    updatedIdentity, target, disconnectViewers);
            if (presentationTransitionHandler == null) {
                commitPresentationTransition(pending);
                return;
            }
            pendingPresentation = pending;
            fullDesktopTransitionInFlight = true;
            PresentationTransitionHandler.Outcome outcome =
                    presentationTransitionHandler.beginPresentationTransition(
                            updatedIdentity, target);
            if (outcome == PresentationTransitionHandler.Outcome.COMMITTED) {
                commitPresentationTransition(pending);
            } else if (outcome == PresentationTransitionHandler.Outcome.PENDING) {
                // Keep presentationKind unchanged until the matching verified RWBN video reply arrives.
                lastMessage = target == PresentationKind.FULL_DESKTOP
                        ? text("ws_msg_switching_desktop",
                                "Switching to full desktop presentation…")
                        : text("ws_msg_switching_apps",
                                "Switching to applications presentation…");
                notifyChanged();
            } else {
                pendingPresentation = null;
                String failure = text("ws_err_full_desktop_refused",
                        "Host presentation could not switch to full desktop.");
                if (target == PresentationKind.FULL_DESKTOP) {
                    reconcileHostScopeToApps(updatedIdentity, failure);
                } else {
                    fullDesktopTransitionInFlight = false;
                    failLocal("presentation", failure);
                }
            }
        }, () -> {
            fullDesktopTransitionInFlight = false;
            pendingPresentation = null;
        });
    }

    /** Commits a pending presentation transition once the matching verified video bind arrives. */
    public void completePresentationTransition(@NonNull AttachmentIdentity identity,
                                               @NonNull PresentationKind target) {
        PendingPresentationTransition pending = pendingPresentation;
        if (pending == null || pending.target != target
                || !pending.identity.equals(identity) || !matchesAttachment(identity)) {
            return;
        }
        commitPresentationTransition(pending);
    }

    /**
     * Fails a pending presentation transition when video bind is refused or falls back to
     * standard video, reconciling the host scope back to {@code apps} when needed.
     */
    public void failPresentationTransition(@NonNull AttachmentIdentity identity,
                                           @Nullable String message) {
        PendingPresentationTransition pending = pendingPresentation;
        if (pending == null || !pending.identity.equals(identity)) {
            return;
        }
        pendingPresentation = null;
        String failure = (message == null || message.isEmpty())
                ? text("ws_err_full_desktop_refused",
                        "Host presentation could not switch to full desktop.")
                : message;
        if (pending.target == PresentationKind.FULL_DESKTOP) {
            reconcileHostScopeToApps(identity, failure);
        } else {
            fullDesktopTransitionInFlight = false;
            failLocal("presentation", failure);
        }
    }

    private void commitPresentationTransition(@NonNull PendingPresentationTransition pending) {
        pendingPresentation = null;
        fullDesktopTransitionInFlight = false;
        presentationKind = pending.target;
        if (pending.target == PresentationKind.FULL_DESKTOP) {
            if (pending.disconnectViewers) {
                viewers = Collections.emptyList();
            }
            lastMessage = pending.disconnectViewers
                    ? text("ws_msg_switched_desktop_disconnected",
                            "Disconnected viewers and switched to full desktop presentation.")
                    : text("ws_msg_switched_desktop",
                            "Switched to full desktop presentation.");
        } else {
            lastMessage = text("ws_msg_switched_apps",
                    "Switched to applications presentation.");
        }
        notifyChanged();
    }

    private static boolean isDefinitiveRollbackRevocation(@NonNull NativeApiException error,
                                                          boolean statusCall) {
        int code = error.getHttpStatus();
        if (code == 401 || code == 403) return true;
        return statusCall && (code == 404 || code == 503);
    }

    private void reconcileHostScopeToApps(@NonNull AttachmentIdentity bound,
                                          @NonNull String failureMessage) {
        if (!matchesAttachment(bound)
                || !NativeWorkstation.PRESENTATION_DESKTOP.equals(bound.scope)) {
            fullDesktopTransitionInFlight = false;
            presentationKind = PresentationKind.APPS;
            failLocal("presentation", failureMessage);
            return;
        }
        final String attachment = attachmentToken;
        if (attachment == null || attachment.isEmpty()) {
            fullDesktopTransitionInFlight = false;
            failLocal("presentation", failureMessage);
            return;
        }
        final long rollbackToken = ++presentationRollbackSeq;
        fullDesktopTransitionInFlight = true;
        final long fallbackGen = generation != 0 ? generation : 1;
        final long fallbackRev = revision;
        worker.execute(() -> {
            NativeWorkstation.Status freshStatus = null;
            NativeWorkstation.SessionReply reply = null;
            NativeApiException revocationError = null;
            String revocationAction = null;
            for (int attempt = 0; attempt < 2; attempt++) {
                try {
                    freshStatus = client.workstationStatus();
                } catch (NativeApiException error) {
                    if (isDefinitiveRollbackRevocation(error, true)) {
                        revocationError = error;
                        revocationAction = "status";
                        break;
                    }
                    // Fall back to latest known baseline if status fetch is transiently unavailable.
                } catch (RuntimeException ignored) {
                    // Fall back to latest known baseline if status fetch is transiently unavailable.
                }
                long gen = freshStatus != null && freshStatus.generation != 0
                        ? freshStatus.generation : fallbackGen;
                long expectedGen = freshStatus != null ? freshStatus.generation : fallbackGen;
                long expectedRev = freshStatus != null ? freshStatus.revision : fallbackRev;
                long request = nextRequestId();
                try {
                    reply = client.workstationSession(
                            NativeWorkstation.SessionRequest.switchPresentation(
                                    attachment, gen, request, expectedGen, expectedRev,
                                    NativeWorkstation.PRESENTATION_APPS, false,
                                    Collections.<Long>emptyList()));
                } catch (NativeApiException error) {
                    reply = null;
                    if (isDefinitiveRollbackRevocation(error, false)) {
                        revocationError = error;
                        revocationAction = "presentation";
                    }
                    break;
                } catch (RuntimeException ignored) {
                    reply = null;
                    break;
                }
                if (reply != null && reply.isRefused() && reply.refused != null
                        && "revision_conflict".equals(reply.refused.reason) && attempt == 0) {
                    continue;
                }
                break;
            }
            NativeWorkstation.Status postStatus = freshStatus;
            if (revocationError == null
                    && reply != null && reply.isTicket() && reply.ticket != null
                    && NativeWorkstation.PRESENTATION_APPS.equals(reply.ticket.scope)) {
                try {
                    postStatus = client.workstationStatus();
                } catch (NativeApiException error) {
                    if (isDefinitiveRollbackRevocation(error, true)) {
                        revocationError = error;
                        revocationAction = "status";
                    }
                    // Keep the pre-rollback status baseline if post-rollback fetch fails transiently.
                } catch (RuntimeException ignored) {
                    // Keep the pre-rollback status baseline if post-rollback fetch fails transiently.
                }
            }
            final NativeWorkstation.Status latestStatus = postStatus;
            final NativeWorkstation.SessionReply finalReply = reply;
            final NativeApiException finalRevocationError = revocationError;
            final String finalRevocationAction = revocationAction;
            main.execute(() -> {
                if (presentationRollbackSeq != rollbackToken || !matchesAttachment(bound)) {
                    // Stale rollback callback: never clear a newer transition's guard.
                    return;
                }
                fullDesktopTransitionInFlight = false;
                if (finalRevocationError != null && finalRevocationAction != null) {
                    reportError(finalRevocationAction, finalRevocationError);
                    return;
                }
                if (latestStatus != null) {
                    revision = latestStatus.revision;
                }
                if (finalReply != null && finalReply.isTicket() && finalReply.ticket != null
                        && NativeWorkstation.PRESENTATION_APPS.equals(finalReply.ticket.scope)) {
                    lastTicket = finalReply.ticket;
                    attachmentToken = finalReply.ticket.token;
                    generation = finalReply.ticket.generation;
                    role = finalReply.ticket.role;
                    currentIdentity = new AttachmentIdentity(stateInstanceId, attachmentEpoch,
                            finalReply.ticket.generation, filesPolicyRevision,
                            finalReply.ticket.role, finalReply.ticket.scope);
                    presentationKind = PresentationKind.APPS;
                    failLocal("presentation", failureMessage);
                } else {
                    // Rollback did not confirm Apps on the host: stay honest about Desktop scope
                    // and never overwrite the active attachment generation.
                    presentationKind = PresentationKind.FULL_DESKTOP;
                    String rollbackDetail = finalReply != null && finalReply.isRefused()
                            && finalReply.refused != null
                            && finalReply.refused.message != null
                            && !finalReply.refused.message.isEmpty()
                            ? finalReply.refused.message
                            : text("ws_err_presentation_rollback_failed",
                                    "Could not revert the host back to applications after video switch failed.");
                    failLocal("presentation", failureMessage + " " + rollbackDetail);
                }
            });
        });
    }

    /** Called by the controller on a transient transport loss; keeps file entries resumable. */
    public void markTransportLost() {
        invalidateAttachmentState();
        attachmentToken = null;
        lastTicket = null;
        phase = "detached";
        presentationKind = PresentationKind.APPS;
        lastMessage = text("ws_msg_connection_lost_resume",
                "Connection lost. Resume to reconnect.");
        inputReleased = false;
        notifyChanged();
    }

    public void releaseLocalInput() {
        inputReleased = true;
        lastMessage = text("ws_msg_input_released", "Local input released.");
        notifyChanged();
    }

    public void takeLocalInput() {
        inputReleased = false;
        notifyChanged();
    }

    /** Publishes inbound clipboard file offers received over {@code RWCB} for explicit consent. */
    public void upsertClipboardFileOffer(@NonNull WorkSessionBridge.ClipboardFileOffer wireOffer) {
        if (wireOffer == null || wireOffer.entries.isEmpty()) return;
        List<FileOffer> next = new ArrayList<>(fileOffers);
        for (int i = 0; i < wireOffer.entries.size(); i++) {
            WorkSessionBridge.ClipboardFileEntry entry = wireOffer.entries.get(i);
            String id = "clip-" + Long.toUnsignedString(wireOffer.revision)
                    + "-" + Long.toUnsignedString(entry.source) + "-" + i;
            boolean exists = false;
            for (FileOffer existing : next) {
                if (existing.id.equals(id)) {
                    exists = true;
                    break;
                }
            }
            if (!exists) {
                next.add(new FileOffer(id, entry.name, "download", entry.size, true,
                        entry.share, entry.source, entry.version, entry.sha256,
                        wireOffer.revision));
            }
        }
        fileOffers = Collections.unmodifiableList(next);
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

    /** Accepts an offered file only after explicit consent; wire offers negotiate RWBN kind 7. */
    public boolean acceptFileOffer(String offerId, boolean consent) {
        return acceptFileOffer(offerId, consent, null);
    }

    /** Accepts an offered file with explicit consent and optional SAF save destination. */
    public boolean acceptFileOffer(String offerId, boolean consent, @Nullable Uri targetUri) {
        if (!consent) {
            failLocal("file offer", text("ws_err_offer_consent_required",
                    "Consent is required before accepting a file offer."));
            return false;
        }
        if (hasActiveFileTransfer()) {
            failLocal("file offer", text("ws_err_transfer_in_progress",
                    "Finish or cancel the active file transfer first."));
            return false;
        }
        List<FileOffer> next = new ArrayList<>();
        FileOffer accepted = null;
        for (FileOffer offer : fileOffers) {
            if (offer.id.equals(offerId)) accepted = offer;
            else next.add(offer);
        }
        if (accepted == null) {
            failLocal("file offer", text("ws_err_offer_unavailable",
                    "That file offer is no longer available."));
            return false;
        }
        if (accepted.isWireBacked()) {
            if (!grants.filesRead || fileTransferHandler == null) {
                failLocal("file offer", text("ws_err_transport_not_attached",
                        "Work file transport is not attached."));
                return false;
            }
            if (!fileTransferHandler.startClipboardFileDownload(accepted, targetUri)) {
                failLocal("file offer", text("ws_err_clipboard_file_failed",
                        "Could not start the offered clipboard file transfer."));
                return false;
            }
            fileOffers = Collections.unmodifiableList(next);
            lastMessage = text("ws_msg_accepted_offer", "Accepted %1$s", accepted.name);
            notifyChanged();
            return true;
        }
        fileOffers = Collections.unmodifiableList(next);
        List<FileTransfer> transfersNext = new ArrayList<>(transfers);
        transfersNext.add(new FileTransfer(accepted.id, accepted.name, accepted.direction, 0,
                accepted.sizeBytes, "active", false));
        transfers = Collections.unmodifiableList(transfersNext);
        lastMessage = text("ws_msg_accepted_offer", "Accepted %1$s", accepted.name);
        notifyChanged();
        return true;
    }

    /** Announces and uploads a staged local file over clipboard files (RWBN kind 7). */
    public boolean sendClipboardFile(@NonNull String name, long size, @NonNull String sha256,
                                     @NonNull String stagingPath,
                                     @Nullable AttachmentIdentity expectedIdentity) {
        if (expectedIdentity != null && !matchesAttachment(expectedIdentity)) {
            deleteQuietly(stagingPath);
            return false;
        }
        if (!hasAttachment()) {
            deleteQuietly(stagingPath);
            failLocal("upload", text("ws_err_connect_first", "Connect to the workstation first."));
            return false;
        }
        if (!grants.filesWrite) {
            deleteQuietly(stagingPath);
            failLocal("upload", text("ws_err_files_write_denied",
                    "Files write access is not granted on the host."));
            return false;
        }
        if (hasActiveFileTransfer()) {
            deleteQuietly(stagingPath);
            failLocal("upload", text("ws_err_transfer_in_progress",
                    "Finish or cancel the active file transfer first."));
            return false;
        }
        if (fileTransferHandler == null
                || !fileTransferHandler.startClipboardFileUpload(name, size, sha256, stagingPath)) {
            deleteQuietly(stagingPath);
            failLocal("upload", text("ws_err_clipboard_file_failed",
                    "Could not start the offered clipboard file transfer."));
            return false;
        }
        notifyChanged();
        return true;
    }

    /** Resumes a transfer only after fresh consent on this attachment; waits for host acceptance. */
    public boolean resumeTransfer(String transferId, boolean freshConsent) {
        if (!freshConsent) {
            failLocal("file transfer", text("ws_err_resume_consent_required",
                    "Fresh consent is required before resuming a transfer."));
            return false;
        }
        if (hasActiveFileTransfer()) {
            failLocal("file transfer", text("ws_err_transfer_in_progress",
                    "Finish or cancel the active file transfer first."));
            return false;
        }
        Long nativeId = parseNativeTransferId(transferId);
        boolean wired = nativeId != null && fileTransferHandler != null;
        String nextState = wired ? "negotiating" : "active";
        boolean changed = false;
        List<FileTransfer> next = new ArrayList<>();
        for (FileTransfer transfer : transfers) {
            if (transfer.id.equals(transferId) && transfer.isResumable()) {
                next.add(new FileTransfer(transfer.id, transfer.name, transfer.direction,
                        transfer.bytesDone, transfer.totalBytes, nextState, false));
                changed = true;
            } else {
                next.add(transfer);
            }
        }
        if (!changed) {
            failLocal("file transfer", text("ws_err_transfer_not_resumable",
                    "That transfer cannot be resumed."));
            return false;
        }
        transfers = Collections.unmodifiableList(next);
        if (wired) {
            fileTransferHandler.resumeTransfer(nativeId);
            lastMessage = text("ws_msg_transfer_resuming", "Resuming transfer…");
        } else {
            lastMessage = text("ws_msg_transfer_resumed", "Transfer resumed.");
        }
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
        fileOperationInFlight = false;
        Long nativeId = parseNativeTransferId(transferId);
        if (nativeId != null && fileTransferHandler != null) {
            fileTransferHandler.cancelTransfer(nativeId);
        }
        notifyChanged();
    }

    /** Applies one native file-pump progress/state event to the transfers list. */
    public void applyFileEvent(@NonNull WorkSessionBridge.FileEvent event) {
        if (event == null) return;
        String id = Long.toUnsignedString(event.id);
        List<FileTransfer> next = new ArrayList<>();
        boolean replaced = false;
        for (FileTransfer transfer : transfers) {
            if (transfer.id.equals(id)) {
                // Never let a late native download "done" overwrite an already-cancelled transfer
                // without verified SAF publication.
                if ("download".equals(event.direction) && "done".equals(event.state)
                        && "cancelled".equals(transfer.state)) {
                    return;
                }
                String state = event.state;
                next.add(new FileTransfer(id, event.name.isEmpty() ? transfer.name : event.name,
                        event.direction, event.bytesDone,
                        event.totalBytes > 0 ? event.totalBytes : transfer.totalBytes,
                        state, "resumable".equals(state)));
                replaced = true;
            } else {
                next.add(transfer);
            }
        }
        if (!replaced) {
            next.add(new FileTransfer(id, event.name, event.direction, event.bytesDone,
                    event.totalBytes, event.state, "resumable".equals(event.state)));
        }
        transfers = Collections.unmodifiableList(next);
        if ("done".equals(event.state) || "failed".equals(event.state)
                || "cancelled".equals(event.state) || "resumable".equals(event.state)) {
            fileOperationInFlight = false;
        }
        if ("failed".equals(event.state) && event.message != null) {
            lastError = event.message;
        }
        notifyChanged();
    }

    @Nullable
    private static Long parseNativeTransferId(@Nullable String id) {
        if (id == null || id.isEmpty()) return null;
        try {
            long value = Long.parseUnsignedLong(id);
            return value != 0 ? value : null;
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    /** Clears a stuck {@code negotiating} state when synchronous resume negotiation is rejected. */
    public void clearResumeNegotiation(long id, boolean keepResumable, @Nullable String message) {
        String key = Long.toUnsignedString(id);
        boolean changed = false;
        List<FileTransfer> next = new ArrayList<>();
        for (FileTransfer transfer : transfers) {
            if (transfer.id.equals(key) && "negotiating".equals(transfer.state)) {
                next.add(new FileTransfer(transfer.id, transfer.name, transfer.direction,
                        transfer.bytesDone, transfer.totalBytes,
                        keepResumable ? "resumable" : "failed", keepResumable));
                changed = true;
            } else {
                next.add(transfer);
            }
        }
        if (changed) {
            transfers = Collections.unmodifiableList(next);
            fileOperationInFlight = false;
            lastMessage = null;
            if (message != null && !message.isEmpty()) {
                lastError = message;
            }
            notifyChanged();
        }
    }

    /** Updates one transfer after Java finished publishing a downloaded file or failed to. */
    public void completeTransferPublication(long id, boolean success, @Nullable String message) {
        completeTransferPublication(id, success, false, message);
    }

    /** Updates one transfer after Java finishes, cancels, or fails verified SAF publication. */
    public void completeTransferPublication(long id, boolean success, boolean cancelled,
                                            @Nullable String message) {
        String key = Long.toUnsignedString(id);
        List<FileTransfer> next = new ArrayList<>();
        boolean changed = false;
        for (FileTransfer transfer : transfers) {
            if (transfer.id.equals(key)) {
                if (transfer.isCancelled()) {
                    next.add(transfer);
                } else {
                    String nextState = cancelled ? "cancelled" : (success ? "done" : "failed");
                    next.add(new FileTransfer(transfer.id, transfer.name, transfer.direction,
                            transfer.bytesDone, transfer.totalBytes, nextState, false));
                    changed = true;
                }
            } else {
                next.add(transfer);
            }
        }
        if (!changed) {
            fileOperationInFlight = false;
            return;
        }
        transfers = Collections.unmodifiableList(next);
        fileOperationInFlight = false;
        if (cancelled) {
            if (message != null && !message.isEmpty()) lastError = message;
        } else if (success) {
            lastMessage = text("ws_msg_download_saved", "Download saved.");
        } else {
            lastError = message == null
                    ? text("ws_err_download_save_failed", "Could not save the downloaded file.")
                    : message;
        }
        notifyChanged();
    }

    /** True when the given transfer id has already been marked cancelled. */
    public boolean isTransferCancelled(long id) {
        String key = Long.toUnsignedString(id);
        for (FileTransfer transfer : transfers) {
            if (transfer.id.equals(key)) return transfer.isCancelled();
        }
        return false;
    }

    // ------------------------------------------------------------------
    // Shared-folder browser and upload preparation
    // ------------------------------------------------------------------

    public void refreshShares() {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        final AttachmentIdentity bound = currentIdentity;
        if (attachment == null || attachment.isEmpty() || bound == null) {
            failLocal("files", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        if (!grants.filesRead && !grants.filesWrite) {
            failLocal("files", text("ws_err_files_grant_required",
                    "The files grant is required to browse shared folders."));
            return;
        }
        final long request = nextRequestId();
        runForAttachment("files", bound, () -> NativeWorkstation.FilesRequest.listShares(
                attachment, gen, request).post(client), reply -> {
            applyFilesReply(reply, true);
            notifyChanged();
        }, null);
    }

    public void openShare(@NonNull NativeWorkstation.ShareSummary share) {
        if (share == null) return;
        browseEpoch++;
        currentShareId = share.shareId;
        currentShareName = share.name;
        currentShareReadOnly = share.readOnly;
        browseTrail.clear();
        browseTrail.add(new BrowseCrumb(share.shareId, null, share.name));
        directoryEntries = Collections.emptyList();
        nextDirectoryCursor = null;
        loadDirectoryPage(share.shareId, null, null, false);
    }

    public void openDirectory(@NonNull NativeWorkstation.FileEntrySummary entry) {
        if (entry == null || !entry.isDir || currentShareId == null) return;
        browseEpoch++;
        browseTrail.add(new BrowseCrumb(currentShareId, entry.entryId, entry.name));
        directoryEntries = Collections.emptyList();
        nextDirectoryCursor = null;
        loadDirectoryPage(currentShareId, entry.entryId, null, false);
    }

    public void navigateUp() {
        if (currentShareId == null || browseTrail.size() <= 1) return;
        browseEpoch++;
        browseTrail.remove(browseTrail.size() - 1);
        BrowseCrumb current = browseTrail.get(browseTrail.size() - 1);
        directoryEntries = Collections.emptyList();
        nextDirectoryCursor = null;
        loadDirectoryPage(current.shareId, current.directoryEntryId, null, false);
    }

    public void loadMoreDirectoryEntries() {
        if (currentShareId == null || nextDirectoryCursor == null) return;
        Long parent = browseTrail.isEmpty() ? null
                : browseTrail.get(browseTrail.size() - 1).directoryEntryId;
        loadDirectoryPage(currentShareId, parent, nextDirectoryCursor, true);
    }

    public void refreshDirectory() {
        if (currentShareId == null) {
            refreshShares();
            return;
        }
        browseEpoch++;
        Long parent = browseTrail.isEmpty() ? null
                : browseTrail.get(browseTrail.size() - 1).directoryEntryId;
        loadDirectoryPage(currentShareId, parent, null, false);
    }

    private void loadDirectoryPage(long shareId, @Nullable Long parentEntry,
                                   @Nullable String cursor, boolean append) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        final AttachmentIdentity bound = currentIdentity;
        if (attachment == null || attachment.isEmpty() || bound == null) {
            failLocal("files", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        if (!grants.filesRead) {
            failLocal("files", text("ws_err_files_read_denied",
                    "Files read access is not granted on the host."));
            return;
        }
        final long expectedBrowseEpoch = browseEpoch;
        final long request = nextRequestId();
        runForAttachment("files", bound, () -> NativeWorkstation.FilesRequest.listDirectory(
                attachment, gen, request, shareId, parentEntry, cursor).post(client), reply -> {
            if (browseEpoch != expectedBrowseEpoch) return;
            if (currentShareId == null || currentShareId != shareId) return;
            Long currentParent = browseTrail.isEmpty() ? null
                    : browseTrail.get(browseTrail.size() - 1).directoryEntryId;
            if (!Objects.equals(currentParent, parentEntry)) return;
            if (reply.policyRevision != 0) filesPolicyRevision = reply.policyRevision;
            if (append) {
                List<NativeWorkstation.FileEntrySummary> combined =
                        new ArrayList<>(directoryEntries);
                combined.addAll(reply.entries);
                directoryEntries = Collections.unmodifiableList(combined);
            } else {
                directoryEntries = reply.entries;
            }
            nextDirectoryCursor = reply.nextCursor;
            notifyChanged();
        }, null);
    }

    /** Resolves one download with the live Stat reply before starting RWBN kind 11. */
    public void downloadEntry(@NonNull NativeWorkstation.FileEntrySummary entry) {
        downloadEntry(entry, null);
    }

    /** Resolves one download and saves it to the user-picked SAF document {@code targetUri}. */
    public void downloadEntry(@NonNull NativeWorkstation.FileEntrySummary entry,
                              @Nullable Uri targetUri) {
        Long share = currentShareId;
        if (share == null) {
            failLocal("download", text("ws_err_open_share_first", "Open a shared folder first."));
            return;
        }
        downloadEntry(share, entry, targetUri, currentIdentity);
    }

    /** Resolves one download for an explicit share (used after the SAF picker round trip). */
    public void downloadEntry(long shareId, @NonNull NativeWorkstation.FileEntrySummary entry,
                              @Nullable Uri targetUri) {
        downloadEntry(shareId, entry, targetUri, currentIdentity);
    }

    /** Resolves one download bound strictly to {@code expectedIdentity}. */
    public void downloadEntry(long shareId, @NonNull NativeWorkstation.FileEntrySummary entry,
                              @Nullable Uri targetUri,
                              @Nullable AttachmentIdentity expectedIdentity) {
        if (entry == null || entry.isDir) return;
        if (expectedIdentity != null && !matchesAttachment(expectedIdentity)) {
            return;
        }
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        final AttachmentIdentity bound = currentIdentity;
        if (attachment == null || attachment.isEmpty() || bound == null) {
            failLocal("download", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        if (hasActiveFileTransfer()) {
            failLocal("download", text("ws_err_transfer_in_progress",
                    "Finish or cancel the active file transfer first."));
            return;
        }
        final Long share = shareId;
        if (!grants.filesRead) {
            failLocal("download", text("ws_err_files_read_denied",
                    "Files read access is not granted on the host."));
            return;
        }
        if (!capabilities.filesDownload) {
            failLocal("download", text("ws_err_files_download_not_advertised",
                    "This host does not advertise file downloads."));
            return;
        }
        if (fileTransferHandler == null) {
            failLocal("download", text("ws_err_transport_not_attached",
                    "Work file transport is not attached."));
            return;
        }
        fileOperationInFlight = true;
        final long request = nextRequestId();
        runForAttachment("download", bound, () -> NativeWorkstation.FilesRequest.stat(
                attachment, gen, request, share, entry.entryId).post(client), reply -> {
            fileOperationInFlight = false;
            if (reply.policyRevision != 0) filesPolicyRevision = reply.policyRevision;
            NativeWorkstation.FileEntrySummary live = reply.entry;
            if (live == null || live.sha256 == null || live.sha256.isEmpty()) {
                failLocal("download", text("ws_err_download_metadata_missing",
                        "The host did not return download metadata for this file."));
                return;
            }
            if (!capabilities.filesDownload || !grants.filesRead) {
                failLocal("download", text("ws_err_files_read_denied",
                        "Files read access is not granted on the host."));
                return;
            }
            if (fileTransferHandler != null) {
                fileTransferHandler.startDownload(share, live, reply.policyRevision, targetUri);
            }
            notifyChanged();
        }, () -> fileOperationInFlight = false);
    }

    /** Prepares an approved upload destination and hands the reservation to the controller. */
    public void prepareUpload(long shareId, @Nullable Long parentEntry, @NonNull String name,
                              long size, @NonNull String sha256, @NonNull String stagingPath) {
        prepareUpload(shareId, parentEntry, name, size, sha256, stagingPath, currentIdentity);
    }

    /** Prepares an approved upload strictly bound to {@code expectedIdentity}. */
    public void prepareUpload(long shareId, @Nullable Long parentEntry, @NonNull String name,
                              long size, @NonNull String sha256, @NonNull String stagingPath,
                              @Nullable AttachmentIdentity expectedIdentity) {
        if (expectedIdentity != null && !matchesAttachment(expectedIdentity)) {
            deleteQuietly(stagingPath);
            return;
        }
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        final AttachmentIdentity bound = currentIdentity;
        if (attachment == null || attachment.isEmpty() || bound == null) {
            deleteQuietly(stagingPath);
            failLocal("upload", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        if (hasActiveFileTransfer()) {
            deleteQuietly(stagingPath);
            failLocal("upload", text("ws_err_transfer_in_progress",
                    "Finish or cancel the active file transfer first."));
            return;
        }
        if (!grants.filesWrite) {
            deleteQuietly(stagingPath);
            failLocal("upload", text("ws_err_files_write_denied",
                    "Files write access is not granted on the host."));
            return;
        }
        if (fileTransferHandler == null) {
            deleteQuietly(stagingPath);
            failLocal("upload", text("ws_err_transport_not_attached",
                    "Work file transport is not attached."));
            return;
        }
        fileOperationInFlight = true;
        final long request = nextRequestId();
        runForAttachment("upload", bound, () -> NativeWorkstation.FilesRequest.prepareUpload(
                attachment, gen, request, shareId, parentEntry, name, size, sha256).post(client),
                reply -> {
                    fileOperationInFlight = false;
                    if (reply.policyRevision != 0) filesPolicyRevision = reply.policyRevision;
                    if (reply.upload == null) {
                        deleteQuietly(stagingPath);
                        failLocal("upload", text("ws_err_upload_reservation_missing",
                                "The host did not reserve an upload destination."));
                        return;
                    }
                    if (!grants.filesWrite) {
                        deleteQuietly(stagingPath);
                        failLocal("upload", text("ws_err_files_write_denied",
                                "Files write access is not granted on the host."));
                        return;
                    }
                    if (fileTransferHandler != null) {
                        fileTransferHandler.startUpload(reply.upload, name, size, sha256,
                                stagingPath);
                    }
                    notifyChanged();
                }, () -> {
                    fileOperationInFlight = false;
                    deleteQuietly(stagingPath);
                });
    }

    private void applyFilesReply(NativeWorkstation.FilesReply reply, boolean replaceShares) {
        if (reply.policyRevision != 0) filesPolicyRevision = reply.policyRevision;
        if (replaceShares) shares = reply.shares;
        if (reply.entries != null && !reply.entries.isEmpty() && currentShareId != null
                && browseTrail.isEmpty()) {
            directoryEntries = reply.entries;
        }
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
        refreshStatusThen(null);
    }

    /** Refreshes authenticated host status and invokes {@code onFreshStatus} on success. */
    public void refreshStatusThen(@Nullable Runnable onFreshStatus) {
        run("status", client::workstationStatusJson, json -> {
            applyStatus(json);
            notifyChanged();
            if (onFreshStatus != null) onFreshStatus.run();
        });
    }

    /** POST /workstation/session start. Explicit user action only. */
    public void start() {
        final long request = nextRequestId();
        final long gen = generation != 0 ? generation : 1;
        final long expectedGen = generation;
        final long expectedRevision = revision;
        run("start", () -> client.workstationSession(
                NativeWorkstation.SessionRequest.start(gen, request, expectedGen,
                        expectedRevision)),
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
            failLocal("handoff", text("ws_err_connect_first", "Connect to the workstation first."));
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
            failLocal("disconnect", text("ws_err_connect_first", "Connect to the workstation first."));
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
            failLocal("restart", text("ws_err_connect_first", "Connect to the workstation first."));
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
            failLocal("end", text("ws_err_connect_first", "Connect to the workstation first."));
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
            failLocal("viewers", text("ws_err_connect_first", "Connect to the workstation first."));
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
            failLocal("invite viewer", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        final long request = nextRequestId();
        final Json.Obj body = envelope(attachment, gen, request,
                Json.obj().put("op", "invite").put("device", device));
        run("invite viewer", () -> client.workstationRoute("viewers", body), json -> {
            parseViewers(json);
            lastMessage = text("ws_msg_viewer_invited", "Viewer invited.");
            notifyChanged();
        });
    }

    public void removeViewer(long visit) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("remove viewer", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        final long request = nextRequestId();
        final Json.Obj body = envelope(attachment, gen, request,
                Json.obj().put("op", "remove").put("viewer", unsigned(visit)));
        run("remove viewer", () -> client.workstationRoute("viewers", body), json -> {
            parseViewers(json);
            lastMessage = text("ws_msg_viewer_removed", "Viewer removed.");
            notifyChanged();
        });
    }

    public void refreshDisplays() {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("displays", text("ws_err_connect_first", "Connect to the workstation first."));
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
        final AttachmentIdentity bound = currentIdentity;
        if (attachment == null || attachment.isEmpty() || bound == null) {
            failLocal("apply displays", text("ws_err_connect_first",
                    "Connect to the workstation first."));
            return;
        }
        if (next == null || next.isEmpty()) {
            failLocal("apply displays", text("ws_err_display_required",
                    "At least one virtual display is required."));
            return;
        }
        if (next.size() > 1) {
            failLocal("apply displays", text("ws_err_single_virtual_monitor",
                    "Rubylight 8.0 supports one virtual monitor; extra monitors are not available."));
            return;
        }
        Display panel = next.get(0);
        if (panel == null) {
            failLocal("apply displays", text("ws_err_display_required",
                    "At least one virtual display is required."));
            return;
        }
        if (displays.isEmpty()) {
            failLocal("apply displays", text("ws_err_display_refresh_required",
                    "Refresh displays before applying a display layout."));
            return;
        }
        if (panel.id != displays.get(0).id) {
            failLocal("apply displays", text("ws_err_display_id_mismatch",
                    "The virtual display ID must match the active monitor."));
            return;
        }
        if (!panel.primary || panel.x != 0 || panel.y != 0) {
            failLocal("apply displays", text("ws_err_display_primary_origin",
                    "The virtual monitor must remain primary at (0, 0)."));
            return;
        }
        if (!isValidOrientation(panel.orientation)) {
            failLocal("apply displays", text("ws_err_display_orientation",
                    "Display orientation is invalid."));
            return;
        }
        if (panel.width < 200 || panel.width > 8192 || panel.height < 200 || panel.height > 8192
                || (panel.width % 2) != 0) {
            failLocal("apply displays", text("ws_err_display_bounds",
                    "Display size must stay within 200–8192 with an even width."));
            return;
        }
        if (panel.isPortrait() ? panel.height < panel.width : panel.width < panel.height) {
            failLocal("apply displays", text("ws_err_display_orientation_size",
                    "Display width and height must match its orientation."));
            return;
        }
        if (panel.scalePct < 100 || panel.scalePct > 500) {
            failLocal("apply displays", text("ws_err_display_scale",
                    "Display scale must be between 100% and 500%."));
            return;
        }
        final long request = nextRequestId();
        Json.Arr array = Json.arr();
        array.add(Json.obj()
                .put("id", unsigned(panel.id))
                .put("x", panel.x)
                .put("y", panel.y)
                .put("width", panel.width)
                .put("height", panel.height)
                .put("scale_pct", panel.scalePct)
                .put("orientation", panel.orientation)
                .put("primary", panel.primary));
        Json.Obj body = envelope(attachment, gen, request, Json.obj()
                .put("op", "apply")
                .put("expected_revision", unsigned(displaysRevision))
                .put("displays", array));
        runForAttachment("apply displays", bound, () -> client.workstationRoute("displays", body),
                json -> {
                    parseDisplays(json);
                    lastMessage = text("ws_msg_display_applied", "Display layout applied.");
                    notifyChanged();
                }, null);
    }

    private static boolean isValidOrientation(@Nullable String orientation) {
        return "landscape".equals(orientation)
                || "portrait".equals(orientation)
                || "landscape_flipped".equals(orientation)
                || "portrait_flipped".equals(orientation);
    }

    public void matchClientDisplay(int width, int height, int refreshMillihz, boolean hdr) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        final AttachmentIdentity bound = currentIdentity;
        if (attachment == null || attachment.isEmpty() || bound == null) {
            failLocal("match display", text("ws_err_connect_first",
                    "Connect to the workstation first."));
            return;
        }
        if (width < 200 || width > 8192 || height < 200 || height > 8192 || (width % 2) != 0) {
            failLocal("match display", text("ws_err_display_bounds",
                    "Display size must stay within 200–8192 with an even width."));
            return;
        }
        if (refreshMillihz <= 0) {
            failLocal("match display", text("ws_err_display_refresh",
                    "Display refresh rate must be positive."));
            return;
        }
        if (hdr) {
            failLocal("match display", text("ws_err_display_hdr_unsupported",
                    "HDR is not supported on the Rubylight 8.0 single virtual display."));
            return;
        }
        final long request = nextRequestId();
        Json.Obj body = envelope(attachment, gen, request, Json.obj()
                .put("op", "match_client")
                .put("preferred", Json.obj()
                        .put("width", width)
                        .put("height", height)
                        .put("refresh_millihz", refreshMillihz)
                        .put("hdr", false)));
        runForAttachment("match display", bound, () -> client.workstationRoute("displays", body),
                json -> {
                    parseDisplays(json);
                    lastMessage = text("ws_msg_display_matched", "Matched the client display.");
                    notifyChanged();
                }, null);
    }

    public void refreshApps() {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("apps", text("ws_err_connect_first", "Connect to the workstation first."));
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
            failLocal("launch app", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        final long request = nextRequestId();
        run("launch app", () -> client.workstationApps(
                NativeWorkstation.OperationRequest.appsLaunch(attachment, gen, request, appId)),
                json -> {
                    parseApps(json);
                    lastMessage = text("ws_msg_app_launch_requested",
                            "Launch requested for app %1$d.", appId);
                    notifyChanged();
                });
    }

    public void closeAppWindow(long appId) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("close window", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        final long request = nextRequestId();
        run("close window", () -> client.workstationApps(
                NativeWorkstation.OperationRequest.appsCloseWindow(attachment, gen, request, appId)),
                json -> {
                    parseApps(json);
                    lastMessage = text("ws_msg_app_window_closed",
                            "Window closed for app %1$d.", appId);
                    notifyChanged();
                });
    }

    public void transferApp(long appId, long presentation) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("transfer app", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        final long request = nextRequestId();
        Json.Obj body = envelope(attachment, gen, request, Json.obj()
                .put("op", "transfer")
                .put("app_id", unsigned(appId))
                .put("presentation", unsigned(presentation)));
        run("transfer app", () -> client.workstationRoute("apps", body), json -> {
            parseApps(json);
            lastMessage = text("ws_msg_app_transfer_requested",
                    "Transfer requested for app %1$d.", appId);
            notifyChanged();
        });
    }

    public void refreshManage() {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("manage", text("ws_err_connect_first", "Connect to the workstation first."));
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
            failLocal("peripherals", text("ws_err_connect_first", "Connect to the workstation first."));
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
            failLocal("terminal", text("ws_err_terminal_grant_required",
                    "The terminal grant is required for the integrated terminal."));
            return;
        }
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("terminal", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        final long request = nextRequestId();
        run("terminal", () -> client.workstationManage(
                NativeWorkstation.OperationRequest.manageOpenTerminal(attachment, gen, request)),
                json -> {
                    parseManage(json);
                    lastMessage = text("ws_msg_terminal_opened",
                            "Terminal opened in the workstation.");
                    notifyChanged();
                });
    }

    public void terminateProcess(int pid, long createdUnixMs) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("terminate process", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        final long request = nextRequestId();
        Json.Obj body = envelope(attachment, gen, request, Json.obj()
                .put("op", "terminate_process")
                .put("pid", pid)
                .put("created_unix_ms", unsigned(createdUnixMs)));
        run("terminate process", () -> client.workstationRoute("manage", body), json -> {
            parseManage(json);
            lastMessage = text("ws_msg_process_terminated", "Process %1$d terminated.", pid);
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
            failLocal("peripheral", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        final long request = nextRequestId();
        Json.Obj body = envelope(attachment, gen, request, Json.obj()
                .put("op", op)
                .put("peripheral", unsigned(peripheralId)));
        run("peripheral", () -> client.workstationRoute("manage", body), json -> {
            parseManage(json);
            lastMessage = text("ws_msg_peripheral_updated", "Peripheral updated.");
            notifyChanged();
        });
    }

    /** Toggles one granted peripheral class by attaching or detaching its known devices. */
    public void setPeripheralClassEnabled(@NonNull String peripheralClass, boolean enabled) {
        if (!grants.hasPeripheral(peripheralClass)) {
            failLocal("peripheral", text("ws_err_peripheral_not_granted",
                    "The %1$s peripheral class is not granted.", peripheralClass));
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
            failLocal("browser grant", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        final long request = nextRequestId();
        run("browser grant", () -> client.workstationBrowser(
                NativeWorkstation.OperationRequest.browserIssue(attachment, gen, request, seconds)),
                json -> {
                    parseBrowser(json);
                    lastMessage = text("ws_msg_browser_grant_issued",
                            "Browser attach grant issued.");
                    notifyChanged();
                });
    }

    public void revokeBrowserGrant(@NonNull String token) {
        final String attachment = attachmentToken;
        final long gen = generation != 0 ? generation : 1;
        if (attachment == null || attachment.isEmpty()) {
            failLocal("browser grant", text("ws_err_connect_first", "Connect to the workstation first."));
            return;
        }
        final long request = nextRequestId();
        run("browser grant", () -> client.workstationBrowser(
                NativeWorkstation.OperationRequest.browserRevoke(attachment, gen, request, token)),
                json -> {
                    parseBrowser(json);
                    lastMessage = text("ws_msg_browser_grant_revoked",
                            "Browser attach grant revoked.");
                    notifyChanged();
                });
    }

    // ------------------------------------------------------------------
    // Parsing and dispatch
    // ------------------------------------------------------------------

    private <T> void run(String action, Call<T> call, java.util.function.Consumer<T> onSuccess) {
        final AttachmentIdentity bound = "status".equals(action)
                || "start".equals(action) || "resume".equals(action) || "watch".equals(action)
                ? null : currentIdentity;
        runForAttachment(action, bound, call, onSuccess, null);
    }

    private <T> void runForAttachment(String action, @Nullable AttachmentIdentity expected,
                                      Call<T> call, java.util.function.Consumer<T> onSuccess,
                                      @Nullable Runnable onAbortOrError) {
        worker.execute(() -> {
            if (expected != null && !matchesAttachment(expected)) {
                if (onAbortOrError != null) main.execute(onAbortOrError);
                return;
            }
            try {
                T result = call.call();
                main.execute(() -> {
                    if (expected != null && !matchesAttachment(expected)) {
                        if (onAbortOrError != null) onAbortOrError.run();
                        return;
                    }
                    lastError = null;
                    onSuccess.accept(result);
                });
            } catch (NativeApiException error) {
                main.execute(() -> {
                    if (onAbortOrError != null) onAbortOrError.run();
                    if (expected != null && !matchesAttachment(expected)) return;
                    reportError(action, error);
                });
            } catch (RuntimeException error) {
                NativeApiException wrapped = new NativeApiException(
                        NativeApiException.Kind.MALFORMED,
                        error.getMessage() == null ? "Invalid workstation reply" : error.getMessage());
                main.execute(() -> {
                    if (onAbortOrError != null) onAbortOrError.run();
                    if (expected != null && !matchesAttachment(expected)) return;
                    reportError(action, wrapped);
                });
            }
        });
    }

    private void invalidateAttachmentState() {
        attachmentEpoch++;
        currentIdentity = null;
        browseEpoch++;
        fileOperationInFlight = false;
        fullDesktopTransitionInFlight = false;
        presentationRollbackSeq++;
        pendingPresentation = null;
        fileOffers = Collections.emptyList();
        displays = Collections.emptyList();
        displaysRevision = 0L;
    }

    private String text(@NonNull String key, @NonNull String fallback, Object... args) {
        TextProvider provider = textProvider;
        if (provider != null) {
            String resolved = provider.resolve(key, args);
            if (resolved != null && !resolved.isEmpty()) return resolved;
        }
        return args != null && args.length > 0 ? String.format(java.util.Locale.US, fallback, args) : fallback;
    }

    private static void deleteQuietly(@Nullable String path) {
        if (path == null || path.isEmpty()) return;
        try {
            File file = new File(path);
            if (file.isFile()) {
                //noinspection ResultOfMethodCallIgnored
                file.delete();
            }
        } catch (RuntimeException ignored) {
        }
    }

    private void reportError(String action, NativeApiException error) {
        lastError = error.getMessage() == null
                ? text("ws_err_action_failed", "Workstation action failed.")
                : error.getMessage();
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
                invalidateAttachmentState();
                attachmentToken = null;
                presentationKind = PresentationKind.APPS;
            } else {
                long previousGeneration = generation;
                attachmentEpoch++;
                attachmentToken = reply.ticket.token;
                generation = reply.ticket.generation;
                if (previousGeneration != 0L && reply.ticket.generation != previousGeneration) {
                    transfers = Collections.emptyList();
                    fileOffers = Collections.emptyList();
                    displays = Collections.emptyList();
                    displaysRevision = 0L;
                }
                currentIdentity = new AttachmentIdentity(stateInstanceId, attachmentEpoch,
                        reply.ticket.generation, filesPolicyRevision,
                        reply.ticket.role, reply.ticket.scope);
                presentationKind = NativeWorkstation.PRESENTATION_DESKTOP.equals(reply.ticket.scope)
                        ? PresentationKind.FULL_DESKTOP
                        : PresentationKind.APPS;
                browseEpoch++;
                fileOperationInFlight = false;
                fullDesktopTransitionInFlight = false;
                pendingPresentation = null;
                if ("ended".equals(phase) || "detached".equals(phase) || "unknown".equals(phase)) {
                    phase = "active";
                }
            }
            if ("disconnect".equals(action)) {
                phase = "detached";
                lastMessage = text("ws_msg_disconnected",
                        "Disconnected; work keeps running.");
            } else if ("handoff".equals(action)) {
                phase = "detached";
                lastMessage = text("ws_msg_handed_off", "Control handed off.");
            } else if ("end".equals(action)) {
                phase = "ended";
                lastMessage = text("ws_msg_ended", "Workstation ended.");
            } else if ("restart".equals(action)) {
                lastMessage = text("ws_msg_restarting", "Workstation restarting its apps.");
            } else if ("resume".equals(action)) {
                lastMessage = text("ws_msg_resumed", "Resumed the workstation.");
            } else if ("watch".equals(action)) {
                lastMessage = text("ws_msg_watching", "Watching the workstation.");
            } else {
                lastMessage = text("ws_msg_started", "Started the workstation.");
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
        capabilities = NativeWorkstation.Capabilities.fromJson(json);
        securityKeyCapability = capabilities.securityKey;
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

    private static List<Member> extractViewers(Json.Obj json) {
        List<Member> next = new ArrayList<>();
        Json.Arr raw = json == null ? null : json.optArray("viewers");
        for (int i = 0; raw != null && i < raw.length(); i++) {
            Json.Obj item = raw.getObject(i);
            Member member = parseMember(item, item.has("visit") ? item.getUnsignedLong("visit") : 0);
            if (member != null) next.add(member);
        }
        return next;
    }

    private void parseViewers(Json.Obj json) {
        if (json.has("revision")) revision = json.getUnsignedLong("revision");
        if (json.has("generation")) generation = json.getUnsignedLong("generation");
        viewers = Collections.unmodifiableList(extractViewers(json));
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
