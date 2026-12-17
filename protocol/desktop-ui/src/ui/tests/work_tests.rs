//! Comprehensive unit tests for the Nightjar 8.0 Work destination, sub-views, grant gating,
//! compact auto-hiding toolbar, and confirmed lifecycle dialogs.

use std::collections::BTreeSet;

use super::*;
use crate::ui::work::{
    apps::{APP_SEARCH_ID, OPEN_TERMINAL_ID},
    devices::{CLIPBOARD_READ_ID, CLIPBOARD_WRITE_ID, NOTIFICATIONS_ID, REMEMBER_IDENTITIES_ID},
    dialogs::{
        WORK_DIALOG_CANCEL_ID, WORK_DIALOG_CONFIRM_END_ID, WORK_DIALOG_CONFIRM_RESTART_ID,
        WORK_DIALOG_CONFIRM_TRANSFER_ID, WORK_DIALOG_SEPARATE_INSTANCE_ID, WorkDialog,
    },
    displays::{APPLY_DISPLAYS_ID, MATCH_CLIENT_ID},
    model::*,
    overview::{
        ACTION_DISCONNECT_ID, ACTION_END_ID, ACTION_HANDOFF_ID, ACTION_REFRESH_ID,
        ACTION_RESTART_ID, ACTION_RESUME_ID, ACTION_START_ID, ACTION_WATCH_ID,
    },
    performance::{APPLY_CAPS_ID, BATTERY_SAVER_ID, RUN_DIAGNOSTICS_ID},
    toolbar::{
        TOOLBAR_DISCONNECT_ID, TOOLBAR_END_ID, TOOLBAR_HANDOFF_ID, TOOLBAR_MODE_APPS_ID,
        TOOLBAR_PIN_ID, TOOLBAR_RELEASE_INPUT_ID, TOOLBAR_RESTART_ID, TOOLBAR_REVEAL_ID,
        TOOLBAR_VIEWERS_ID, WorkToolbar, WorkToolbarState,
    },
};
use rubylight_native_api::workspace::Template;

fn offer_work(pc: &mut Host, view: bool) {
    let native: nightjar_policy::http::NativeCapabilities = serde_json::from_str(&format!(
        r#"{{"api_version":1,"host":{{"name":"PC","version":"8","unique_id":"pc"}},"features":["workstation.workspaces.v1"],"permissions":{{"list":true,"view":{view},"launch":true,"host_control":true}}}}"#
    ))
    .unwrap();
    let mut info = pc.info.take().unwrap_or_else(|| answer(true, 0));
    info.capabilities = nightjar_policy::http::HostCapabilities::from_server_info_xml(
        include_str!("../../../../../app/src/test/resources/protocol/rubylight-30-serverinfo.xml"),
    )
    .unwrap()
    .with_native(&native);
    pc.reach = Reach::Online;
    pc.info = Some(info);
    pc.native.work_offered = native.offers_workstation_workspaces();
    pc.native.capabilities = Some(native);
}

fn sample_work_state() -> WorkHostState {
    let mut peripherals_granted = BTreeSet::new();
    peripherals_granted.insert(PeripheralClass::Playback);
    peripherals_granted.insert(PeripheralClass::Microphone);

    WorkHostState {
        generation: 42,
        revision: 7,
        phase: WorkSessionPhase::Active,
        readiness: WorkReadiness {
            ready: true,
            summary: "Workstation ready".into(),
            windows_edition: "Windows 11 Pro".into(),
            session_provider: "Native child session".into(),
            encoder: "AMD AMF".into(),
            isolation_verified: true,
            checks: vec![
                ReadinessItem {
                    label: "Session boundary".into(),
                    ready: true,
                    detail: Some("Verified".into()),
                },
                ReadinessItem {
                    label: "Audio isolation".into(),
                    ready: true,
                    detail: None,
                },
            ],
            next_step: None,
        },
        grants: WorkGrants {
            view: true,
            control: true,
            wan: false,
            terminal: false,
            clipboard_read: true,
            clipboard_write: false,
            files_read: true,
            files_write: false,
            mounts: false,
            notifications: true,
            approval_required: true,
            local_auth_required: true,
            peripherals: peripherals_granted,
        },
        controller: Some(WorkMember {
            visit_id: 1,
            device: "ThinkPad".into(),
            role: WorkRole::Control,
            is_self: true,
            since_label: "4m ago".into(),
        }),
        viewers: vec![WorkMember {
            visit_id: 9,
            device: "Galaxy Tab".into(),
            role: WorkRole::Viewer,
            is_self: false,
            since_label: "1m ago".into(),
        }],
        presentation: PresentationMode::Desktop,
        active_display_id: Some(1),
        recent_workspaces: vec![RecentWorkspaceSummary {
            key: "ws-dev".into(),
            name: "Rust Backend".into(),
            template: Template::Development,
            apps: 3,
            displays: 2,
        }],
        apps: vec![
            WorkAppEntry {
                app_id: 101,
                name: "Code Studio".into(),
                category: "Development".into(),
                pinned: true,
                state: AppLaunchState::Running,
                presentation: Some(1),
                handoff: AppHandoffPolicy::DocumentHandoff {
                    open_on_pc: true,
                    document_hint: Some("workspace.sln".into()),
                    affects_original: "Original window on PC stays open until verified.".into(),
                },
                can_create_shortcut: true,
            },
            WorkAppEntry {
                app_id: 102,
                name: "Notes".into(),
                category: "Office".into(),
                pinned: false,
                state: AppLaunchState::Closed,
                presentation: None,
                handoff: AppHandoffPolicy::SeparateInstanceOnly,
                can_create_shortcut: true,
            },
            WorkAppEntry {
                app_id: 103,
                name: "SingleLock App".into(),
                category: "Utilities".into(),
                pinned: false,
                state: AppLaunchState::Closed,
                presentation: None,
                handoff: AppHandoffPolicy::RefusedSingleInstance {
                    reason: "Activating this single-instance app would focus the physical PC."
                        .into(),
                },
                can_create_shortcut: true,
            },
        ],
        processes: vec![
            WorkProcessEntry {
                pid: 4120,
                created_unix_ms: 1_700_000_001_000,
                label: "Code Studio".into(),
                kind: WorkProcessKind::App,
                cpu_pct: 12.5,
                memory_mib: 640,
                can_terminate: true,
            },
            WorkProcessEntry {
                pid: 4100,
                created_unix_ms: 1_700_000_000_500,
                label: "Workstation worker".into(),
                kind: WorkProcessKind::Worker,
                cpu_pct: 1.2,
                memory_mib: 48,
                can_terminate: false,
            },
        ],
        terminal: WorkTerminalState {
            running: false,
            app_id: None,
            note: Some("Runs under your standard user token.".into()),
        },
        displays: vec![
            WorkDisplayEntry {
                id: 1,
                label: "Work 1".into(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                scale_pct: 100,
                orientation: DisplayOrientation::Landscape,
                primary: true,
                refresh_hz: 60,
            },
            WorkDisplayEntry {
                id: 2,
                label: "Work 2".into(),
                x: 2560,
                y: 0,
                width: 1920,
                height: 1080,
                scale_pct: 125,
                orientation: DisplayOrientation::Portrait,
                primary: false,
                refresh_hz: 60,
            },
        ],
        saved_layouts: vec![SavedDisplayLayout {
            id: "dual-desk".into(),
            name: "Dual desk".into(),
            display_count: 2,
            active: true,
        }],
        peripherals: vec![
            WorkPeripheralDevice {
                id: 11,
                class: PeripheralClass::Playback,
                name: "Virtual Work Speakers".into(),
                attached: true,
                active_recording: false,
                remembered: false,
            },
            WorkPeripheralDevice {
                id: 12,
                class: PeripheralClass::Microphone,
                name: "USB Desk Mic".into(),
                attached: true,
                active_recording: true,
                remembered: false,
            },
            WorkPeripheralDevice {
                id: 13,
                class: PeripheralClass::Usb,
                name: "Hardware Security Key".into(),
                attached: false,
                active_recording: false,
                remembered: false,
            },
        ],
        device_settings: WorkDeviceSettings {
            clipboard_read_enabled: true,
            clipboard_write_enabled: false,
            notifications_enabled: false,
            remember_identities_opt_in: true,
            privacy_verified: true,
        },
        shared_folders: vec![WorkSharedFolder {
            id: "proj".into(),
            name: "Projects".into(),
            read_only: false,
            mounted: true,
        }],
        drive_mounts: vec![WorkDriveMount {
            id: "drive-d".into(),
            label: "Local Work Drive".into(),
            mounted: false,
            read_only: false,
        }],
        file_offers: vec![WorkFileOffer {
            offer_id: 55,
            name: "report.pdf".into(),
            size_bytes: 2 * 1024 * 1024,
            source_label: "Workstation clipboard".into(),
            accepted: false,
        }],
        transfers: vec![
            WorkFileTransfer {
                transfer_id: 77,
                name: "archive.tar.zst".into(),
                direction: TransferDirection::Download,
                bytes_done: 512 * 1024,
                bytes_total: 2 * 1024 * 1024,
                status: TransferStatus::PausedResumable,
                integrity_verified: false,
                requires_fresh_consent: true,
                detail: Some("Reattach detected; confirm resume to verify offset.".into()),
            },
            WorkFileTransfer {
                transfer_id: 78,
                name: "upload.bin".into(),
                direction: TransferDirection::Upload,
                bytes_done: 0,
                bytes_total: 1024 * 1024,
                status: TransferStatus::AwaitingConsent,
                integrity_verified: false,
                requires_fresh_consent: true,
                detail: None,
            },
        ],
        quality_mode: WorkQualityMode::TextFullChroma,
        lossless_compat: LosslessCompatibility::Incompatible {
            reason: "Current decoder does not support exact 4:4:4 lossless output.".into(),
        },
        battery_saver: false,
        resource_profile: WorkResourceProfile::Balanced,
        custom_caps: CustomResourceCaps {
            cpu_cap_pct: 60,
            bandwidth_mbps: 45,
            max_fps: 60,
            gpu_cap_pct: Some(50),
            can_enforce_gpu_cap: false,
        },
        telemetry: Some(WorkTelemetry {
            scope_label: "Workstation session only".into(),
            cpu_pct: 18.4,
            gpu_pct: 11.2,
            vram_used_mib: 1024,
            vram_total_mib: 20480,
            ram_used_mib: 4096,
            ram_total_mib: 32768,
            bandwidth_kbps: 24_500,
            video_fps: 60.0,
            encode_ms: 2.3,
            sample_age_ms: 40,
            contention_throttled: false,
        }),
        diagnostics: ConnectionDiagnostic {
            path_label: "Direct LAN".into(),
            healthy: true,
            summary: "Direct encrypted LAN path verified.".into(),
            recovery_steps: vec![
                "Re-check local device access if permissions changed.".into(),
                "Reconnect without ending the workstation to keep apps running.".into(),
            ],
        },
        status_notice: None,
        input_release_shortcut: "Ctrl+Alt+Shift+G".into(),
        recording_active: true,
        sharing_active: true,
    }
}

fn work_frames(work: Option<WorkHostState>) -> Frames {
    let mut f = home_with_games(1);
    f.size = vec2(1280.0, 2200.0);
    let pc = &mut f.hosts.list[0];
    offer_work(pc, true);
    pc.record.last_home_work = true;
    pc.native.work = work;
    f.settle();
    f
}

fn click_id(f: &mut Frames, id: Id) -> Vec<HostWorkIntent> {
    let _ = f.l.take_work_intents();
    let rect = f
        .ctx
        .read_response(id)
        .unwrap_or_else(|| panic!("widget {id:?} not laid out; drawn: {:?}", f.drawn))
        .rect;
    f.click_at(rect.center(), egui::PointerButton::Primary);
    f.l.take_work_intents()
}

fn focused_id(f: &Frames) -> Option<Id> {
    f.ctx.memory(|m| m.focused())
}

#[test]
fn work_destination_preserves_truthful_placeholder_when_host_work_control_is_none() {
    let mut f = work_frames(None);
    assert!(shows(&f, "No active Work session"));
    assert!(shows(&f, "Check again"));
    assert!(shows(&f, "Games"));
    assert!(shows(&f, "Go to PCs"));
    assert!(!shows(&f, "Applications"));
    assert!(!shows(&f, "Performance"));
    assert!(f.l.take_work_intents().is_empty());
}

#[test]
fn work_overview_renders_readiness_never_autostarts_and_emits_lifecycle_intents() {
    let mut work = sample_work_state();
    work.phase = WorkSessionPhase::Idle;
    work.controller = None;
    let mut f = work_frames(Some(work));
    let host = f.hosts.list[0].id;

    // Restoring the Work tab must NEVER auto-start a stream.
    assert!(f.l.take_work_intents().is_empty());
    assert!(shows(&f, "Workstation ready"));
    assert!(shows(&f, "Windows 11 Pro · Native child session · AMD AMF"));
    assert!(shows(
        &f,
        "Local biometric or PIN verification on this device is required before attaching."
    ));
    assert!(shows(
        &f,
        "Local approval on the PC is required before starting, resuming, or taking control."
    ));

    // Start emits WorkIntent::Start only on explicit click.
    let intents = click_id(&mut f, Id::unique(ACTION_START_ID));
    assert_eq!(
        intents,
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::Start
        }]
    );

    // Detached phase offers Resume and Watch.
    f.hosts.list[0].native.work.as_mut().unwrap().phase = WorkSessionPhase::Detached;
    f.settle();
    assert_eq!(
        click_id(&mut f, Id::unique(ACTION_RESUME_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::Resume
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(ACTION_WATCH_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::Watch
        }]
    );

    // Another device controlling offers Continue here (Handoff) and Watch.
    let w = f.hosts.list[0].native.work.as_mut().unwrap();
    w.phase = WorkSessionPhase::Active;
    w.controller = Some(WorkMember {
        visit_id: 2,
        device: "Surface".into(),
        role: WorkRole::Control,
        is_self: false,
        since_label: "2m ago".into(),
    });
    f.settle();
    assert_eq!(
        click_id(&mut f, Id::unique(ACTION_HANDOFF_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::Handoff
        }]
    );

    // Self controlling offers Disconnect, Viewer removal, Restore workspace, and Refresh.
    let w = f.hosts.list[0].native.work.as_mut().unwrap();
    w.controller.as_mut().unwrap().is_self = true;
    f.settle();
    assert_eq!(
        click_id(&mut f, Id::unique(ACTION_DISCONNECT_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::Disconnect
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(("work-overview-remove-viewer", 9u64))),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::RemoveViewer { visit_id: 9 }
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(("work-overview-restore-ws", "ws-dev"))),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::RestoreWorkspace {
                key: "ws-dev".into()
            }
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(ACTION_REFRESH_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::RefreshStatus
        }]
    );
}

#[test]
fn restart_and_end_dialogs_focus_cancel_by_default_and_require_explicit_confirmation() {
    let mut f = work_frames(Some(sample_work_state()));
    let host = f.hosts.list[0].id;

    // 1. Restart workstation dialog: never reboots PC, lists affected apps, Cancel default.
    assert!(click_id(&mut f, Id::unique(ACTION_RESTART_ID)).is_empty());
    assert!(matches!(
        f.l.work_ui.dialog.active(),
        Some(WorkDialog::RestartWorkstation { .. })
    ));
    assert!(shows(
        &f,
        "Restarts workstation applications only and never reboots the PC."
    ));
    assert!(shows(&f, "• Code Studio"));
    assert_eq!(focused_id(&f), Some(Id::unique(WORK_DIALOG_CANCEL_ID)));

    // Pressing Enter while Cancel has default focus cancels without emitting RestartConfirmed.
    let _ = f.l.take_work_intents();
    f.press(Key::Enter);
    assert!(!f.l.work_ui.has_open_dialog());
    assert!(f.l.take_work_intents().is_empty());

    // Open again and explicitly click Confirm Restart.
    click_id(&mut f, Id::unique(ACTION_RESTART_ID));
    let intents = click_id(&mut f, Id::unique(WORK_DIALOG_CONFIRM_RESTART_ID));
    assert_eq!(
        intents,
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::RestartConfirmed {
                expected_generation: 42,
                expected_revision: 7,
            }
        }]
    );

    // 2. End workstation dialog: warns about unsaved documents, Cancel default, Escape closes.
    assert!(click_id(&mut f, Id::unique(ACTION_END_ID)).is_empty());
    assert!(matches!(
        f.l.work_ui.dialog.active(),
        Some(WorkDialog::EndWorkstation { .. })
    ));
    assert!(shows(
        &f,
        "Sign out of the workstation session? Unsaved documents will be lost."
    ));
    assert_eq!(focused_id(&f), Some(Id::unique(WORK_DIALOG_CANCEL_ID)));

    // Escape closes only the modal and stays on Work page without emitting EndConfirmed.
    f.press(Key::Escape);
    assert!(!f.l.work_ui.has_open_dialog());
    assert_eq!(f.l.work_host, Some(host));
    assert!(f.l.take_work_intents().is_empty());

    // Open again and explicitly confirm End workstation.
    click_id(&mut f, Id::unique(ACTION_END_ID));
    let intents = click_id(&mut f, Id::unique(WORK_DIALOG_CONFIRM_END_ID));
    assert_eq!(
        intents,
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::EndConfirmed {
                expected_generation: 42,
                expected_revision: 7,
            }
        }]
    );
}

#[test]
fn apps_handoff_task_manager_and_terminal_grant_gating_are_strictly_enforced() {
    let mut f = work_frames(Some(sample_work_state()));
    let host = f.hosts.list[0].id;
    f.l.work_ui.select_tab(WorkTab::Applications);
    f.settle();

    // Terminal grant is false initially: launch button must NOT exist.
    assert!(f.ctx.read_response(Id::unique(OPEN_TERMINAL_ID)).is_none());
    assert!(shows(&f, "Grant required"));

    // Unsafe single-instance app shows refusal reason and disabled launch button emits nothing.
    assert!(shows(
        &f,
        "Single-instance launch refused: Activating this single-instance app would focus the physical PC."
    ));
    let refused_btn = f
        .ctx
        .read_response(Id::unique(("work-app-launch", 103u64)))
        .unwrap();
    assert!(!refused_btn.enabled());
    assert!(click_id(&mut f, Id::unique(("work-app-launch", 103u64))).is_empty());

    // Normal separate-instance launch and pin/shortcut emit typed intents.
    assert_eq!(
        click_id(&mut f, Id::unique(("work-app-launch", 102u64))),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::LaunchApp { app_id: 102 }
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(("work-app-pin", 102u64))),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::TogglePinApp {
                app_id: 102,
                pinned: true,
            }
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(("work-app-shortcut", 102u64))),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::CreateAppShortcut { app_id: 102 }
        }]
    );

    // Transfer opens AppTransfer dialog with Cancel default, offering Separate vs Transfer.
    assert!(click_id(&mut f, Id::unique(("work-app-transfer", 101u64))).is_empty());
    assert_eq!(focused_id(&f), Some(Id::unique(WORK_DIALOG_CANCEL_ID)));
    assert_eq!(
        click_id(&mut f, Id::unique(WORK_DIALOG_SEPARATE_INSTANCE_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::LaunchApp { app_id: 101 }
        }]
    );
    click_id(&mut f, Id::unique(("work-app-transfer", 101u64)));
    assert_eq!(
        click_id(&mut f, Id::unique(WORK_DIALOG_CONFIRM_TRANSFER_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::TransferApp {
                app_id: 101,
                close_original_after_verify: false,
            }
        }]
    );

    // Task manager terminates PID+start-time verified App process; Worker has no terminate control.
    assert!(
        f.ctx
            .read_response(Id::unique((
                "work-proc-terminate",
                4100u32,
                1_700_000_000_500u64
            )))
            .is_none()
    );
    assert_eq!(
        click_id(
            &mut f,
            Id::unique(("work-proc-terminate", 4120u32, 1_700_000_001_000u64))
        ),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::TerminateProcess {
                pid: 4120,
                created_unix_ms: 1_700_000_001_000,
            }
        }]
    );

    // Search filters visible apps.
    assert!(f.ctx.read_response(Id::unique(APP_SEARCH_ID)).is_some());
    f.l.work_ui.app_search = "Notes".into();
    f.settle();
    assert!(
        f.ctx
            .read_response(Id::unique(("work-app-launch", 102u64)))
            .is_some()
    );
    assert!(
        f.ctx
            .read_response(Id::unique(("work-app-launch", 101u64)))
            .is_none()
    );

    // Granting terminal reveals the launcher and emits OpenTerminal.
    f.hosts.list[0]
        .native
        .work
        .as_mut()
        .unwrap()
        .grants
        .terminal = true;
    f.settle();
    assert_eq!(
        click_id(&mut f, Id::unique(OPEN_TERMINAL_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::OpenTerminal
        }]
    );
}

#[test]
fn devices_peripherals_and_clipboard_enforce_live_host_grants() {
    let mut f = work_frames(Some(sample_work_state()));
    let host = f.hosts.list[0].id;
    f.l.work_ui.select_tab(WorkTab::Devices);
    f.settle();

    // Recording badge shows for active microphone.
    assert!(shows(&f, "Recording"));

    // Granted Playback device (id 11) toggles and emits TogglePeripheral.
    assert_eq!(
        click_id(&mut f, Id::unique(("work-peripheral-toggle", 11u64))),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::TogglePeripheral {
                peripheral_id: 11,
                class: PeripheralClass::Playback,
                attach: false,
            }
        }]
    );

    // Ungranted USB device (id 13) is disabled and NEVER emits TogglePeripheral.
    let usb_btn = f
        .ctx
        .read_response(Id::unique(("work-peripheral-toggle", 13u64)))
        .unwrap();
    assert!(!usb_btn.enabled());
    assert!(click_id(&mut f, Id::unique(("work-peripheral-toggle", 13u64))).is_empty());

    // Clipboard read is granted; clipboard write is NOT granted.
    assert_eq!(
        click_id(&mut f, Id::unique(CLIPBOARD_READ_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::SetClipboardRead(false)
        }]
    );
    assert!(
        !f.ctx
            .read_response(Id::unique(CLIPBOARD_WRITE_ID))
            .unwrap()
            .enabled()
    );
    assert!(click_id(&mut f, Id::unique(CLIPBOARD_WRITE_ID)).is_empty());

    // Notifications and remember-identities opt-in emit typed intents.
    assert_eq!(
        click_id(&mut f, Id::unique(NOTIFICATIONS_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::SetNotifications(true)
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(REMEMBER_IDENTITIES_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::SetRememberIdentitiesOptIn(false)
        }]
    );
}

#[test]
fn displays_files_and_performance_sub_views_emit_typed_intents_and_enforce_constraints() {
    let mut f = work_frames(Some(sample_work_state()));
    let host = f.hosts.list[0].id;

    // 1. Displays sub-view
    f.l.work_ui.select_tab(WorkTab::Displays);
    f.settle();
    assert_eq!(
        click_id(&mut f, Id::unique(MATCH_CLIENT_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::MatchClientMonitors
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(("work-displays-switch", 2u64))),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::SelectActiveDisplay { display_id: 2 }
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(("work-displays-layout", "dual-desk"))),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::ApplySavedLayout {
                layout_id: "dual-desk".into()
            }
        }]
    );
    // Cycle display 1 scale & set display 2 primary, then Apply.
    click_id(&mut f, Id::unique(("work-display-scale", 1u64)));
    click_id(&mut f, Id::unique(("work-display-primary", 2u64)));
    let apply_intents = click_id(&mut f, Id::unique(APPLY_DISPLAYS_ID));
    assert_eq!(apply_intents.len(), 1);
    match &apply_intents[0].intent {
        WorkIntent::ApplyDisplays {
            expected_revision,
            displays,
        } => {
            assert_eq!(*expected_revision, 7);
            assert_eq!(displays[0].scale_pct, 125);
            assert!(!displays[0].primary && displays[1].primary);
        }
        other => panic!("unexpected intent: {other:?}"),
    }

    // 2. Files sub-view
    f.l.work_ui.select_tab(WorkTab::Files);
    f.settle();
    assert_eq!(
        click_id(&mut f, Id::unique(("work-files-accept-offer", 55u64))),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::AcceptFileOffer { offer_id: 55 }
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(("work-files-browse-folder", "proj"))),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::BrowseSharedFolder {
                folder_id: "proj".into()
            }
        }]
    );
    // Mounts grant is false -> mount button disabled & emits nothing.
    assert!(
        !f.ctx
            .read_response(Id::unique(("work-files-toggle-mount", "drive-d")))
            .unwrap()
            .enabled()
    );
    assert!(click_id(&mut f, Id::unique(("work-files-toggle-mount", "drive-d"))).is_empty());
    // Download transfer 77 has files_read grant -> Consent & resume emits ResumeTransfer.
    assert_eq!(
        click_id(&mut f, Id::unique(("work-files-resume", 77u64))),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::ResumeTransfer { transfer_id: 77 }
        }]
    );
    // Upload transfer 78 lacks files_write grant -> disabled & emits nothing, while Cancel works.
    assert!(
        !f.ctx
            .read_response(Id::unique(("work-files-resume", 78u64)))
            .unwrap()
            .enabled()
    );
    assert!(click_id(&mut f, Id::unique(("work-files-resume", 78u64))).is_empty());
    assert_eq!(
        click_id(&mut f, Id::unique(("work-files-cancel", 78u64))),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::CancelTransfer { transfer_id: 78 }
        }]
    );

    // 3. Performance sub-view
    f.l.work_ui.select_tab(WorkTab::Performance);
    f.settle();
    assert!(shows(&f, "Workstation session only"));
    assert!(shows(&f, "Incompatible"));
    // Lossless desktop is incompatible -> disabled and NEVER emits SetQualityMode(LosslessDesktop).
    assert!(
        !f.ctx
            .read_response(Id::unique(WorkQualityMode::LosslessDesktop.key()))
            .unwrap()
            .enabled()
    );
    assert!(click_id(&mut f, Id::unique(WorkQualityMode::LosslessDesktop.key())).is_empty());

    assert_eq!(
        click_id(
            &mut f,
            Id::unique(WorkQualityMode::Drawing3dLowLatency.key())
        ),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::SetQualityMode(WorkQualityMode::Drawing3dLowLatency)
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(BATTERY_SAVER_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::SetBatterySaver(true)
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(WorkResourceProfile::Custom.key())),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::SetResourceProfile(WorkResourceProfile::Custom)
        }]
    );
    // Switch host state to Custom and verify ApplyCustomResourceCaps strips unenforced GPU cap.
    f.hosts.list[0]
        .native
        .work
        .as_mut()
        .unwrap()
        .resource_profile = WorkResourceProfile::Custom;
    f.settle();
    let cap_intents = click_id(&mut f, Id::unique(APPLY_CAPS_ID));
    assert_eq!(
        cap_intents,
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::ApplyCustomResourceCaps(CustomResourceCaps {
                cpu_cap_pct: 60,
                bandwidth_mbps: 45,
                max_fps: 60,
                gpu_cap_pct: None,
                can_enforce_gpu_cap: false,
            })
        }]
    );
    assert_eq!(
        click_id(&mut f, Id::unique(RUN_DIAGNOSTICS_ID)),
        vec![HostWorkIntent {
            host,
            intent: WorkIntent::RunConnectionDiagnostics
        }]
    );
}

#[test]
fn subnav_supports_keyboard_arrow_navigation_across_all_work_tabs() {
    let mut f = work_frames(Some(sample_work_state()));
    assert_eq!(f.l.work_ui.tab, WorkTab::Overview);

    f.ctx
        .memory_mut(|m| m.request_focus(Id::unique(WorkTab::Overview.key())));
    f.settle();

    for expected in [
        WorkTab::Applications,
        WorkTab::Displays,
        WorkTab::Devices,
        WorkTab::Files,
        WorkTab::Performance,
        WorkTab::Overview,
    ] {
        f.press(Key::ArrowRight);
        assert_eq!(f.l.work_ui.tab, expected);
        assert_eq!(focused_id(&f), Some(Id::unique(expected.key())));
    }
    f.press(Key::ArrowLeft);
    assert_eq!(f.l.work_ui.tab, WorkTab::Performance);
}

#[test]
fn compact_toolbar_auto_hides_keeps_input_release_reachable_and_confirms_lifecycle_actions() {
    crate::theme::own_palette();
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let mut toolbar = WorkToolbar::default();
    let state = WorkToolbarState::from(&sample_work_state());
    let mut time = 0.0;

    let run = |ctx: &egui::Context,
               toolbar: &mut WorkToolbar,
               state: &WorkToolbarState,
               time: &mut f64,
               events: Vec<egui::Event>|
     -> (Vec<WorkIntent>, Vec<String>) {
        *time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
            time: Some(*time),
            events,
            focused: true,
            ..Default::default()
        };
        let mut intents = Vec::new();
        let output = ctx.run_ui(input, |_| {
            intents = toolbar.show(ctx, state);
        });
        let mut drawn = Vec::new();
        for clipped in &output.shapes {
            collect_text(&clipped.shape, &mut drawn);
        }
        let mut delta = output.textures_delta;
        delta.clear();
        (intents, drawn)
    };

    // Initially collapsed (auto-hidden), yet Release input and Reveal remain directly reachable.
    let (intents, _) = run(&ctx, &mut toolbar, &state, &mut time, Vec::new());
    assert!(intents.is_empty());
    assert!(!toolbar.is_expanded(time));
    assert!(ctx.read_response(Id::unique(TOOLBAR_REVEAL_ID)).is_some());
    let release_rect = ctx
        .read_response(Id::unique(TOOLBAR_RELEASE_INPUT_ID))
        .expect("release input must remain reachable while collapsed")
        .rect;

    // Clicking Release input while collapsed immediately emits WorkIntent::ReleaseInput.
    let _ = run(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        vec![egui::Event::PointerMoved(release_rect.center())],
    );
    let _ = run(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        vec![egui::Event::PointerButton {
            pos: release_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    let (intents, _) = run(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        vec![egui::Event::PointerButton {
            pos: release_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert_eq!(intents, vec![WorkIntent::ReleaseInput]);

    // Programmatic keyboard/controller reveal expands the toolbar and focuses Release input.
    toolbar.reveal(time);
    let (_, drawn) = run(&ctx, &mut toolbar, &state, &mut time, Vec::new());
    let _ = run(&ctx, &mut toolbar, &state, &mut time, Vec::new());
    assert!(toolbar.is_expanded(time));
    assert!(drawn.iter().any(|t| t == "Sharing"));
    assert!(drawn.iter().any(|t| t == "Recording"));
    assert!(
        drawn
            .iter()
            .any(|t| t == "Disconnect leaves work running on the PC.")
    );
    assert_eq!(
        ctx.memory(|m| m.focused()),
        Some(Id::unique(TOOLBAR_RELEASE_INPUT_ID))
    );

    // Pressing Enter while Release input is focused emits ReleaseInput via keyboard/controller.
    let (intents, _) = run(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        tap_key(Key::Enter).to_vec(),
    );
    assert_eq!(intents, vec![WorkIntent::ReleaseInput]);

    // Helper to click a toolbar button by Id.
    let click_tb = |ctx: &egui::Context,
                    toolbar: &mut WorkToolbar,
                    state: &WorkToolbarState,
                    time: &mut f64,
                    id: Id|
     -> (Vec<WorkIntent>, Vec<String>) {
        let pos = ctx
            .read_response(id)
            .expect("toolbar widget exists")
            .rect
            .center();
        let _ = run(
            ctx,
            toolbar,
            state,
            time,
            vec![egui::Event::PointerMoved(pos)],
        );
        let _ = run(
            ctx,
            toolbar,
            state,
            time,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run(
            ctx,
            toolbar,
            state,
            time,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
    };

    // Pin toolbar, switch presentation, open viewers & remove viewer, handoff, disconnect.
    click_tb(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        Id::unique(TOOLBAR_PIN_ID),
    );
    assert!(toolbar.pinned);
    let (intents, _) = click_tb(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        Id::unique(TOOLBAR_MODE_APPS_ID),
    );
    assert_eq!(
        intents,
        vec![WorkIntent::SwitchPresentation(PresentationMode::AppWindows)]
    );
    let _ = click_tb(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        Id::unique(TOOLBAR_VIEWERS_ID),
    );
    let _ = run(&ctx, &mut toolbar, &state, &mut time, Vec::new());
    let _ = run(&ctx, &mut toolbar, &state, &mut time, Vec::new());
    let (intents, _) = click_tb(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        Id::unique(("work-toolbar-remove-viewer", 9u64)),
    );
    assert_eq!(intents, vec![WorkIntent::RemoveViewer { visit_id: 9 }]);
    let (intents, _) = click_tb(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        Id::unique(TOOLBAR_HANDOFF_ID),
    );
    assert_eq!(intents, vec![WorkIntent::Handoff]);
    let (intents, _) = click_tb(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        Id::unique(TOOLBAR_DISCONNECT_ID),
    );
    assert_eq!(intents, vec![WorkIntent::Disconnect]);

    // Restart & End from toolbar require confirmation dialogs with Cancel focused by default.
    let (intents, _) = click_tb(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        Id::unique(TOOLBAR_RESTART_ID),
    );
    assert!(intents.is_empty());
    assert!(toolbar.has_open_dialog());
    let _ = run(&ctx, &mut toolbar, &state, &mut time, Vec::new());
    let _ = run(&ctx, &mut toolbar, &state, &mut time, Vec::new());
    assert_eq!(
        ctx.memory(|m| m.focused()),
        Some(Id::unique(WORK_DIALOG_CANCEL_ID))
    );
    let (intents, _) = click_tb(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        Id::unique(WORK_DIALOG_CONFIRM_RESTART_ID),
    );
    assert_eq!(
        intents,
        vec![WorkIntent::RestartConfirmed {
            expected_generation: 42,
            expected_revision: 7,
        }]
    );

    let (intents, _) = click_tb(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        Id::unique(TOOLBAR_END_ID),
    );
    assert!(intents.is_empty());
    let _ = run(&ctx, &mut toolbar, &state, &mut time, Vec::new());
    let _ = run(&ctx, &mut toolbar, &state, &mut time, Vec::new());
    let (intents, _) = click_tb(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        Id::unique(WORK_DIALOG_CONFIRM_END_ID),
    );
    assert_eq!(
        intents,
        vec![WorkIntent::EndConfirmed {
            expected_generation: 42,
            expected_revision: 7,
        }]
    );

    // Unpinning and advancing time past auto_hide_delay_secs auto-hides the toolbar again.
    click_tb(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        Id::unique(TOOLBAR_PIN_ID),
    );
    click_tb(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        Id::unique(TOOLBAR_VIEWERS_ID),
    );
    ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
    time += toolbar.auto_hide_delay_secs + 1.0;
    let _ = run(
        &ctx,
        &mut toolbar,
        &state,
        &mut time,
        vec![egui::Event::PointerMoved(pos2(640.0, 500.0))],
    );
    assert!(!toolbar.is_expanded(time));
}
