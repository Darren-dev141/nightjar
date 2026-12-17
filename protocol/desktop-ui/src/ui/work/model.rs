//! Pure UI projection models and typed user intents for Nightjar 8.0 Workstation Mode.
//!
//! `WorkHostState` carries the live, host-verified workstation state into `nightjar-desktop-ui`
//! without coupling the UI crate to networking or platform APIs. Every interactive control in the
//! Work destination, compact stream toolbar, and confirmation dialogs emits a typed [`WorkIntent`]
//! that `nightjar-desktop` can dispatch directly to the native workstation client and runtime.

use std::collections::BTreeSet;

use rubylight_native_api::workspace::Template;

/// Sub-navigation destinations inside the 8.0 Work page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorkTab {
    #[default]
    Overview,
    Applications,
    Displays,
    Devices,
    Files,
    Performance,
}

impl WorkTab {
    pub const ALL: [Self; 6] = [
        Self::Overview,
        Self::Applications,
        Self::Displays,
        Self::Devices,
        Self::Files,
        Self::Performance,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Overview => "work-tab-overview",
            Self::Applications => "work-tab-apps",
            Self::Displays => "work-tab-displays",
            Self::Devices => "work-tab-devices",
            Self::Files => "work-tab-files",
            Self::Performance => "work-tab-performance",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Applications => "Applications",
            Self::Displays => "Displays",
            Self::Devices => "Devices",
            Self::Files => "Files",
            Self::Performance => "Performance",
        }
    }
}

/// Lifetime phase of the host's workstation session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorkSessionPhase {
    /// Ready to start a fresh workstation session.
    #[default]
    Idle,
    /// Checking host readiness, provider health, and isolation boundaries.
    Checking,
    /// Starting the workstation provider and verifying the first frame.
    Starting,
    /// A verified workstation is running with an active attachment.
    Active,
    /// Work keeps running on the host with no controller attached; ready to resume.
    Detached,
    /// Isolation or authorization was lost; recovery is required before delivery resumes.
    Blocked,
    /// The workstation was signed out.
    Ended,
}

/// How a member participates in the workstation session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorkRole {
    #[default]
    None,
    Control,
    Viewer,
}

/// How the workstation is presented on this client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PresentationMode {
    #[default]
    Desktop,
    AppWindows,
    SingleMonitor {
        display_id: u64,
    },
}

/// Peripheral device classes that must be explicitly granted one class at a time on the PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PeripheralClass {
    Playback,
    Microphone,
    Webcam,
    Printer,
    Usb,
    Tablet,
    SecurityKey,
}

impl PeripheralClass {
    pub const ALL: [Self; 7] = [
        Self::Playback,
        Self::Microphone,
        Self::Webcam,
        Self::Printer,
        Self::Usb,
        Self::Tablet,
        Self::SecurityKey,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Playback => "playback",
            Self::Microphone => "microphone",
            Self::Webcam => "webcam",
            Self::Printer => "printer",
            Self::Usb => "usb",
            Self::Tablet => "tablet",
            Self::SecurityKey => "security_key",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Playback => "Audio playback",
            Self::Microphone => "Microphone",
            Self::Webcam => "Webcam",
            Self::Printer => "Printer forwarding",
            Self::Usb => "Approved USB devices",
            Self::Tablet => "Drawing tablet",
            Self::SecurityKey => "Security keys",
        }
    }

    pub const fn is_recording_class(self) -> bool {
        matches!(self, Self::Microphone | Self::Webcam)
    }
}

/// Live host grants for this device. Defaults to deny-all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkGrants {
    pub view: bool,
    pub control: bool,
    pub wan: bool,
    /// Separate grant for the workstation-scoped integrated terminal.
    pub terminal: bool,
    pub clipboard_read: bool,
    pub clipboard_write: bool,
    pub files_read: bool,
    pub files_write: bool,
    pub mounts: bool,
    pub notifications: bool,
    /// Host requires the PC owner to approve the next attachment locally.
    pub approval_required: bool,
    /// Client requires a local biometric or PIN check before attaching.
    pub local_auth_required: bool,
    /// Explicitly granted peripheral classes.
    pub peripherals: BTreeSet<PeripheralClass>,
}

impl WorkGrants {
    pub fn can_control(&self) -> bool {
        self.control
    }

    pub fn can_watch(&self) -> bool {
        self.view || self.control
    }

    pub fn can_open_terminal(&self) -> bool {
        self.control && self.terminal
    }

    pub fn has_peripheral(&self, class: PeripheralClass) -> bool {
        self.control && self.peripherals.contains(&class)
    }

    pub fn can_clipboard_read(&self) -> bool {
        self.control && self.clipboard_read
    }

    pub fn can_clipboard_write(&self) -> bool {
        self.control && self.clipboard_write
    }

    pub fn can_files_read(&self) -> bool {
        self.control && self.files_read
    }

    pub fn can_files_write(&self) -> bool {
        self.control && self.files_write
    }

    pub fn can_mount(&self) -> bool {
        self.control && self.mounts
    }
}

/// One attached controller or viewer summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkMember {
    /// Opaque host visit id used for targeted viewer removal.
    pub visit_id: u64,
    pub device: String,
    pub role: WorkRole,
    pub is_self: bool,
    pub since_label: String,
}

/// One line in the host readiness summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadinessItem {
    pub label: String,
    pub ready: bool,
    pub detail: Option<String>,
}

/// PC readiness summary projected from host Work checks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkReadiness {
    pub ready: bool,
    pub summary: String,
    pub windows_edition: String,
    pub session_provider: String,
    pub encoder: String,
    pub isolation_verified: bool,
    pub checks: Vec<ReadinessItem>,
    pub next_step: Option<String>,
}

/// Compact summary of a recently used workspace shown on Overview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentWorkspaceSummary {
    pub key: String,
    pub name: String,
    pub template: Template,
    pub apps: u32,
    pub displays: u32,
}

/// Lifecycle state of an approved workstation application.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppLaunchState {
    #[default]
    Closed,
    Preparing,
    Running,
    Uncertain,
}

/// How an application handles launching when it may already be running on the PC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AppHandoffPolicy {
    /// Opens a separate instance inside the workstation by default.
    #[default]
    SeparateInstanceOnly,
    /// Offers explicit document/session transfer with confirmation before affecting the PC original.
    DocumentHandoff {
        open_on_pc: bool,
        document_hint: Option<String>,
        affects_original: String,
    },
    /// Single-instance app whose activation would disturb the physical PC; refused before launch.
    RefusedSingleInstance { reason: String },
}

/// One approved application entry in the Applications sub-view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkAppEntry {
    pub app_id: u64,
    pub name: String,
    pub category: String,
    pub pinned: bool,
    pub state: AppLaunchState,
    pub presentation: Option<u64>,
    pub handoff: AppHandoffPolicy,
    pub can_create_shortcut: bool,
}

/// Kind of process in the workstation-scoped Task Manager.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorkProcessKind {
    #[default]
    App,
    Worker,
}

/// One workstation-scoped process entry verified by PID and creation time.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkProcessEntry {
    pub pid: u32,
    pub created_unix_ms: u64,
    pub label: String,
    pub kind: WorkProcessKind,
    pub cpu_pct: f32,
    pub memory_mib: u32,
    pub can_terminate: bool,
}

/// State of the workstation-scoped integrated terminal (strictly gated by `grants.terminal`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkTerminalState {
    pub running: bool,
    pub app_id: Option<u64>,
    pub note: Option<String>,
}

/// Orientation of a virtual workstation monitor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DisplayOrientation {
    #[default]
    Landscape,
    Portrait,
    LandscapeFlipped,
    PortraitFlipped,
}

impl DisplayOrientation {
    pub const ALL: [Self; 4] = [
        Self::Landscape,
        Self::Portrait,
        Self::LandscapeFlipped,
        Self::PortraitFlipped,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Landscape => "Landscape",
            Self::Portrait => "Portrait",
            Self::LandscapeFlipped => "Landscape (flipped)",
            Self::PortraitFlipped => "Portrait (flipped)",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Landscape => Self::Portrait,
            Self::Portrait => Self::LandscapeFlipped,
            Self::LandscapeFlipped => Self::PortraitFlipped,
            Self::PortraitFlipped => Self::Landscape,
        }
    }
}

/// One virtual display in the workstation layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkDisplayEntry {
    pub id: u64,
    pub label: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_pct: u16,
    pub orientation: DisplayOrientation,
    pub primary: bool,
    pub refresh_hz: u32,
}

/// One saved display layout preset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedDisplayLayout {
    pub id: String,
    pub name: String,
    pub display_count: usize,
    pub active: bool,
}

/// One peripheral device available for workstation-only forwarding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkPeripheralDevice {
    pub id: u64,
    pub class: PeripheralClass,
    pub name: String,
    pub attached: bool,
    pub active_recording: bool,
    pub remembered: bool,
}

/// Live toggles and privacy verification status on the Devices sub-view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkDeviceSettings {
    pub clipboard_read_enabled: bool,
    pub clipboard_write_enabled: bool,
    pub notifications_enabled: bool,
    pub remember_identities_opt_in: bool,
    pub privacy_verified: bool,
}

/// One shared folder exposed to this device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkSharedFolder {
    pub id: String,
    pub name: String,
    pub read_only: bool,
    pub mounted: bool,
}

/// One selected drive mount exposed to the workstation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkDriveMount {
    pub id: String,
    pub label: String,
    pub mounted: bool,
    pub read_only: bool,
}

/// One pending file clipboard offer requiring explicit acceptance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkFileOffer {
    pub offer_id: u64,
    pub name: String,
    pub size_bytes: u64,
    pub source_label: String,
    pub accepted: bool,
}

/// Direction of a resumable file transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransferDirection {
    Upload,
    Download,
}

/// Verification and progress state of a workstation file transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransferStatus {
    AwaitingConsent,
    InProgress,
    PausedResumable,
    VerifyingIntegrity,
    CompletedVerified,
    FailedIntegrity,
    Cancelled,
}

/// One active, resumable, or completed workstation file transfer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkFileTransfer {
    pub transfer_id: u64,
    pub name: String,
    pub direction: TransferDirection,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub status: TransferStatus,
    pub integrity_verified: bool,
    pub requires_fresh_consent: bool,
    pub detail: Option<String>,
}

/// Adaptive workstation image quality profile (§5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorkQualityMode {
    #[default]
    TextFullChroma,
    Drawing3dLowLatency,
    VideoCadence,
    CreativeColor,
    LosslessDesktop,
}

impl WorkQualityMode {
    pub const ALL: [Self; 5] = [
        Self::TextFullChroma,
        Self::Drawing3dLowLatency,
        Self::VideoCadence,
        Self::CreativeColor,
        Self::LosslessDesktop,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::TextFullChroma => "work-quality-text",
            Self::Drawing3dLowLatency => "work-quality-drawing",
            Self::VideoCadence => "work-quality-video",
            Self::CreativeColor => "work-quality-creative",
            Self::LosslessDesktop => "work-quality-lossless",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::TextFullChroma => "Text & fine lines (4:4:4)",
            Self::Drawing3dLowLatency => "Drawing & 3D (low latency)",
            Self::VideoCadence => "Video cadence",
            Self::CreativeColor => "Creative color",
            Self::LosslessDesktop => "Lossless desktop",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::TextFullChroma => {
                "Native resolution, full chroma and idle frame suppression for crisp text."
            }
            Self::Drawing3dLowLatency => {
                "Prioritizes input delay and refresh responsiveness for pen and 3D work."
            }
            Self::VideoCadence => "Smooth frame pacing for timeline playback and calls.",
            Self::CreativeColor => {
                "Verified transfer function, primaries, range and bit depth for color work."
            }
            Self::LosslessDesktop => {
                "Exact decoded sample equality for colored text and fine edges."
            }
        }
    }
}

/// Compatibility report shown before selecting Lossless desktop mode.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LosslessCompatibility {
    #[default]
    Compatible,
    Incompatible {
        reason: String,
    },
}

impl LosslessCompatibility {
    pub fn is_compatible(&self) -> bool {
        matches!(self, Self::Compatible)
    }
}

/// Host resource allocation profile (§5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorkResourceProfile {
    #[default]
    Balanced,
    ProtectLocalGaming,
    WorkstationPriority,
    Custom,
}

impl WorkResourceProfile {
    pub const ALL: [Self; 4] = [
        Self::Balanced,
        Self::ProtectLocalGaming,
        Self::WorkstationPriority,
        Self::Custom,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Balanced => "work-resource-balanced",
            Self::ProtectLocalGaming => "work-resource-gaming",
            Self::WorkstationPriority => "work-resource-priority",
            Self::Custom => "work-resource-custom",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Balanced => "Balanced",
            Self::ProtectLocalGaming => "Protect local gaming",
            Self::WorkstationPriority => "Workstation priority",
            Self::Custom => "Custom",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Balanced => {
                "Automatically protects local gaming under GPU or encoder contention."
            }
            Self::ProtectLocalGaming => {
                "Strictly caps workstation capture cost so the console game stays in front."
            }
            Self::WorkstationPriority => {
                "Prioritizes workstation responsiveness and frame delivery."
            }
            Self::Custom => "Apply explicit caps enforced by the workstation provider.",
        }
    }
}

/// Custom provider-enforced resource limits for [`WorkResourceProfile::Custom`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustomResourceCaps {
    pub cpu_cap_pct: u8,
    pub bandwidth_mbps: u16,
    pub max_fps: u16,
    /// Only offered and applied when `can_enforce_gpu_cap` is true.
    pub gpu_cap_pct: Option<u8>,
    pub can_enforce_gpu_cap: bool,
}

impl Default for CustomResourceCaps {
    fn default() -> Self {
        Self {
            cpu_cap_pct: 60,
            bandwidth_mbps: 45,
            max_fps: 60,
            gpu_cap_pct: None,
            can_enforce_gpu_cap: false,
        }
    }
}

/// Live workstation-scoped telemetry (never reports system-wide unrelated processes).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkTelemetry {
    pub scope_label: String,
    pub cpu_pct: f32,
    pub gpu_pct: f32,
    pub vram_used_mib: u32,
    pub vram_total_mib: u32,
    pub ram_used_mib: u32,
    pub ram_total_mib: u32,
    pub bandwidth_kbps: u32,
    pub video_fps: f32,
    pub encode_ms: f32,
    pub sample_age_ms: u64,
    pub contention_throttled: bool,
}

/// Connection diagnostics and actionable safe recovery steps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConnectionDiagnostic {
    pub path_label: String,
    pub healthy: bool,
    pub summary: String,
    pub recovery_steps: Vec<String>,
}

/// Full live Work host projection stored in `Host.native.work`.
///
/// When `Host.native.work` is `None`, the Work destination keeps the truthful
/// placeholder and never claims a host without verified Work control can start a session.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkHostState {
    pub generation: u64,
    pub revision: u64,
    pub phase: WorkSessionPhase,
    pub readiness: WorkReadiness,
    pub grants: WorkGrants,
    pub controller: Option<WorkMember>,
    pub viewers: Vec<WorkMember>,
    pub presentation: PresentationMode,
    pub active_display_id: Option<u64>,
    pub recent_workspaces: Vec<RecentWorkspaceSummary>,
    pub apps: Vec<WorkAppEntry>,
    pub processes: Vec<WorkProcessEntry>,
    pub terminal: WorkTerminalState,
    pub displays: Vec<WorkDisplayEntry>,
    pub saved_layouts: Vec<SavedDisplayLayout>,
    pub peripherals: Vec<WorkPeripheralDevice>,
    pub device_settings: WorkDeviceSettings,
    pub shared_folders: Vec<WorkSharedFolder>,
    pub drive_mounts: Vec<WorkDriveMount>,
    pub file_offers: Vec<WorkFileOffer>,
    pub transfers: Vec<WorkFileTransfer>,
    pub quality_mode: WorkQualityMode,
    pub lossless_compat: LosslessCompatibility,
    pub battery_saver: bool,
    pub resource_profile: WorkResourceProfile,
    pub custom_caps: CustomResourceCaps,
    pub telemetry: Option<WorkTelemetry>,
    pub diagnostics: ConnectionDiagnostic,
    pub status_notice: Option<String>,
    pub input_release_shortcut: String,
    pub recording_active: bool,
    pub sharing_active: bool,
}

impl Default for WorkHostState {
    fn default() -> Self {
        Self {
            generation: 0,
            revision: 0,
            phase: WorkSessionPhase::Idle,
            readiness: WorkReadiness::default(),
            grants: WorkGrants::default(),
            controller: None,
            viewers: Vec::new(),
            presentation: PresentationMode::Desktop,
            active_display_id: None,
            recent_workspaces: Vec::new(),
            apps: Vec::new(),
            processes: Vec::new(),
            terminal: WorkTerminalState::default(),
            displays: Vec::new(),
            saved_layouts: Vec::new(),
            peripherals: Vec::new(),
            device_settings: WorkDeviceSettings::default(),
            shared_folders: Vec::new(),
            drive_mounts: Vec::new(),
            file_offers: Vec::new(),
            transfers: Vec::new(),
            quality_mode: WorkQualityMode::TextFullChroma,
            lossless_compat: LosslessCompatibility::Compatible,
            battery_saver: false,
            resource_profile: WorkResourceProfile::Balanced,
            custom_caps: CustomResourceCaps::default(),
            telemetry: None,
            diagnostics: ConnectionDiagnostic::default(),
            status_notice: None,
            input_release_shortcut: "Ctrl+Alt+Shift+G".to_owned(),
            recording_active: false,
            sharing_active: false,
        }
    }
}

impl WorkHostState {
    /// Whether this device currently holds controller ownership.
    pub fn self_is_controller(&self) -> bool {
        self.controller
            .as_ref()
            .is_some_and(|member| member.is_self)
    }

    /// Whether another paired device currently holds controller ownership.
    pub fn another_device_controls(&self) -> bool {
        self.controller
            .as_ref()
            .is_some_and(|member| !member.is_self)
    }

    /// Whether this device currently participates as a viewer.
    pub fn self_is_viewer(&self) -> bool {
        self.viewers.iter().any(|viewer| viewer.is_self)
    }

    /// Names of currently running apps affected by a workstation restart or sign-out.
    pub fn running_app_names(&self) -> Vec<String> {
        self.apps
            .iter()
            .filter(|app| {
                matches!(
                    app.state,
                    AppLaunchState::Running | AppLaunchState::Preparing
                )
            })
            .map(|app| app.name.clone())
            .collect()
    }

    /// Whether any recording peripheral (microphone or webcam) is currently active.
    pub fn any_recording_active(&self) -> bool {
        self.recording_active
            || self
                .peripherals
                .iter()
                .any(|dev| dev.attached && (dev.active_recording || dev.class.is_recording_class()))
    }
}

/// Typed user action emitted by every Work sub-view, toolbar control, and confirmation dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkIntent {
    // Session lifecycle
    Start,
    Resume,
    Watch,
    Handoff,
    Disconnect,
    RestartConfirmed {
        expected_generation: u64,
        expected_revision: u64,
    },
    EndConfirmed {
        expected_generation: u64,
        expected_revision: u64,
    },
    RefreshStatus,

    // Viewers & presentation
    InviteViewer {
        device: String,
    },
    RemoveViewer {
        visit_id: u64,
    },
    SwitchPresentation(PresentationMode),
    ReleaseInput,

    // Workspaces
    RestoreWorkspace {
        key: String,
    },

    // Applications, handoff, task manager & terminal
    LaunchApp {
        app_id: u64,
    },
    TogglePinApp {
        app_id: u64,
        pinned: bool,
    },
    CreateAppShortcut {
        app_id: u64,
    },
    TransferApp {
        app_id: u64,
        close_original_after_verify: bool,
    },
    CloseAppWindow {
        app_id: u64,
    },
    TerminateProcess {
        pid: u32,
        created_unix_ms: u64,
    },
    OpenTerminal,

    // Displays
    MatchClientMonitors,
    ApplyDisplays {
        expected_revision: u64,
        displays: Vec<WorkDisplayEntry>,
    },
    ApplySavedLayout {
        layout_id: String,
    },
    SelectActiveDisplay {
        display_id: u64,
    },

    // Devices & peripherals (grant-gated before emission)
    TogglePeripheral {
        peripheral_id: u64,
        class: PeripheralClass,
        attach: bool,
    },
    SetPeripheralRemembered {
        peripheral_id: u64,
        remembered: bool,
    },
    SetClipboardRead(bool),
    SetClipboardWrite(bool),
    SetNotifications(bool),
    SetRememberIdentitiesOptIn(bool),

    // Files & transfers
    BrowseSharedFolder {
        folder_id: String,
    },
    ToggleDriveMount {
        mount_id: String,
        mount: bool,
    },
    AcceptFileOffer {
        offer_id: u64,
    },
    DeclineFileOffer {
        offer_id: u64,
    },
    ResumeTransfer {
        transfer_id: u64,
    },
    CancelTransfer {
        transfer_id: u64,
    },

    // Performance & diagnostics
    SetQualityMode(WorkQualityMode),
    SetBatterySaver(bool),
    SetResourceProfile(WorkResourceProfile),
    ApplyCustomResourceCaps(CustomResourceCaps),
    RunConnectionDiagnostics,
}

/// A [`WorkIntent`] tagged with the PC it targets, returned by `Launcher::take_work_intents`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostWorkIntent {
    pub host: u64,
    pub intent: WorkIntent,
}
