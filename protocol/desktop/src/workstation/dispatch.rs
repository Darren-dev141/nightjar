//! Typed translation from UI [`WorkIntent`]s into validated, idempotent
//! `/api/native/v1/workstation/*` wire requests and local runtime actions.
//!
//! Every outgoing wire request carries a monotonically increasing nonzero
//! `request_id`, carries `expected_generation` / `expected_revision` on session
//! lifecycle mutations, sets explicit `confirm_restart` / `confirm_end` flags
//! only for confirmed intents, and is validated with `request.validate()` before
//! leaving the UI thread.

use nightjar_core::http::native_api::workstation::{
    AppsOperation, AppsRequest, BrowserRequest, ClientDisplay, DisplaysOperation, DisplaysRequest,
    ManageOperation, ManageRequest, SessionAction, SessionRequest, ViewersOperation,
    ViewersRequest,
};
use nightjar_desktop_ui::ui::work::{
    CustomResourceCaps, PeripheralClass, PresentationMode, WorkHostState, WorkIntent,
    WorkQualityMode, WorkResourceProfile,
};

use super::projection::entry_to_workspace_display;

/// Monotonically increasing nonzero request id generator for idempotent Work
/// native API calls.
#[derive(Clone, Debug)]
pub struct RequestIdGenerator {
    next: u64,
}

impl Default for RequestIdGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl RequestIdGenerator {
    pub const fn new() -> Self {
        Self { next: 1 }
    }

    /// Allocates the next strictly increasing nonzero request id.
    pub fn next_id(&mut self) -> Result<u64, &'static str> {
        let id = self.next;
        self.next = id
            .checked_add(1)
            .ok_or("workstation request id sequence exhausted")?;
        Ok(id)
    }

    #[allow(dead_code)]
    pub const fn peek(&self) -> u64 {
        self.next
    }
}

/// Snapshot of local attachment and display parameters used to build validated
/// workstation wire requests from a [`WorkIntent`].
#[derive(Clone, Debug)]
pub struct DispatchContext<'a> {
    pub work: &'a WorkHostState,
    /// Opaque attachment token from the live `AttachmentTicket`, if attached.
    pub attachment_token: Option<&'a str>,
    /// Generation bound to the live `AttachmentTicket`, if attached.
    pub attachment_generation: Option<u64>,
    /// Active presentation identifier for app window transfers.
    pub presentation_id: u64,
    /// Client panel geometry for `DisplaysOperation::MatchClient`.
    pub client_display: ClientDisplay,
}

/// One validated host native API request ready for a background worker lane.
#[derive(Clone, Debug)]
pub enum WorkApiRequest {
    RefreshStatus,
    Session(SessionRequest),
    Viewers(ViewersRequest),
    Displays(DisplaysRequest),
    Apps(AppsRequest),
    Manage(ManageRequest),
    #[allow(dead_code)]
    Browser(BrowserRequest),
}

/// One local runtime or UI preference action handled without a host POST.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkLocalAction {
    SwitchPresentation(PresentationMode),
    SelectActiveDisplay { display_id: u64 },
    ReleaseInput,
    RestoreWorkspace { key: String },
    TogglePinApp { app_id: u64, pinned: bool },
    CreateAppShortcut { app_id: u64 },
    ApplySavedLayout { layout_id: String },
    SetPeripheralRemembered { peripheral_id: u64, remembered: bool },
    SetClipboardRead(bool),
    SetClipboardWrite(bool),
    SetNotifications(bool),
    SetRememberIdentitiesOptIn(bool),
    BrowseSharedFolder { folder_id: String },
    ToggleDriveMount { mount_id: String, mount: bool },
    AcceptFileOffer { offer_id: u64 },
    DeclineFileOffer { offer_id: u64 },
    ResumeTransfer { transfer_id: u64 },
    CancelTransfer { transfer_id: u64 },
    SetQualityMode(WorkQualityMode),
    SetBatterySaver(bool),
    SetResourceProfile(WorkResourceProfile),
    ApplyCustomResourceCaps(CustomResourceCaps),
    RunConnectionDiagnostics,
}

/// Result of translating a [`WorkIntent`] on the UI thread.
#[derive(Clone, Debug)]
pub enum DispatchedWorkAction {
    Api(WorkApiRequest),
    Local(WorkLocalAction),
    /// Truthful local refusal when a precondition (grant, attachment token, bounds)
    /// is missing; never falls back to GameStream or ordinary Desktop.
    RefusedLocally(String),
}

fn require_attachment<'a>(ctx: &DispatchContext<'a>) -> Result<(&'a str, u64), String> {
    let Some(token) = ctx.attachment_token.filter(|t| !t.is_empty()) else {
        return Err("Attach to the workstation before performing this action.".to_owned());
    };
    let generation = ctx
        .attachment_generation
        .unwrap_or(ctx.work.generation)
        .max(1);
    Ok((token, generation))
}

fn require_control(ctx: &DispatchContext<'_>) -> Result<(), String> {
    if ctx.work.grants.can_control() {
        Ok(())
    } else {
        Err("This device does not hold a Work control grant on this PC.".to_owned())
    }
}

fn require_peripheral(ctx: &DispatchContext<'_>, class: PeripheralClass) -> Result<(), String> {
    if ctx.work.grants.has_peripheral(class) {
        Ok(())
    } else {
        Err(format!(
            "{} forwarding is not granted for this device on this PC.",
            class.label()
        ))
    }
}

/// Translates one [`WorkIntent`] into a validated [`WorkApiRequest`], local action,
/// or truthful local refusal.
pub fn translate_intent(
    ids: &mut RequestIdGenerator,
    ctx: &DispatchContext<'_>,
    intent: WorkIntent,
) -> DispatchedWorkAction {
    match intent {
        WorkIntent::RefreshStatus => DispatchedWorkAction::Api(WorkApiRequest::RefreshStatus),

        // Session lifecycle (create attachment: attachment token intentionally empty)
        WorkIntent::Start => {
            if let Err(msg) = require_control(ctx) {
                return DispatchedWorkAction::RefusedLocally(msg);
            }
            build_session_request(
                ids,
                String::new(),
                ctx.work.generation.max(1),
                ctx.work.generation,
                ctx.work.revision,
                SessionAction::Start {},
            )
        }
        WorkIntent::Resume => {
            if let Err(msg) = require_control(ctx) {
                return DispatchedWorkAction::RefusedLocally(msg);
            }
            build_session_request(
                ids,
                String::new(),
                ctx.work.generation.max(1),
                ctx.work.generation,
                ctx.work.revision,
                SessionAction::Resume {},
            )
        }
        WorkIntent::Watch => {
            if !ctx.work.grants.can_watch() {
                return DispatchedWorkAction::RefusedLocally(
                    "This device does not hold a Work view grant on this PC.".to_owned(),
                );
            }
            build_session_request(
                ids,
                String::new(),
                ctx.work.generation.max(1),
                ctx.work.generation,
                ctx.work.revision,
                SessionAction::Watch {},
            )
        }

        // Session lifecycle requiring live attachment
        WorkIntent::Handoff => {
            if let Err(msg) = require_control(ctx) {
                return DispatchedWorkAction::RefusedLocally(msg);
            }
            let (token, generation) = match require_attachment(ctx) {
                Ok(pair) => pair,
                Err(msg) => return DispatchedWorkAction::RefusedLocally(msg),
            };
            build_session_request(
                ids,
                token.to_owned(),
                generation,
                ctx.work.generation,
                ctx.work.revision,
                SessionAction::Handoff {},
            )
        }
        WorkIntent::Disconnect => {
            let (token, generation) = match require_attachment(ctx) {
                Ok(pair) => pair,
                Err(msg) => return DispatchedWorkAction::RefusedLocally(msg),
            };
            build_session_request(
                ids,
                token.to_owned(),
                generation,
                ctx.work.generation,
                ctx.work.revision,
                SessionAction::Disconnect {},
            )
        }
        WorkIntent::RestartConfirmed {
            expected_generation,
            expected_revision,
        } => {
            if let Err(msg) = require_control(ctx) {
                return DispatchedWorkAction::RefusedLocally(msg);
            }
            let (token, generation) = match require_attachment(ctx) {
                Ok(pair) => pair,
                Err(msg) => return DispatchedWorkAction::RefusedLocally(msg),
            };
            build_session_request(
                ids,
                token.to_owned(),
                generation,
                expected_generation,
                expected_revision,
                SessionAction::Restart {
                    confirm_restart: true,
                },
            )
        }
        WorkIntent::EndConfirmed {
            expected_generation,
            expected_revision,
        } => {
            if let Err(msg) = require_control(ctx) {
                return DispatchedWorkAction::RefusedLocally(msg);
            }
            let (token, generation) = match require_attachment(ctx) {
                Ok(pair) => pair,
                Err(msg) => return DispatchedWorkAction::RefusedLocally(msg),
            };
            build_session_request(
                ids,
                token.to_owned(),
                generation,
                expected_generation,
                expected_revision,
                SessionAction::End { confirm_end: true },
            )
        }

        // Viewers
        WorkIntent::InviteViewer { device } => {
            if let Err(msg) = require_control(ctx) {
                return DispatchedWorkAction::RefusedLocally(msg);
            }
            let (token, generation) = match require_attachment(ctx) {
                Ok(pair) => pair,
                Err(msg) => return DispatchedWorkAction::RefusedLocally(msg),
            };
            let request_id = match ids.next_id() {
                Ok(id) => id,
                Err(msg) => return DispatchedWorkAction::RefusedLocally(msg.to_owned()),
            };
            let req = ViewersRequest {
                attachment: token.to_owned(),
                generation,
                request_id,
                operation: ViewersOperation::Invite {
                    device: device.trim().to_owned(),
                },
            };
            match req.validate() {
                Ok(()) => DispatchedWorkAction::Api(WorkApiRequest::Viewers(req)),
                Err(msg) => DispatchedWorkAction::RefusedLocally(msg.to_owned()),
            }
        }
        WorkIntent::RemoveViewer { visit_id } => {
            if let Err(msg) = require_control(ctx) {
                return DispatchedWorkAction::RefusedLocally(msg);
            }
            let (token, generation) = match require_attachment(ctx) {
                Ok(pair) => pair,
                Err(msg) => return DispatchedWorkAction::RefusedLocally(msg),
            };
            let request_id = match ids.next_id() {
                Ok(id) => id,
                Err(msg) => return DispatchedWorkAction::RefusedLocally(msg.to_owned()),
            };
            let req = ViewersRequest {
                attachment: token.to_owned(),
                generation,
                request_id,
                operation: ViewersOperation::Remove { viewer: visit_id },
            };
            match req.validate() {
                Ok(()) => DispatchedWorkAction::Api(WorkApiRequest::Viewers(req)),
                Err(msg) => DispatchedWorkAction::RefusedLocally(msg.to_owned()),
            }
        }

        // Applications & task manager / terminal
        WorkIntent::LaunchApp { app_id } => {
            build_apps_request(ids, ctx, AppsOperation::Launch { app_id })
        }
        WorkIntent::TransferApp {
            app_id,
            close_original_after_verify: _,
        } => build_apps_request(
            ids,
            ctx,
            AppsOperation::Transfer {
                app_id,
                presentation: ctx.presentation_id.max(1),
            },
        ),
        WorkIntent::CloseAppWindow { app_id } => {
            build_apps_request(ids, ctx, AppsOperation::CloseWindow { app_id })
        }
        WorkIntent::TerminateProcess {
            pid,
            created_unix_ms,
        } => build_manage_request(
            ids,
            ctx,
            ManageOperation::TerminateProcess {
                pid,
                created_unix_ms,
            },
        ),
        WorkIntent::OpenTerminal => {
            if !ctx.work.grants.can_open_terminal() {
                return DispatchedWorkAction::RefusedLocally(
                    "Integrated terminal access is not granted for this device.".to_owned(),
                );
            }
            build_manage_request(ids, ctx, ManageOperation::OpenTerminal {})
        }

        // Displays
        WorkIntent::MatchClientMonitors => build_displays_request(
            ids,
            ctx,
            DisplaysOperation::MatchClient {
                preferred: ctx.client_display,
            },
        ),
        WorkIntent::ApplyDisplays {
            expected_revision,
            displays,
        } => {
            let wire_displays = displays.iter().map(entry_to_workspace_display).collect();
            build_displays_request(
                ids,
                ctx,
                DisplaysOperation::Apply {
                    expected_revision,
                    displays: wire_displays,
                },
            )
        }

        // Peripherals (grant-gated per class)
        WorkIntent::TogglePeripheral {
            peripheral_id,
            class,
            attach,
        } => {
            if let Err(msg) = require_peripheral(ctx, class) {
                return DispatchedWorkAction::RefusedLocally(msg);
            }
            let op = if attach {
                ManageOperation::AttachPeripheral {
                    peripheral: peripheral_id,
                }
            } else {
                ManageOperation::DetachPeripheral {
                    peripheral: peripheral_id,
                }
            };
            build_manage_request(ids, ctx, op)
        }

        // Local runtime & UI state intents
        WorkIntent::SwitchPresentation(mode) => {
            DispatchedWorkAction::Local(WorkLocalAction::SwitchPresentation(mode))
        }
        WorkIntent::SelectActiveDisplay { display_id } => {
            DispatchedWorkAction::Local(WorkLocalAction::SelectActiveDisplay { display_id })
        }
        WorkIntent::ReleaseInput => DispatchedWorkAction::Local(WorkLocalAction::ReleaseInput),
        WorkIntent::RestoreWorkspace { key } => {
            DispatchedWorkAction::Local(WorkLocalAction::RestoreWorkspace { key })
        }
        WorkIntent::TogglePinApp { app_id, pinned } => {
            DispatchedWorkAction::Local(WorkLocalAction::TogglePinApp { app_id, pinned })
        }
        WorkIntent::CreateAppShortcut { app_id } => {
            DispatchedWorkAction::Local(WorkLocalAction::CreateAppShortcut { app_id })
        }
        WorkIntent::ApplySavedLayout { layout_id } => {
            DispatchedWorkAction::Local(WorkLocalAction::ApplySavedLayout { layout_id })
        }
        WorkIntent::SetPeripheralRemembered {
            peripheral_id,
            remembered,
        } => DispatchedWorkAction::Local(WorkLocalAction::SetPeripheralRemembered {
            peripheral_id,
            remembered,
        }),
        WorkIntent::SetClipboardRead(enabled) => {
            DispatchedWorkAction::Local(WorkLocalAction::SetClipboardRead(enabled))
        }
        WorkIntent::SetClipboardWrite(enabled) => {
            DispatchedWorkAction::Local(WorkLocalAction::SetClipboardWrite(enabled))
        }
        WorkIntent::SetNotifications(enabled) => {
            DispatchedWorkAction::Local(WorkLocalAction::SetNotifications(enabled))
        }
        WorkIntent::SetRememberIdentitiesOptIn(enabled) => {
            DispatchedWorkAction::Local(WorkLocalAction::SetRememberIdentitiesOptIn(enabled))
        }
        WorkIntent::BrowseSharedFolder { folder_id } => {
            DispatchedWorkAction::Local(WorkLocalAction::BrowseSharedFolder { folder_id })
        }
        WorkIntent::ToggleDriveMount { mount_id, mount } => {
            DispatchedWorkAction::Local(WorkLocalAction::ToggleDriveMount { mount_id, mount })
        }
        WorkIntent::AcceptFileOffer { offer_id } => {
            DispatchedWorkAction::Local(WorkLocalAction::AcceptFileOffer { offer_id })
        }
        WorkIntent::DeclineFileOffer { offer_id } => {
            DispatchedWorkAction::Local(WorkLocalAction::DeclineFileOffer { offer_id })
        }
        WorkIntent::ResumeTransfer { transfer_id } => {
            DispatchedWorkAction::Local(WorkLocalAction::ResumeTransfer { transfer_id })
        }
        WorkIntent::CancelTransfer { transfer_id } => {
            DispatchedWorkAction::Local(WorkLocalAction::CancelTransfer { transfer_id })
        }
        WorkIntent::SetQualityMode(mode) => {
            DispatchedWorkAction::Local(WorkLocalAction::SetQualityMode(mode))
        }
        WorkIntent::SetBatterySaver(enabled) => {
            DispatchedWorkAction::Local(WorkLocalAction::SetBatterySaver(enabled))
        }
        WorkIntent::SetResourceProfile(profile) => {
            DispatchedWorkAction::Local(WorkLocalAction::SetResourceProfile(profile))
        }
        WorkIntent::ApplyCustomResourceCaps(caps) => {
            DispatchedWorkAction::Local(WorkLocalAction::ApplyCustomResourceCaps(caps))
        }
        WorkIntent::RunConnectionDiagnostics => {
            DispatchedWorkAction::Local(WorkLocalAction::RunConnectionDiagnostics)
        }
    }
}

fn build_session_request(
    ids: &mut RequestIdGenerator,
    attachment: String,
    generation: u64,
    expected_generation: u64,
    expected_revision: u64,
    action: SessionAction,
) -> DispatchedWorkAction {
    let request_id = match ids.next_id() {
        Ok(id) => id,
        Err(msg) => return DispatchedWorkAction::RefusedLocally(msg.to_owned()),
    };
    let req = SessionRequest {
        attachment,
        generation,
        request_id,
        expected_generation,
        expected_revision,
        action,
    };
    match req.validate() {
        Ok(()) => DispatchedWorkAction::Api(WorkApiRequest::Session(req)),
        Err(msg) => DispatchedWorkAction::RefusedLocally(msg.to_owned()),
    }
}

fn build_apps_request(
    ids: &mut RequestIdGenerator,
    ctx: &DispatchContext<'_>,
    operation: AppsOperation,
) -> DispatchedWorkAction {
    if let Err(msg) = require_control(ctx) {
        return DispatchedWorkAction::RefusedLocally(msg);
    }
    let (token, generation) = match require_attachment(ctx) {
        Ok(pair) => pair,
        Err(msg) => return DispatchedWorkAction::RefusedLocally(msg),
    };
    let request_id = match ids.next_id() {
        Ok(id) => id,
        Err(msg) => return DispatchedWorkAction::RefusedLocally(msg.to_owned()),
    };
    let req = AppsRequest {
        attachment: token.to_owned(),
        generation,
        request_id,
        operation,
    };
    match req.validate() {
        Ok(()) => DispatchedWorkAction::Api(WorkApiRequest::Apps(req)),
        Err(msg) => DispatchedWorkAction::RefusedLocally(msg.to_owned()),
    }
}

fn build_displays_request(
    ids: &mut RequestIdGenerator,
    ctx: &DispatchContext<'_>,
    operation: DisplaysOperation,
) -> DispatchedWorkAction {
    if let Err(msg) = require_control(ctx) {
        return DispatchedWorkAction::RefusedLocally(msg);
    }
    let (token, generation) = match require_attachment(ctx) {
        Ok(pair) => pair,
        Err(msg) => return DispatchedWorkAction::RefusedLocally(msg),
    };
    let request_id = match ids.next_id() {
        Ok(id) => id,
        Err(msg) => return DispatchedWorkAction::RefusedLocally(msg.to_owned()),
    };
    let req = DisplaysRequest {
        attachment: token.to_owned(),
        generation,
        request_id,
        operation,
    };
    match req.validate() {
        Ok(()) => DispatchedWorkAction::Api(WorkApiRequest::Displays(req)),
        Err(msg) => DispatchedWorkAction::RefusedLocally(msg.to_owned()),
    }
}

fn build_manage_request(
    ids: &mut RequestIdGenerator,
    ctx: &DispatchContext<'_>,
    operation: ManageOperation,
) -> DispatchedWorkAction {
    if let Err(msg) = require_control(ctx) {
        return DispatchedWorkAction::RefusedLocally(msg);
    }
    let (token, generation) = match require_attachment(ctx) {
        Ok(pair) => pair,
        Err(msg) => return DispatchedWorkAction::RefusedLocally(msg),
    };
    let request_id = match ids.next_id() {
        Ok(id) => id,
        Err(msg) => return DispatchedWorkAction::RefusedLocally(msg.to_owned()),
    };
    let req = ManageRequest {
        attachment: token.to_owned(),
        generation,
        request_id,
        operation,
    };
    match req.validate() {
        Ok(()) => DispatchedWorkAction::Api(WorkApiRequest::Manage(req)),
        Err(msg) => DispatchedWorkAction::RefusedLocally(msg.to_owned()),
    }
}

/// Helper to build initial post-attach poll requests (displays, apps, viewers, manage).
pub fn build_post_attach_fetches(
    ids: &mut RequestIdGenerator,
    token: &str,
    generation: u64,
    can_control: bool,
) -> Vec<WorkApiRequest> {
    let mut out = Vec::new();
    let generation = generation.max(1);
    if let Ok(req_id) = ids.next_id() {
        let req = DisplaysRequest {
            attachment: token.to_owned(),
            generation,
            request_id: req_id,
            operation: DisplaysOperation::Get {},
        };
        if req.validate().is_ok() {
            out.push(WorkApiRequest::Displays(req));
        }
    }
    if let Ok(req_id) = ids.next_id() {
        let req = AppsRequest {
            attachment: token.to_owned(),
            generation,
            request_id: req_id,
            operation: AppsOperation::List {},
        };
        if req.validate().is_ok() {
            out.push(WorkApiRequest::Apps(req));
        }
    }
    if let Ok(req_id) = ids.next_id() {
        let req = ViewersRequest {
            attachment: token.to_owned(),
            generation,
            request_id: req_id,
            operation: ViewersOperation::List {},
        };
        if req.validate().is_ok() {
            out.push(WorkApiRequest::Viewers(req));
        }
    }
    if can_control && let Ok(req_id) = ids.next_id() {
        let req = ManageRequest {
            attachment: token.to_owned(),
            generation,
            request_id: req_id,
            operation: ManageOperation::ListProcesses {},
        };
        if req.validate().is_ok() {
            out.push(WorkApiRequest::Manage(req));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightjar_desktop_ui::ui::work::{DisplayOrientation, WorkDisplayEntry, WorkGrants};

    fn control_state() -> WorkHostState {
        let mut work = WorkHostState {
            generation: 9,
            revision: 14,
            grants: WorkGrants {
                view: true,
                control: true,
                terminal: false,
                ..WorkGrants::default()
            },
            ..WorkHostState::default()
        };
        work.grants.peripherals.insert(PeripheralClass::Microphone);
        work
    }

    fn client_display() -> ClientDisplay {
        ClientDisplay {
            width: 2560,
            height: 1440,
            refresh_millihz: 120_000,
            hdr: false,
        }
    }

    #[test]
    fn session_intents_assign_monotonic_request_ids_and_explicit_confirm_flags() {
        let work = control_state();
        let mut ids = RequestIdGenerator::new();
        let ctx = DispatchContext {
            work: &work,
            attachment_token: Some("tok-live-1"),
            attachment_generation: Some(9),
            presentation_id: 2,
            client_display: client_display(),
        };

        let DispatchedWorkAction::Api(WorkApiRequest::Session(start)) =
            translate_intent(&mut ids, &ctx, WorkIntent::Start)
        else {
            panic!("expected start session request");
        };
        assert_eq!(start.request_id, 1);
        assert!(start.attachment.is_empty());
        assert_eq!(start.expected_generation, 9);
        assert_eq!(start.expected_revision, 14);
        assert_eq!(start.action, SessionAction::Start {});

        let DispatchedWorkAction::Api(WorkApiRequest::Session(restart)) = translate_intent(
            &mut ids,
            &ctx,
            WorkIntent::RestartConfirmed {
                expected_generation: 9,
                expected_revision: 14,
            },
        ) else {
            panic!("expected restart request");
        };
        assert_eq!(restart.request_id, 2);
        assert_eq!(restart.attachment, "tok-live-1");
        assert_eq!(
            restart.action,
            SessionAction::Restart {
                confirm_restart: true
            }
        );

        let DispatchedWorkAction::Api(WorkApiRequest::Session(end)) = translate_intent(
            &mut ids,
            &ctx,
            WorkIntent::EndConfirmed {
                expected_generation: 9,
                expected_revision: 14,
            },
        ) else {
            panic!("expected end request");
        };
        assert_eq!(end.request_id, 3);
        assert_eq!(end.expected_generation, 9);
        assert_eq!(end.expected_revision, 14);
        assert_eq!(end.action, SessionAction::End { confirm_end: true });
    }

    #[test]
    fn unattached_or_ungranted_intents_refuse_locally_without_fallback() {
        let work = control_state();
        let mut ids = RequestIdGenerator::new();
        let unattached = DispatchContext {
            work: &work,
            attachment_token: None,
            attachment_generation: None,
            presentation_id: 1,
            client_display: client_display(),
        };

        assert!(matches!(
            translate_intent(&mut ids, &unattached, WorkIntent::Disconnect),
            DispatchedWorkAction::RefusedLocally(_)
        ));
        assert!(matches!(
            translate_intent(
                &mut ids,
                &unattached,
                WorkIntent::EndConfirmed {
                    expected_generation: 9,
                    expected_revision: 14
                }
            ),
            DispatchedWorkAction::RefusedLocally(_)
        ));

        let attached = DispatchContext {
            attachment_token: Some("tok-live-1"),
            attachment_generation: Some(9),
            ..unattached
        };
        // Terminal grant is false -> refused locally.
        assert!(matches!(
            translate_intent(&mut ids, &attached, WorkIntent::OpenTerminal),
            DispatchedWorkAction::RefusedLocally(_)
        ));
        // Webcam peripheral is not granted -> refused locally; Microphone is granted -> Api.
        assert!(matches!(
            translate_intent(
                &mut ids,
                &attached,
                WorkIntent::TogglePeripheral {
                    peripheral_id: 5,
                    class: PeripheralClass::Webcam,
                    attach: true
                }
            ),
            DispatchedWorkAction::RefusedLocally(_)
        ));
        assert!(matches!(
            translate_intent(
                &mut ids,
                &attached,
                WorkIntent::TogglePeripheral {
                    peripheral_id: 5,
                    class: PeripheralClass::Microphone,
                    attach: true
                }
            ),
            DispatchedWorkAction::Api(WorkApiRequest::Manage(_))
        ));
    }

    #[test]
    fn apply_displays_maps_entries_and_validates_bounds() {
        let work = control_state();
        let mut ids = RequestIdGenerator::new();
        let ctx = DispatchContext {
            work: &work,
            attachment_token: Some("tok-live-1"),
            attachment_generation: Some(9),
            presentation_id: 1,
            client_display: client_display(),
        };

        // Empty list fails validation cleanly.
        assert!(matches!(
            translate_intent(
                &mut ids,
                &ctx,
                WorkIntent::ApplyDisplays {
                    expected_revision: 14,
                    displays: vec![],
                }
            ),
            DispatchedWorkAction::RefusedLocally(_)
        ));

        let entry = WorkDisplayEntry {
            id: 1,
            label: "Primary".into(),
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
            scale_pct: 125,
            orientation: DisplayOrientation::Landscape,
            primary: true,
            refresh_hz: 120,
        };
        let DispatchedWorkAction::Api(WorkApiRequest::Displays(req)) = translate_intent(
            &mut ids,
            &ctx,
            WorkIntent::ApplyDisplays {
                expected_revision: 14,
                displays: vec![entry],
            },
        ) else {
            panic!("expected displays request");
        };
        assert!(req.validate().is_ok());
        assert_eq!(req.generation, 9);
    }
}
