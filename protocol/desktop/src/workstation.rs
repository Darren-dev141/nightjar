//! Nightjar Desktop Workstation Mode coordinator: drains `Launcher::take_work_intents()`,
//! tracks per-host idempotent `request_id`s and active `AttachmentTicket`s, projects live
//! `/api/native/v1/workstation/*` snapshots into `Host.native.work`, and manages the
//! active [`WorkSessionRuntime`] and multi-window SDL3 surfaces without affecting the
//! single-window GameStream path.

pub mod dispatch;
pub mod present;
pub mod projection;
pub mod runtime;
pub mod webauthn;
pub mod windows;

use std::collections::BTreeMap;
use std::time::Instant;

use nightjar_core::http::native_api::workstation::{
    AttachmentTicket, ClientDisplay, RefusalReason, SessionAction, SessionReply,
};
use nightjar_core::work_audio::Direction as AudioDirection;
use nightjar_core::work_connection::{Event as ChannelEvent, Service};
use nightjar_desktop_media::workstation::audio::{SdlWorkAudioSink, WorkAudioSink};
use nightjar_desktop_media::workstation::clipboard::{SdlWorkClipboard, WorkClipboardBackend};
use nightjar_desktop_media::workstation::input::sdl_mouse_button_to_work;
use nightjar_desktop_media::workstation::video::WorkVideoSink;
use nightjar_desktop_ui::ui::work::{
    HostWorkIntent, PeripheralClass, WebAuthnBannerAction, WorkRole, WorkSessionPhase, WorkToolbar,
};
use nightjar_policy::workstation::{
    LossReason, webauthn::CeremonyState, windows::PointerAction,
};
use sdl3_sys::everything::*;

use crate::hosts::{Hosts, WorkstationEvent, device_name};
use crate::ui::Launcher;

use self::dispatch::{
    DispatchContext, DispatchedWorkAction, RequestIdGenerator, WorkApiRequest, WorkLocalAction,
    build_post_attach_fetches, translate_intent,
};
use self::present::SdlWorkVideoSink;
use self::projection::{WorkExtras, apply_error, apply_refusal, project_if_offered};
use self::runtime::WorkSessionRuntime;
use self::windows::SdlWindowBackend;

/// Maximum non-blocking framed TLS records drained per launcher tick so 5 ms
/// audio blocks (200/s) and `RWVD` video datagrams never back up at 60 Hz.
const MAX_CHANNEL_POLLS_PER_TICK: usize = 32;

#[derive(Default)]
struct HostWorkState {
    request_ids: RequestIdGenerator,
    ticket: Option<AttachmentTicket>,
    extras: WorkExtras,
}

/// Top-level desktop coordinator for Workstation Mode, owned by `App`.
pub struct WorkCoordinator {
    hosts: BTreeMap<u64, HostWorkState>,
    runtime: Option<WorkSessionRuntime<SdlWindowBackend>>,
    toolbar: WorkToolbar,
    video_sink: SdlWorkVideoSink,
    audio_sink: Box<dyn WorkAudioSink>,
    clipboard_backend: Box<dyn WorkClipboardBackend>,
    local_clipboard_dirty: bool,
}

impl Default for WorkCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkCoordinator {
    pub fn new() -> Self {
        Self {
            hosts: BTreeMap::new(),
            runtime: None,
            toolbar: WorkToolbar::default(),
            video_sink: SdlWorkVideoSink::new(),
            audio_sink: Box::new(SdlWorkAudioSink::new()),
            clipboard_backend: Box::new(SdlWorkClipboard::new()),
            local_clipboard_dirty: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_test_io(
        audio_sink: Box<dyn WorkAudioSink>,
        clipboard_backend: Box<dyn WorkClipboardBackend>,
    ) -> Self {
        Self {
            hosts: BTreeMap::new(),
            runtime: None,
            toolbar: WorkToolbar::default(),
            video_sink: SdlWorkVideoSink::new(),
            audio_sink,
            clipboard_backend,
            local_clipboard_dirty: false,
        }
    }

    pub fn has_active_session(&self) -> bool {
        self.runtime.as_ref().is_some_and(WorkSessionRuntime::is_active)
    }

    #[allow(dead_code)]
    pub fn video_sink(&self) -> &SdlWorkVideoSink {
        &self.video_sink
    }

    #[allow(dead_code)]
    pub fn toolbar_mut(&mut self) -> &mut WorkToolbar {
        &mut self.toolbar
    }

    fn flush_local_media_teardown(&mut self) {
        self.audio_sink.flush_and_stop();
        self.clipboard_backend.clear_session_state();
        self.local_clipboard_dirty = false;
    }

    /// Drains all queued [`HostWorkIntent`]s and any WebAuthn RP ID banner action
    /// from `launcher`, routing each to the host's background worker lane or local
    /// runtime state, and keeps `launcher.work_ui.webauthn_state()` synchronized.
    /// Never falls back to GameStream.
    pub fn drain_intents(
        &mut self,
        launcher: &mut Launcher,
        hosts: &mut Hosts,
        client_display: ClientDisplay,
    ) -> bool {
        let mut changed = false;
        if let Some(action) = launcher.work_ui.take_webauthn_action()
            && self.handle_webauthn_banner_action(action, launcher)
        {
            changed = true;
        }
        let intents = launcher.take_work_intents();
        if !intents.is_empty() {
            changed = true;
            for HostWorkIntent { host: id, intent } in intents {
                self.dispatch_intent(id, intent, launcher, hosts, client_display);
            }
        }
        if self.sync_webauthn_banner(launcher) {
            changed = true;
        }
        changed
    }

    /// Routes one [`WebAuthnBannerAction`] (`Approve` / `Cancel`) from the
    /// `desktop-ui` RP ID confirmation banner directly into the active runtime.
    pub fn handle_webauthn_banner_action(
        &mut self,
        action: WebAuthnBannerAction,
        launcher: &mut Launcher,
    ) -> bool {
        let changed = match (self.runtime.as_mut(), action) {
            (Some(rt), WebAuthnBannerAction::Approve { ceremony_id }) => {
                rt.handle_webauthn_approve(ceremony_id)
            }
            (Some(rt), WebAuthnBannerAction::Cancel { ceremony_id }) => {
                rt.handle_webauthn_cancel(ceremony_id)
            }
            (None, _) => false,
        };
        let synced = self.sync_webauthn_banner(launcher);
        changed || synced
    }

    fn sync_webauthn_banner(&self, launcher: &mut Launcher) -> bool {
        let desired = self
            .runtime
            .as_ref()
            .map_or(CeremonyState::Idle, |rt| rt.webauthn_state().clone());
        if launcher.work_ui.webauthn_state() != &desired {
            launcher.work_ui.set_webauthn_state(desired);
            true
        } else {
            false
        }
    }

    fn sync_webauthn_access(&mut self, host_id: u64, hosts: &Hosts) {
        let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) else {
            return;
        };
        let capability = self
            .hosts
            .get(&host_id)
            .is_some_and(|entry| entry.extras.capabilities.security_key);
        let granted = hosts
            .get(host_id)
            .and_then(|h| h.native.work.as_ref())
            .is_some_and(|work| work.grants.has_peripheral(PeripheralClass::SecurityKey));
        rt.sync_webauthn_policy(granted, capability);
    }

    pub fn dispatch_intent(
        &mut self,
        host_id: u64,
        intent: nightjar_desktop_ui::ui::work::WorkIntent,
        launcher: &mut Launcher,
        hosts: &mut Hosts,
        client_display: ClientDisplay,
    ) {
        if !hosts.offers_workstation_control(host_id) {
            if let Some(host) = hosts.get_mut(host_id) {
                host.native.work = None;
            }
            launcher.toast("This PC does not currently offer Work control.");
            return;
        }
        let Some(work_snapshot) = hosts
            .get(host_id)
            .and_then(|h| h.native.work.clone())
        else {
            if matches!(intent, nightjar_desktop_ui::ui::work::WorkIntent::RefreshStatus) {
                let _ = hosts.refresh_workstation_status(host_id);
            }
            return;
        };

        let entry = self.hosts.entry(host_id).or_default();
        let active_ticket = entry.ticket.as_ref();
        let presentation_id = self
            .runtime
            .as_ref()
            .filter(|rt| rt.host_id() == host_id)
            .map_or(1, |rt| rt.stamp().presentation.raw());
        let ctx = DispatchContext {
            work: &work_snapshot,
            attachment_token: active_ticket.map(|t| t.attachment_token.as_str()),
            attachment_generation: active_ticket.map(|t| t.generation),
            presentation_id,
            client_display,
        };

        match translate_intent(&mut entry.request_ids, &ctx, intent) {
            DispatchedWorkAction::Api(api) => {
                let dispatched = self.send_api_request(host_id, api, hosts);
                if !dispatched && let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    apply_error(work, "Could not reach this PC's workstation worker.");
                }
            }
            DispatchedWorkAction::Local(local) => {
                self.apply_local_action(host_id, local, launcher, hosts);
            }
            DispatchedWorkAction::RefusedLocally(message) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.status_notice = Some(message.clone());
                }
                launcher.toast(message);
            }
        }
    }

    fn send_api_request(&self, host_id: u64, request: WorkApiRequest, hosts: &mut Hosts) -> bool {
        match request {
            WorkApiRequest::RefreshStatus => hosts.refresh_workstation_status(host_id),
            WorkApiRequest::Session(req) => hosts.workstation_session_async(host_id, req),
            WorkApiRequest::Viewers(req) => hosts.workstation_viewers_async(host_id, req),
            WorkApiRequest::Displays(req) => hosts.workstation_displays_async(host_id, req),
            WorkApiRequest::Apps(req) => hosts.workstation_apps_async(host_id, req),
            WorkApiRequest::Manage(req) => hosts.workstation_manage_async(host_id, req),
            WorkApiRequest::Browser(req) => hosts.workstation_browser_async(host_id, req),
        }
    }

    fn apply_local_action(
        &mut self,
        host_id: u64,
        action: WorkLocalAction,
        launcher: &mut Launcher,
        hosts: &mut Hosts,
    ) {
        match action {
            WorkLocalAction::SwitchPresentation(mode) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.presentation = mode;
                }
                if let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) {
                    rt.switch_presentation(mode);
                }
            }
            WorkLocalAction::SelectActiveDisplay { display_id } => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.active_display_id = Some(display_id);
                }
                if let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) {
                    rt.switch_presentation(
                        nightjar_desktop_ui::ui::work::PresentationMode::SingleMonitor {
                            display_id,
                        },
                    );
                }
            }
            WorkLocalAction::ReleaseInput => {
                if let Some(rt) = self.runtime.as_mut() {
                    let _ = rt.handle_release_input(&mut self.video_sink);
                    let _ = self.video_sink.flush_to_windows(rt.windows_mut());
                }
                self.flush_local_media_teardown();
                launcher.toast("Workstation input released locally.");
            }
            WorkLocalAction::TogglePinApp { app_id, pinned } => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                    && let Some(app) = work.apps.iter_mut().find(|a| a.app_id == app_id)
                {
                    app.pinned = pinned;
                }
            }
            WorkLocalAction::SetPeripheralRemembered {
                peripheral_id,
                remembered,
            } => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                    && let Some(dev) = work.peripherals.iter_mut().find(|p| p.id == peripheral_id)
                {
                    dev.remembered = remembered;
                }
            }
            WorkLocalAction::SetClipboardRead(enabled) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.device_settings.clipboard_read_enabled =
                        enabled && work.grants.can_clipboard_read();
                }
                self.sync_clipboard_access(host_id, hosts);
            }
            WorkLocalAction::SetClipboardWrite(enabled) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.device_settings.clipboard_write_enabled =
                        enabled && work.grants.can_clipboard_write();
                }
                self.sync_clipboard_access(host_id, hosts);
            }
            WorkLocalAction::SetNotifications(enabled) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.device_settings.notifications_enabled =
                        enabled && work.grants.control && work.grants.notifications;
                }
            }
            WorkLocalAction::SetRememberIdentitiesOptIn(enabled) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.device_settings.remember_identities_opt_in = enabled;
                }
            }
            WorkLocalAction::AcceptFileOffer { offer_id } => {
                if let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) {
                    let _ = rt.media_clipboard_mut().accept_file_offer(offer_id);
                }
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                    && let Some(offer) = work.file_offers.iter_mut().find(|o| o.offer_id == offer_id)
                {
                    offer.accepted = true;
                }
            }
            WorkLocalAction::DeclineFileOffer { offer_id } => {
                if let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) {
                    let _ = rt.media_clipboard_mut().decline_file_offer(offer_id);
                }
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.file_offers.retain(|o| o.offer_id != offer_id);
                }
            }
            WorkLocalAction::SetQualityMode(mode) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.quality_mode = mode;
                }
            }
            WorkLocalAction::SetBatterySaver(enabled) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.battery_saver = enabled;
                }
            }
            WorkLocalAction::SetResourceProfile(profile) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.resource_profile = profile;
                }
            }
            WorkLocalAction::ApplyCustomResourceCaps(caps) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.custom_caps = caps;
                }
            }
            WorkLocalAction::RunConnectionDiagnostics => {
                let _ = hosts.refresh_workstation_status(host_id);
            }
            WorkLocalAction::RestoreWorkspace { .. }
            | WorkLocalAction::CreateAppShortcut { .. }
            | WorkLocalAction::ApplySavedLayout { .. }
            | WorkLocalAction::BrowseSharedFolder { .. }
            | WorkLocalAction::ToggleDriveMount { .. }
            | WorkLocalAction::ResumeTransfer { .. }
            | WorkLocalAction::CancelTransfer { .. } => {
                let _ = hosts.refresh_workstation_status(host_id);
            }
        }
    }

    fn sync_clipboard_access(&mut self, host_id: u64, hosts: &Hosts) {
        let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) else {
            return;
        };
        let Some(work) = hosts.get(host_id).and_then(|h| h.native.work.as_ref()) else {
            rt.media_clipboard_mut()
                .teardown_with_backend(self.clipboard_backend.as_mut());
            self.local_clipboard_dirty = false;
            return;
        };
        let access = nightjar_core::work_clipboard::Access {
            read: work.device_settings.clipboard_read_enabled && work.grants.can_clipboard_read(),
            write: work.device_settings.clipboard_write_enabled && work.grants.can_clipboard_write(),
            files_read: work.grants.can_files_read(),
            files_write: work.grants.can_files_write(),
        };
        rt.sync_clipboard_grant(access);
        if !access.read && !access.write {
            self.clipboard_backend.clear_session_state();
            self.local_clipboard_dirty = false;
        }
    }

    /// Processes a [`WorkstationEvent`] answered by a background host worker.
    pub fn handle_event(
        &mut self,
        host_id: u64,
        reply: WorkstationEvent,
        launcher: &mut Launcher,
        hosts: &mut Hosts,
    ) {
        let offered = hosts.offers_workstation_control(host_id);
        let local_name = device_name();

        match reply {
            WorkstationEvent::Status(Ok(status)) => {
                let entry = self.hosts.entry(host_id).or_default();
                entry.extras.capabilities = status.capabilities;
                let next = {
                    let prev = hosts.get(host_id).and_then(|h| h.native.work.as_ref());
                    project_if_offered(offered, Some(&status), prev, &entry.extras, &local_name)
                };
                if let Some(host) = hosts.get_mut(host_id) {
                    host.native.work = next;
                }
                // If the host ended or blocked the workstation while we had a live runtime, tear down immediately.
                let live_phase = hosts
                    .get(host_id)
                    .and_then(|h| h.native.work.as_ref())
                    .map(|w| w.phase);
                if self.runtime.as_ref().is_some_and(|rt| rt.host_id() == host_id) {
                    match live_phase {
                        Some(WorkSessionPhase::Ended) => {
                            if let Some(mut rt) = self.runtime.take() {
                                let _ = rt.handle_host_ended(&mut self.video_sink);
                            }
                            self.flush_local_media_teardown();
                            if let Some(entry) = self.hosts.get_mut(&host_id) {
                                entry.ticket = None;
                                entry.extras.local_role = None;
                            }
                        }
                        Some(WorkSessionPhase::Blocked) => {
                            if let Some(mut rt) = self.runtime.take() {
                                let _ = rt.handle_revocation(
                                    LossReason::IsolationLost,
                                    &mut self.video_sink,
                                );
                            }
                            self.flush_local_media_teardown();
                            if let Some(entry) = self.hosts.get_mut(&host_id) {
                                entry.ticket = None;
                                entry.extras.local_role = None;
                            }
                        }
                        _ => {
                            self.sync_clipboard_access(host_id, hosts);
                            self.sync_webauthn_access(host_id, hosts);
                        }
                    }
                }
                self.sync_webauthn_banner(launcher);
            }
            WorkstationEvent::Status(Err(err)) => {
                // STRICT GATE: If status fails, clear `host.native.work` when not yet populated,
                // or surface the truthful error without falling back.
                if !offered {
                    if let Some(host) = hosts.get_mut(host_id) {
                        host.native.work = None;
                    }
                } else if let Some(host) = hosts.get_mut(host_id)
                    && let Some(work) = host.native.work.as_mut()
                {
                    apply_error(work, &err);
                }
            }
            WorkstationEvent::Session { action, result } => match result {
                Ok(SessionReply::Ticket { ticket, .. }) => {
                    self.handle_session_ticket(host_id, action, ticket, launcher, hosts);
                }
                Ok(SessionReply::Refused { reason, message, .. }) => {
                    if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                        apply_refusal(work, reason, &message);
                    }
                    if reason == RefusalReason::StaleAttachment {
                        self.teardown_host_session(host_id, Some(LossReason::Revoked));
                        self.sync_webauthn_banner(launcher);
                    }
                    let toast = if message.trim().is_empty() {
                        projection::default_refusal_message(reason).to_owned()
                    } else {
                        message
                    };
                    launcher.toast(toast);
                }
                Ok(SessionReply::Unknown) => {
                    let msg = "The host returned an unrecognized workstation session reply.";
                    if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                        apply_error(work, msg);
                    }
                    launcher.toast(msg);
                }
                Err(err) => {
                    if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                        apply_error(work, &err);
                    }
                    launcher.toast(err);
                }
            },
            WorkstationEvent::Displays(Ok(displays)) => {
                let displays_clone = displays.clone();
                let entry = self.hosts.entry(host_id).or_default();
                entry.extras.displays = Some(displays);
                self.reproject_from_extras(host_id, hosts);
                self.reconcile_monitor_surfaces(host_id, &displays_clone);
            }
            WorkstationEvent::Displays(Err(err)) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    apply_error(work, &err);
                }
            }
            WorkstationEvent::Apps(Ok(apps)) => {
                let entry = self.hosts.entry(host_id).or_default();
                entry.extras.apps = Some(apps);
                self.reproject_from_extras(host_id, hosts);
            }
            WorkstationEvent::Apps(Err(err)) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    apply_error(work, &err);
                }
            }
            WorkstationEvent::Viewers(Ok(viewers)) => {
                let entry = self.hosts.entry(host_id).or_default();
                entry.extras.viewers = Some(viewers);
                self.reproject_from_extras(host_id, hosts);
            }
            WorkstationEvent::Viewers(Err(err)) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    apply_error(work, &err);
                }
            }
            WorkstationEvent::Manage(Ok(manage)) => {
                let entry = self.hosts.entry(host_id).or_default();
                entry.extras.manage = Some(manage);
                self.reproject_from_extras(host_id, hosts);
            }
            WorkstationEvent::Manage(Err(err)) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    apply_error(work, &err);
                }
            }
            WorkstationEvent::Browser(Ok(_)) => {
                let _ = hosts.refresh_workstation_status(host_id);
            }
            WorkstationEvent::Browser(Err(err)) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    apply_error(work, &err);
                }
            }
        }
    }

    fn handle_session_ticket(
        &mut self,
        host_id: u64,
        action: SessionAction,
        ticket: AttachmentTicket,
        launcher: &mut Launcher,
        hosts: &mut Hosts,
    ) {
        // Disconnect / Handoff / Restart / End tear down the current local runtime cleanly.
        // For Handoff, the host releases control and returns the retired visit as a
        // 'released' acknowledgement so another device can take control; never dial it.
        if matches!(
            action,
            SessionAction::Disconnect {}
                | SessionAction::Handoff {}
                | SessionAction::Restart { .. }
                | SessionAction::End { .. }
        ) {
            if let Some(mut rt) = self.runtime.take() {
                match action {
                    SessionAction::Disconnect {} => {
                        let _ = rt.handle_disconnect(&mut self.video_sink);
                    }
                    SessionAction::Handoff {} => {
                        let _ = rt.handle_handoff(&mut self.video_sink);
                    }
                    SessionAction::Restart { .. } | SessionAction::End { .. } => {
                        let _ = rt.handle_host_ended(&mut self.video_sink);
                    }
                    _ => {}
                }
            }
            self.flush_local_media_teardown();
            self.sync_webauthn_banner(launcher);
            if let Some(entry) = self.hosts.get_mut(&host_id) {
                entry.ticket = None;
                entry.extras.local_role = None;
            }
            let _ = hosts.refresh_workstation_status(host_id);
            return;
        }

        // Start, Resume, or Watch: open WorkSessionRuntime and dial the live
        // mutual-TLS 1.3 ALPN `rubylight-work/1` endpoint bound to this ticket.
        if let Some(mut old) = self.runtime.take() {
            let _ = old.handle_disconnect(&mut self.video_sink);
        }
        self.flush_local_media_teardown();

        let (Some(identity), Some(host)) = (hosts.identity().cloned(), hosts.get(host_id)) else {
            launcher.toast("Client identity or paired PC is unavailable.");
            return;
        };
        let record = host.connect_record();
        match WorkSessionRuntime::connect_from_ticket(
            host_id,
            ticket.clone(),
            &record,
            &identity,
            SdlWindowBackend::new(),
        ) {
            Ok(mut rt) => {
                // Request playback audio route on attach (negotiated on the host only if granted).
                let _ = rt.begin_audio(AudioDirection::Playback);
                let role = projection::map_role(ticket.role);
                let can_control = role == WorkRole::Control;
                let entry = self.hosts.entry(host_id).or_default();
                entry.ticket = Some(ticket.clone());
                entry.extras.local_role = Some(role);
                entry.extras.status_notice = None;
                let fetches = build_post_attach_fetches(
                    &mut entry.request_ids,
                    &ticket.attachment_token,
                    ticket.generation,
                    can_control,
                );
                self.runtime = Some(rt);
                self.sync_clipboard_access(host_id, hosts);
                self.sync_webauthn_access(host_id, hosts);
                self.sync_webauthn_banner(launcher);
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.status_notice = None;
                }
                let _ = hosts.refresh_workstation_status(host_id);
                for fetch in fetches {
                    let _ = self.send_api_request(host_id, fetch, hosts);
                }
            }
            Err(err) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    apply_error(work, &err);
                }
                launcher.toast(err);
            }
        }
    }

    fn reproject_from_extras(&mut self, host_id: u64, hosts: &mut Hosts) {
        let Some(entry) = self.hosts.get(&host_id) else {
            return;
        };
        let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) else {
            return;
        };
        if let Some(displays) = &entry.extras.displays {
            work.displays = displays
                .displays
                .iter()
                .enumerate()
                .map(|(i, d)| projection::work_display_to_entry(d, i))
                .collect();
        }
        if let Some(apps) = &entry.extras.apps {
            let existing: BTreeMap<u64, _> = work
                .apps
                .iter()
                .map(|a| (a.app_id, (a.name.clone(), a.category.clone(), a.pinned)))
                .collect();
            work.apps = apps
                .apps
                .iter()
                .map(|a| {
                    let (name, category, pinned) = existing
                        .get(&a.app_id)
                        .cloned()
                        .unwrap_or_else(|| (format!("App #{}", a.app_id), "Workstation".into(), false));
                    nightjar_desktop_ui::ui::work::WorkAppEntry {
                        app_id: a.app_id,
                        name,
                        category,
                        pinned,
                        state: match a.state {
                            nightjar_core::http::native_api::workstation::AppState::Closed => {
                                nightjar_desktop_ui::ui::work::AppLaunchState::Closed
                            }
                            nightjar_core::http::native_api::workstation::AppState::Preparing => {
                                nightjar_desktop_ui::ui::work::AppLaunchState::Preparing
                            }
                            nightjar_core::http::native_api::workstation::AppState::Running => {
                                nightjar_desktop_ui::ui::work::AppLaunchState::Running
                            }
                            _ => nightjar_desktop_ui::ui::work::AppLaunchState::Uncertain,
                        },
                        presentation: a.presentation,
                        handoff: nightjar_desktop_ui::ui::work::AppHandoffPolicy::SeparateInstanceOnly,
                        can_create_shortcut: true,
                    }
                })
                .collect();
        }
        if let Some(viewers) = &entry.extras.viewers {
            let local_name = device_name();
            work.viewers = viewers
                .viewers
                .iter()
                .map(|v| nightjar_desktop_ui::ui::work::WorkMember {
                    visit_id: v.visit,
                    device: v.device.clone(),
                    role: projection::map_role(v.role),
                    is_self: entry.extras.local_role == Some(WorkRole::Viewer)
                        && !local_name.is_empty()
                        && v.device == local_name,
                    since_label: if v.since_unix_ms == 0 {
                        String::new()
                    } else {
                        "Connected".to_owned()
                    },
                })
                .collect();
            work.sharing_active = !work.viewers.is_empty();
        }
        if let Some(manage) = &entry.extras.manage {
            work.processes = manage
                .processes
                .iter()
                .map(|p| {
                    let kind = match p.kind {
                        nightjar_core::http::native_api::workstation::ProcessKind::Worker => {
                            nightjar_desktop_ui::ui::work::WorkProcessKind::Worker
                        }
                        _ => nightjar_desktop_ui::ui::work::WorkProcessKind::App,
                    };
                    nightjar_desktop_ui::ui::work::WorkProcessEntry {
                        pid: p.pid,
                        created_unix_ms: p.created_unix_ms,
                        label: format!("Work process (PID {})", p.pid),
                        kind,
                        cpu_pct: 0.0,
                        memory_mib: 0,
                        can_terminate: work.grants.can_control()
                            && kind == nightjar_desktop_ui::ui::work::WorkProcessKind::App,
                    }
                })
                .collect();
            work.peripherals = manage
                .peripherals
                .iter()
                .filter_map(|p| {
                    let class = projection::map_peripheral_class(p.class)?;
                    Some(nightjar_desktop_ui::ui::work::WorkPeripheralDevice {
                        id: p.id,
                        class,
                        name: format!("{} #{}", class.label(), p.id),
                        attached: p.attached,
                        active_recording: p.attached && class.is_recording_class(),
                        remembered: false,
                    })
                })
                .collect();
            work.recording_active = work
                .peripherals
                .iter()
                .any(|p| p.attached && p.class.is_recording_class());
            work.terminal = match manage.terminal {
                Some(t) => nightjar_desktop_ui::ui::work::WorkTerminalState {
                    running: true,
                    app_id: Some(t.app_id),
                    note: Some(format!("Running (app #{})", t.app_id)),
                },
                None => Default::default(),
            };
        }
    }

    /// Tears down any active runtime for `host_id` (e.g. host offline, unpaired, or revoked).
    pub fn teardown_host_session(&mut self, host_id: u64, loss: Option<LossReason>) {
        if self.runtime.as_ref().is_some_and(|rt| rt.host_id() == host_id)
            && let Some(mut rt) = self.runtime.take()
        {
            if let Some(reason) = loss {
                let _ = rt.handle_revocation(reason, &mut self.video_sink);
            } else {
                let _ = rt.handle_disconnect(&mut self.video_sink);
            }
            self.flush_local_media_teardown();
        }
        if let Some(entry) = self.hosts.get_mut(&host_id) {
            entry.ticket = None;
            entry.extras.local_role = None;
        }
    }

    /// Pumps the live TLS `Channels` non-blockingly each launcher frame when attached:
    /// drains up to `MAX_CHANNEL_POLLS_PER_TICK` records (including `RWVD` video datagrams),
    /// delivers fresh 5 ms playback PCM to the dedicated SDL3 audio stream, synchronizes
    /// live OS clipboard within active grants, and presents dirty/cleared SDL3 windows.
    ///
    /// Returns `true` when session lifecycle state changed (e.g. connection lost teardown).
    pub fn poll_runtime(&mut self) -> bool {
        let Some(rt) = self.runtime.as_mut() else {
            return false;
        };
        let mut state_changed = false;
        let mut torn_down = false;
        for _ in 0..MAX_CHANNEL_POLLS_PER_TICK {
            match rt.poll_channels_or_teardown(&mut self.video_sink) {
                Ok(Some(ev)) => {
                    if matches!(
                        ev,
                        ChannelEvent::Bound(_)
                            | ChannelEvent::Stopped(_)
                            | ChannelEvent::Refused(_)
                    ) || matches!(
                        ev,
                        ChannelEvent::Received(ref route) if route.service() == Service::WebAuthn
                    ) {
                        state_changed = true;
                    }
                }
                Ok(None) => break,
                Err(_) => {
                    torn_down = true;
                    break;
                }
            }
        }
        if torn_down {
            let host_id = self.runtime.as_ref().map(|r| r.host_id());
            self.runtime = None;
            self.flush_local_media_teardown();
            if let Some(host_id) = host_id
                && let Some(entry) = self.hosts.get_mut(&host_id)
            {
                entry.ticket = None;
                entry.extras.local_role = None;
            }
            return true;
        }

        if let Some(rt) = self.runtime.as_mut() {
            if rt.poll_webauthn() {
                state_changed = true;
            }
            let _ = rt.drain_audio_to_sink(Instant::now(), self.audio_sink.as_mut());
            let local_clip = std::mem::take(&mut self.local_clipboard_dirty);
            rt.sync_clipboard_with_os(self.clipboard_backend.as_mut(), local_clip);
            let _ = self.video_sink.flush_to_windows(rt.windows_mut());
        }
        state_changed
    }

    /// Flushes any dirty decoded Work frames or pending opaque-black clears onto
    /// the active multi-window SDL3 surfaces. Returns the count of presented surfaces.
    pub fn render_surfaces(&mut self) -> usize {
        let Some(rt) = self.runtime.as_mut() else {
            return 0;
        };
        self.video_sink.flush_to_windows(rt.windows_mut())
    }

    /// Intercepts SDL3 events targeting auxiliary Work surface windows only (plus
    /// non-consuming observation of `SDL_EVENT_CLIPBOARD_UPDATE` when a Work session
    /// is active). Returns `true` when the event was consumed by a managed Work surface
    /// window so the launcher/GameStream window never processes it.
    pub fn handle_sdl_event(&mut self, event: &SDL_Event) -> bool {
        let Some(rt) = self.runtime.as_mut() else {
            return false;
        };
        // SAFETY: SDL_Event union fields matched strictly by `event.r#type`.
        let kind = SDL_EventType(unsafe { event.r#type });
        if kind == SDL_EVENT_CLIPBOARD_UPDATE {
            if rt.is_active() && rt.media_clipboard().access().write {
                self.local_clipboard_dirty = true;
            }
            return false;
        }
        if rt.windows().backend().open_count() == 0 {
            return false;
        }
        let mut soft_torn_down = false;
        // SAFETY: SDL_Event union fields matched strictly by `event.r#type`.
        let consumed = unsafe {
            match kind {
                SDL_EVENT_WINDOW_RESIZED
                | SDL_EVENT_WINDOW_MINIMIZED
                | SDL_EVENT_WINDOW_CLOSE_REQUESTED
                | SDL_EVENT_WINDOW_FOCUS_GAINED
                | SDL_EVENT_WINDOW_FOCUS_LOST => {
                    let sdl_id = event.window.windowID.0;
                    let Some(handle) = rt.windows().backend().handle_for_sdl_window_id(sdl_id)
                    else {
                        return false;
                    };
                    let Some(surface) = rt.windows().surface_for_handle(handle) else {
                        return true;
                    };
                    match kind {
                        SDL_EVENT_WINDOW_RESIZED => {
                            let w = event.window.data1.max(1) as u32;
                            let h = event.window.data2.max(1) as u32;
                            rt.handle_window_resize(surface, w, h);
                        }
                        SDL_EVENT_WINDOW_MINIMIZED => {
                            rt.handle_window_minimize(surface);
                        }
                        SDL_EVENT_WINDOW_CLOSE_REQUESTED => {
                            rt.handle_window_close(surface);
                        }
                        SDL_EVENT_WINDOW_FOCUS_GAINED => {
                            rt.handle_window_focus(surface);
                        }
                        SDL_EVENT_WINDOW_FOCUS_LOST => {
                            let _ = rt.handle_focus_loss(&mut self.video_sink);
                            let _ = self.video_sink.flush_to_windows(rt.windows_mut());
                            soft_torn_down = true;
                        }
                        _ => {}
                    }
                    true
                }
                SDL_EVENT_KEY_DOWN | SDL_EVENT_KEY_UP => {
                    let sdl_id = event.key.windowID.0;
                    if rt
                        .windows()
                        .backend()
                        .handle_for_sdl_window_id(sdl_id)
                        .is_none()
                    {
                        return false;
                    }
                    if rt
                        .handle_sdl_key(
                            event.key.scancode,
                            event.key.r#mod,
                            kind == SDL_EVENT_KEY_DOWN,
                            event.key.repeat,
                            &mut self.video_sink,
                        )
                        .is_some()
                    {
                        let _ = self.video_sink.flush_to_windows(rt.windows_mut());
                        soft_torn_down = true;
                    }
                    true
                }
                SDL_EVENT_MOUSE_MOTION => {
                    let sdl_id = event.motion.windowID.0;
                    let Some(handle) = rt.windows().backend().handle_for_sdl_window_id(sdl_id)
                    else {
                        return false;
                    };
                    if let Some(surface) = rt.windows().surface_for_handle(handle) {
                        rt.handle_sdl_pointer(
                            surface,
                            event.motion.x,
                            event.motion.y,
                            PointerAction::Move,
                        );
                    }
                    true
                }
                SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP => {
                    let sdl_id = event.button.windowID.0;
                    let Some(handle) = rt.windows().backend().handle_for_sdl_window_id(sdl_id)
                    else {
                        return false;
                    };
                    if let (Some(surface), Some(button)) = (
                        rt.windows().surface_for_handle(handle),
                        sdl_mouse_button_to_work(event.button.button),
                    ) {
                        let action = if kind == SDL_EVENT_MOUSE_BUTTON_DOWN {
                            PointerAction::Down(button)
                        } else {
                            PointerAction::Up(button)
                        };
                        rt.handle_sdl_pointer(surface, event.button.x, event.button.y, action);
                    }
                    true
                }
                SDL_EVENT_MOUSE_WHEEL => {
                    let sdl_id = event.wheel.windowID.0;
                    let Some(handle) = rt.windows().backend().handle_for_sdl_window_id(sdl_id)
                    else {
                        return false;
                    };
                    if let Some(surface) = rt.windows().surface_for_handle(handle) {
                        let flipped = event.wheel.direction == SDL_MOUSEWHEEL_FLIPPED;
                        let _ = rt.handle_sdl_wheel(
                            surface,
                            event.wheel.mouse_x,
                            event.wheel.mouse_y,
                            event.wheel.x,
                            event.wheel.y,
                            flipped,
                        );
                    }
                    true
                }
                _ => false,
            }
        };
        if soft_torn_down {
            self.flush_local_media_teardown();
        }
        consumed
    }

    fn reconcile_monitor_surfaces(
        &mut self,
        host_id: u64,
        displays: &nightjar_core::http::native_api::workstation::Displays,
    ) {
        let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id && r.is_active())
        else {
            return;
        };
        if displays.displays.is_empty() {
            return;
        }
        let prev_rev = rt.controller().snapshot().map_or(0, |s| s.revision);
        let revision = displays.revision.max(prev_rev.saturating_add(1));
        let surfaces: Vec<nightjar_policy::workstation::windows::Surface> = displays
            .displays
            .iter()
            .filter(|d| d.id != 0 && d.width > 0 && d.height > 0)
            .map(|d| nightjar_policy::workstation::windows::Surface {
                key: nightjar_policy::workstation::windows::SurfaceKey::new(
                    nightjar_policy::workstation::windows::WindowId::new(d.id),
                    nightjar_policy::workstation::windows::Incarnation::new(
                        displays.generation.max(1),
                    ),
                ),
                kind: nightjar_policy::workstation::windows::SurfaceKind::Monitor,
                parent: None,
                modal: false,
                bounds: nightjar_policy::workstation::windows::Rect {
                    x: d.x,
                    y: d.y,
                    width: d.width,
                    height: d.height,
                },
                scale_pct: d.scale_pct.clamp(50, 500),
            })
            .collect();
        if surfaces.is_empty() {
            return;
        }
        let focused = surfaces.first().map(|s| s.key);
        let snapshot = nightjar_policy::workstation::windows::SurfaceSnapshot {
            stamp: rt.stamp(),
            revision,
            surfaces,
            focused,
        };
        let _ = rt.reconcile_snapshot(snapshot, &mut self.video_sink);
        let _ = self.video_sink.flush_to_windows(rt.windows_mut());
    }

    /// Cleanly shuts down any active Work session runtime, live sinks, and auxiliary
    /// windows before SDL_Quit.
    pub fn shutdown(&mut self) {
        if let Some(mut rt) = self.runtime.take() {
            rt.shutdown_with_sink(&mut self.video_sink);
        }
        self.video_sink.clear_all();
        self.flush_local_media_teardown();
        self.hosts.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use nightjar_core::http::native_api::workstation::{
        CallerStatus, PeripheralClass as WirePeripheral, Status, WORK_ALPN, WorkPhase,
        WorkRole as WireRole, WorkstationCapabilities,
    };
    use nightjar_core::http::{ClientIdentity, HostCapabilities, NativeCapabilities, ServerInfo};
    use nightjar_desktop_ui::ui::work::{PresentationMode, WorkIntent};

    use crate::config::HostRecord;
    use crate::hosts::Reach;

    fn work_status(phase: WorkPhase, ready: bool) -> Status {
        Status {
            revision: 3,
            generation: 7,
            phase,
            ready,
            controller: None,
            viewers: Vec::new(),
            caller: CallerStatus {
                role: WireRole::Control,
                wan: false,
                control: true,
                terminal: false,
                clipboard_read: true,
                clipboard_write: true,
                files_read: false,
                files_write: false,
                notifications: true,
                approval_required: false,
                peripherals: Vec::new(),
            },
            displays: 1,
            apps: 0,
            peripherals_attached: 0,
            telemetry: None,
            capabilities: WorkstationCapabilities::default(),
        }
    }

    fn setup_host(with_work_control: bool) -> (Hosts, u64, Arc<ClientIdentity>) {
        let identity = Arc::new(ClientIdentity::generate().unwrap());
        let record = HostRecord {
            unique_id: "work-pc-1".into(),
            name: "WorkPC".into(),
            address: "127.0.0.1".into(),
            http_port: 47989,
            https_port: 47984,
            server_certificate: Some(identity.certificate_pem().to_owned()),
            ..Default::default()
        };
        let mut hosts = Hosts::without_discovery(vec![record], Arc::new(|| {}));
        hosts.set_identity(Arc::clone(&identity));
        let id = hosts.list[0].id;
        let features = if with_work_control {
            r#"["workstation.control.v1"]"#
        } else {
            r#"[]"#
        };
        let native_caps: NativeCapabilities = serde_json::from_str(&format!(
            r#"{{"api_version":1,"host":{{"name":"WorkPC","version":"8","unique_id":"work-pc-1"}},"features":{features},"permissions":{{"list":true,"view":true,"launch":true,"host_control":true}}}}"#
        ))
        .unwrap();
        let mut info = ServerInfo::parse(
            include_str!("../../../app/src/test/resources/protocol/rubylight-30-serverinfo.xml"),
            47989,
        )
        .unwrap();
        info.paired = true;
        info.unique_id = "work-pc-1".into();
        info.hostname = "WorkPC".into();
        info.capabilities = HostCapabilities::from_server_info_xml(include_str!(
            "../../../app/src/test/resources/protocol/rubylight-30-serverinfo.xml"
        ))
        .unwrap()
        .with_native(&native_caps);
        hosts.list[0].reach = Reach::Online;
        hosts.list[0].info = Some(info);
        hosts.list[0].native.capabilities = Some(native_caps);
        (hosts, id, identity)
    }

    fn test_launcher() -> Launcher {
        Launcher::new(
            crate::config::Settings::default(),
            crate::config::Profiles::default(),
            crate::shortcuts::Shortcuts::default(),
            crate::stream::Display {
                width: 1920,
                height: 1080,
                refresh_hz: 60.0,
                refresh_reported: true,
            },
        )
    }

    #[test]
    fn offers_workstation_control_and_status_gate_preserve_truthful_placeholder() {
        let (mut hosts_no_cap, id_no_cap, _) = setup_host(false);
        assert!(!hosts_no_cap.offers_workstation_control(id_no_cap));
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();

        // Even if a status event arrives, without Feature::WorkstationControl host.native.work stays None.
        coord.handle_event(
            id_no_cap,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Ended, true))),
            &mut launcher,
            &mut hosts_no_cap,
        );
        assert!(hosts_no_cap.get(id_no_cap).unwrap().native.work.is_none());

        // With Feature::WorkstationControl + successful status, host.native.work is populated.
        let (mut hosts, id, _) = setup_host(true);
        assert!(hosts.offers_workstation_control(id));
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );
        let work = hosts.get(id).unwrap().native.work.as_ref().expect("projected");
        assert_eq!(work.generation, 7);
        assert_eq!(work.phase, WorkSessionPhase::Active);
    }

    #[test]
    fn coordinator_handles_refusal_error_ticket_and_disconnect_truthfully() {
        let (mut hosts, id, _) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();

        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Ended, true))),
            &mut launcher,
            &mut hosts,
        );

        // Structured refusal surfaces truthfully without opening a runtime.
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                action: SessionAction::Start {},
                result: Ok(SessionReply::Refused {
                    request_id: 1,
                    reason: RefusalReason::ApprovalRequired,
                    message: "Approve this device on the PC first.".into(),
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(!coord.has_active_session());
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .status_notice
                .as_deref(),
            Some("Approve this device on the PC first.")
        );

        // HTTP error surfaces truthfully without fallback.
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                action: SessionAction::Start {},
                result: Err("Host returned HTTP 503".into()),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(!coord.has_active_session());
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .status_notice
                .as_deref(),
            Some("Host returned HTTP 503")
        );

        // Unreachable Work TLS port surfaces a truthful error in WorkHostState
        // without opening a session or falling back to GameStream.
        let closed_port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let unreachable_ticket = AttachmentTicket {
            attachment_token: "unreachable_work_token".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: closed_port,
        };
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 2,
                    ticket: unreachable_ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(!coord.has_active_session());
        let notice = hosts
            .get(id)
            .unwrap()
            .native
            .work
            .as_ref()
            .unwrap()
            .status_notice
            .as_deref()
            .expect("truthful TLS dial error notice");
        assert!(notice.contains("Work TLS 1.3 connection failed"));
        assert!(!notice.contains("unreachable_work_token"));

        // Valid ticket against a live loopback TLS 1.3 Work server attaches Channels.
        let identity = hosts.identity().unwrap().clone();
        let server = nightjar_core::work_connection::loopback::LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![nightjar_core::work_connection::ALPN.to_vec()],
        )
        .unwrap();
        let live_port = server.port();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport("live_work_token_1", 7, std::time::Duration::from_secs(5))
                .expect("loopback TLS 1.3 accept");
            let _ = done_rx.recv();
            transport.close();
        });

        let ticket = AttachmentTicket {
            attachment_token: "live_work_token_1".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: live_port,
        };
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 3,
                    ticket: ticket.clone(),
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(coord.has_active_session());
        assert!(
            coord
                .runtime
                .as_ref()
                .is_some_and(WorkSessionRuntime::has_live_channels)
        );

        // Switching presentation mode updates WorkHostState without ending the session.
        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };
        coord.dispatch_intent(
            id,
            WorkIntent::SwitchPresentation(PresentationMode::AppWindows),
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert!(coord.has_active_session());
        assert_eq!(
            hosts.get(id).unwrap().native.work.as_ref().unwrap().presentation,
            PresentationMode::AppWindows
        );

        // Disconnect tears down the runtime cleanly.
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                action: SessionAction::Disconnect {},
                result: Ok(SessionReply::Ticket {
                    request_id: 4,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(!coord.has_active_session());
        let _ = done_tx.send(());
        server_thread.join().unwrap();
    }

    #[test]
    fn coordinator_handoff_tears_down_runtime_without_dialing_released_ticket() {
        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();

        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );

        let server = nightjar_core::work_connection::loopback::LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![nightjar_core::work_connection::ALPN.to_vec()],
        )
        .unwrap();
        let live_port = server.port();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport("handoff_live_tok", 7, std::time::Duration::from_secs(5))
                .expect("loopback TLS 1.3 accept");
            let _ = done_rx.recv();
            transport.close();
        });

        let ticket = AttachmentTicket {
            attachment_token: "handoff_live_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: live_port,
        };
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(coord.has_active_session());

        // Host answers Handoff with the retired visit as a 'released' ticket ack;
        // coordinator must tear down locally and NEVER attempt to dial it.
        let released_ack = AttachmentTicket {
            attachment_token: "released".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: 0,
        };
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                action: SessionAction::Handoff {},
                result: Ok(SessionReply::Ticket {
                    request_id: 2,
                    ticket: released_ack,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(!coord.has_active_session());
        assert!(coord.hosts.get(&id).is_some_and(|h| h.ticket.is_none()));
        assert!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .status_notice
                .is_none(),
            "handoff teardown must not produce a dial error notice"
        );

        let _ = done_tx.send(());
        server_thread.join().unwrap();
    }

    #[test]
    fn coordinator_persistent_sinks_decode_drain_audio_sync_clipboard_and_wipe_on_release_and_disconnect()
    {
        use std::sync::Mutex;

        #[derive(Default)]
        struct SpyAudioState {
            active: bool,
            blocks: u64,
            flushes: u64,
        }
        struct SpyAudio(Arc<Mutex<SpyAudioState>>);
        impl WorkAudioSink for SpyAudio {
            fn set_active(&mut self, active: bool) -> Result<(), String> {
                let mut g = self.0.lock().unwrap();
                g.active = active;
                if !active {
                    g.flushes += 1;
                }
                Ok(())
            }
            fn write_playback_pcm(&mut self, _samples: &[i16]) -> Result<(), String> {
                let mut g = self.0.lock().unwrap();
                g.blocks += 1;
                Ok(())
            }
            fn flush_and_stop(&mut self) {
                let mut g = self.0.lock().unwrap();
                g.active = false;
                g.flushes += 1;
            }
        }

        #[derive(Default)]
        struct SpyClipState {
            os_text: Option<String>,
            sets: u64,
            clears: u64,
        }
        struct SpyClip(Arc<Mutex<SpyClipState>>);
        impl WorkClipboardBackend for SpyClip {
            fn get_text(&self) -> Result<Option<String>, String> {
                Ok(self.0.lock().unwrap().os_text.clone())
            }
            fn set_text(&mut self, text: &str) -> Result<(), String> {
                let mut g = self.0.lock().unwrap();
                g.os_text = Some(text.to_owned());
                g.sets += 1;
                Ok(())
            }
            fn clear_session_state(&mut self) {
                self.0.lock().unwrap().clears += 1;
            }
        }

        let audio_state = Arc::new(Mutex::new(SpyAudioState::default()));
        let clip_state = Arc::new(Mutex::new(SpyClipState::default()));
        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::with_test_io(
            Box::new(SpyAudio(Arc::clone(&audio_state))),
            Box::new(SpyClip(Arc::clone(&clip_state))),
        );
        let mut launcher = test_launcher();

        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );

        let server = nightjar_core::work_connection::loopback::LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![nightjar_core::work_connection::ALPN.to_vec()],
        )
        .unwrap();
        let live_port = server.port();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport("persistent_sink_tok", 7, std::time::Duration::from_secs(5))
                .expect("loopback TLS 1.3 accept");
            let _ = done_rx.recv();
            transport.close();
        });

        let ticket = AttachmentTicket {
            attachment_token: "persistent_sink_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: live_port,
        };
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(coord.has_active_session());

        // Decode a real H.264 frame into the coordinator's persistent SdlWorkVideoSink,
        // stage a playback PCM block and a remote clipboard item, then pump poll_runtime().
        let surf = nightjar_policy::workstation::windows::SurfaceKey::new(
            nightjar_policy::workstation::windows::WindowId::new(10),
            nightjar_policy::workstation::windows::Incarnation::new(1),
        );
        let track = nightjar_core::work_video::Track {
            window: 10,
            incarnation: 1,
            base: 1,
            x: 0,
            y: 0,
            width: 256,
            height: 256,
            scale_pct: 100,
            video_width: 256,
            video_height: 256,
            format: 0x0001,
            colorspace: 1,
            hdr: false,
            packing: 0,
            full_range: false,
        };
        let h264 = include_bytes!("../../desktop-media/tests/fixtures/h264-444-8.bin");
        assert!(coord.video_sink.inner_mut().decode_bitstream(surf, track, 1, true, h264));
        assert_eq!(coord.video_sink.decoded_surface_count(), 1);

        {
            let rt = coord.runtime.as_mut().unwrap();
            let now = Instant::now();
            rt.media_audio_mut().set_playback_enabled(true);
            rt.media_audio_mut()
                .push_playback_block(
                    &vec![5i16; nightjar_desktop_media::workstation::audio::WORK_PLAYBACK_BLOCK_SAMPLES],
                    now,
                    now,
                )
                .unwrap();
            rt.media_clipboard_mut().set_access(nightjar_core::work_clipboard::Access {
                read: true,
                write: true,
                files_read: false,
                files_write: false,
            });
            let rev = rt.media_clipboard().current_revision();
            rt.media_clipboard_mut()
                .accept_remote_item(rev, nightjar_core::work_clipboard::Item::Text("work-copy".into()))
                .unwrap();
        }

        // SDL_EVENT_CLIPBOARD_UPDATE marks local clipboard dirty without consuming launcher event.
        let mut clip_ev: SDL_Event = unsafe { std::mem::zeroed() };
        clip_ev.r#type = SDL_EVENT_CLIPBOARD_UPDATE.0;
        assert!(!coord.handle_sdl_event(&clip_ev));
        assert!(coord.local_clipboard_dirty);

        // poll_runtime drains audio block to spy sink and publishes remote clipboard to OS.
        let _ = coord.poll_runtime();
        assert_eq!(audio_state.lock().unwrap().blocks, 1);
        assert!(audio_state.lock().unwrap().active);
        assert_eq!(clip_state.lock().unwrap().os_text.as_deref(), Some("work-copy"));
        assert_eq!(clip_state.lock().unwrap().sets, 1);

        // ReleaseInput immediately wipes persistent video_sink, flushes audio_sink, and clears clipboard!
        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };
        coord.dispatch_intent(
            id,
            WorkIntent::ReleaseInput,
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert_eq!(coord.video_sink.decoded_surface_count(), 0);
        assert_eq!(coord.video_sink.active_decoder_count(), 0);
        assert!(!audio_state.lock().unwrap().active);
        assert!(audio_state.lock().unwrap().flushes >= 1);
        assert!(clip_state.lock().unwrap().clears >= 1);

        // Server disconnect tears down session cleanly on next poll_runtime.
        let _ = done_tx.send(());
        server_thread.join().unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(3);
        while Instant::now() < deadline && coord.has_active_session() {
            let _ = coord.poll_runtime();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!coord.has_active_session());
    }

    #[test]
    fn coordinator_webauthn_banner_sync_and_actions_end_to_end() {
        use crate::workstation::webauthn::{
            AuthenticatorRequest, BackendOutcome, CTAP2_CMD_GET_ASSERTION, CancelHandle, CborValue,
            WorkWebAuthnBackend, encode_cbor, encode_ctap2_get_assertion_response,
        };
        use nightjar_core::work_connection::{ALPN, Error as WireError, loopback::LoopbackWorkServer};
        use nightjar_core::work_webauthn::Record;
        use std::time::Duration;

        struct InstantSignBackend(Vec<u8>);
        impl WorkWebAuthnBackend for InstantSignBackend {
            fn api_version(&self) -> u32 {
                7
            }
            fn execute(&self, _req: AuthenticatorRequest, _cancel: CancelHandle) -> BackendOutcome {
                BackendOutcome::Signed(self.0.clone())
            }
        }

        let mut ctap2_req = vec![CTAP2_CMD_GET_ASSERTION];
        encode_cbor(
            &CborValue::Map(vec![
                (CborValue::Unsigned(1), CborValue::Text("github.com".into())),
                (CborValue::Unsigned(2), CborValue::Bytes(vec![0x77; 32])),
            ]),
            &mut ctap2_req,
        );
        let ctap2_resp =
            encode_ctap2_get_assertion_response(&[4, 5, 6], &[0xCC; 37], &[0xDD; 64], &[]);

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();

        let mut status = work_status(WorkPhase::Active, true);
        status.caller.peripherals.push(WirePeripheral::SecurityKey);
        status.capabilities.security_key = true;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status)),
            &mut launcher,
            &mut hosts,
        );

        let server = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let live_port = server.port();
        let cid = [0xC1; 16];
        let ctap2_req_srv = ctap2_req.clone();
        let ctap2_resp_srv = ctap2_resp.clone();
        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport("coord_webauthn_tok", 7, Duration::from_secs(5))
                .expect("loopback accept");

            // Handle initial playback/clipboard binds (refuse) until WebAuthn (RWBN kind 10) arrives.
            let mut ch = None;
            for _ in 0..4 {
                let raw = transport.receive().expect("bind request");
                if raw.starts_with(b"RWBN") && raw.get(5) == Some(&10) {
                    transport
                        .respond(|srv, req_bytes, send| -> Result<(), WireError> {
                            let verified = srv.receive("coord_webauthn_tok", 7, req_bytes)?;
                            let (wa, reply) = verified.webauthn([0x88; 16])?;
                            ch = Some(wa);
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                            Ok(())
                        })
                        .unwrap();
                    break;
                } else if raw.starts_with(b"RWBN") {
                    let _ = transport.respond(|srv, req_bytes, _send| -> Result<(), WireError> {
                        let _ = srv.receive("coord_webauthn_tok", 7, req_bytes)?;
                        Err(WireError::Denied)
                    });
                }
            }
            let mut ch = ch.expect("WebAuthn channel bound");

            let req_wire = ch
                .seal(&Record::request(cid, "github.com", 30_000, &ctap2_req_srv).unwrap())
                .unwrap();
            transport.send(&req_wire).unwrap();

            let resp_bytes = transport.receive().expect("WebAuthn response");
            assert!(resp_bytes.starts_with(b"RWWA"));
            assert_eq!(
                ch.open(&resp_bytes).unwrap(),
                Record::response(cid, 0, &ctap2_resp_srv).unwrap()
            );
            transport.close();
        });

        let ticket = AttachmentTicket {
            attachment_token: "coord_webauthn_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: live_port,
        };
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(coord.has_active_session());

        // Inject mock backend and present one frame so owner consent is live.
        {
            let rt = coord.runtime.as_mut().unwrap();
            rt.set_webauthn_backend(Arc::new(InstantSignBackend(ctap2_resp)));
            let surf = nightjar_policy::workstation::windows::Surface {
                key: nightjar_policy::workstation::windows::SurfaceKey::new(
                    nightjar_policy::workstation::windows::WindowId::new(1),
                    nightjar_policy::workstation::windows::Incarnation::new(1),
                ),
                kind: nightjar_policy::workstation::windows::SurfaceKind::Monitor,
                parent: None,
                modal: false,
                bounds: nightjar_policy::workstation::windows::Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
                scale_pct: 100,
            };
            let mut sink = nightjar_desktop_media::workstation::video::NoopVideoSink::default();
            rt.reconcile_snapshot(
                nightjar_policy::workstation::windows::SurfaceSnapshot {
                    stamp: rt.stamp(),
                    revision: 1,
                    surfaces: vec![surf],
                    focused: Some(surf.key),
                },
                &mut sink,
            )
            .unwrap();
            rt.accept_surface_frame(nightjar_policy::workstation::windows::SurfaceFrame {
                stamp: rt.stamp(),
                snapshot_revision: 1,
                surface: surf.key,
                revision: 1,
            })
            .unwrap();
        }

        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };

        // Poll until Request arrives and drain_intents syncs the RP ID banner into launcher.work_ui.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _ = coord.poll_runtime();
            let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
            if matches!(
                launcher.work_ui.webauthn_state(),
                CeremonyState::AwaitingApproval(_)
            ) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(
            launcher.work_ui.webauthn_state(),
            CeremonyState::AwaitingApproval(p)
                if p.ceremony_id == cid
                    && p.message() == "WorkPC is asking for a security key for github.com"
        ));

        // User explicitly clicks "Use security key" -> banner transitions and signed CTAP2 response is sent.
        assert!(coord.handle_webauthn_banner_action(
            WebAuthnBannerAction::Approve { ceremony_id: cid },
            &mut launcher,
        ));
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && launcher.work_ui.webauthn_state() != &CeremonyState::Idle
        {
            let _ = coord.poll_runtime();
            let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(launcher.work_ui.webauthn_state(), &CeremonyState::Idle);
        server_thread.join().unwrap();
    }
}
