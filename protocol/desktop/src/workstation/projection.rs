//! Pure projection from host-verified `/api/native/v1/workstation/*` wire
//! snapshots into `nightjar_desktop_ui::ui::work::WorkHostState`.
//!
//! Strict gating rule: `Host.native.work` is populated ONLY when the host
//! advertises `Feature::WorkstationControl` AND `GET /workstation/status`
//! succeeds. When absent, refused, or offline, `None` is returned so the Work
//! destination keeps its truthful placeholder.

use std::collections::{BTreeMap, BTreeSet};

use nightjar_core::http::native_api::{
    workspace::{Display as WorkspaceDisplay, Orientation as WorkspaceOrientation},
    workstation::{
        AppState, Apps, CallerStatus, Displays, Manage, MemberSummary,
        PeripheralClass as WirePeripheral, ProcessKind, RefusalReason, Status,
        Telemetry as WireTelemetry, Viewers, WorkDisplay, WorkOrientation, WorkPhase,
        WorkRole as WireRole, WorkstationCapabilities,
    },
};
use nightjar_desktop_media::workstation::WORK_RELEASE_INPUT_SHORTCUT;
use nightjar_desktop_ui::ui::work::{
    AppHandoffPolicy, AppLaunchState, ConnectionDiagnostic, DisplayOrientation, PeripheralClass,
    PresentationMode, ReadinessItem, WorkAppEntry, WorkDeviceSettings, WorkDisplayEntry,
    WorkGrants, WorkHostState, WorkMember, WorkPeripheralDevice, WorkProcessEntry,
    WorkProcessKind, WorkReadiness, WorkRole, WorkSessionPhase, WorkTelemetry, WorkTerminalState,
};

/// Optional supplementary host snapshots cached alongside `GET /workstation/status`.
#[derive(Clone, Debug, Default)]
pub struct WorkExtras {
    pub displays: Option<Displays>,
    pub apps: Option<Apps>,
    pub viewers: Option<Viewers>,
    pub manage: Option<Manage>,
    pub capabilities: WorkstationCapabilities,
    pub path_label: Option<String>,
    pub status_notice: Option<String>,
    pub local_role: Option<WorkRole>,
}

/// True only when the host has verified isolated child-session WebAuthn support
/// AND this controller holds an explicit live `security_key` peripheral grant.
#[allow(dead_code)]
pub fn security_key_channel_ready(status: &Status) -> bool {
    status.caller.has_security_key() && status.capabilities.security_key
}

/// Strict gate: projects `WorkHostState` ONLY when the host advertises
/// `Feature::WorkstationControl` AND `status` succeeded. Returns `None` otherwise
/// so `Host.native.work` preserves the truthful placeholder.
pub fn project_if_offered(
    offers_workstation_control: bool,
    status: Option<&Status>,
    previous: Option<&WorkHostState>,
    extras: &WorkExtras,
    local_device_name: &str,
) -> Option<WorkHostState> {
    if !offers_workstation_control {
        return None;
    }
    let status = status?;
    Some(project_work_host_state(
        previous,
        status,
        extras,
        local_device_name,
    ))
}

/// Projects a live [`Status`] (plus optional displays/apps/viewers/manage snapshots)
/// into [`WorkHostState`], preserving local non-authoritative preferences clamped to
/// the host's live grants.
pub fn project_work_host_state(
    previous: Option<&WorkHostState>,
    status: &Status,
    extras: &WorkExtras,
    local_device_name: &str,
) -> WorkHostState {
    let phase = map_phase(status.phase, status.generation, status.ready);
    let grants = map_grants(&status.caller, previous.map(|p| &p.grants));

    let controller = status.controller.as_ref().map(|member| {
        let is_self = extras.local_role == Some(WorkRole::Control)
            || (!local_device_name.is_empty() && member.device == local_device_name);
        WorkMember {
            visit_id: 0,
            device: member.device.clone(),
            role: map_role(member.role),
            is_self,
            since_label: format_since(member.since_unix_ms),
        }
    });

    let viewers = project_viewers(status, extras.viewers.as_ref(), local_device_name, extras.local_role);
    let displays = project_displays(extras.displays.as_ref(), previous);
    let apps = project_apps(extras.apps.as_ref(), previous);
    let (processes, peripherals, terminal) =
        project_manage(extras.manage.as_ref(), &grants, previous);

    let active_display_id = previous
        .and_then(|p| p.active_display_id)
        .filter(|id| displays.iter().any(|d| d.id == *id))
        .or_else(|| displays.iter().find(|d| d.primary).map(|d| d.id))
        .or_else(|| displays.first().map(|d| d.id));

    let presentation = previous
        .map(|p| match p.presentation {
            PresentationMode::SingleMonitor { display_id }
                if !displays.is_empty() && !displays.iter().any(|d| d.id == display_id) =>
            {
                PresentationMode::Desktop
            }
            mode => mode,
        })
        .unwrap_or(PresentationMode::Desktop);

    let device_settings = project_device_settings(&grants, previous.map(|p| &p.device_settings));
    let telemetry = status.telemetry.map(map_telemetry);
    let readiness = project_readiness(status, phase);
    let diagnostics = project_diagnostics(status, phase, extras.path_label.as_deref(), previous);

    let status_notice = extras.status_notice.clone().or_else(|| {
        previous
            .filter(|prev| prev.revision == status.revision && prev.generation == status.generation)
            .and_then(|prev| prev.status_notice.clone())
    });

    let recording_active = peripherals
        .iter()
        .any(|p| p.attached && p.class.is_recording_class());
    let sharing_active = !viewers.is_empty();

    WorkHostState {
        generation: status.generation,
        revision: status.revision,
        phase,
        readiness,
        grants,
        controller,
        viewers,
        presentation,
        active_display_id,
        recent_workspaces: previous
            .map(|p| p.recent_workspaces.clone())
            .unwrap_or_default(),
        apps,
        processes,
        terminal,
        displays,
        saved_layouts: previous.map(|p| p.saved_layouts.clone()).unwrap_or_default(),
        peripherals,
        device_settings,
        shared_folders: previous
            .map(|p| p.shared_folders.clone())
            .unwrap_or_default(),
        drive_mounts: previous.map(|p| p.drive_mounts.clone()).unwrap_or_default(),
        file_offers: previous.map(|p| p.file_offers.clone()).unwrap_or_default(),
        transfers: previous.map(|p| p.transfers.clone()).unwrap_or_default(),
        quality_mode: previous.map(|p| p.quality_mode).unwrap_or_default(),
        lossless_compat: previous
            .map(|p| p.lossless_compat.clone())
            .unwrap_or_default(),
        battery_saver: previous.is_some_and(|p| p.battery_saver),
        resource_profile: previous.map(|p| p.resource_profile).unwrap_or_default(),
        custom_caps: previous.map(|p| p.custom_caps).unwrap_or_default(),
        telemetry,
        diagnostics,
        status_notice,
        input_release_shortcut: WORK_RELEASE_INPUT_SHORTCUT.to_owned(),
        recording_active,
        sharing_active,
    }
}

/// Surfaces a structured `SessionReply::Refused` message truthfully in [`WorkHostState`]
/// without falling back to GameStream or ordinary Desktop.
pub fn apply_refusal(work: &mut WorkHostState, reason: RefusalReason, message: &str) {
    let text = if message.trim().is_empty() {
        default_refusal_message(reason).to_owned()
    } else {
        message.trim().to_owned()
    };
    work.status_notice = Some(text.clone());
    if reason == RefusalReason::NotActive && work.phase == WorkSessionPhase::Active {
        work.phase = WorkSessionPhase::Blocked;
    }
    work.diagnostics.healthy = false;
    work.diagnostics.summary = text;
}

/// Surfaces an HTTP or transport error truthfully in [`WorkHostState`] without falling back.
pub fn apply_error(work: &mut WorkHostState, error: &str) {
    let text = error.trim();
    if text.is_empty() {
        return;
    }
    work.status_notice = Some(text.to_owned());
    work.diagnostics.healthy = false;
    work.diagnostics.summary = text.to_owned();
}

pub fn default_refusal_message(reason: RefusalReason) -> &'static str {
    match reason {
        RefusalReason::NotActive => "No workstation is active on this PC.",
        RefusalReason::AlreadyAttached => "This device already holds that workstation attachment.",
        RefusalReason::StaleAttachment => {
            "Your workstation attachment expired. Refresh and reattach."
        }
        RefusalReason::NotPermitted => "This device's Work grant does not allow that action.",
        RefusalReason::WanNotGranted => {
            "Workstation access over the internet is not granted for this device."
        }
        RefusalReason::RevisionConflict => {
            "The workstation state changed before your request arrived. Refresh and try again."
        }
        RefusalReason::ConfirmRequired => "Explicit confirmation is required for this action.",
        RefusalReason::ApprovalRequired => {
            "Local approval on the PC is required before this device can attach."
        }
        RefusalReason::InvalidRequest => "The host rejected the workstation request.",
        RefusalReason::Unknown => "The host refused the workstation request.",
    }
}

pub fn map_phase(phase: WorkPhase, generation: u64, ready: bool) -> WorkSessionPhase {
    match phase {
        WorkPhase::Active => WorkSessionPhase::Active,
        WorkPhase::Detached => WorkSessionPhase::Detached,
        WorkPhase::Blocked | WorkPhase::Unknown => WorkSessionPhase::Blocked,
        WorkPhase::Ended => {
            if ready && generation == 0 {
                WorkSessionPhase::Idle
            } else {
                WorkSessionPhase::Ended
            }
        }
    }
}

pub fn map_role(role: WireRole) -> WorkRole {
    match role {
        WireRole::Control => WorkRole::Control,
        WireRole::Viewer => WorkRole::Viewer,
        WireRole::Unknown => WorkRole::None,
    }
}

pub fn map_peripheral_class(class: WirePeripheral) -> Option<PeripheralClass> {
    match class {
        WirePeripheral::Playback => Some(PeripheralClass::Playback),
        WirePeripheral::Microphone => Some(PeripheralClass::Microphone),
        WirePeripheral::Webcam => Some(PeripheralClass::Webcam),
        WirePeripheral::Printer => Some(PeripheralClass::Printer),
        WirePeripheral::Usb => Some(PeripheralClass::Usb),
        WirePeripheral::Tablet => Some(PeripheralClass::Tablet),
        WirePeripheral::SecurityKey => Some(PeripheralClass::SecurityKey),
        WirePeripheral::Unknown => None,
    }
}

pub fn map_orientation(orientation: WorkOrientation) -> DisplayOrientation {
    match orientation {
        WorkOrientation::Landscape | WorkOrientation::Unknown => DisplayOrientation::Landscape,
        WorkOrientation::Portrait => DisplayOrientation::Portrait,
        WorkOrientation::LandscapeFlipped => DisplayOrientation::LandscapeFlipped,
        WorkOrientation::PortraitFlipped => DisplayOrientation::PortraitFlipped,
    }
}

pub fn entry_to_workspace_display(entry: &WorkDisplayEntry) -> WorkspaceDisplay {
    WorkspaceDisplay {
        id: entry.id,
        x: entry.x,
        y: entry.y,
        width: entry.width,
        height: entry.height,
        scale_pct: entry.scale_pct,
        orientation: match entry.orientation {
            DisplayOrientation::Landscape => WorkspaceOrientation::Landscape,
            DisplayOrientation::Portrait => WorkspaceOrientation::Portrait,
            DisplayOrientation::LandscapeFlipped => WorkspaceOrientation::LandscapeFlipped,
            DisplayOrientation::PortraitFlipped => WorkspaceOrientation::PortraitFlipped,
        },
        primary: entry.primary,
    }
}

pub fn work_display_to_entry(display: &WorkDisplay, index: usize) -> WorkDisplayEntry {
    WorkDisplayEntry {
        id: display.id,
        label: format!("Display {}", index + 1),
        x: display.x,
        y: display.y,
        width: display.width,
        height: display.height,
        scale_pct: display.scale_pct,
        orientation: map_orientation(display.orientation),
        primary: display.primary,
        refresh_hz: 60,
    }
}

fn map_grants(caller: &CallerStatus, previous: Option<&WorkGrants>) -> WorkGrants {
    let mut peripherals = BTreeSet::new();
    if caller.control {
        for class in &caller.peripherals {
            if let Some(mapped) = map_peripheral_class(*class) {
                peripherals.insert(mapped);
            }
        }
    }
    let view = caller.role == WireRole::Viewer || caller.role == WireRole::Control || caller.control;
    WorkGrants {
        view,
        control: caller.control,
        wan: caller.wan,
        terminal: caller.control && caller.terminal,
        clipboard_read: caller.control && caller.clipboard_read,
        clipboard_write: caller.control && caller.clipboard_write,
        files_read: caller.control && caller.files_read,
        files_write: caller.control && caller.files_write,
        mounts: false,
        notifications: caller.control && caller.notifications,
        approval_required: caller.approval_required,
        local_auth_required: previous.is_some_and(|p| p.local_auth_required),
        peripherals,
    }
}

fn project_viewers(
    status: &Status,
    detailed: Option<&Viewers>,
    local_device_name: &str,
    local_role: Option<WorkRole>,
) -> Vec<WorkMember> {
    if let Some(viewers) = detailed
        && viewers.generation == status.generation
    {
        return viewers
            .viewers
            .iter()
            .map(|entry| WorkMember {
                visit_id: entry.visit,
                device: entry.device.clone(),
                role: map_role(entry.role),
                is_self: local_role == Some(WorkRole::Viewer)
                    && !local_device_name.is_empty()
                    && entry.device == local_device_name,
                since_label: format_since(entry.since_unix_ms),
            })
            .collect();
    }
    status
        .viewers
        .iter()
        .map(|member: &MemberSummary| WorkMember {
            visit_id: 0,
            device: member.device.clone(),
            role: map_role(member.role),
            is_self: local_role == Some(WorkRole::Viewer)
                && !local_device_name.is_empty()
                && member.device == local_device_name,
            since_label: format_since(member.since_unix_ms),
        })
        .collect()
}

fn project_displays(
    displays: Option<&Displays>,
    previous: Option<&WorkHostState>,
) -> Vec<WorkDisplayEntry> {
    if let Some(displays) = displays {
        let prev_by_id: BTreeMap<u64, &WorkDisplayEntry> = previous
            .map(|p| p.displays.iter().map(|d| (d.id, d)).collect())
            .unwrap_or_default();
        return displays
            .displays
            .iter()
            .enumerate()
            .map(|(idx, d)| {
                let mut entry = work_display_to_entry(d, idx);
                if let Some(old) = prev_by_id.get(&d.id) {
                    if !old.label.is_empty() {
                        entry.label = old.label.clone();
                    }
                    if old.refresh_hz > 0 {
                        entry.refresh_hz = old.refresh_hz;
                    }
                }
                entry
            })
            .collect();
    }
    previous.map(|p| p.displays.clone()).unwrap_or_default()
}

fn project_apps(apps: Option<&Apps>, previous: Option<&WorkHostState>) -> Vec<WorkAppEntry> {
    if let Some(apps) = apps {
        let prev_by_id: BTreeMap<u64, &WorkAppEntry> = previous
            .map(|p| p.apps.iter().map(|a| (a.app_id, a)).collect())
            .unwrap_or_default();
        return apps
            .apps
            .iter()
            .map(|app| {
                let old = prev_by_id.get(&app.app_id);
                WorkAppEntry {
                    app_id: app.app_id,
                    name: old
                        .map(|a| a.name.clone())
                        .unwrap_or_else(|| format!("App #{}", app.app_id)),
                    category: old
                        .map(|a| a.category.clone())
                        .unwrap_or_else(|| "Workstation".to_owned()),
                    pinned: old.is_some_and(|a| a.pinned),
                    state: match app.state {
                        AppState::Closed => AppLaunchState::Closed,
                        AppState::Preparing => AppLaunchState::Preparing,
                        AppState::Running => AppLaunchState::Running,
                        AppState::Uncertain | AppState::Unknown => AppLaunchState::Uncertain,
                    },
                    presentation: app.presentation,
                    handoff: old
                        .map(|a| a.handoff.clone())
                        .unwrap_or(AppHandoffPolicy::SeparateInstanceOnly),
                    can_create_shortcut: old.is_none_or(|a| a.can_create_shortcut),
                }
            })
            .collect();
    }
    previous.map(|p| p.apps.clone()).unwrap_or_default()
}

fn project_manage(
    manage: Option<&Manage>,
    grants: &WorkGrants,
    previous: Option<&WorkHostState>,
) -> (
    Vec<WorkProcessEntry>,
    Vec<WorkPeripheralDevice>,
    WorkTerminalState,
) {
    let Some(manage) = manage else {
        return (
            previous.map(|p| p.processes.clone()).unwrap_or_default(),
            previous.map(|p| p.peripherals.clone()).unwrap_or_default(),
            previous.map(|p| p.terminal.clone()).unwrap_or_default(),
        );
    };

    let processes = manage
        .processes
        .iter()
        .map(|proc| {
            let kind = match proc.kind {
                ProcessKind::App | ProcessKind::Unknown => WorkProcessKind::App,
                ProcessKind::Worker => WorkProcessKind::Worker,
            };
            WorkProcessEntry {
                pid: proc.pid,
                created_unix_ms: proc.created_unix_ms,
                label: match kind {
                    WorkProcessKind::App => format!("Work app (PID {})", proc.pid),
                    WorkProcessKind::Worker => format!("Workstation worker (PID {})", proc.pid),
                },
                kind,
                cpu_pct: 0.0,
                memory_mib: 0,
                can_terminate: grants.can_control() && kind == WorkProcessKind::App,
            }
        })
        .collect();

    let prev_periph: BTreeMap<u64, &WorkPeripheralDevice> = previous
        .map(|p| p.peripherals.iter().map(|d| (d.id, d)).collect())
        .unwrap_or_default();
    let peripherals = manage
        .peripherals
        .iter()
        .filter_map(|p| {
            let class = map_peripheral_class(p.class)?;
            let old = prev_periph.get(&p.id);
            Some(WorkPeripheralDevice {
                id: p.id,
                class,
                name: old
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| format!("{} #{}", class.label(), p.id)),
                attached: p.attached,
                active_recording: p.attached && class.is_recording_class(),
                remembered: old.is_some_and(|d| d.remembered),
            })
        })
        .collect();

    let terminal = match manage.terminal {
        Some(term) => WorkTerminalState {
            running: true,
            app_id: Some(term.app_id),
            note: Some(format!("Running (app #{})", term.app_id)),
        },
        None => WorkTerminalState::default(),
    };

    (processes, peripherals, terminal)
}

fn project_device_settings(
    grants: &WorkGrants,
    previous: Option<&WorkDeviceSettings>,
) -> WorkDeviceSettings {
    let prev = previous.cloned().unwrap_or_default();
    WorkDeviceSettings {
        clipboard_read_enabled: grants.can_clipboard_read() && prev.clipboard_read_enabled,
        clipboard_write_enabled: grants.can_clipboard_write() && prev.clipboard_write_enabled,
        notifications_enabled: grants.control && grants.notifications && prev.notifications_enabled,
        remember_identities_opt_in: prev.remember_identities_opt_in,
        privacy_verified: true,
    }
}

fn map_telemetry(t: WireTelemetry) -> WorkTelemetry {
    WorkTelemetry {
        scope_label: "Workstation only".to_owned(),
        cpu_pct: 0.0,
        gpu_pct: 0.0,
        vram_used_mib: 0,
        vram_total_mib: 0,
        ram_used_mib: 0,
        ram_total_mib: 0,
        bandwidth_kbps: t.bitrate_kbps,
        video_fps: t.video_rate_millihz as f32 / 1000.0,
        encode_ms: 0.0,
        sample_age_ms: t.sample_age_ms,
        contention_throttled: false,
    }
}

fn project_readiness(status: &Status, phase: WorkSessionPhase) -> WorkReadiness {
    let isolation_verified = status.ready && phase != WorkSessionPhase::Blocked;
    let summary = match phase {
        WorkSessionPhase::Active => "Workstation is active".to_owned(),
        WorkSessionPhase::Detached => "Workstation is running (detached)".to_owned(),
        WorkSessionPhase::Blocked => "Workstation blocked: isolation or grant unverified".to_owned(),
        WorkSessionPhase::Idle => "Workstation ready".to_owned(),
        WorkSessionPhase::Ended => {
            if status.ready {
                "Workstation ended · ready to start".to_owned()
            } else {
                "Workstation unavailable on this PC".to_owned()
            }
        }
        WorkSessionPhase::Checking => "Checking workstation readiness".to_owned(),
        WorkSessionPhase::Starting => "Starting workstation".to_owned(),
    };
    let mut checks = vec![
        ReadinessItem {
            label: "Session isolation".to_owned(),
            ready: isolation_verified,
            detail: Some(if isolation_verified {
                "Verified by host".to_owned()
            } else {
                "Verification required on PC".to_owned()
            }),
        },
        ReadinessItem {
            label: "Workstation displays".to_owned(),
            ready: status.ready,
            detail: Some(format!("{} virtual display(s)", status.displays)),
        },
    ];
    if status.capabilities.security_key || status.caller.has_security_key() {
        checks.push(ReadinessItem {
            label: "Security keys (WebAuthn)".to_owned(),
            ready: status.capabilities.security_key,
            detail: Some(if status.capabilities.security_key {
                "Isolated child channel ready".to_owned()
            } else {
                "Waiting for host isolation verification".to_owned()
            }),
        });
    }
    let next_step = if !status.ready || phase == WorkSessionPhase::Blocked {
        Some("Check Rubylight Console -> Workstations on the PC to verify isolation and grants.".to_owned())
    } else {
        None
    };

    WorkReadiness {
        ready: status.ready,
        summary,
        windows_edition: String::new(),
        session_provider: "Verified workstation".to_owned(),
        encoder: String::new(),
        isolation_verified,
        checks,
        next_step,
    }
}

fn project_diagnostics(
    status: &Status,
    phase: WorkSessionPhase,
    path_label: Option<&str>,
    previous: Option<&WorkHostState>,
) -> ConnectionDiagnostic {
    let healthy = status.ready && phase != WorkSessionPhase::Blocked;
    let path_label = path_label
        .map(ToOwned::to_owned)
        .or_else(|| previous.map(|p| p.diagnostics.path_label.clone()))
        .unwrap_or_else(|| "Paired TLS 1.3 (rubylight-work/1)".to_owned());
    let summary = if healthy {
        "Host workstation control reachable".to_owned()
    } else {
        "Workstation is blocked or not ready on the PC".to_owned()
    };
    let recovery_steps = if healthy {
        Vec::new()
    } else {
        vec![
            "Confirm the PC has a verified Work provider and active grant for this device."
                .to_owned(),
            "Refresh workstation status after resolving any isolation warning on the PC.".to_owned(),
        ]
    };
    ConnectionDiagnostic {
        path_label,
        healthy,
        summary,
        recovery_steps,
    }
}

fn format_since(since_unix_ms: u64) -> String {
    if since_unix_ms == 0 {
        String::new()
    } else {
        "Connected".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_status(phase: WorkPhase, ready: bool, control: bool) -> Status {
        Status {
            revision: 7,
            generation: 42,
            phase,
            ready,
            controller: Some(MemberSummary {
                role: WireRole::Control,
                device: "ThinkPad".into(),
                since_unix_ms: 1_700_000_000_000,
            }),
            viewers: vec![MemberSummary {
                role: WireRole::Viewer,
                device: "Retroid".into(),
                since_unix_ms: 1_700_000_005_000,
            }],
            caller: CallerStatus {
                role: if control {
                    WireRole::Control
                } else {
                    WireRole::Viewer
                },
                wan: false,
                control,
                terminal: false,
                clipboard_read: true,
                clipboard_write: false,
                files_read: true,
                files_write: false,
                notifications: true,
                approval_required: true,
                peripherals: vec![WirePeripheral::Playback, WirePeripheral::Microphone],
            },
            displays: 2,
            apps: 1,
            peripherals_attached: 1,
            telemetry: Some(WireTelemetry {
                video_rate_millihz: 60_000,
                bitrate_kbps: 24_000,
                sample_age_ms: 15,
            }),
            capabilities: WorkstationCapabilities::default(),
        }
    }

    #[test]
    fn strict_gate_returns_none_without_capability_or_status() {
        let status = sample_status(WorkPhase::Active, true, true);
        let extras = WorkExtras::default();
        assert!(project_if_offered(false, Some(&status), None, &extras, "ThinkPad").is_none());
        assert!(project_if_offered(true, None, None, &extras, "ThinkPad").is_none());
        let projected =
            project_if_offered(true, Some(&status), None, &extras, "ThinkPad").expect("projected");
        assert_eq!(projected.generation, 42);
        assert_eq!(projected.revision, 7);
        assert_eq!(projected.phase, WorkSessionPhase::Active);
        assert!(projected.self_is_controller());
        assert!(projected.grants.can_control());
        assert!(!projected.grants.can_open_terminal());
        assert!(projected.grants.has_peripheral(PeripheralClass::Playback));
        assert!(projected.grants.has_peripheral(PeripheralClass::Microphone));
        assert_eq!(projected.input_release_shortcut, WORK_RELEASE_INPUT_SHORTCUT);
    }

    #[test]
    fn viewer_role_never_gains_control_or_peripheral_grants() {
        let status = sample_status(WorkPhase::Active, true, false);
        let projected =
            project_work_host_state(None, &status, &WorkExtras::default(), "Retroid");
        assert!(!projected.grants.can_control());
        assert!(projected.grants.can_watch());
        assert!(projected.grants.peripherals.is_empty());
        assert!(!projected.grants.can_clipboard_read());
        assert!(!projected.grants.can_files_read());
    }

    #[test]
    fn blocked_and_refusal_preserve_truthful_status_without_fallback() {
        let status = sample_status(WorkPhase::Blocked, false, true);
        let mut projected =
            project_work_host_state(None, &status, &WorkExtras::default(), "ThinkPad");
        assert_eq!(projected.phase, WorkSessionPhase::Blocked);
        assert!(!projected.readiness.isolation_verified);

        apply_refusal(
            &mut projected,
            RefusalReason::ApprovalRequired,
            "Approve this device on the PC first.",
        );
        assert_eq!(
            projected.status_notice.as_deref(),
            Some("Approve this device on the PC first.")
        );
        assert!(!projected.diagnostics.healthy);
    }

    #[test]
    fn security_key_peripheral_class_and_capabilities_project_for_controller_only() {
        assert_eq!(
            map_peripheral_class(WirePeripheral::SecurityKey),
            Some(PeripheralClass::SecurityKey)
        );

        let mut status = sample_status(WorkPhase::Active, true, true);
        status.caller.peripherals.push(WirePeripheral::SecurityKey);
        status.capabilities.security_key = false;
        assert!(!security_key_channel_ready(&status));
        let unverified =
            project_work_host_state(None, &status, &WorkExtras::default(), "ThinkPad");
        assert!(unverified.grants.has_peripheral(PeripheralClass::SecurityKey));
        assert!(
            unverified
                .readiness
                .checks
                .iter()
                .any(|c| c.label == "Security keys (WebAuthn)" && !c.ready)
        );

        status.capabilities.security_key = true;
        assert!(security_key_channel_ready(&status));
        let verified = project_work_host_state(None, &status, &WorkExtras::default(), "ThinkPad");
        assert!(verified.grants.has_peripheral(PeripheralClass::SecurityKey));
        assert!(
            verified
                .readiness
                .checks
                .iter()
                .any(|c| c.label == "Security keys (WebAuthn)" && c.ready)
        );

        // Viewers never receive SecurityKey peripheral grants even if the host advertises capability.
        let mut viewer_status = sample_status(WorkPhase::Active, true, false);
        viewer_status
            .caller
            .peripherals
            .push(WirePeripheral::SecurityKey);
        viewer_status.capabilities.security_key = true;
        assert!(!security_key_channel_ready(&viewer_status));
        let viewer =
            project_work_host_state(None, &viewer_status, &WorkExtras::default(), "Retroid");
        assert!(!viewer.grants.has_peripheral(PeripheralClass::SecurityKey));
    }
}
