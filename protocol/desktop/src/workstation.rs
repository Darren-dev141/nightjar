//! Nightjar Desktop Workstation Mode coordinator: drains `Launcher::take_work_intents()`,
//! tracks per-host idempotent `request_id`s and active `AttachmentTicket`s, projects live
//! `/api/native/v1/workstation/*` snapshots into `Host.native.work`, and manages the
//! active [`WorkSessionRuntime`] and multi-window SDL3 surfaces without affecting the
//! single-window GameStream path.

#![deny(clippy::undocumented_unsafe_blocks)]

mod browser;
pub mod dispatch;
pub mod files;
pub mod present;
pub mod projection;
pub mod runtime;
pub mod webauthn;
pub mod windows;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ffi::CStr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nightjar_core::http::native_api::workstation::{
    AttachmentTicket, ClientDisplay, Displays, FilesOperation, MAX_REAUTHORIZE_VIEWERS,
    PresentationTarget, RefusalReason, SessionAction, SessionReply, SessionRequest,
    ViewersOperation, ViewersRequest, WorkOrientation, WorkRole as WireRole,
};
use nightjar_core::work_clipboard::FileEntry as ClipboardFileEntry;
use nightjar_core::work_connection::{Event as ChannelEvent, Service};
use nightjar_desktop_config::strings::en;
#[cfg(test)]
use nightjar_desktop_media::workstation::audio::NoopWorkMicSource;
use nightjar_desktop_media::workstation::audio::{
    SdlWorkAudioSink, SdlWorkMicSource, WorkAudioSink, WorkMicSource,
};
use nightjar_desktop_media::workstation::clipboard::{
    FileOfferState, PendingFileOffer, SdlWorkClipboard, WorkClipboardBackend,
};
use nightjar_desktop_media::workstation::input::{
    is_release_input_chord, is_sdl_pen_proximity_out, is_synthetic_pen_mouse,
    sdl_mouse_button_to_work, sdl_pen_window_id,
};
use nightjar_desktop_media::workstation::video::WorkVideoSink;
use nightjar_desktop_ui::ui::work::{
    AppLaunchState, HostWorkIntent, PeripheralClass, PresentationMode, WebAuthnBannerAction,
    WorkAttachmentTag, WorkFileOffer, WorkFileOfferState, WorkIntent, WorkRole, WorkSessionPhase,
    WorkToolbar, WorkToolbarState,
};
use nightjar_policy::workstation::{
    LossReason,
    webauthn::CeremonyState,
    windows::{PointerAction, SurfaceKey},
};
use sdl3_sys::everything::*;

use crate::hosts::{Hosts, WorkstationEvent, device_name};
use crate::ui::Launcher;

use self::dispatch::{
    DispatchContext, DispatchedWorkAction, RequestIdGenerator, WorkApiRequest, WorkLocalAction,
    build_post_attach_fetches, build_validated_files_request, translate_intent,
};
use self::files::{
    ApprovedUploadTarget, AttachmentIdentity, ListDirectoryJob, PrepareClipboardUploadJob,
    PrepareUploadJob, PublishDownloadJob, StatForDownloadJob, WorkFilesWorker,
    WorkFilesWorkerEvent,
};
use self::present::SdlWorkVideoSink;
use self::projection::{
    DirectoryReplyOutcome, WorkExtras, apply_directory_reply, apply_error, apply_refusal,
    apply_shares_reply, project_if_offered,
};
use self::runtime::{DetachedWorkSession, WorkSessionRuntime};
use self::windows::{NativeWindowId, SdlWindowBackend};

/// WindowId bit separating approved app surface IDs from virtual display IDs.
const APP_WINDOW_ID_BASE: u64 = 1u64 << 32;

/// Maximum non-blocking framed TLS records drained per launcher tick so 5 ms
/// audio blocks (200/s) and large `RWVD` keyframes drain cleanly in one tick.
const MAX_CHANNEL_POLLS_PER_TICK: usize = 256;

/// Soft wall-clock budget for draining TLS records per tick before yielding to UI.
const MAX_CHANNEL_POLL_BUDGET: Duration = Duration::from_millis(2);

/// Result of one non-blocking media runtime poll step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkMediaPoll {
    /// Session lifecycle state changed (e.g. teardown, bind/stop/refusal, WebAuthn).
    pub state_changed: bool,
    /// Draining stopped at the record/time cap with more work likely queued; avoid
    /// sleeping `WORK_MEDIA_POLL_MS` so bursts finish promptly without idle spin.
    pub progressed: bool,
}

/// Tracks an in-flight `/workstation/session` request so delayed replies for a
/// replaced host or stale attachment can never touch the live runtime (B3).
#[derive(Clone, Debug)]
struct PendingSessionRequest {
    expected_identity: Option<AttachmentIdentity>,
    expected_epoch: u64,
    expected_generation: u64,
    expected_revision: u64,
    action: SessionAction,
}

/// Expected metadata for an in-flight `WorkFilesWorker` operation so stale or
/// mismatched replies are rejected deterministically (B2 + H7).
#[derive(Clone, Debug)]
enum ExpectedFileOp {
    ListShares {
        identity: AttachmentIdentity,
    },
    ListDirectory {
        identity: AttachmentIdentity,
        share_id: u64,
        parent_entry: Option<u64>,
        cursor: Option<String>,
        expected_policy_revision: Option<u64>,
    },
    StatForDownload {
        identity: AttachmentIdentity,
        share_id: u64,
        entry_id: u64,
    },
    PrepareUpload {
        identity: AttachmentIdentity,
        share_id: u64,
        parent_entry: Option<u64>,
    },
    FilePicker {
        identity: AttachmentIdentity,
        target: ApprovedUploadTarget,
    },
    ClipboardFilePicker {
        identity: AttachmentIdentity,
    },
    PrepareClipboardUpload {
        identity: AttachmentIdentity,
    },
    PublishDownload {
        identity: AttachmentIdentity,
        transfer_id: u64,
    },
}

/// One queued file transfer waiting for the single active `RWFT` wire transfer
/// slot on the current controller attachment (B2 + H4).
#[derive(Clone, Debug)]
enum QueuedFileTransferOp {
    DirectDownload {
        identity: AttachmentIdentity,
        share_id: u64,
        entry_id: u64,
        name: String,
    },
    DirectUpload {
        identity: AttachmentIdentity,
        share_id: u64,
        parent_entry: Option<u64>,
        local_path: PathBuf,
    },
    ClipboardUpload {
        identity: AttachmentIdentity,
        local_path: PathBuf,
    },
    ClipboardDownload {
        identity: AttachmentIdentity,
        offer_id: u64,
        /// Consented inbound clipboard offer metadata used to match a fresh host offer
        /// after `PendingFileTransportReset` without fabricating a stale offer locally (H4).
        offer: PendingFileOffer,
        /// True after `PendingFileTransportReset`: waits for a fresh matching host clipboard
        /// offer on the new TLS connection before negotiating `RWBN` kind 7 (H4).
        requires_fresh_host_offer: bool,
    },
}

/// Host-confirmed presentation switch (`AppWindows`, `Desktop`, or `SingleMonitor`)
/// bound to one exact controller attachment, request ID, and expected host scope (B5).
/// Local presentation NEVER mutates until the host answers `POST /workstation/session`
/// (`SessionAction::SwitchPresentation`) with `SessionReply::Ticket` carrying the
/// matching authoritative `ticket.scope` (`"desktop"` or `"apps"`).
#[derive(Clone, Debug)]
struct PendingPresentationSwitch {
    identity: AttachmentIdentity,
    request_id: u64,
    target: PresentationMode,
    expected_scope: &'static str,
    action: SessionAction,
}

/// Canonical display geometry signature used to detect display layout, dimension,
/// scale, orientation, or primary changes that require `work_video` renegotiation (B1).
#[derive(Clone, Debug, PartialEq, Eq)]
struct DisplayGeometryKey {
    id: u64,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    scale_pct: u16,
    orientation: WorkOrientation,
    primary: bool,
}

fn display_geometry_layout(displays: &Displays) -> Vec<DisplayGeometryKey> {
    displays
        .displays
        .iter()
        .map(|d| DisplayGeometryKey {
            id: d.id,
            x: d.x,
            y: d.y,
            width: d.width,
            height: d.height,
            scale_pct: d.scale_pct.clamp(50, 500),
            orientation: d.orientation,
            primary: d.primary,
        })
        .collect()
}

fn is_attach_action(action: &SessionAction) -> bool {
    matches!(
        action,
        SessionAction::Start {}
            | SessionAction::Resume {}
            | SessionAction::Watch {}
            | SessionAction::Handoff {}
    )
}

fn is_released_handoff_ticket(ticket: &AttachmentTicket) -> bool {
    ticket.scope == "released" || ticket.attachment_token == "released"
}

fn is_confirmation_intent(intent: &WorkIntent) -> bool {
    intent.is_confirmation()
}

fn queue_toolbar_intents_inner(
    pending: &mut Vec<(AttachmentIdentity, WorkIntent)>,
    current_identity: &AttachmentIdentity,
    dialog_identity: Option<&AttachmentIdentity>,
    emitted: Vec<WorkIntent>,
) {
    for intent in emitted {
        if is_confirmation_intent(&intent) {
            // B2: Confirmation intents MUST bind strictly to the immutable identity captured
            // when the confirmation dialog opened — never freshly to `self.active_identity`!
            if let Some(bound_id) = dialog_identity
                && bound_id == current_identity
            {
                pending.push((bound_id.clone(), intent));
            }
        } else {
            pending.push((current_identity.clone(), intent));
        }
    }
}

/// Latched ownership for an active native stylus/pen contact (`PEN_DOWN` -> `PEN_MOTION` ->
/// `PEN_UP`) so one pen contact targets EITHER local toolbar/modal UI OR remote pen input —
/// NEVER both and NEVER flipping mid-contact (H3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PenContactTarget {
    LocalUi {
        window: NativeWindowId,
    },
    RemoteSurface {
        window: NativeWindowId,
    },
    /// Remote contact interrupted by a modal opening mid-stroke: remote pen has been
    /// released and remaining events are suppressed until lift/proximity-out without
    /// transferring ownership into `LocalUi` (H3).
    Suppressed {
        window: NativeWindowId,
    },
}

fn sdl_pen_coords(event: &SDL_Event) -> Option<(f32, f32)> {
    // SAFETY: union member accessed matches the SDL pen event discriminant.
    unsafe {
        match SDL_EventType(event.r#type) {
            SDL_EVENT_PEN_MOTION => Some((event.pmotion.x, event.pmotion.y)),
            SDL_EVENT_PEN_DOWN | SDL_EVENT_PEN_UP => Some((event.ptouch.x, event.ptouch.y)),
            SDL_EVENT_PEN_BUTTON_DOWN | SDL_EVENT_PEN_BUTTON_UP => {
                Some((event.pbutton.x, event.pbutton.y))
            }
            SDL_EVENT_PEN_AXIS => Some((event.paxis.x, event.paxis.y)),
            _ => None,
        }
    }
}

/// Clean three-step transport reset (`Disconnect` -> `RefreshStatus` -> `Resume`)
/// triggered automatically when a bound wire file transfer was cancelled and more file
/// transfers remain queued (H4).
#[derive(Clone, Debug)]
enum FileTransportResetStage {
    Disconnecting { disconnect_request_id: u64 },
    RefreshingStatus,
    Resuming { resume_request_id: u64 },
}

#[derive(Clone, Debug)]
struct PendingFileTransportReset {
    host_id: u64,
    generation: u64,
    revision: u64,
    stage: FileTransportResetStage,
    queued_ops: VecDeque<QueuedFileTransferOp>,
}

impl QueuedFileTransferOp {
    fn rebind_identity(self, identity: AttachmentIdentity) -> Self {
        match self {
            Self::DirectDownload {
                share_id,
                entry_id,
                name,
                ..
            } => Self::DirectDownload {
                identity,
                share_id,
                entry_id,
                name,
            },
            Self::DirectUpload {
                share_id,
                parent_entry,
                local_path,
                ..
            } => Self::DirectUpload {
                identity,
                share_id,
                parent_entry,
                local_path,
            },
            Self::ClipboardUpload { local_path, .. } => Self::ClipboardUpload {
                identity,
                local_path,
            },
            Self::ClipboardDownload {
                offer_id, offer, ..
            } => Self::ClipboardDownload {
                identity,
                offer_id,
                offer,
                requires_fresh_host_offer: true,
            },
        }
    }

    fn identity(&self) -> &AttachmentIdentity {
        match self {
            Self::DirectDownload { identity, .. }
            | Self::DirectUpload { identity, .. }
            | Self::ClipboardUpload { identity, .. }
            | Self::ClipboardDownload { identity, .. } => identity,
        }
    }
}

#[derive(Default)]
struct HostWorkState {
    request_ids: RequestIdGenerator,
    ticket: Option<AttachmentTicket>,
    extras: WorkExtras,
    pending_session_requests: BTreeMap<u64, PendingSessionRequest>,
    // Only the most recently requested list on this exact attachment may
    // replace the controller's private paired-device choices.
    pending_viewers: Option<(u64, AttachmentIdentity)>,
    last_video_display_layout: Option<Vec<DisplayGeometryKey>>,
    /// B5: Authoritative `(generation, revision)` from the latest `GET /workstation/status`
    /// (`Some((0, rev))` is distinct from `None` = unknown baseline).
    latest_status: Option<(u64, u64)>,
}

/// Top-level desktop coordinator for Workstation Mode, owned by `App`.
pub struct WorkCoordinator {
    hosts: BTreeMap<u64, HostWorkState>,
    detached_sessions: BTreeMap<u64, DetachedWorkSession>,
    /// H1: Declared STRICTLY BEFORE `runtime` (and explicitly released in `Drop`) so
    /// renderer-owned toolbar GUI textures are always freed BEFORE `runtime::Drop` destroys
    /// SDL renderers, even on fallback `Drop`!
    toolbar_gui: Option<crate::gui::Gui>,
    runtime: Option<WorkSessionRuntime<SdlWindowBackend>>,
    attachment_epoch: u64,
    active_identity: Option<AttachmentIdentity>,
    browser: browser::Invites,
    latest_attach_request: Option<(u64, u64)>,
    active_cancel: Arc<AtomicBool>,
    /// B4: Per-job cancellation flags scoped to `(AttachmentIdentity, operation_id)` storing
    /// `(transfer_id, cancel_flag)` so reused transfer IDs across hosts or attachments can
    /// never cancel or remove another host/attachment's active publication job!
    active_publish_cancels: HashMap<(AttachmentIdentity, u64), (u64, Arc<AtomicBool>)>,
    /// B2: Set on attachment invalidation (including transport loss in `poll_runtime`) so
    /// `launcher.work_ui.dialog` is closed on the very next sync/dispatch tick BEFORE any
    /// stale dialog action can fire!
    pending_close_launcher_dialog: bool,
    /// Latches lifecycle/UI `state_changed` emitted during `poll_runtime_media_step()` so the
    /// next full `poll_runtime()` / `launcher_frame()` never drops it on an early return.
    pending_ui_state_changed: bool,
    /// Deferred focused surface keys whose decoded textures were uploaded without presenting
    /// so `render_surfaces()` presents bare video for any surface that lost focus mid-poll.
    pending_deferred_surfaces: Vec<SurfaceKey>,
    next_file_op_id: u64,
    pending_file_ops: BTreeMap<u64, ExpectedFileOp>,
    active_browse_op_id: Option<u64>,
    active_browse_target: Option<(u64, Option<u64>, Option<String>)>,
    pending_file_queue: VecDeque<QueuedFileTransferOp>,
    pending_file_transport_reset: Option<PendingFileTransportReset>,
    in_flight_file_prep_op: Option<u64>,
    pending_presentation_switch: Option<PendingPresentationSwitch>,
    toolbar: WorkToolbar,
    toolbar_dialog_identity: Option<AttachmentIdentity>,
    toolbar_window: Option<NativeWindowId>,
    toolbar_hovered: bool,
    toolbar_state: WorkToolbarState,
    surface_render_at: Option<Instant>,
    video_overlay_pending: bool,
    overlay_dirty: bool,
    /// H3: Contact-locked ownership for native SDL3 stylus/pen strokes.
    pen_contact: Option<PenContactTarget>,
    pending_toolbar_intents: Vec<(AttachmentIdentity, WorkIntent)>,
    pending_dropped_uploads: Vec<(AttachmentIdentity, PathBuf)>,
    files_worker: WorkFilesWorker,
    video_sink: SdlWorkVideoSink,
    audio_sink: Box<dyn WorkAudioSink>,
    mic_source: Box<dyn WorkMicSource>,
    clipboard_backend: Box<dyn WorkClipboardBackend>,
    local_clipboard_dirty: bool,
    clipboard_upload_route_held: bool,
    #[cfg(test)]
    drop_trace: Option<Arc<std::sync::Mutex<Vec<&'static str>>>>,
}

impl Drop for WorkCoordinator {
    fn drop(&mut self) {
        // H1: Even on fallback `Drop` (without explicit `shutdown()`), ALWAYS release
        // renderer-owned toolbar GUI textures STRICTLY BEFORE `self.runtime` destroys SDL
        // renderers and windows!
        self.latest_attach_request = None;
        self.pending_file_transport_reset = None;
        self.release_toolbar_gui_renderer();
        self.invalidate_active_attachment();
        if let Some(mut rt) = self.runtime.take() {
            rt.shutdown_with_sink(&mut self.video_sink);
        }
        self.video_sink.clear_all();
        self.flush_local_media_teardown();
        if let Some(mut gui) = self.toolbar_gui.take() {
            #[cfg(test)]
            if let Some(trace) = self.drop_trace.as_ref()
                && let Ok(mut guard) = trace.lock()
            {
                guard.push("gui_destroy");
            }
            gui.destroy();
        }
    }
}

impl Default for WorkCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkCoordinator {
    pub fn new() -> Self {
        Self::with_io(
            Box::new(SdlWorkAudioSink::new()),
            Box::new(SdlWorkMicSource::new()),
            Box::new(SdlWorkClipboard::new()),
        )
    }

    #[cfg(test)]
    pub(crate) fn with_test_io(
        audio_sink: Box<dyn WorkAudioSink>,
        clipboard_backend: Box<dyn WorkClipboardBackend>,
    ) -> Self {
        Self::with_io(
            audio_sink,
            Box::new(NoopWorkMicSource::default()),
            clipboard_backend,
        )
    }

    fn with_io(
        audio_sink: Box<dyn WorkAudioSink>,
        mic_source: Box<dyn WorkMicSource>,
        clipboard_backend: Box<dyn WorkClipboardBackend>,
    ) -> Self {
        Self {
            hosts: BTreeMap::new(),
            detached_sessions: BTreeMap::new(),
            toolbar_gui: None,
            runtime: None,
            attachment_epoch: 0,
            active_identity: None,
            browser: browser::Invites::default(),
            latest_attach_request: None,
            active_cancel: Arc::new(AtomicBool::new(false)),
            active_publish_cancels: HashMap::new(),
            pending_close_launcher_dialog: false,
            pending_ui_state_changed: false,
            pending_deferred_surfaces: Vec::new(),
            next_file_op_id: 1,
            pending_file_ops: BTreeMap::new(),
            active_browse_op_id: None,
            active_browse_target: None,
            pending_file_queue: VecDeque::new(),
            pending_file_transport_reset: None,
            in_flight_file_prep_op: None,
            pending_presentation_switch: None,
            toolbar: WorkToolbar::default(),
            toolbar_dialog_identity: None,
            toolbar_window: None,
            toolbar_hovered: false,
            toolbar_state: WorkToolbarState::default(),
            surface_render_at: None,
            video_overlay_pending: false,
            overlay_dirty: false,
            pen_contact: None,
            pending_toolbar_intents: Vec::new(),
            pending_dropped_uploads: Vec::new(),
            files_worker: WorkFilesWorker::new(),
            video_sink: SdlWorkVideoSink::new(),
            audio_sink,
            mic_source,
            clipboard_backend,
            local_clipboard_dirty: false,
            clipboard_upload_route_held: false,
            #[cfg(test)]
            drop_trace: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn register_pending_session_request_for_test(
        &mut self,
        host_id: u64,
        request_id: u64,
        action: SessionAction,
    ) {
        let expected_identity = if is_attach_action(&action) {
            self.active_identity.clone()
        } else {
            self.active_identity
                .clone()
                .filter(|id| id.host_id == host_id)
        };
        let expected_epoch = self.attachment_epoch;
        if is_attach_action(&action) {
            self.latest_attach_request = Some((host_id, request_id));
        }
        let (expected_generation, expected_revision) = self
            .hosts
            .get(&host_id)
            .and_then(|entry| entry.latest_status)
            .unwrap_or_default();
        self.hosts
            .entry(host_id)
            .or_default()
            .pending_session_requests
            .insert(
                request_id,
                PendingSessionRequest {
                    expected_identity,
                    expected_epoch,
                    expected_generation,
                    expected_revision,
                    action,
                },
            );
    }

    #[cfg(test)]
    pub(crate) fn open_toolbar_dialog_for_active(
        &mut self,
        dialog: nightjar_desktop_ui::ui::work::WorkDialog,
    ) {
        self.toolbar.open_dialog(dialog);
        self.toolbar_dialog_identity = self.active_identity.clone();
        self.overlay_dirty = true;
        self.suppress_remote_pen_for_modal();
    }

    fn suppress_remote_pen_for_modal(&mut self) {
        if let Some(PenContactTarget::RemoteSurface { window }) = self.pen_contact {
            if let Some(rt) = self.runtime.as_mut() {
                rt.release_active_pen();
            }
            self.pen_contact = Some(PenContactTarget::Suppressed { window });
        }
    }

    #[cfg(test)]
    pub(crate) fn submit_toolbar_emitted_intents(
        &mut self,
        dialog_identity: Option<AttachmentIdentity>,
        emitted: Vec<WorkIntent>,
    ) {
        if let Some(current) = self.active_identity.clone() {
            queue_toolbar_intents_inner(
                &mut self.pending_toolbar_intents,
                &current,
                dialog_identity.as_ref(),
                emitted,
            );
        }
    }

    pub fn has_active_session(&self) -> bool {
        self.runtime
            .as_ref()
            .is_some_and(WorkSessionRuntime::is_active)
    }

    #[allow(dead_code)]
    pub fn active_identity(&self) -> Option<&AttachmentIdentity> {
        self.active_identity.as_ref()
    }

    #[allow(dead_code)]
    pub fn video_sink(&self) -> &SdlWorkVideoSink {
        &self.video_sink
    }

    fn alloc_file_op_id(&mut self) -> u64 {
        let id = self.next_file_op_id.max(1);
        self.next_file_op_id = id.saturating_add(1);
        id
    }

    /// H1: Releases renderer-owned GUI textures while the SDL renderer is STILL alive.
    /// Must be called BEFORE destroying or replacing `self.runtime` or `self.toolbar_window`.
    fn release_toolbar_gui_renderer(&mut self) {
        if let Some(gui) = self.toolbar_gui.as_mut() {
            #[cfg(test)]
            if let Some(trace) = self.drop_trace.as_ref()
                && let Ok(mut guard) = trace.lock()
            {
                if self.runtime.is_some() {
                    guard.push("gui_release_renderer_before_runtime");
                } else {
                    guard.push("gui_release_renderer_after_runtime");
                }
            }
            gui.release_renderer();
        }
        self.toolbar_window = None;
        self.toolbar_hovered = false;
        self.pen_contact = None;
        self.overlay_dirty = true;
    }

    fn current_attachment_tag(&self) -> Option<WorkAttachmentTag> {
        self.active_identity.as_ref().map(|id| WorkAttachmentTag {
            host_id: id.host_id,
            attachment_epoch: id.attachment_epoch,
            generation: id.generation,
        })
    }

    /// B2: Synchronizes `launcher.work_ui` with the coordinator's live attachment identity
    /// and immediately closes any open launcher confirmation modal & drops stale queued
    /// confirmation intents whenever an attachment invalidation (e.g. transport loss) occurred.
    pub fn sync_launcher_attachment(&mut self, launcher: &mut Launcher) {
        let tag = self.current_attachment_tag();
        if std::mem::take(&mut self.pending_close_launcher_dialog) {
            launcher.work_ui.close_dialog();
            launcher.discard_stale_work_confirmation_intents(tag);
        }
        launcher.work_ui.set_active_attachment(tag);
    }

    /// B2 + B3 + B4: Cancels every in-flight worker job (including per-transfer publish jobs),
    /// picker callback, dropped path, queued transfer, pending session/attach request, open
    /// toolbar & launcher confirmation dialogs, pending toolbar GUI input, browse cursor,
    /// toolbar intent, pen contact latch, and pending Desktop switch bound to the prior attachment.
    fn invalidate_active_attachment(&mut self) {
        self.active_cancel.store(true, Ordering::SeqCst);
        self.active_cancel = Arc::new(AtomicBool::new(false));
        for (_, (_, job_cancel)) in self.active_publish_cancels.drain() {
            job_cancel.store(true, Ordering::SeqCst);
        }
        self.active_identity = None;
        self.browser = browser::Invites::default();
        self.latest_attach_request = None;
        for entry in self.hosts.values_mut() {
            entry.pending_session_requests.clear();
            entry.pending_viewers = None;
        }
        self.pending_close_launcher_dialog = true;
        self.pending_deferred_surfaces.clear();
        self.toolbar.reset_for_attachment();
        self.toolbar_dialog_identity = None;
        self.toolbar_hovered = false;
        self.pen_contact = None;
        if let Some(gui) = self.toolbar_gui.as_mut() {
            gui.clear_pending_input();
        }
        self.pending_toolbar_intents.clear();
        self.pending_dropped_uploads.clear();
        self.pending_file_ops.clear();
        self.active_browse_op_id = None;
        self.active_browse_target = None;
        self.pending_file_queue.clear();
        self.in_flight_file_prep_op = None;
        self.clipboard_upload_route_held = false;
        self.pending_presentation_switch = None;
        self.attachment_epoch = self.attachment_epoch.saturating_add(1);
    }

    fn is_current_identity(&self, identity: &AttachmentIdentity) -> bool {
        self.active_identity.as_ref() == Some(identity)
            && self
                .runtime
                .as_ref()
                .is_some_and(|rt| rt.host_id() == identity.host_id && rt.is_active())
    }

    fn is_live_controller(&self, identity: &AttachmentIdentity) -> bool {
        identity.role == WorkRole::Control && self.is_current_identity(identity)
    }

    fn known_status_revision(&self, host_id: u64, hosts: &Hosts) -> Option<(u64, u64)> {
        self.hosts
            .get(&host_id)
            .and_then(|entry| entry.latest_status)
            .or_else(|| {
                hosts
                    .get(host_id)
                    .and_then(|h| h.native.work.as_ref())
                    .map(|work| (work.generation, work.revision))
            })
    }

    /// Adopts a non-session route reply's authoritative `(generation, revision)` without
    /// ever letting a stale or wrong-generation reply roll back the monotonic watermark.
    fn adopt_reply_revision(
        &mut self,
        host_id: u64,
        generation: u64,
        revision: u64,
        hosts: &mut Hosts,
    ) -> bool {
        if let Some((current_generation, current_revision)) =
            self.known_status_revision(host_id, hosts)
            && (generation != current_generation || revision < current_revision)
        {
            return false;
        }
        self.hosts.entry(host_id).or_default().latest_status = Some((generation, revision));
        if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
            && work.generation == generation
            && work.revision < revision
        {
            work.revision = revision;
        }
        true
    }

    fn clear_host_session_ui_snapshots(&self, host_id: u64, hosts: &mut Hosts) {
        if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
            work.file_offers.clear();
            work.viewer_choices = Default::default();
            work.file_browser = Default::default();
            work.readiness.webauthn_channel_bound = false;
            if let Some(detached) = self.detached_sessions.get(&host_id) {
                work.transfers = detached
                    .transfers
                    .values()
                    .map(files::ManagedFileTransfer::to_ui_model)
                    .collect();
            } else {
                work.transfers.clear();
            }
        }
    }

    fn flush_local_media_teardown(&mut self) {
        self.audio_sink.flush_and_stop();
        self.mic_source.flush_and_stop();
        if let Some(rt) = self.runtime.as_mut() {
            rt.teardown_os_clipboard(self.clipboard_backend.as_mut());
        } else {
            // H5: Only clear OS clipboard if Nightjar still owns it; never wipe another app's copy.
            if self.clipboard_backend.owns_current_os_clipboard() {
                self.clipboard_backend.clear_session_state();
            }
        }
        self.local_clipboard_dirty = false;
        self.pen_contact = None;
    }

    /// Drains all queued [`HostWorkIntent`]s, toolbar/window intents, dropped file
    /// uploads, background `POST /workstation/files` results, and WebAuthn banner
    /// actions, keeping `Host.native.work` and `launcher.work_ui` synchronized.
    /// Never falls back to GameStream.
    pub fn drain_intents(
        &mut self,
        launcher: &mut Launcher,
        hosts: &mut Hosts,
        client_display: ClientDisplay,
    ) -> bool {
        let mut changed = false;
        // B2: Close any invalidated launcher confirmation modal & discard stale queued
        // confirmation intents BEFORE any pending intent or dialog action can fire!
        self.sync_launcher_attachment(launcher);
        if self.dispatch_pending_download_publishes() {
            changed = true;
        }
        if self.drain_files_worker_events(launcher, hosts) {
            changed = true;
        }
        if !self.pending_dropped_uploads.is_empty() {
            let drops = std::mem::take(&mut self.pending_dropped_uploads);
            for (identity, path) in drops {
                if self.is_current_identity(&identity) {
                    self.enqueue_dropped_upload(identity, path, launcher, hosts);
                }
            }
            changed = true;
        }
        if !self.pending_toolbar_intents.is_empty() {
            let queued = std::mem::take(&mut self.pending_toolbar_intents);
            for (identity, intent) in queued {
                if self.is_current_identity(&identity) {
                    self.dispatch_intent(identity.host_id, intent, launcher, hosts, client_display);
                }
            }
            changed = true;
        }
        if let Some(action) = launcher.work_ui.take_webauthn_action()
            && self.handle_webauthn_banner_action(action, launcher)
        {
            changed = true;
        }
        let intents = launcher.take_work_intents();
        if !intents.is_empty() {
            changed = true;
            for HostWorkIntent {
                host: id,
                attachment,
                intent,
            } in intents
            {
                if is_confirmation_intent(&intent) {
                    // B2: Launcher confirmation intents MUST carry the exact immutable
                    // WorkAttachmentTag captured at dialog open and match the live attachment!
                    let current_tag = self.current_attachment_tag();
                    if attachment.is_none()
                        || attachment != current_tag
                        || attachment.is_some_and(|tag| tag.host_id != id)
                    {
                        continue;
                    }
                }
                self.dispatch_intent(id, intent, launcher, hosts, client_display);
            }
        }
        if self.pump_file_transfer_queue(launcher, hosts) {
            changed = true;
        }
        if let Some(identity) = self.active_identity.clone() {
            let needed = self.clipboard_file_upload_activity(identity.host_id);
            if needed != self.clipboard_upload_route_held {
                self.clipboard_upload_route_held = needed;
                self.sync_clipboard_access(identity.host_id, hosts);
                changed = true;
            }
        }
        if self.sync_runtime_ui_snapshots(launcher, hosts) {
            changed = true;
        }
        if self.sync_webauthn_banner(launcher) {
            changed = true;
        }
        self.sync_launcher_attachment(launcher);
        changed |= self.sync_browser_invite(launcher, hosts);
        changed
    }

    fn dispatch_pending_download_publishes(&mut self) -> bool {
        let Some(identity) = self.active_identity.clone() else {
            return false;
        };
        let jobs = self
            .runtime
            .as_mut()
            .map(WorkSessionRuntime::take_pending_download_publishes)
            .unwrap_or_default();
        if jobs.is_empty() {
            return false;
        }
        let attachment_cancel = Arc::clone(&self.active_cancel);
        for job in jobs {
            let op_id = self.alloc_file_op_id();
            let transfer_id = job.transfer_id;
            // B4: Give every PublishDownloadJob its own per-transfer AtomicBool cancel flag
            // (linked to `active_publish_cancels` AND `active_cancel`) so CancelTransfer
            // immediately aborts an actively copying publication worker!
            let job_cancel = Arc::new(AtomicBool::new(false));
            self.active_publish_cancels.insert(
                (identity.clone(), op_id),
                (transfer_id, Arc::clone(&job_cancel)),
            );
            self.pending_file_ops.insert(
                op_id,
                ExpectedFileOp::PublishDownload {
                    identity: identity.clone(),
                    transfer_id,
                },
            );
            let publish_job = PublishDownloadJob {
                attachment_identity: identity.clone(),
                operation_id: op_id,
                cancel: job_cancel,
                attachment_cancel: Arc::clone(&attachment_cancel),
                transfer_id,
                handle: job.handle,
                staging_path: Some(job.staging_path),
                staging_reservation: job.staging_reservation,
                expected_sha256: job.expected_sha256,
                expected_size: job.expected_size,
                display_name: job.display_name,
                dest_dir: job.dest_dir,
                #[cfg(test)]
                force_cross_fs: job.force_cross_fs,
                #[cfg(test)]
                on_chunk: job.on_chunk,
            };
            if let Err(failed_job) = self.files_worker.spawn_publish_download(publish_job) {
                // M3: Immediately truncate/close handle & unlink staging file BEFORE dropping its
                // staging budget reservation so zero orphaned staging files remain!
                failed_job.cleanup_staging();
                self.pending_file_ops.remove(&op_id);
                self.active_publish_cancels
                    .remove(&(identity.clone(), op_id));
                if let Some(rt) = self.runtime.as_mut() {
                    rt.complete_download_publish(
                        transfer_id,
                        Err(
                            en("File worker queue is full; download publication failed.")
                                .to_owned(),
                        ),
                    );
                }
            }
        }
        true
    }

    fn sync_runtime_ui_snapshots(&mut self, launcher: &mut Launcher, hosts: &mut Hosts) -> bool {
        let Some(rt) = self.runtime.as_mut() else {
            // M2: Ensure no host displays stale bound-channel readiness after runtime teardown.
            let mut changed = false;
            for host in &mut hosts.list {
                if let Some(work) = host.native.work.as_mut()
                    && work.readiness.webauthn_channel_bound
                {
                    work.readiness.webauthn_channel_bound = false;
                    changed = true;
                }
            }
            return changed;
        };
        let host_id = rt.host_id();
        let webauthn_bound = rt.has_webauthn_route();
        let video_notice = rt.take_video_negotiation_notice();
        let transfers = rt.file_transfer_snapshots();
        let offers: Vec<WorkFileOffer> = rt
            .media_clipboard()
            .pending_file_offers()
            .into_iter()
            .map(|o| {
                let state = match &o.state {
                    FileOfferState::Pending => WorkFileOfferState::Pending,
                    FileOfferState::Negotiating => WorkFileOfferState::Negotiating,
                    FileOfferState::Accepted => WorkFileOfferState::Accepted,
                    FileOfferState::Failed { detail } => WorkFileOfferState::Failed(detail.clone()),
                };
                WorkFileOffer {
                    offer_id: o.offer_id,
                    name: o.name.clone(),
                    size_bytes: o.size,
                    source_label: String::new(),
                    accepted: matches!(state, WorkFileOfferState::Accepted),
                    state,
                }
            })
            .collect();
        let mut changed = false;
        if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
            // B3: ALWAYS propagate runtime snapshots (including empty lists) so stale
            // offers and transfers never survive revocation or replacement.
            if work.transfers != transfers {
                work.transfers = transfers;
                changed = true;
            }
            if work.file_offers != offers {
                work.file_offers = offers;
                changed = true;
            }
            // M2: Propagate actual negotiated WebAuthn channel state for Overview readiness badge.
            if work.readiness.webauthn_channel_bound != webauthn_bound {
                work.readiness.webauthn_channel_bound = webauthn_bound;
                changed = true;
            }
            // B1: Surface explicit terminal video negotiation failure to user.
            if let Some(notice) = video_notice {
                work.status_notice = Some(notice.to_owned());
                launcher.toast(notice);
                changed = true;
            }
            let next_toolbar_state = WorkToolbarState::from(&*work);
            if next_toolbar_state != self.toolbar_state {
                self.toolbar_state = next_toolbar_state;
                self.overlay_dirty = true;
            }
        }
        changed
    }

    fn drain_files_worker_events(&mut self, launcher: &mut Launcher, hosts: &mut Hosts) -> bool {
        let events = self.files_worker.drain();
        if events.is_empty() {
            return false;
        }
        let mut applied_any = false;
        for event in events {
            match event {
                WorkFilesWorkerEvent::SharesListed {
                    identity,
                    operation_id,
                    result,
                } => {
                    let expected = self.pending_file_ops.remove(&operation_id);
                    if !self.is_live_controller(&identity) {
                        continue;
                    }
                    if !matches!(expected, Some(ExpectedFileOp::ListShares { identity: exp }) if exp == identity)
                    {
                        continue;
                    }
                    applied_any = true;
                    if let Some(work) = hosts
                        .get_mut(identity.host_id)
                        .and_then(|h| h.native.work.as_mut())
                    {
                        match result {
                            Ok(reply) => apply_shares_reply(work, &reply),
                            Err(err) => {
                                work.file_browser.loading = false;
                                work.file_browser.error = Some(err);
                            }
                        }
                    }
                }
                WorkFilesWorkerEvent::DirectoryListed {
                    identity,
                    operation_id,
                    share_id,
                    parent_entry,
                    cursor,
                    expected_policy_revision,
                    result,
                } => {
                    let expected = self.pending_file_ops.remove(&operation_id);
                    if !self.is_live_controller(&identity) {
                        continue;
                    }
                    // H7: Strictly bind directory listing responses to the CURRENT active
                    // browse operation ID, share, parent directory, and pagination cursor so
                    // delayed pages from Share A can NEVER append onto Share B even when
                    // `policy_revision` coincides!
                    if self.active_browse_op_id != Some(operation_id)
                        || self.active_browse_target
                            != Some((share_id, parent_entry, cursor.clone()))
                    {
                        continue;
                    }
                    let matches_op = matches!(
                        expected,
                        Some(ExpectedFileOp::ListDirectory {
                            identity: exp_id,
                            share_id: exp_share,
                            parent_entry: exp_parent,
                            cursor: exp_cursor,
                            expected_policy_revision: exp_rev,
                        }) if exp_id == identity
                            && exp_share == share_id
                            && exp_parent == parent_entry
                            && exp_cursor == cursor
                            && exp_rev == expected_policy_revision
                    );
                    if !matches_op {
                        continue;
                    }
                    self.active_browse_op_id = None;
                    self.active_browse_target = None;
                    applied_any = true;
                    let append = cursor.is_some();
                    let mut relist_after_policy_change = false;
                    if let Some(work) = hosts
                        .get_mut(identity.host_id)
                        .and_then(|h| h.native.work.as_mut())
                    {
                        if append
                            && (work.file_browser.active_share_id != Some(share_id)
                                || work.file_browser.current_parent_entry() != parent_entry
                                || work.file_browser.next_cursor != cursor)
                        {
                            continue;
                        }
                        match result {
                            Ok(reply) => {
                                let outcome = apply_directory_reply(
                                    work,
                                    share_id,
                                    parent_entry,
                                    append,
                                    &reply,
                                );
                                if outcome == DirectoryReplyOutcome::PolicyRevisionChanged {
                                    relist_after_policy_change = true;
                                }
                            }
                            Err(err) => {
                                work.file_browser.loading = false;
                                work.file_browser.error = Some(err);
                            }
                        }
                    }
                    // H7: Invalidate & re-list cleanly whenever host `policy_revision` advances.
                    if relist_after_policy_change {
                        self.trigger_clean_files_relist(identity.host_id, share_id, hosts);
                    }
                }
                WorkFilesWorkerEvent::StatForDownload {
                    identity,
                    operation_id,
                    share_id,
                    entry_id,
                    display_name,
                    result,
                } => {
                    if self.in_flight_file_prep_op == Some(operation_id) {
                        self.in_flight_file_prep_op = None;
                    }
                    let expected = self.pending_file_ops.remove(&operation_id);
                    if !self.is_live_controller(&identity) {
                        continue;
                    }
                    let matches_op = matches!(
                        expected,
                        Some(ExpectedFileOp::StatForDownload {
                            identity: exp_id,
                            share_id: exp_share,
                            entry_id: exp_entry,
                        }) if exp_id == identity && exp_share == share_id && exp_entry == entry_id
                    );
                    if !matches_op {
                        continue;
                    }
                    applied_any = true;
                    let still_allowed = hosts
                        .get(identity.host_id)
                        .and_then(|h| h.native.work.as_ref())
                        .is_some_and(|w| {
                            w.grants.can_files_read() && w.capabilities.files_download
                        });
                    if !still_allowed {
                        launcher.toast(en(
                            "Download cancelled because Files read grant or capability is no longer active.",
                        ));
                        continue;
                    }
                    match result {
                        Ok(reply) => {
                            if let Some(stat) = reply.entry.as_ref() {
                                // H7: Reject mismatched entry_id in host Stat reply!
                                if stat.entry_id != entry_id {
                                    launcher.toast(en(
                                        "The host Stat reply did not match the requested file entry.",
                                    ));
                                    continue;
                                }
                                if let Some(rt) = self
                                    .runtime
                                    .as_mut()
                                    .filter(|r| r.host_id() == identity.host_id)
                                {
                                    let mut stat = stat.clone();
                                    if stat.name.is_empty() {
                                        stat.name = display_name;
                                    }
                                    if let Err(err) = rt.start_direct_download(
                                        share_id,
                                        &stat,
                                        reply.policy_revision,
                                        None,
                                    ) {
                                        launcher.toast(err);
                                    }
                                }
                            } else {
                                launcher.toast(en(
                                    "The host Stat reply did not include file metadata.",
                                ));
                            }
                        }
                        Err(err) => launcher.toast(err),
                    }
                }
                WorkFilesWorkerEvent::FilesPicked {
                    identity,
                    operation_id,
                    target,
                    paths,
                } => {
                    let expected = self.pending_file_ops.remove(&operation_id);
                    if !self.is_live_controller(&identity) {
                        continue;
                    }
                    let matches_op = matches!(
                        expected,
                        Some(ExpectedFileOp::FilePicker {
                            identity: exp_id,
                            target: exp_target,
                        }) if exp_id == identity && exp_target == target
                    );
                    if !matches_op {
                        continue;
                    }
                    applied_any = true;
                    let still_writable = hosts
                        .get(identity.host_id)
                        .and_then(|h| h.native.work.as_ref())
                        .is_some_and(|w| {
                            w.grants.can_files_write()
                                && w.shared_folders
                                    .iter()
                                    .find(|s| s.share_id == target.share_id)
                                    .is_some_and(|s| !s.read_only)
                        });
                    if !still_writable {
                        launcher.toast(en(
                            "Upload cancelled because the target share is no longer writable.",
                        ));
                        continue;
                    }
                    // H4: Queue picked files strictly behind any active transfer.
                    for path in paths {
                        self.pending_file_queue
                            .push_back(QueuedFileTransferOp::DirectUpload {
                                identity: identity.clone(),
                                share_id: target.share_id,
                                parent_entry: target.parent_entry,
                                local_path: path,
                            });
                    }
                }
                WorkFilesWorkerEvent::UploadPrepared {
                    identity,
                    operation_id,
                    share_id,
                    parent_entry,
                    display_name,
                    local_file,
                    size,
                    sha256,
                    result,
                } => {
                    if self.in_flight_file_prep_op == Some(operation_id) {
                        self.in_flight_file_prep_op = None;
                    }
                    let expected = self.pending_file_ops.remove(&operation_id);
                    if !self.is_live_controller(&identity) {
                        drop(local_file);
                        continue;
                    }
                    let matches_op = matches!(
                        expected,
                        Some(ExpectedFileOp::PrepareUpload {
                            identity: exp_id,
                            share_id: exp_share,
                            parent_entry: exp_parent,
                        }) if exp_id == identity
                            && exp_share == share_id
                            && exp_parent == parent_entry
                    );
                    if !matches_op {
                        drop(local_file);
                        continue;
                    }
                    applied_any = true;
                    let still_allowed = hosts
                        .get(identity.host_id)
                        .and_then(|h| h.native.work.as_ref())
                        .is_some_and(|w| w.grants.can_files_write());
                    if !still_allowed {
                        drop(local_file);
                        launcher.toast(en(
                            "Upload cancelled because Files write grant is no longer active.",
                        ));
                        continue;
                    }
                    match result {
                        Ok(reply) => {
                            let Some(prep) = reply.upload else {
                                drop(local_file);
                                launcher.toast(en(
                                    "The host PrepareUpload reply did not include a reservation.",
                                ));
                                continue;
                            };
                            // H7: Reject mismatched share_id in host PrepareUpload reservation!
                            if prep.share_id != share_id {
                                drop(local_file);
                                launcher.toast(en(
                                    "The host PrepareUpload reservation did not match the approved share.",
                                ));
                                continue;
                            }
                            let Some(handle) = local_file else {
                                launcher.toast(en("Local upload handle was unavailable."));
                                continue;
                            };
                            if let Some(rt) = self
                                .runtime
                                .as_mut()
                                .filter(|r| r.host_id() == identity.host_id)
                                && let Err(err) = rt.start_direct_upload(
                                    &prep,
                                    display_name,
                                    handle,
                                    size,
                                    sha256,
                                )
                            {
                                launcher.toast(err);
                            }
                        }
                        Err(err) => {
                            drop(local_file);
                            launcher.toast(err);
                        }
                    }
                }
                WorkFilesWorkerEvent::ClipboardFilesPicked {
                    identity,
                    operation_id,
                    paths,
                } => {
                    let expected = self.pending_file_ops.remove(&operation_id);
                    if !self.is_live_controller(&identity) {
                        continue;
                    }
                    let matches_op = matches!(
                        expected,
                        Some(ExpectedFileOp::ClipboardFilePicker { identity: exp_id })
                            if exp_id == identity
                    );
                    if !matches_op {
                        continue;
                    }
                    if paths.is_empty() {
                        continue;
                    }
                    let still_allowed = hosts
                        .get(identity.host_id)
                        .and_then(|h| h.native.work.as_ref())
                        .is_some_and(|w| {
                            w.grants.can_clipboard_write() && w.grants.can_files_write()
                        });
                    if !still_allowed {
                        let msg = if hosts
                            .get(identity.host_id)
                            .and_then(|h| h.native.work.as_ref())
                            .is_some_and(|w| !w.grants.can_clipboard_write())
                        {
                            en("Requires Clipboard write grant on the PC.")
                        } else {
                            en("Uploading files requires the Files write grant on this PC.")
                        };
                        if let Some(work) = hosts
                            .get_mut(identity.host_id)
                            .and_then(|h| h.native.work.as_mut())
                        {
                            work.status_notice = Some(msg.to_owned());
                        }
                        launcher.toast(msg);
                        continue;
                    }
                    // Queue this exact attachment's explicit selection now; `pump_file_transfer_queue`
                    // waits for the clipboard route to finish negotiating before opening/hashing the
                    // file, and rejects it if the route is refused or any grant is revoked.
                    applied_any = true;
                    for path in paths {
                        self.pending_file_queue
                            .push_back(QueuedFileTransferOp::ClipboardUpload {
                                identity: identity.clone(),
                                local_path: path,
                            });
                    }
                }
                WorkFilesWorkerEvent::ClipboardUploadPrepared {
                    identity,
                    operation_id,
                    display_name,
                    local_file,
                    size,
                    sha256,
                    result,
                } => {
                    if self.in_flight_file_prep_op == Some(operation_id) {
                        self.in_flight_file_prep_op = None;
                    }
                    let expected = self.pending_file_ops.remove(&operation_id);
                    if !self.is_live_controller(&identity) {
                        drop(local_file);
                        continue;
                    }
                    let matches_op = matches!(
                        expected,
                        Some(ExpectedFileOp::PrepareClipboardUpload { identity: exp_id })
                            if exp_id == identity
                    );
                    if !matches_op {
                        drop(local_file);
                        continue;
                    }
                    applied_any = true;
                    if let Err(err) = result {
                        drop(local_file);
                        if let Some(work) = hosts
                            .get_mut(identity.host_id)
                            .and_then(|h| h.native.work.as_mut())
                        {
                            work.status_notice = Some(err.clone());
                        }
                        launcher.toast(err);
                        continue;
                    }
                    let still_allowed = hosts
                        .get(identity.host_id)
                        .and_then(|h| h.native.work.as_ref())
                        .is_some_and(|w| {
                            w.grants.can_clipboard_write() && w.grants.can_files_write()
                        });
                    if !still_allowed {
                        drop(local_file);
                        let msg =
                            en("Upload cancelled. Permission to send clipboard files was revoked.");
                        if let Some(work) = hosts
                            .get_mut(identity.host_id)
                            .and_then(|h| h.native.work.as_mut())
                        {
                            work.status_notice = Some(msg.to_owned());
                        }
                        launcher.toast(msg);
                        continue;
                    }
                    if !self.runtime.as_ref().is_some_and(|rt| {
                        rt.host_id() == identity.host_id && rt.clipboard_file_upload_ready()
                    }) {
                        drop(local_file);
                        let msg = en("Upload cancelled. The workstation clipboard disconnected.");
                        if let Some(work) = hosts
                            .get_mut(identity.host_id)
                            .and_then(|h| h.native.work.as_mut())
                        {
                            work.status_notice = Some(msg.to_owned());
                        }
                        launcher.toast(msg);
                        continue;
                    }
                    let Some(handle) = local_file else {
                        launcher.toast(en("Local upload handle was unavailable."));
                        continue;
                    };
                    let entry = ClipboardFileEntry {
                        share: 1,
                        source: operation_id.max(1),
                        version: 1,
                        size,
                        sha256,
                        name: display_name,
                    };
                    let started = self
                        .runtime
                        .as_mut()
                        .filter(|r| r.host_id() == identity.host_id)
                        .map(|rt| rt.start_clipboard_upload(&entry, handle));
                    match started {
                        Some(Ok(_)) => {
                            if let Some(work) = hosts
                                .get_mut(identity.host_id)
                                .and_then(|h| h.native.work.as_mut())
                            {
                                work.status_notice = None;
                            }
                        }
                        Some(Err(err)) => {
                            if let Some(work) = hosts
                                .get_mut(identity.host_id)
                                .and_then(|h| h.native.work.as_mut())
                            {
                                work.status_notice = Some(err.clone());
                            }
                            launcher.toast(err);
                        }
                        None => {
                            launcher.toast(en("The previous workstation connection expired. Reconnect to continue."));
                        }
                    }
                }
                WorkFilesWorkerEvent::DownloadPublished {
                    identity,
                    operation_id,
                    transfer_id,
                    result,
                } => {
                    let cancel_key = (identity.clone(), operation_id);
                    let expected = self.pending_file_ops.remove(&operation_id);
                    if !self.is_live_controller(&identity) {
                        self.active_publish_cancels.remove(&cancel_key);
                        if let Ok(published_path) = result {
                            files::remove_staging_file(&published_path);
                        }
                        continue;
                    }
                    if !matches!(
                        expected,
                        Some(ExpectedFileOp::PublishDownload {
                            identity: exp_id,
                            transfer_id: exp_tid,
                        }) if exp_id == identity && exp_tid == transfer_id
                    ) {
                        self.active_publish_cancels.remove(&cancel_key);
                        if let Ok(published_path) = result {
                            files::remove_staging_file(&published_path);
                        }
                        continue;
                    }
                    self.active_publish_cancels.remove(&cancel_key);
                    applied_any = true;
                    if let Some(rt) = self
                        .runtime
                        .as_mut()
                        .filter(|r| r.host_id() == identity.host_id)
                    {
                        if let Err(ref err) = result {
                            launcher.toast(err.clone());
                        }
                        rt.complete_download_publish(transfer_id, result);
                    }
                }
            }
        }
        applied_any
    }

    fn trigger_clean_files_relist(&mut self, host_id: u64, share_id: u64, hosts: &mut Hosts) {
        let Some(entry) = self.hosts.get_mut(&host_id) else {
            return;
        };
        let Some(ticket) = entry.ticket.clone() else {
            return;
        };
        if let Ok(req) = build_validated_files_request(
            &mut entry.request_ids,
            &ticket.attachment_token,
            ticket.generation,
            FilesOperation::ListShares {},
        ) {
            let _ = self.send_api_request(host_id, WorkApiRequest::Files(req), hosts);
        }
        if let Some(entry) = self.hosts.get_mut(&host_id)
            && let Ok(req) = build_validated_files_request(
                &mut entry.request_ids,
                &ticket.attachment_token,
                ticket.generation,
                FilesOperation::ListDirectory {
                    share: share_id,
                    parent_entry: None,
                    cursor: None,
                },
            )
        {
            let _ = self.send_api_request(host_id, WorkApiRequest::Files(req), hosts);
        }
    }

    /// H4: Dispatches the next queued file transfer ONLY when no `Stat`/`PrepareUpload`
    /// is in flight and the runtime has no active `RWFT` transfer on the wire.
    /// If a prior bound wire transfer was cancelled (`needs_transport_reset == true`) and
    /// more transfers are queued, initiates a clean `Disconnect` -> `Resume` transport reset
    /// so queued transfers advance cleanly without colliding with the host's wire slot!
    fn pump_file_transfer_queue(&mut self, launcher: &mut Launcher, hosts: &mut Hosts) -> bool {
        if self.in_flight_file_prep_op.is_some() || self.pending_file_transport_reset.is_some() {
            return false;
        }
        let (busy, needs_reset, has_presented) = {
            let Some(rt) = self.runtime.as_mut() else {
                return false;
            };
            (
                rt.has_active_file_transfer() || rt.has_in_flight_rwbn(),
                rt.needs_transport_reset(),
                rt.has_presented_frame(),
            )
        };
        if busy {
            return false;
        }
        if needs_reset {
            if self.pending_file_queue.is_empty() {
                return false;
            }
            return self.begin_file_transport_reset(launcher, hosts);
        }
        // H4: Scan queued transfers by index so a post-reset `ClipboardDownload` waiting for a
        // fresh matching host clipboard offer (or initial owner frame presentation receipt)
        // never fabricates a local offer and never blocks unrelated direct file transfers.
        let mut idx = 0usize;
        while idx < self.pending_file_queue.len() {
            let is_current = self.is_live_controller(self.pending_file_queue[idx].identity());
            if !is_current {
                self.pending_file_queue.remove(idx);
                continue;
            }
            match &self.pending_file_queue[idx] {
                QueuedFileTransferOp::DirectDownload { .. } => {
                    let Some(QueuedFileTransferOp::DirectDownload {
                        identity,
                        share_id,
                        entry_id,
                        name,
                    }) = self.pending_file_queue.remove(idx)
                    else {
                        break;
                    };
                    if self.start_stat_for_download(identity, share_id, entry_id, name, hosts) {
                        return true;
                    }
                }
                QueuedFileTransferOp::DirectUpload { .. } => {
                    let Some(QueuedFileTransferOp::DirectUpload {
                        identity,
                        share_id,
                        parent_entry,
                        local_path,
                    }) = self.pending_file_queue.remove(idx)
                    else {
                        break;
                    };
                    if self.spawn_upload_for_path(
                        identity,
                        share_id,
                        parent_entry,
                        local_path,
                        launcher,
                        hosts,
                    ) {
                        return true;
                    }
                }
                QueuedFileTransferOp::ClipboardUpload { .. } => {
                    let Some(QueuedFileTransferOp::ClipboardUpload {
                        identity,
                        local_path,
                    }) = self.pending_file_queue.get(idx).cloned()
                    else {
                        break;
                    };
                    let still_allowed = hosts
                        .get(identity.host_id)
                        .and_then(|h| h.native.work.as_ref())
                        .is_some_and(|w| {
                            w.grants.can_clipboard_write() && w.grants.can_files_write()
                        });
                    if !still_allowed {
                        self.pending_file_queue.remove(idx);
                        let msg =
                            en("Upload cancelled. Permission to send clipboard files was revoked.");
                        if let Some(work) = hosts
                            .get_mut(identity.host_id)
                            .and_then(|h| h.native.work.as_mut())
                        {
                            work.status_notice = Some(msg.to_owned());
                        }
                        launcher.toast(msg);
                        continue;
                    }
                    let route = self
                        .runtime
                        .as_ref()
                        .filter(|rt| rt.host_id() == identity.host_id)
                        .map(|rt| {
                            (
                                rt.clipboard_file_upload_ready(),
                                rt.clipboard_file_upload_negotiating(),
                            )
                        });
                    match route {
                        Some((true, _)) => {}
                        Some((false, true)) => {
                            // Wait for the explicit upload clipboard route to finish negotiating
                            // before reading and hashing the selected local file.
                            idx += 1;
                            continue;
                        }
                        _ => {
                            // The live route was refused, closed, or retired while grants still
                            // looked allowed; drop this attachment's pending selections loudly
                            // and never read/export the files.
                            self.pending_file_queue.remove(idx);
                            self.pending_file_queue.retain(|op| {
                                !matches!(
                                    op,
                                    QueuedFileTransferOp::ClipboardUpload {
                                        identity: queued,
                                        ..
                                    } if queued == &identity
                                )
                            });
                            let msg = en(
                                "The workstation clipboard is unavailable. Reconnect and try again.",
                            );
                            if let Some(work) = hosts
                                .get_mut(identity.host_id)
                                .and_then(|h| h.native.work.as_mut())
                            {
                                work.status_notice = Some(msg.to_owned());
                            }
                            launcher.toast(msg);
                            continue;
                        }
                    }
                    self.pending_file_queue.remove(idx);
                    if self.spawn_clipboard_upload_for_path(identity, local_path, launcher, hosts) {
                        return true;
                    }
                }
                QueuedFileTransferOp::ClipboardDownload {
                    identity,
                    offer_id,
                    offer: saved_offer,
                    requires_fresh_host_offer,
                } => {
                    if !has_presented {
                        idx += 1;
                        continue;
                    }
                    let host_id = identity.host_id;
                    let files_read_allowed = hosts
                        .get(host_id)
                        .and_then(|h| h.native.work.as_ref())
                        .is_some_and(|w| w.grants.can_files_read());
                    if !files_read_allowed {
                        self.pending_file_queue.remove(idx);
                        continue;
                    }
                    let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) else {
                        self.pending_file_queue.remove(idx);
                        continue;
                    };
                    // H4: Require an active real offer on the current clipboard route (never
                    // fabricating/restoring a pre-disconnect snapshot locally!).
                    let matched_offer = if *requires_fresh_host_offer {
                        rt.media_clipboard().find_matching_file_offer(
                            saved_offer.share,
                            saved_offer.source,
                            saved_offer.version,
                            saved_offer.size,
                            &saved_offer.sha256,
                        )
                    } else {
                        rt.media_clipboard().peek_file_offer(*offer_id).or_else(|| {
                            rt.media_clipboard().find_matching_file_offer(
                                saved_offer.share,
                                saved_offer.source,
                                saved_offer.version,
                                saved_offer.size,
                                &saved_offer.sha256,
                            )
                        })
                    };
                    let Some(fresh_offer) = matched_offer else {
                        if *requires_fresh_host_offer {
                            // Keep waiting until the host re-announces the matching clipboard
                            // offer on the reattached clipboard route.
                            idx += 1;
                        } else {
                            // Offer was declined or retired on the current connection.
                            self.pending_file_queue.remove(idx);
                        }
                        continue;
                    };
                    let _ = self.pending_file_queue.remove(idx);
                    match rt.start_clipboard_download(&fresh_offer, None) {
                        Ok(_) => {
                            // H8: `start_clipboard_download` placed the offer into `Negotiating`;
                            // `handle_file_negotiation_reply` promotes it to `Accepted` ONLY
                            // once the host confirms `RWBN` kind 7 (or `Failed` on rejection)!
                            return true;
                        }
                        Err(err) => {
                            launcher.toast(err);
                        }
                    }
                }
            }
        }
        false
    }

    /// H4: Initiates a clean `Disconnect` -> `Resume` file transport reset after a bound
    /// transfer cancellation so queued transfers advance automatically instead of stalling.
    fn begin_file_transport_reset(&mut self, launcher: &mut Launcher, hosts: &mut Hosts) -> bool {
        let Some(identity) = self.active_identity.clone() else {
            self.pending_file_queue.clear();
            return false;
        };
        let host_id = identity.host_id;
        let queued_ops: VecDeque<QueuedFileTransferOp> = self
            .pending_file_queue
            .drain(..)
            .filter(|op| op.identity() == &identity)
            .collect();
        if queued_ops.is_empty() {
            return false;
        }
        let Some(ticket) = self.hosts.get(&host_id).and_then(|e| e.ticket.clone()) else {
            self.revert_queued_clipboard_offers(&queued_ops);
            launcher.toast(en(
                "Transfer cancelled. Reattach before starting another file transfer.",
            ));
            return false;
        };
        let (expected_generation, expected_revision) = hosts
            .get(host_id)
            .and_then(|h| h.native.work.as_ref())
            .map(|w| (w.generation.max(ticket.generation), w.revision))
            .unwrap_or((ticket.generation.max(1), 0));
        let req_id = match self
            .hosts
            .get_mut(&host_id)
            .and_then(|e| e.request_ids.next_id().ok())
        {
            Some(id) => id,
            None => {
                self.revert_queued_clipboard_offers(&queued_ops);
                return false;
            }
        };
        let req = SessionRequest {
            attachment: ticket.attachment_token,
            generation: ticket.generation.max(1),
            request_id: req_id,
            expected_generation,
            expected_revision,
            action: SessionAction::Disconnect {},
        };
        if req.validate().is_ok()
            && self.send_api_request(host_id, WorkApiRequest::Session(req), hosts)
        {
            self.pending_file_transport_reset = Some(PendingFileTransportReset {
                host_id,
                generation: identity.generation,
                revision: expected_revision,
                stage: FileTransportResetStage::Disconnecting {
                    disconnect_request_id: req_id,
                },
                queued_ops,
            });
            return true;
        }
        self.revert_queued_clipboard_offers(&queued_ops);
        launcher.toast(en(
            "Transfer cancelled. Reattach before starting another file transfer.",
        ));
        false
    }

    fn revert_queued_clipboard_offers(&mut self, ops: &VecDeque<QueuedFileTransferOp>) {
        if let Some(rt) = self.runtime.as_mut() {
            for op in ops {
                if let QueuedFileTransferOp::ClipboardDownload { offer_id, .. } = op {
                    rt.media_clipboard_mut()
                        .set_file_offer_state(*offer_id, FileOfferState::Pending);
                }
            }
        }
    }

    fn abort_file_transport_reset(&mut self, launcher: &mut Launcher, notify: bool) {
        if let Some(reset) = self.pending_file_transport_reset.take() {
            self.revert_queued_clipboard_offers(&reset.queued_ops);
            if notify {
                launcher.toast(en(
                    "Could not reset the file transfer connection; please reattach and try again.",
                ));
            }
        }
    }

    fn start_stat_for_download(
        &mut self,
        identity: AttachmentIdentity,
        share_id: u64,
        entry_id: u64,
        display_name: String,
        hosts: &Hosts,
    ) -> bool {
        let host_id = identity.host_id;
        let (Some(client_id), Some(host)) = (hosts.identity().cloned(), hosts.get(host_id)) else {
            return false;
        };
        let record = host.connect_record();
        let Some(entry) = self.hosts.get_mut(&host_id) else {
            return false;
        };
        let Some(ticket) = entry.ticket.clone() else {
            return false;
        };
        let Ok(req) = build_validated_files_request(
            &mut entry.request_ids,
            &ticket.attachment_token,
            ticket.generation,
            FilesOperation::Stat {
                share: share_id,
                entry: entry_id,
            },
        ) else {
            return false;
        };
        let op_id = self.alloc_file_op_id();
        self.pending_file_ops.insert(
            op_id,
            ExpectedFileOp::StatForDownload {
                identity: identity.clone(),
                share_id,
                entry_id,
            },
        );
        self.in_flight_file_prep_op = Some(op_id);
        let sent = self
            .files_worker
            .spawn_stat_for_download(StatForDownloadJob {
                target: files::FilesHostTarget {
                    host_id,
                    identity: client_id,
                    record,
                },
                attachment_identity: identity,
                operation_id: op_id,
                cancel: Arc::clone(&self.active_cancel),
                share_id,
                entry_id,
                display_name,
                request: req,
            });
        if !sent {
            self.pending_file_ops.remove(&op_id);
            self.in_flight_file_prep_op = None;
        }
        sent
    }

    fn enqueue_dropped_upload(
        &mut self,
        identity: AttachmentIdentity,
        path: PathBuf,
        launcher: &mut Launcher,
        hosts: &Hosts,
    ) {
        let host_id = identity.host_id;
        let Some(work) = hosts.get(host_id).and_then(|h| h.native.work.as_ref()) else {
            return;
        };
        if !work.grants.can_files_write() {
            launcher.toast(en(
                "Uploading files requires the Files write grant on this PC.",
            ));
            return;
        }
        // H7: Never silently redirect a dropped file to a different share if the active
        // share is read-only or unavailable!
        let target = if let Some(active_id) = work.file_browser.active_share_id {
            let active_share = work.shared_folders.iter().find(|s| s.share_id == active_id);
            let is_writable = !work.file_browser.active_share_read_only
                && active_share.is_some_and(|s| !s.read_only);
            if !is_writable {
                launcher.toast(en(
                    "The active shared folder is read-only. Select a writable share before dropping files.",
                ));
                return;
            }
            Some((active_id, work.file_browser.current_parent_entry()))
        } else {
            let writable: Vec<_> = work
                .shared_folders
                .iter()
                .filter(|s| !s.read_only && s.share_id != 0)
                .collect();
            if writable.len() == 1 {
                Some((writable[0].share_id, None))
            } else {
                None
            }
        };
        let Some((share_id, parent_entry)) = target else {
            launcher.toast(en(
                "Open or select a writable shared folder before dropping files.",
            ));
            return;
        };
        if !self.is_live_controller(&identity) {
            launcher.toast(en("Take control of the workstation to transfer files."));
            return;
        }
        self.pending_file_queue
            .push_back(QueuedFileTransferOp::DirectUpload {
                identity,
                share_id,
                parent_entry,
                local_path: path,
            });
    }

    fn spawn_upload_for_path(
        &mut self,
        attachment_identity: AttachmentIdentity,
        share_id: u64,
        parent_entry: Option<u64>,
        local_path: PathBuf,
        launcher: &mut Launcher,
        hosts: &Hosts,
    ) -> bool {
        let host_id = attachment_identity.host_id;
        let (Some(identity), Some(host)) = (hosts.identity().cloned(), hosts.get(host_id)) else {
            launcher.toast(en("Client identity or paired PC is unavailable."));
            return false;
        };
        let entry = self.hosts.entry(host_id).or_default();
        let Some(ticket) = entry.ticket.as_ref() else {
            launcher.toast(en("Attach to the workstation before uploading files."));
            return false;
        };
        let Ok(request_id) = entry.request_ids.next_id() else {
            return false;
        };
        let attachment = ticket.attachment_token.clone();
        let generation = ticket.generation;
        let op_id = self.alloc_file_op_id();
        self.pending_file_ops.insert(
            op_id,
            ExpectedFileOp::PrepareUpload {
                identity: attachment_identity.clone(),
                share_id,
                parent_entry,
            },
        );
        self.in_flight_file_prep_op = Some(op_id);
        let sent = self.files_worker.spawn_prepare_upload(PrepareUploadJob {
            target: files::FilesHostTarget {
                host_id,
                identity,
                record: host.connect_record(),
            },
            attachment_identity,
            operation_id: op_id,
            cancel: Arc::clone(&self.active_cancel),
            attachment,
            generation,
            request_id,
            share_id,
            parent_entry,
            local_path,
        });
        if !sent {
            self.pending_file_ops.remove(&op_id);
            self.in_flight_file_prep_op = None;
            launcher.toast(en("File upload worker queue is busy; try again shortly."));
        }
        sent
    }

    fn spawn_clipboard_upload_for_path(
        &mut self,
        attachment_identity: AttachmentIdentity,
        local_path: PathBuf,
        launcher: &mut Launcher,
        hosts: &mut Hosts,
    ) -> bool {
        let host_id = attachment_identity.host_id;
        if !self.is_live_controller(&attachment_identity) {
            return false;
        }
        let allowed = hosts
            .get(host_id)
            .and_then(|h| h.native.work.as_ref())
            .is_some_and(|w| w.grants.can_clipboard_write() && w.grants.can_files_write());
        if !allowed {
            let msg = en("Upload cancelled. Permission to send clipboard files was revoked.");
            if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                work.status_notice = Some(msg.to_owned());
            }
            launcher.toast(msg);
            return false;
        }
        let op_id = self.alloc_file_op_id();
        self.pending_file_ops.insert(
            op_id,
            ExpectedFileOp::PrepareClipboardUpload {
                identity: attachment_identity.clone(),
            },
        );
        self.in_flight_file_prep_op = Some(op_id);
        let sent = self
            .files_worker
            .spawn_prepare_clipboard_upload(PrepareClipboardUploadJob {
                attachment_identity,
                operation_id: op_id,
                cancel: Arc::clone(&self.active_cancel),
                local_path,
            });
        if !sent {
            self.pending_file_ops.remove(&op_id);
            self.in_flight_file_prep_op = None;
            launcher.toast(en("File upload worker queue is busy; try again shortly."));
        }
        sent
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
            launcher.toast(en("This PC does not currently offer Work control."));
            return;
        }
        let Some(work_snapshot) = hosts.get(host_id).and_then(|h| h.native.work.clone()) else {
            if matches!(
                intent,
                nightjar_desktop_ui::ui::work::WorkIntent::RefreshStatus
            ) {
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

        let needs_file_control = matches!(
            intent,
            WorkIntent::RefreshSharedFolders
                | WorkIntent::BrowseSharedFolder { .. }
                | WorkIntent::BrowseDirectory { .. }
                | WorkIntent::DownloadSharedFile { .. }
                | WorkIntent::UploadFilesToShare { .. }
                | WorkIntent::UploadClipboardFile
                | WorkIntent::AcceptFileOffer { .. }
                | WorkIntent::ResumeTransfer { .. }
        );
        let needs_viewer_control = matches!(
            intent,
            WorkIntent::RefreshViewers
                | WorkIntent::InviteViewer { .. }
                | WorkIntent::RemoveViewer { .. }
        );
        let mut dispatch = translate_intent(&mut entry.request_ids, &ctx, intent);
        // The grants in a status response also describe potential permissions
        // for viewers. Only this live ticket may start a picker or file request.
        if (needs_file_control || needs_viewer_control)
            && !matches!(dispatch, DispatchedWorkAction::RefusedLocally(_))
        {
            let identity = active_ticket
                .map(|t| AttachmentIdentity::from_ticket(host_id, self.attachment_epoch, t));
            if !identity.as_ref().is_some_and(|id| {
                id.generation == work_snapshot.generation && self.is_live_controller(id)
            }) {
                let reason = if needs_viewer_control {
                    en("Attach to the workstation before performing this action.")
                } else {
                    en("Take control of the workstation to transfer files.")
                };
                dispatch = DispatchedWorkAction::RefusedLocally(reason.to_owned());
            }
        }
        match dispatch {
            DispatchedWorkAction::Api(api) => {
                let dispatched = self.send_api_request(host_id, api, hosts);
                if !dispatched
                    && let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                {
                    apply_error(work, en("Could not reach this PC's workstation worker."));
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

    fn send_api_request(
        &mut self,
        host_id: u64,
        request: WorkApiRequest,
        hosts: &mut Hosts,
    ) -> bool {
        match request {
            WorkApiRequest::RefreshStatus => hosts.refresh_workstation_status(host_id),
            WorkApiRequest::Session(req) => {
                let req_id = req.request_id;
                let expected_generation = req.expected_generation;
                let expected_revision = req.expected_revision;
                let action = req.action.clone();
                let sent = hosts.workstation_session_async(host_id, req);
                if sent {
                    if is_attach_action(&action) {
                        self.latest_attach_request = Some((host_id, req_id));
                    }
                    let expected_identity = if is_attach_action(&action) {
                        self.active_identity.clone()
                    } else {
                        self.active_identity
                            .clone()
                            .filter(|id| id.host_id == host_id)
                    };
                    let expected_epoch = self.attachment_epoch;
                    self.hosts
                        .entry(host_id)
                        .or_default()
                        .pending_session_requests
                        .insert(
                            req_id,
                            PendingSessionRequest {
                                expected_identity,
                                expected_epoch,
                                expected_generation,
                                expected_revision,
                                action,
                            },
                        );
                }
                sent
            }
            WorkApiRequest::Viewers(req) => {
                let pending = self
                    .active_identity
                    .as_ref()
                    .filter(|id| {
                        id.host_id == host_id
                            && id.generation == req.generation
                            && self.is_live_controller(id)
                    })
                    .map(|id| (req.request_id, id.clone()));
                let sent = hosts.workstation_viewers_async(host_id, req);
                if sent {
                    self.hosts.entry(host_id).or_default().pending_viewers = pending;
                }
                sent
            }
            WorkApiRequest::Displays(req) => hosts.workstation_displays_async(host_id, req),
            WorkApiRequest::Apps(req) => hosts.workstation_apps_async(host_id, req),
            WorkApiRequest::Manage(req) => hosts.workstation_manage_async(host_id, req),
            WorkApiRequest::Files(req) => {
                let Some(attachment_identity) = self
                    .active_identity
                    .clone()
                    .filter(|id| id.host_id == host_id)
                else {
                    return false;
                };
                let (Some(identity), Some(host)) = (hosts.identity().cloned(), hosts.get(host_id))
                else {
                    return false;
                };
                let record = host.connect_record();
                let cancel = Arc::clone(&self.active_cancel);
                match &req.operation {
                    FilesOperation::ListShares {} => {
                        let op_id = self.alloc_file_op_id();
                        self.pending_file_ops.insert(
                            op_id,
                            ExpectedFileOp::ListShares {
                                identity: attachment_identity.clone(),
                            },
                        );
                        if let Some(work) =
                            hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                        {
                            work.file_browser.loading = true;
                            work.file_browser.error = None;
                        }
                        let sent = self.files_worker.spawn_list_shares(
                            files::FilesHostTarget {
                                host_id,
                                identity,
                                record,
                            },
                            attachment_identity,
                            op_id,
                            cancel,
                            req,
                        );
                        if !sent {
                            self.pending_file_ops.remove(&op_id);
                        }
                        sent
                    }
                    FilesOperation::ListDirectory {
                        share,
                        parent_entry,
                        cursor,
                    } => {
                        let share_id = *share;
                        let parent = *parent_entry;
                        let cursor_clone = cursor.clone();
                        let expected_policy_revision = hosts
                            .get(host_id)
                            .and_then(|h| h.native.work.as_ref())
                            .map(|w| w.file_browser.policy_revision)
                            .filter(|&rev| rev != 0);
                        let op_id = self.alloc_file_op_id();
                        // H7: Prune any superseded ListDirectory operations and bind the single
                        // active browse operation + (share, parent, cursor) target strictly!
                        self.pending_file_ops
                            .retain(|_, op| !matches!(op, ExpectedFileOp::ListDirectory { .. }));
                        self.pending_file_ops.insert(
                            op_id,
                            ExpectedFileOp::ListDirectory {
                                identity: attachment_identity.clone(),
                                share_id,
                                parent_entry: parent,
                                cursor: cursor_clone.clone(),
                                expected_policy_revision,
                            },
                        );
                        if let Some(work) =
                            hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                        {
                            work.file_browser.loading = true;
                            work.file_browser.error = None;
                        }
                        let sent = self.files_worker.spawn_list_directory(ListDirectoryJob {
                            target: files::FilesHostTarget {
                                host_id,
                                identity,
                                record,
                            },
                            attachment_identity,
                            operation_id: op_id,
                            cancel,
                            share_id,
                            parent_entry: parent,
                            cursor: cursor_clone.clone(),
                            expected_policy_revision,
                            request: req,
                        });
                        if sent {
                            self.active_browse_op_id = Some(op_id);
                            self.active_browse_target = Some((share_id, parent, cursor_clone));
                        } else {
                            self.pending_file_ops.remove(&op_id);
                        }
                        sent
                    }
                    FilesOperation::Stat { .. } | FilesOperation::PrepareUpload { .. } => false,
                }
            }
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
            WorkLocalAction::Browser(action) => self.browser_action(host_id, action, hosts),
            WorkLocalAction::SwitchPresentation(mode) => {
                self.begin_presentation_switch(host_id, mode, None, launcher, hosts);
            }
            WorkLocalAction::ConfirmDesktopSwitch {
                target,
                expected_generation,
                expected_revision,
                viewer_visit_ids,
                reauthorize_viewers,
            } => {
                self.begin_presentation_switch(
                    host_id,
                    target,
                    Some((
                        expected_generation,
                        expected_revision,
                        viewer_visit_ids,
                        reauthorize_viewers,
                    )),
                    launcher,
                    hosts,
                );
            }
            WorkLocalAction::SelectActiveDisplay { display_id } => {
                // B5: Apply the EXACT same confirmation + atomic host-confirmed path to single-monitor entry points!
                let target = PresentationMode::SingleMonitor { display_id };
                self.begin_presentation_switch(host_id, target, None, launcher, hosts);
            }
            WorkLocalAction::ReleaseInput => {
                if let Some(rt) = self.runtime.as_mut() {
                    let _ = rt.handle_release_input(&mut self.video_sink);
                    let _ = self.video_sink.flush_to_windows(rt.windows_mut());
                }
                self.flush_local_media_teardown();
                launcher.toast(en("Workstation input released locally."));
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
            WorkLocalAction::ToggleMicrophoneMute => {
                // H6: Bind mute to active attachment, synchronously stop/wipe SDL + adapter
                // buffers on mute, and revalidate all preconditions before unmuting!
                let Some(identity) = self
                    .active_identity
                    .as_ref()
                    .filter(|id| id.host_id == host_id)
                else {
                    self.mic_source.set_muted(true);
                    launcher.toast(en(
                        "Attach to the workstation before toggling the microphone.",
                    ));
                    return;
                };
                let _ = identity;
                let (want_muted, mic_attached) = hosts
                    .get(host_id)
                    .and_then(|h| h.native.work.as_ref())
                    .map(|work| (!work.device_settings.mic_muted, work.microphone_attached()))
                    .unwrap_or((true, false));
                let confirmed_muted =
                    if let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) {
                        match rt.set_microphone_muted(
                            self.mic_source.as_mut(),
                            want_muted,
                            mic_attached,
                        ) {
                            Ok(muted) => muted,
                            Err(err) => {
                                launcher.toast(err);
                                true
                            }
                        }
                    } else {
                        self.mic_source.set_muted(true);
                        true
                    };
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.device_settings.mic_muted = confirmed_muted;
                    work.recording_active = work.any_recording_active();
                }
            }
            WorkLocalAction::BrowseSharedFolder { folder_id } => {
                let share_id = hosts
                    .get(host_id)
                    .and_then(|h| h.native.work.as_ref())
                    .and_then(|w| {
                        w.shared_folders
                            .iter()
                            .find(|f| f.id == folder_id)
                            .map(|f| f.share_id)
                    })
                    .filter(|&id| id != 0)
                    .or_else(|| folder_id.parse::<u64>().ok().filter(|&id| id != 0));
                if let Some(share_id) = share_id
                    && let Some(entry) = self.hosts.get_mut(&host_id)
                    && let Some(ticket) = entry.ticket.clone()
                    && let Ok(req) = build_validated_files_request(
                        &mut entry.request_ids,
                        &ticket.attachment_token,
                        ticket.generation,
                        FilesOperation::ListDirectory {
                            share: share_id,
                            parent_entry: None,
                            cursor: None,
                        },
                    )
                {
                    let _ = self.send_api_request(host_id, WorkApiRequest::Files(req), hosts);
                }
            }
            WorkLocalAction::DownloadSharedFile {
                share_id,
                entry_id,
                name,
            } => {
                let Some(identity) = self
                    .active_identity
                    .clone()
                    .filter(|id| id.host_id == host_id)
                else {
                    launcher.toast(en("Attach to the workstation before downloading files."));
                    return;
                };
                // H4: Queue behind any active transfer rather than issuing overlapping Stat/RWFT.
                self.pending_file_queue
                    .push_back(QueuedFileTransferOp::DirectDownload {
                        identity,
                        share_id,
                        entry_id,
                        name,
                    });
                let _ = self.pump_file_transfer_queue(launcher, hosts);
            }
            WorkLocalAction::UploadClipboardFile => {
                let Some(identity) = self
                    .active_identity
                    .clone()
                    .filter(|id| id.host_id == host_id)
                else {
                    let msg = en("Attach to the workstation before uploading files.");
                    if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                    {
                        work.status_notice = Some(msg.to_owned());
                    }
                    launcher.toast(msg);
                    return;
                };
                let grants = hosts
                    .get(host_id)
                    .and_then(|h| h.native.work.as_ref())
                    .map(|w| (w.grants.can_clipboard_write(), w.grants.can_files_write()));
                let msg = match grants {
                    Some((false, _)) => Some(en("Requires Clipboard write grant on the PC.")),
                    Some((_, false)) => Some(en(
                        "Uploading files requires the Files write grant on this PC.",
                    )),
                    None => Some(en("This PC does not currently offer Work control.")),
                    Some((true, true)) => None,
                };
                if let Some(msg) = msg {
                    if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                    {
                        work.status_notice = Some(msg.to_owned());
                    }
                    launcher.toast(msg);
                    return;
                }
                if !self
                    .runtime
                    .as_ref()
                    .is_some_and(|rt| rt.host_id() == host_id && rt.is_active())
                {
                    let msg = en("Attach to the workstation before uploading files.");
                    if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                    {
                        work.status_notice = Some(msg.to_owned());
                    }
                    launcher.toast(msg);
                    return;
                }
                let op_id = self.alloc_file_op_id();
                self.pending_file_ops.insert(
                    op_id,
                    ExpectedFileOp::ClipboardFilePicker {
                        identity: identity.clone(),
                    },
                );
                self.sync_clipboard_access(host_id, hosts);
                let parent_win = self
                    .runtime
                    .as_ref()
                    .and_then(|rt| {
                        rt.windows()
                            .focused_visible_surface()
                            .and_then(|k| rt.windows().handle_for(k))
                            .and_then(|h| rt.windows().backend().raw_window(h))
                    })
                    .unwrap_or(std::ptr::null_mut());
                self.files_worker.open_clipboard_file_picker(
                    identity,
                    op_id,
                    Arc::clone(&self.active_cancel),
                    parent_win,
                );
            }
            WorkLocalAction::UploadFilesToShare {
                share_id,
                parent_entry,
            } => {
                let Some(identity) = self
                    .active_identity
                    .clone()
                    .filter(|id| id.host_id == host_id)
                else {
                    launcher.toast(en("Attach to the workstation before uploading files."));
                    return;
                };
                let target = ApprovedUploadTarget {
                    share_id,
                    parent_entry,
                };
                let op_id = self.alloc_file_op_id();
                self.pending_file_ops.insert(
                    op_id,
                    ExpectedFileOp::FilePicker {
                        identity: identity.clone(),
                        target,
                    },
                );
                let parent_win = self
                    .runtime
                    .as_ref()
                    .and_then(|rt| {
                        rt.windows()
                            .focused_visible_surface()
                            .and_then(|k| rt.windows().handle_for(k))
                            .and_then(|h| rt.windows().backend().raw_window(h))
                    })
                    .unwrap_or(std::ptr::null_mut());
                self.files_worker.open_file_picker(
                    identity,
                    op_id,
                    target,
                    Arc::clone(&self.active_cancel),
                    parent_win,
                );
            }
            WorkLocalAction::AcceptFileOffer { offer_id } => {
                // H8: Keep offer actionable (`Pending` / `Failed`) until host confirms `RWBN` kind 7!
                let Some(identity) = self
                    .active_identity
                    .clone()
                    .filter(|id| id.host_id == host_id)
                else {
                    launcher.toast(en(
                        "Attach to the workstation before accepting file offers.",
                    ));
                    return;
                };
                let offer = self
                    .runtime
                    .as_ref()
                    .filter(|r| r.host_id() == host_id)
                    .and_then(|rt| rt.media_clipboard().peek_file_offer(offer_id));
                let Some(offer) = offer else {
                    launcher.toast(en("That file offer is no longer available."));
                    return;
                };
                if matches!(
                    offer.state,
                    FileOfferState::Negotiating | FileOfferState::Accepted
                ) {
                    return;
                }
                let already_queued = self.pending_file_queue.iter().any(|op| {
                    matches!(
                        op,
                        QueuedFileTransferOp::ClipboardDownload {
                            offer_id: id,
                            offer: queued_offer,
                            requires_fresh_host_offer,
                            ..
                        } if if *requires_fresh_host_offer {
                            queued_offer.share == offer.share
                                && queued_offer.source == offer.source
                                && queued_offer.version == offer.version
                                && queued_offer.size == offer.size
                                && queued_offer.sha256 == offer.sha256
                        } else {
                            *id == offer_id
                        }
                    )
                });
                if already_queued {
                    return;
                }
                if matches!(offer.state, FileOfferState::Failed { .. })
                    && let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id)
                {
                    rt.media_clipboard_mut()
                        .set_file_offer_state(offer_id, FileOfferState::Pending);
                }
                self.pending_file_queue
                    .push_back(QueuedFileTransferOp::ClipboardDownload {
                        identity,
                        offer_id,
                        offer,
                        requires_fresh_host_offer: false,
                    });
                let _ = self.pump_file_transfer_queue(launcher, hosts);
            }
            WorkLocalAction::DeclineFileOffer { offer_id } => {
                // H4: Capture offer wire tuple before declining so we purge ANY matching queued
                // ClipboardDownload from BOTH `pending_file_queue` AND `pending_file_transport_reset`!
                let declined_sig = self
                    .runtime
                    .as_ref()
                    .filter(|r| r.host_id() == host_id)
                    .and_then(|rt| rt.media_clipboard().peek_file_offer(offer_id))
                    .map(|o| (o.share, o.source, o.version, o.size, o.sha256));
                let matches_declined = |op: &QueuedFileTransferOp| match op {
                    QueuedFileTransferOp::ClipboardDownload {
                        identity,
                        offer_id: qid,
                        offer,
                        requires_fresh_host_offer,
                    } if identity.host_id == host_id => {
                        let matches_wire = declined_sig.is_some_and(|(sh, src, ver, sz, sha)| {
                            offer.share == sh
                                && offer.source == src
                                && offer.version == ver
                                && offer.size == sz
                                && offer.sha256 == sha
                        });
                        if *requires_fresh_host_offer {
                            matches_wire
                        } else {
                            *qid == offer_id || matches_wire
                        }
                    }
                    _ => false,
                };
                self.pending_file_queue.retain(|op| !matches_declined(op));
                if let Some(reset) = self
                    .pending_file_transport_reset
                    .as_mut()
                    .filter(|r| r.host_id == host_id)
                {
                    reset.queued_ops.retain(|op| !matches_declined(op));
                }
                if let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) {
                    let _ = rt.media_clipboard_mut().decline_file_offer(offer_id);
                }
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.file_offers.retain(|o| o.offer_id != offer_id);
                }
            }
            WorkLocalAction::PauseTransfer { transfer_id } => {
                if let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) {
                    let _ = rt.pause_file_transfer(transfer_id);
                }
            }
            WorkLocalAction::ResumeTransfer { transfer_id } => {
                // Explicit user click supplies fresh_consent = true (B3).
                if let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id)
                    && let Err(err) = rt.resume_file_transfer(transfer_id, true)
                {
                    launcher.toast(err);
                }
            }
            WorkLocalAction::CancelTransfer { transfer_id } => {
                // B4: Scope cancellation strictly to the current active attachment for `host_id`
                // so a reused `transfer_id` can NEVER cancel another host or attachment's worker!
                if let Some(active) = self
                    .active_identity
                    .clone()
                    .filter(|id| id.host_id == host_id)
                {
                    let keys: Vec<(AttachmentIdentity, u64)> = self
                        .active_publish_cancels
                        .iter()
                        .filter(|((id, _), (tid, _))| *id == active && *tid == transfer_id)
                        .map(|(k, _)| k.clone())
                        .collect();
                    for key in keys {
                        if let Some((_, job_cancel)) = self.active_publish_cancels.remove(&key) {
                            job_cancel.store(true, Ordering::SeqCst);
                        }
                    }
                }
                if let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) {
                    let _ = rt.cancel_file_transfer(transfer_id);
                } else if let Some(detached) = self.detached_sessions.get_mut(&host_id) {
                    let cancelled = detached.cancel_file_transfer(transfer_id);
                    if cancelled {
                        let snapshots: Vec<_> = detached
                            .transfers
                            .values()
                            .map(files::ManagedFileTransfer::to_ui_model)
                            .collect();
                        if let Some(work) =
                            hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                            && work.transfers != snapshots
                        {
                            work.transfers = snapshots;
                        }
                    }
                }
                // H4: Advance queued transfers cleanly (initiating automatic Disconnect -> Resume
                // transport reset if a bound wire transfer was cancelled while more remain queued).
                let advanced = self.pump_file_transfer_queue(launcher, hosts);
                if !advanced
                    && self
                        .runtime
                        .as_ref()
                        .is_some_and(|rt| rt.host_id() == host_id && rt.needs_transport_reset())
                {
                    launcher.toast(en(
                        "Transfer cancelled. Reattach before starting another file transfer.",
                    ));
                }
            }
            WorkLocalAction::OpenWorkTab(tab) => {
                launcher.work_ui.select_tab(tab);
            }
            WorkLocalAction::RunConnectionDiagnostics => {
                let _ = hosts.refresh_workstation_status(host_id);
            }
            WorkLocalAction::RestoreWorkspace { .. } => {
                // H8: Honest refusal when no live workspace session exists; never fake success via refresh.
                let has_workspace = hosts
                    .get(host_id)
                    .is_some_and(|h| h.native.workspace.is_some());
                let msg = if has_workspace {
                    en("Use the Workspaces panel below to restore a saved workspace.")
                } else {
                    en("Attach as controller before restoring a saved workspace.")
                };
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.status_notice = Some(msg.to_owned());
                }
                launcher.toast(msg);
            }
            WorkLocalAction::SetQualityMode(_)
            | WorkLocalAction::SetBatterySaver(_)
            | WorkLocalAction::SetResourceProfile(_)
            | WorkLocalAction::ApplyCustomResourceCaps(_)
            | WorkLocalAction::CreateAppShortcut { .. }
            | WorkLocalAction::ApplySavedLayout { .. }
            | WorkLocalAction::ToggleDriveMount { .. } => {
                // H8: Refuse host-unsupported controls honestly instead of faking local mutation.
                let msg = en("This workstation control is not supported by the host yet.");
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    work.status_notice = Some(msg.to_owned());
                }
                launcher.toast(msg);
            }
        }
    }

    /// B5: Atomic host-confirmed presentation switch (`SessionAction::SwitchPresentation`).
    /// Never mutates local presentation optimistically before the host returns
    /// `SessionReply::Ticket` with matching authoritative `ticket.scope` (`"desktop"` or
    /// `"apps"`), never ignores enqueue failures, and enforces viewer confirmation /
    /// audience continuity across ALL Desktop and Single-Monitor entry points.
    fn begin_presentation_switch(
        &mut self,
        host_id: u64,
        target: PresentationMode,
        confirmation: Option<(u64, u64, Vec<u64>, bool)>,
        launcher: &mut Launcher,
        hosts: &mut Hosts,
    ) {
        let Some(identity) = self
            .active_identity
            .clone()
            .filter(|id| id.host_id == host_id && id.role == WorkRole::Control)
        else {
            launcher.toast(en(
                "An active controller attachment is required to switch presentation.",
            ));
            return;
        };
        // B5: Serialize overlapping switches — never overwrite an in-flight SwitchPresentation!
        if self
            .pending_presentation_switch
            .as_ref()
            .is_some_and(|p| p.identity == identity)
        {
            let msg =
                en("A presentation switch is already in progress. Wait for the host to confirm.");
            if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                work.status_notice = Some(msg.to_owned());
            }
            launcher.toast(msg);
            return;
        }
        let Some(work) = hosts.get(host_id).and_then(|h| h.native.work.as_ref()) else {
            return;
        };
        let (wire_target, expected_scope) = match target {
            PresentationMode::AppWindows => {
                if !work.capabilities.multi_app {
                    launcher.toast(en(
                        "Multi-app window presentation is not advertised by this host.",
                    ));
                    return;
                }
                (PresentationTarget::Apps, "apps")
            }
            PresentationMode::Desktop | PresentationMode::SingleMonitor { .. } => {
                if !work.capabilities.desktop_presentation {
                    launcher.toast(en(
                        "Full Desktop presentation is not advertised by this host.",
                    ));
                    return;
                }
                (PresentationTarget::Desktop, "desktop")
            }
        };

        let current_gen = work.generation;
        let current_rev = work.revision;
        let non_self_viewers: Vec<(u64, String)> = work
            .viewers
            .iter()
            .filter(|v| !v.is_self)
            .map(|v| (v.visit_id, v.device.clone()))
            .collect();

        let (disconnect_viewers, reauthorize_viewers) = match wire_target {
            PresentationTarget::Apps => (false, Vec::new()),
            PresentationTarget::Desktop => match confirmation {
                None => {
                    if !non_self_viewers.is_empty() {
                        let msg = en(
                            "Confirm disconnecting active viewers before switching to Full Desktop.",
                        );
                        if let Some(work) =
                            hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                        {
                            work.status_notice = Some(msg.to_owned());
                        }
                        launcher.toast(msg);
                        return;
                    }
                    (false, Vec::new())
                }
                Some((exp_gen, exp_rev, confirmed_ids, reauthorize)) => {
                    let drift_msg = en(
                        "Viewer audience changed before confirmation; review viewers and try again.",
                    );
                    if exp_gen != current_gen || exp_rev != current_rev {
                        if let Some(work) =
                            hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                        {
                            work.status_notice = Some(drift_msg.to_owned());
                        }
                        launcher.toast(drift_msg);
                        let _ = hosts.refresh_workstation_status(host_id);
                        self.request_viewers_refresh(host_id, hosts);
                        return;
                    }
                    let has_unresolved_visit_id = non_self_viewers.iter().any(|(vid, _)| *vid == 0);
                    let live_ids: BTreeSet<u64> =
                        non_self_viewers.iter().map(|(vid, _)| *vid).collect();
                    let confirmed_set: BTreeSet<u64> = confirmed_ids.iter().copied().collect();
                    if reauthorize {
                        if confirmed_ids.is_empty()
                            || confirmed_ids.len() > MAX_REAUTHORIZE_VIEWERS
                            || confirmed_ids.contains(&0)
                            || confirmed_set.len() != confirmed_ids.len()
                            || has_unresolved_visit_id
                            || live_ids != confirmed_set
                        {
                            if let Some(work) =
                                hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                            {
                                work.status_notice = Some(drift_msg.to_owned());
                            }
                            launcher.toast(drift_msg);
                            let _ = hosts.refresh_workstation_status(host_id);
                            self.request_viewers_refresh(host_id, hosts);
                            return;
                        }
                        let sorted: Vec<u64> = confirmed_set.into_iter().collect();
                        (false, sorted)
                    } else {
                        // B5: Never skip audience drift comparison on empty or unresolved live
                        // audiences! If viewers changed or any visit ID is unresolved, refuse
                        // cleanly and refresh status + viewers!
                        if has_unresolved_visit_id
                            || confirmed_ids.contains(&0)
                            || confirmed_set.len() != confirmed_ids.len()
                            || live_ids != confirmed_set
                        {
                            if let Some(work) =
                                hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                            {
                                work.status_notice = Some(drift_msg.to_owned());
                            }
                            launcher.toast(drift_msg);
                            let _ = hosts.refresh_workstation_status(host_id);
                            self.request_viewers_refresh(host_id, hosts);
                            return;
                        }
                        // Atomic host-enforced disconnect of all native + connected browser viewers.
                        (true, Vec::new())
                    }
                }
            },
        };

        let Some(ticket) = self.hosts.get(&host_id).and_then(|e| e.ticket.clone()) else {
            launcher.toast(en(
                "Attach to the workstation before switching presentation.",
            ));
            return;
        };
        let Some(entry) = self.hosts.get_mut(&host_id) else {
            return;
        };
        let Ok(req_id) = entry.request_ids.next_id() else {
            return;
        };
        let action = SessionAction::SwitchPresentation {
            target: wire_target,
            disconnect_viewers,
            reauthorize_viewers,
        };
        let req = SessionRequest {
            attachment: ticket.attachment_token,
            generation: ticket.generation.max(1),
            request_id: req_id,
            expected_generation: current_gen,
            expected_revision: current_rev,
            action: action.clone(),
        };
        if req.validate().is_err() || !hosts.workstation_session_async(host_id, req) {
            let msg = en("Failed to request presentation switch from host; keeping current view.");
            if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                work.status_notice = Some(msg.to_owned());
            }
            launcher.toast(msg);
            return;
        }
        let expected_epoch = self.attachment_epoch;
        if let Some(entry) = self.hosts.get_mut(&host_id) {
            entry.pending_session_requests.insert(
                req_id,
                PendingSessionRequest {
                    expected_identity: Some(identity.clone()),
                    expected_epoch,
                    expected_generation: current_gen,
                    expected_revision: current_rev,
                    action: action.clone(),
                },
            );
        }
        self.pending_presentation_switch = Some(PendingPresentationSwitch {
            identity,
            request_id: req_id,
            target,
            expected_scope,
            action,
        });
    }

    fn request_viewers_refresh(&mut self, host_id: u64, hosts: &mut Hosts) {
        let Some(entry) = self.hosts.get_mut(&host_id) else {
            return;
        };
        let Some(ticket) = entry.ticket.clone() else {
            return;
        };
        let Ok(request_id) = entry.request_ids.next_id() else {
            return;
        };
        let req = ViewersRequest {
            attachment: ticket.attachment_token,
            generation: ticket.generation.max(1),
            request_id,
            operation: ViewersOperation::List {},
        };
        if req.validate().is_ok() {
            let _ = self.send_api_request(host_id, WorkApiRequest::Viewers(req), hosts);
        }
    }

    fn commit_presentation_switch(
        &mut self,
        host_id: u64,
        target: PresentationMode,
        disconnect_viewers: bool,
        ticket: AttachmentTicket,
        hosts: &mut Hosts,
    ) {
        if let Some(entry) = self.hosts.get_mut(&host_id) {
            entry.ticket = Some(ticket.clone());
            entry.extras.ticket_scope = Some(ticket.scope.clone());
            if disconnect_viewers {
                // B5: Clear cached detailed viewers immediately so stale viewers never survive
                // across `Status` re-projection while the fresh `ViewersOperation::List` is in flight.
                entry.extras.viewers = None;
            }
        }
        if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
            work.presentation = target;
            if let PresentationMode::SingleMonitor { display_id } = target {
                work.active_display_id = Some(display_id);
            }
            if disconnect_viewers {
                work.viewers.retain(|v| v.is_self);
                work.sharing_active = !work.viewers.is_empty();
            }
            work.status_notice = None;
        }
        if let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) {
            // B5: Synchronize BOTH runtime cached ticket/endpoint scope AND window presentation!
            rt.apply_confirmed_presentation_switch(target, ticket);
            if rt.has_host_video_tracks() {
                rt.request_video_renegotiation();
            }
        }
        if disconnect_viewers {
            self.request_viewers_refresh(host_id, hosts);
        }
    }

    fn sync_runtime_capabilities_and_peripherals(&mut self, host_id: u64, hosts: &Hosts) {
        let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) else {
            return;
        };
        if let Some(entry) = self.hosts.get(&host_id) {
            rt.set_capabilities(entry.extras.capabilities);
        }
        if let Some(work) = hosts.get(host_id).and_then(|h| h.native.work.as_ref()) {
            let playback = work.grants.has_peripheral(PeripheralClass::Playback);
            let mic = work.grants.has_peripheral(PeripheralClass::Microphone)
                && work.microphone_attached();
            let tablet = work.grants.has_peripheral(PeripheralClass::Tablet);
            let current = work.generation == rt.stamp().generation && work.grants.can_control();
            rt.sync_file_grants(
                current && work.grants.can_files_read(),
                current && work.grants.can_files_write(),
            );
            rt.sync_peripheral_grants(playback, mic, tablet);
            let _ = rt.set_microphone_muted(
                self.mic_source.as_mut(),
                work.device_settings.mic_muted,
                work.microphone_attached(),
            );
        }
    }

    /// True while an explicit clipboard-file upload is picking, hashing, queued, or live on
    /// the current attachment.
    fn clipboard_file_upload_activity(&self, host_id: u64) -> bool {
        if !self
            .active_identity
            .as_ref()
            .is_some_and(|identity| identity.host_id == host_id)
        {
            return false;
        }
        self.pending_file_ops.values().any(|op| match op {
            ExpectedFileOp::ClipboardFilePicker { identity }
            | ExpectedFileOp::PrepareClipboardUpload { identity } => identity.host_id == host_id,
            _ => false,
        }) || self.pending_file_queue.iter().any(|op| {
            matches!(
                op,
                QueuedFileTransferOp::ClipboardUpload { identity, .. }
                    if identity.host_id == host_id
            )
        }) || self
            .runtime
            .as_ref()
            .is_some_and(|rt| rt.host_id() == host_id && rt.has_clipboard_file_upload_activity())
    }

    fn sync_clipboard_access(&mut self, host_id: u64, hosts: &Hosts) {
        if !self
            .runtime
            .as_ref()
            .is_some_and(|r| r.host_id() == host_id)
        {
            return;
        }
        let Some(work) = hosts.get(host_id).and_then(|h| h.native.work.as_ref()) else {
            if let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) {
                rt.teardown_os_clipboard(self.clipboard_backend.as_mut());
            }
            self.local_clipboard_dirty = false;
            return;
        };
        let auto_read =
            work.device_settings.clipboard_read_enabled && work.grants.can_clipboard_read();
        let auto_write =
            work.device_settings.clipboard_write_enabled && work.grants.can_clipboard_write();
        let file_read_grants = work.grants.can_clipboard_read() && work.grants.can_files_read();
        let file_write_grants = work.grants.can_clipboard_write() && work.grants.can_files_write();
        let upload_needed = file_write_grants && self.clipboard_file_upload_activity(host_id);
        // Clipboard-file offers/downloads need the read+files_read clipboard route without
        // ever publishing host clipboard text/images to the local OS clipboard when automatic
        // clipboard sync is off. Explicit uploads similarly negotiate write+files_write while
        // `set_os_clipboard_sync` keeps automatic OS clipboard export suppressed.
        let read = auto_read || file_read_grants;
        let write = auto_write || upload_needed;
        let access = nightjar_core::work_clipboard::Access {
            read,
            write,
            files_read: read && file_read_grants,
            files_write: write && file_write_grants,
        };
        let Some(rt) = self.runtime.as_mut().filter(|r| r.host_id() == host_id) else {
            return;
        };
        // When automatic clipboard sync is off but file grants still negotiate the route, keep
        // OS clipboard read/publish suppressed. Without file grants (or with the toggle on),
        // preserve the runtime's normal OS clipboard behavior for direct use/tests.
        let os_read_allowed = auto_read || !file_read_grants;
        let os_write_allowed = auto_write || !file_write_grants;
        rt.set_os_clipboard_sync(os_read_allowed, os_write_allowed);
        rt.sync_clipboard_grant(access);
        if !access.read && !access.write {
            rt.teardown_os_clipboard(self.clipboard_backend.as_mut());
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
                let known_before = self.known_status_revision(host_id, hosts);
                if let Some((prev_gen, prev_rev)) = known_before
                    && status.generation == prev_gen
                    && status.revision < prev_rev
                {
                    // A delayed older status for the same generation must never roll back the
                    // monotonic revision or overwrite a newer route-confirmed snapshot.
                    return;
                }
                let entry = self.hosts.entry(host_id).or_default();
                entry.extras.capabilities = status.capabilities;
                // B5: Track authoritative status `(generation, revision)` watermark — using
                // `Option<(u64, u64)>` so an authoritative zero-generation ended/idle status is
                // NEVER confused with an unknown baseline — and clear cached detailed viewers
                // whenever status reports an empty audience or advances past cached Viewers!
                let previous_status = entry.latest_status.or(known_before);
                let status_is_newer = match previous_status {
                    None => true,
                    Some((prev_gen, prev_rev)) => {
                        status.generation != prev_gen || status.revision >= prev_rev
                    }
                };
                if status_is_newer {
                    entry.latest_status = Some((status.generation, status.revision));
                }
                if status.viewers.is_empty()
                    || entry.extras.viewers.as_ref().is_some_and(|v| {
                        v.generation != status.generation || v.revision < status.revision
                    })
                {
                    entry.extras.viewers = None;
                }
                let next = {
                    let prev = hosts.get(host_id).and_then(|h| h.native.work.as_ref());
                    project_if_offered(offered, Some(&status), prev, &entry.extras, &local_name)
                };
                if let Some(host) = hosts.get_mut(host_id) {
                    host.native.work = next;
                }
                // A detached controller has no live runtime to revoke. Do not retain
                // its handles through a host end, lost isolation or a different owner.
                if let Some(saved) = self.detached_sessions.get_mut(&host_id) {
                    // The host increments its revision when it prunes the visit.
                    // A generation step with a reset revision can be a new host run.
                    let continuous = previous_status.is_none_or(|(generation, revision)| {
                        if status.generation == generation {
                            status.revision >= revision
                        } else {
                            status.generation > generation && status.revision > revision
                        }
                    });
                    if offered
                        && continuous
                        && status.caller.control
                        && status.controller.is_none()
                        && matches!(
                            status.phase,
                            nightjar_core::http::native_api::workstation::WorkPhase::Detached
                                | nightjar_core::http::native_api::workstation::WorkPhase::Active
                        )
                        && saved.permits_generation(status.generation)
                        && hosts.get(host_id).zip(hosts.identity()).is_some_and(
                            |(host, identity)| {
                                saved.same_pairing(host_id, &host.connect_record(), identity)
                            },
                        )
                    {
                        saved.retain_granted_files(&status.caller);
                    } else {
                        self.detached_sessions.remove(&host_id);
                    }
                    self.clear_host_session_ui_snapshots(host_id, hosts);
                }
                // If the host ended or blocked the workstation while we had a live runtime, tear down immediately.
                let live_phase = hosts
                    .get(host_id)
                    .and_then(|h| h.native.work.as_ref())
                    .map(|w| w.phase);
                if self
                    .runtime
                    .as_ref()
                    .is_some_and(|rt| rt.host_id() == host_id)
                {
                    match live_phase {
                        Some(WorkSessionPhase::Ended) => {
                            // H1 + B2: Release toolbar GUI textures BEFORE destroying SDL renderers
                            // and close any open confirmation modal immediately!
                            launcher.work_ui.close_dialog();
                            self.abort_file_transport_reset(launcher, false);
                            self.release_toolbar_gui_renderer();
                            self.invalidate_active_attachment();
                            if let Some(mut rt) = self.runtime.take() {
                                let _ = rt.handle_host_ended(&mut self.video_sink);
                            }
                            self.detached_sessions.remove(&host_id);
                            self.flush_local_media_teardown();
                            self.clear_host_session_ui_snapshots(host_id, hosts);
                            if let Some(entry) = self.hosts.get_mut(&host_id) {
                                entry.ticket = None;
                                entry.extras.local_role = None;
                                entry.extras.ticket_scope = None;
                                entry.last_video_display_layout = None;
                            }
                            self.sync_launcher_attachment(launcher);
                        }
                        Some(WorkSessionPhase::Blocked) => {
                            // H1 + B2: Release toolbar GUI textures BEFORE destroying SDL renderers
                            // and close any open confirmation modal immediately!
                            launcher.work_ui.close_dialog();
                            self.abort_file_transport_reset(launcher, false);
                            self.release_toolbar_gui_renderer();
                            self.invalidate_active_attachment();
                            if let Some(mut rt) = self.runtime.take() {
                                let _ = rt.handle_revocation(
                                    LossReason::IsolationLost,
                                    &mut self.video_sink,
                                );
                            }
                            self.detached_sessions.remove(&host_id);
                            self.flush_local_media_teardown();
                            self.clear_host_session_ui_snapshots(host_id, hosts);
                            if let Some(entry) = self.hosts.get_mut(&host_id) {
                                entry.ticket = None;
                                entry.extras.local_role = None;
                                entry.extras.ticket_scope = None;
                                entry.last_video_display_layout = None;
                            }
                            self.sync_launcher_attachment(launcher);
                        }
                        _ => {
                            self.sync_runtime_capabilities_and_peripherals(host_id, hosts);
                            self.sync_clipboard_access(host_id, hosts);
                            self.sync_webauthn_access(host_id, hosts);
                        }
                    }
                }
                self.sync_webauthn_banner(launcher);
                // H4: Step 2 of automatic file-transfer transport reset: authoritative post-disconnect
                // status arrived with the host's incremented `revision` — now send `Resume` with
                // that fresh `expected_revision` (never reusing the stale pre-disconnect revision)!
                if let Some(mut reset) = self.pending_file_transport_reset.take_if(|r| {
                    r.host_id == host_id
                        && matches!(r.stage, FileTransportResetStage::RefreshingStatus)
                }) {
                    // Resume only from the post-disconnect status. The host refuses
                    // Resume while another controller or viewer keeps it active.
                    let can_resume = status_is_newer
                        && status.revision > reset.revision
                        && status.phase
                            == nightjar_core::http::native_api::workstation::WorkPhase::Detached
                        && self.detached_sessions.get(&host_id).is_some_and(|session| {
                            session.generation == reset.generation
                                && session.permits_generation(status.generation)
                        });
                    reset.queued_ops.retain(|op| match op {
                        QueuedFileTransferOp::DirectDownload { .. } => {
                            status.caller.files_read && status.capabilities.files_download
                        }
                        QueuedFileTransferOp::DirectUpload { .. } => status.caller.files_write,
                        QueuedFileTransferOp::ClipboardUpload { .. } => {
                            status.caller.files_write && status.caller.clipboard_write
                        }
                        QueuedFileTransferOp::ClipboardDownload { .. } => {
                            status.caller.files_read && status.caller.clipboard_read
                        }
                    });
                    if !can_resume || reset.queued_ops.is_empty() {
                        self.pending_file_transport_reset = Some(reset);
                        self.abort_file_transport_reset(launcher, !can_resume);
                    } else {
                        let expected_generation = status.generation;
                        let expected_revision = status.revision;
                        let resume_req_id = self
                            .hosts
                            .get_mut(&host_id)
                            .and_then(|e| e.request_ids.next_id().ok());
                        let sent_resume = resume_req_id.is_some_and(|req_id| {
                            let req = SessionRequest {
                                attachment: String::new(),
                                generation: expected_generation,
                                request_id: req_id,
                                expected_generation,
                                expected_revision,
                                action: SessionAction::Resume {},
                            };
                            if req.validate().is_ok()
                                && self.send_api_request(
                                    host_id,
                                    WorkApiRequest::Session(req),
                                    hosts,
                                )
                            {
                                reset.stage = FileTransportResetStage::Resuming {
                                    resume_request_id: req_id,
                                };
                                reset.generation = expected_generation;
                                self.pending_file_transport_reset = Some(reset);
                                true
                            } else {
                                false
                            }
                        });
                        if !sent_resume {
                            launcher.toast(en(
                                "Could not reset the file transfer connection; please reattach and try again.",
                            ));
                        }
                    }
                }
            }
            WorkstationEvent::Status(Err(err)) => {
                if self.pending_file_transport_reset.as_ref().is_some_and(|r| {
                    r.host_id == host_id
                        && matches!(r.stage, FileTransportResetStage::RefreshingStatus)
                }) {
                    self.abort_file_transport_reset(launcher, true);
                }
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
            WorkstationEvent::Session {
                request_id: origin_req_id,
                action,
                result,
            } => match result {
                Ok(SessionReply::Ticket {
                    request_id, ticket, ..
                }) => {
                    if origin_req_id != 0 && request_id != origin_req_id {
                        return;
                    }
                    let pending = self
                        .hosts
                        .get_mut(&host_id)
                        .and_then(|e| e.pending_session_requests.remove(&request_id));
                    self.handle_session_ticket(
                        host_id, request_id, action, ticket, pending, launcher, hosts,
                    );
                }
                Ok(SessionReply::Refused {
                    request_id,
                    reason,
                    message,
                    ..
                }) => {
                    if origin_req_id != 0 && request_id != origin_req_id {
                        return;
                    }
                    let pending = self
                        .hosts
                        .get_mut(&host_id)
                        .and_then(|e| e.pending_session_requests.remove(&request_id));
                    let was_latest_attach =
                        self.latest_attach_request == Some((host_id, request_id));
                    if was_latest_attach {
                        self.latest_attach_request = None;
                    }
                    if self.pending_presentation_switch.as_ref().is_some_and(|p| {
                        p.identity.host_id == host_id && p.request_id == request_id
                    }) {
                        self.pending_presentation_switch = None;
                    }
                    let matched_reset =
                        self.pending_file_transport_reset.as_ref().is_some_and(|r| {
                            r.host_id == host_id
                                && matches!(
                                    r.stage,
                                    FileTransportResetStage::Disconnecting {
                                        disconnect_request_id: id
                                    } | FileTransportResetStage::Resuming {
                                        resume_request_id: id
                                    } if id == request_id
                                )
                        });
                    if matched_reset {
                        self.abort_file_transport_reset(launcher, true);
                    }
                    // B3: Require an exact matching, un-superseded pending request before
                    // mutating live state so a superseded/stale refusal can NEVER transition
                    // the current live session to `Blocked`!
                    let Some(pending) = pending.filter(|p| p.action == action) else {
                        return;
                    };
                    if !self.pending_request_is_current(host_id, &pending, was_latest_attach) {
                        return;
                    }
                    if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                    {
                        apply_refusal(work, reason, &message);
                    }
                    // B3: Correlate StaleAttachment refusal strictly to the active attachment!
                    let matches_active = self
                        .runtime
                        .as_ref()
                        .is_some_and(|rt| rt.host_id() == host_id)
                        && pending.expected_identity.is_some()
                        && pending.expected_identity == self.active_identity;
                    if reason == RefusalReason::StaleAttachment && matches_active {
                        launcher.work_ui.close_dialog();
                        self.abort_file_transport_reset(launcher, false);
                        self.teardown_host_session(host_id, Some(LossReason::Revoked));
                        self.clear_host_session_ui_snapshots(host_id, hosts);
                        self.sync_webauthn_banner(launcher);
                        self.sync_launcher_attachment(launcher);
                    } else if matches!(action, SessionAction::SwitchPresentation { .. })
                        && matches!(
                            reason,
                            RefusalReason::ConfirmRequired | RefusalReason::RevisionConflict
                        )
                    {
                        let _ = hosts.refresh_workstation_status(host_id);
                        self.request_viewers_refresh(host_id, hosts);
                    }
                    let toast = if message.trim().is_empty() {
                        projection::default_refusal_message(reason).to_owned()
                    } else {
                        message
                    };
                    launcher.toast(toast);
                }
                Ok(SessionReply::Unknown) => {
                    // B3: Match strictly by originating `origin_req_id` (NEVER by action alone)
                    // so a delayed `Unknown` for an invalidated request can NEVER consume a fresh
                    // same-action request!
                    let req_id = origin_req_id;
                    let Some(pending) = self
                        .hosts
                        .get_mut(&host_id)
                        .and_then(|e| e.pending_session_requests.remove(&req_id))
                        .filter(|p| p.action == action)
                    else {
                        return;
                    };
                    let was_latest_attach = self.latest_attach_request == Some((host_id, req_id));
                    if was_latest_attach {
                        self.latest_attach_request = None;
                    }
                    if matches!(action, SessionAction::SwitchPresentation { .. })
                        && self.pending_presentation_switch.as_ref().is_some_and(|p| {
                            p.identity.host_id == host_id && p.request_id == req_id
                        })
                    {
                        self.pending_presentation_switch = None;
                    }
                    if self.pending_file_transport_reset.as_ref().is_some_and(|r| {
                        r.host_id == host_id
                            && matches!(
                                r.stage,
                                FileTransportResetStage::Disconnecting {
                                    disconnect_request_id: id
                                } | FileTransportResetStage::Resuming {
                                    resume_request_id: id
                                } if id == req_id
                            )
                    }) {
                        self.abort_file_transport_reset(launcher, true);
                    }
                    if !self.pending_request_is_current(host_id, &pending, was_latest_attach) {
                        return;
                    }
                    let msg = en("The host returned an unrecognized workstation session reply.");
                    if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                    {
                        apply_error(work, msg);
                    }
                    launcher.toast(msg);
                }
                Err(err) => {
                    // B3: Match strictly by originating `origin_req_id` (NEVER by action alone)
                    // so a delayed `Err` for an invalidated request can NEVER consume a fresh
                    // same-action request!
                    let req_id = origin_req_id;
                    let Some(pending) = self
                        .hosts
                        .get_mut(&host_id)
                        .and_then(|e| e.pending_session_requests.remove(&req_id))
                        .filter(|p| p.action == action)
                    else {
                        return;
                    };
                    let was_latest_attach = self.latest_attach_request == Some((host_id, req_id));
                    if was_latest_attach {
                        self.latest_attach_request = None;
                    }
                    if matches!(action, SessionAction::SwitchPresentation { .. })
                        && self.pending_presentation_switch.as_ref().is_some_and(|p| {
                            p.identity.host_id == host_id && p.request_id == req_id
                        })
                    {
                        self.pending_presentation_switch = None;
                    }
                    if self.pending_file_transport_reset.as_ref().is_some_and(|r| {
                        r.host_id == host_id
                            && matches!(
                                r.stage,
                                FileTransportResetStage::Disconnecting {
                                    disconnect_request_id: id
                                } | FileTransportResetStage::Resuming {
                                    resume_request_id: id
                                } if id == req_id
                            )
                    }) {
                        self.abort_file_transport_reset(launcher, true);
                    }
                    if !self.pending_request_is_current(host_id, &pending, was_latest_attach) {
                        return;
                    }
                    if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                    {
                        apply_error(work, &err);
                    }
                    launcher.toast(err);
                }
            },
            WorkstationEvent::Displays(Ok(displays)) => {
                if !self.adopt_reply_revision(
                    host_id,
                    displays.generation,
                    displays.revision,
                    hosts,
                ) {
                    return;
                }
                let next_layout = display_geometry_layout(&displays);
                let prev_layout = self
                    .hosts
                    .get(&host_id)
                    .and_then(|e| e.last_video_display_layout.clone());
                let entry = self.hosts.entry(host_id).or_default();
                entry.extras.displays = Some(displays);
                self.reproject_from_extras(host_id, hosts);
                // B1: When authenticated video tracks are already live, compare strictly against
                // the previously recorded Displays baseline (never comparing monitor lists against
                // app-only tracks, never renegotiating twice, and never resetting retry attempts
                // on a redundant unchanged Displays refresh!).
                let live_tracks = self.runtime.as_ref().is_some_and(|r| {
                    r.host_id() == host_id && r.is_active() && r.has_host_video_tracks()
                });
                if live_tracks {
                    let geometry_changed = match prev_layout.as_ref() {
                        Some(prev) => prev != &next_layout,
                        None => self.initial_desktop_surfaces_differ_from(host_id, &next_layout),
                    };
                    if let Some(entry) = self.hosts.get_mut(&host_id) {
                        entry.last_video_display_layout = Some(next_layout);
                    }
                    if geometry_changed
                        && let Some(rt) = self.runtime.as_mut().filter(|r| {
                            r.host_id() == host_id && r.is_active() && r.has_host_video_tracks()
                        })
                    {
                        rt.request_video_renegotiation();
                    }
                } else if let Some(entry) = self.hosts.get_mut(&host_id) {
                    entry.last_video_display_layout = Some(next_layout);
                }
                self.reconcile_work_surfaces(host_id, hosts);
            }
            WorkstationEvent::Displays(Err(err)) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    apply_error(work, &err);
                }
            }
            WorkstationEvent::Apps(Ok(apps)) => {
                if !self.adopt_reply_revision(host_id, apps.generation, apps.revision, hosts) {
                    return;
                }
                let prev_running: BTreeSet<u64> = self
                    .hosts
                    .get(&host_id)
                    .and_then(|e| e.extras.apps.as_ref())
                    .map(|a| {
                        a.apps
                            .iter()
                            .filter(|app| {
                                app.state
                                    == nightjar_core::http::native_api::workstation::AppState::Running
                            })
                            .map(|app| app.app_id)
                            .collect()
                    })
                    .unwrap_or_default();
                let next_running: BTreeSet<u64> = apps
                    .apps
                    .iter()
                    .filter(|app| {
                        app.state == nightjar_core::http::native_api::workstation::AppState::Running
                    })
                    .map(|app| app.app_id)
                    .collect();
                let entry = self.hosts.entry(host_id).or_default();
                entry.extras.apps = Some(apps);
                self.reproject_from_extras(host_id, hosts);
                if prev_running != next_running
                    && let Some(rt) = self.runtime.as_mut().filter(|r| {
                        r.host_id() == host_id && r.is_active() && r.has_host_video_tracks()
                    })
                {
                    // B1: Renegotiate authenticated host video tracks when running apps change!
                    rt.request_video_renegotiation();
                }
                self.reconcile_work_surfaces(host_id, hosts);
            }
            WorkstationEvent::Apps(Err(err)) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    apply_error(work, &err);
                }
            }
            WorkstationEvent::Viewers(Ok(mut viewers)) => {
                let matching_controller = self
                    .hosts
                    .get_mut(&host_id)
                    .and_then(|entry| {
                        entry
                            .pending_viewers
                            .take_if(|(id, _)| *id == viewers.request_id)
                    })
                    .is_some_and(|(_, id)| {
                        id.generation == viewers.generation && self.is_live_controller(&id)
                    });
                let viewers_generation = viewers.generation;
                let viewers_revision = viewers.revision;
                let invitees = viewers.invitees.take();
                let (work_gen, work_rev) = hosts
                    .get(host_id)
                    .and_then(|h| h.native.work.as_ref())
                    .map_or((0, 0), |w| (w.generation, w.revision));
                let known_status = self.hosts.get(&host_id).and_then(|e| e.latest_status);
                let rev_fresh_vs_prev = self
                    .hosts
                    .get(&host_id)
                    .and_then(|e| e.extras.viewers.as_ref())
                    .is_none_or(|prev| {
                        prev.generation != viewers_generation || viewers_revision >= prev.revision
                    });
                // B5: Guard detailed Viewers replies strictly against authoritative Status
                // (`Some((status_gen, status_rev))`, INCLUDING zero-generation ended/idle status!)
                // AND last cached Viewers so an older delayed reply can NEVER repopulate an empty
                // ended session or overwrite a newer audience!
                let fresh_vs_status = match known_status {
                    Some((status_gen, status_rev)) => {
                        let effective_rev = if work_gen == status_gen {
                            work_rev.max(status_rev)
                        } else {
                            status_rev
                        };
                        viewers_generation == status_gen && viewers_revision >= effective_rev
                    }
                    None => {
                        work_gen == 0
                            || (viewers_generation == work_gen && viewers_revision >= work_rev)
                    }
                };
                if fresh_vs_status
                    && rev_fresh_vs_prev
                    && self.adopt_reply_revision(
                        host_id,
                        viewers_generation,
                        viewers_revision,
                        hosts,
                    )
                {
                    if matching_controller
                        && let Some(work) =
                            hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                    {
                        use nightjar_desktop_ui::ui::work::ViewerChoices;
                        work.viewer_choices = match invitees {
                            Some(devices) => ViewerChoices::Devices(devices),
                            None => ViewerChoices::Manual,
                        };
                    }
                    if let Some(entry) = self.hosts.get_mut(&host_id) {
                        entry.extras.viewers = Some(viewers);
                    }
                    self.reproject_from_extras(host_id, hosts);
                }
            }
            WorkstationEvent::Viewers(Err(err)) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    apply_error(work, &err);
                }
            }
            WorkstationEvent::Manage(Ok(manage)) => {
                if !self.adopt_reply_revision(host_id, manage.generation, manage.revision, hosts) {
                    return;
                }
                let entry = self.hosts.entry(host_id).or_default();
                entry.extras.manage = Some(manage);
                self.reproject_from_extras(host_id, hosts);
                self.sync_runtime_capabilities_and_peripherals(host_id, hosts);
            }
            WorkstationEvent::Manage(Err(err)) => {
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    apply_error(work, &err);
                }
            }
            WorkstationEvent::Browser { request_id, result } => {
                self.browser_reply(host_id, request_id, result, hosts);
            }
        }
    }

    fn pending_request_is_current(
        &self,
        host_id: u64,
        pending: &PendingSessionRequest,
        was_latest_attach: bool,
    ) -> bool {
        if is_attach_action(&pending.action) {
            was_latest_attach
                && pending.expected_epoch == self.attachment_epoch
                && pending.expected_identity == self.active_identity
        } else {
            let current_host_identity = self
                .active_identity
                .clone()
                .filter(|id| id.host_id == host_id);
            pending.expected_epoch == self.attachment_epoch
                && pending.expected_identity == current_host_identity
        }
    }

    /// B1: Used ONLY when no prior `WorkstationEvent::Displays` baseline has been recorded
    /// yet for this attachment (`last_video_display_layout.is_none()`). Never compares
    /// monitor lists against application-only tracks (`AppWindows` or authenticated app
    /// tracks), and never treats missing `SurfaceKind::Monitor` tracks as a diff!
    fn initial_desktop_surfaces_differ_from(
        &self,
        host_id: u64,
        layout: &[DisplayGeometryKey],
    ) -> bool {
        let Some(rt) = self
            .runtime
            .as_ref()
            .filter(|r| r.host_id() == host_id && r.is_active())
        else {
            return false;
        };
        if matches!(rt.windows().presentation(), PresentationMode::AppWindows)
            || rt.has_authenticated_app_tracks()
        {
            return false;
        }
        let Some(snapshot) = rt.controller().snapshot() else {
            return false;
        };
        let explicit_monitors: Vec<_> = snapshot
            .surfaces
            .iter()
            .filter(|s| s.kind == nightjar_policy::workstation::windows::SurfaceKind::Monitor)
            .collect();
        if !explicit_monitors.is_empty() {
            if explicit_monitors.len() != layout.len() {
                return true;
            }
            return layout.iter().any(|d| {
                !explicit_monitors.iter().any(|s| {
                    s.key.window.raw() == d.id
                        && s.bounds.x == d.x
                        && s.bounds.y == d.y
                        && s.bounds.width == d.width
                        && s.bounds.height == d.height
                        && s.scale_pct == d.scale_pct
                })
            });
        }
        // Host-authenticated desktop `work_video` tracks carry `SurfaceKind::Application`;
        // only compare tracks whose window ID matches a reported display ID so unrelated
        // app-only tracks never trigger spurious display diffs.
        for d in layout {
            if let Some(surface) = snapshot
                .surfaces
                .iter()
                .find(|s| s.key.window.raw() == d.id)
                && (surface.bounds.x != d.x
                    || surface.bounds.y != d.y
                    || surface.bounds.width != d.width
                    || surface.bounds.height != d.height
                    || surface.scale_pct != d.scale_pct)
            {
                return true;
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_session_ticket(
        &mut self,
        host_id: u64,
        request_id: u64,
        action: SessionAction,
        ticket: AttachmentTicket,
        pending: Option<PendingSessionRequest>,
        launcher: &mut Launcher,
        hosts: &mut Hosts,
    ) {
        // Disconnect / caller-release Handoff / Restart / End tear down ONLY if
        // correlated to an exact pending request & live attachment identity (B3).
        // A handoff that returns a fresh controller ticket is an attach below.
        if matches!(
            action,
            SessionAction::Disconnect {}
                | SessionAction::Restart { .. }
                | SessionAction::End { .. }
        ) || (matches!(action, SessionAction::Handoff {}) && is_released_handoff_ticket(&ticket))
        {
            let Some(pending) = pending.filter(|p| p.action == action) else {
                return;
            };
            let targets_active_runtime = self
                .runtime
                .as_ref()
                .is_some_and(|rt| rt.host_id() == host_id)
                && pending.expected_identity.is_some()
                && pending.expected_identity == self.active_identity;

            let is_reset_disconnect = matches!(action, SessionAction::Disconnect {})
                && self.pending_file_transport_reset.as_ref().is_some_and(|r| {
                    r.host_id == host_id
                        && matches!(
                            r.stage,
                            FileTransportResetStage::Disconnecting {
                                disconnect_request_id
                            } if disconnect_request_id == request_id
                        )
                });

            if targets_active_runtime {
                // H1 + B2: Release renderer-owned GUI textures BEFORE destroying SDL renderers
                // and close any open confirmation dialog immediately!
                launcher.work_ui.close_dialog();
                if !is_reset_disconnect {
                    self.abort_file_transport_reset(launcher, false);
                }
                self.release_toolbar_gui_renderer();
                self.invalidate_active_attachment();
                if let Some(mut rt) = self.runtime.take() {
                    match action {
                        SessionAction::Disconnect {} => {
                            let _ = rt.handle_disconnect(&mut self.video_sink);
                            if let Some(detached) = rt.into_detached_session() {
                                self.detached_sessions.insert(host_id, detached);
                            }
                        }
                        SessionAction::Handoff {} => {
                            let _ = rt.handle_handoff(&mut self.video_sink);
                            self.detached_sessions.remove(&host_id);
                        }
                        SessionAction::Restart { .. } | SessionAction::End { .. } => {
                            let _ = rt.handle_host_ended(&mut self.video_sink);
                            self.detached_sessions.remove(&host_id);
                        }
                        _ => {}
                    }
                }
                self.flush_local_media_teardown();
                self.sync_webauthn_banner(launcher);
                self.clear_host_session_ui_snapshots(host_id, hosts);
                if let Some(entry) = self.hosts.get_mut(&host_id) {
                    entry.ticket = None;
                    entry.extras.local_role = None;
                    entry.extras.ticket_scope = None;
                    entry.last_video_display_layout = None;
                }
                self.sync_launcher_attachment(launcher);
            } else if pending.expected_identity.is_none() {
                // Request was sent while detached (e.g. End/Restart from detached Overview).
                if !matches!(action, SessionAction::Disconnect {}) {
                    self.detached_sessions.remove(&host_id);
                }
                self.clear_host_session_ui_snapshots(host_id, hosts);
                if let Some(entry) = self.hosts.get_mut(&host_id) {
                    entry.ticket = None;
                    entry.extras.local_role = None;
                    entry.extras.ticket_scope = None;
                    entry.last_video_display_layout = None;
                }
            } else {
                // Delayed reply for an already-replaced attachment: discard without disturbing
                // the newer live session!
                return;
            }

            // H4: Step 2 of automatic file-transfer transport reset: Disconnect succeeded, and
            // the host increments its revision when pruning the disconnected visit. Refresh
            // authoritative `GET /workstation/status` FIRST so `SessionAction::Resume` sends the
            // host's fresh post-disconnect revision instead of the stale pre-disconnect revision!
            if is_reset_disconnect && let Some(mut reset) = self.pending_file_transport_reset.take()
            {
                reset.stage = FileTransportResetStage::RefreshingStatus;
                self.pending_file_transport_reset = Some(reset);
                if !hosts.refresh_workstation_status(host_id) {
                    self.abort_file_transport_reset(launcher, true);
                }
                return;
            }

            let _ = hosts.refresh_workstation_status(host_id);
            return;
        }

        if matches!(action, SessionAction::SwitchPresentation { .. }) {
            // B5: Atomic presentation switch preserves the live runtime & attachment!
            // Commit local presentation ONLY if the reply correlates strictly to our exact
            // pending request, live attachment identity, and authoritative `ticket.scope`.
            let Some(pending) = pending.filter(|p| p.action == action) else {
                return;
            };
            let matched = self
                .pending_presentation_switch
                .take_if(|p| p.identity.host_id == host_id && p.request_id == request_id);
            if let Some(ps) = matched {
                let pending_matches = pending.expected_identity.as_ref() == Some(&ps.identity);
                let ticket_identity =
                    AttachmentIdentity::from_ticket(host_id, ps.identity.attachment_epoch, &ticket);
                if self.is_current_identity(&ps.identity)
                    && ps.action == action
                    && pending_matches
                    && ticket.role == WireRole::Control
                    && ticket_identity == ps.identity
                    && ticket.scope == ps.expected_scope
                    && self
                        .runtime
                        .as_ref()
                        .is_some_and(|rt| rt.accepts_presentation_switch(ps.target, &ticket))
                {
                    let disconnect_viewers = matches!(
                        ps.action,
                        SessionAction::SwitchPresentation {
                            disconnect_viewers: true,
                            ..
                        }
                    );
                    self.commit_presentation_switch(
                        host_id,
                        ps.target,
                        disconnect_viewers,
                        ticket,
                        hosts,
                    );
                } else {
                    let msg =
                        en("Host returned an unexpected presentation scope; keeping current view.");
                    if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut())
                    {
                        work.status_notice = Some(msg.to_owned());
                    }
                    launcher.toast(msg);
                }
            }
            let _ = hosts.refresh_workstation_status(host_id);
            return;
        }

        // B3: Start / Resume / Watch / Continue here handoff MUST match an exact live
        // pending request, current epoch, exact expected_identity, AND be the latest
        // un-superseded attach request! Discard any stale/uncorrelated/superseded ticket
        // cleanly WITHOUT displacing the newer live session!
        let Some(pending) = pending.filter(|p| p.action == action) else {
            return;
        };
        if self.latest_attach_request != Some((host_id, request_id))
            || pending.expected_epoch != self.attachment_epoch
            || pending.expected_identity != self.active_identity
        {
            return;
        }
        self.latest_attach_request = None;

        let resume = matches!(action, SessionAction::Resume {});
        if (resume
            && (ticket.generation != pending.expected_generation
                || ticket.role != WireRole::Control))
            || self
                .detached_sessions
                .get(&host_id)
                .is_some_and(|saved| saved.retired_token(&ticket))
        {
            self.abort_file_transport_reset(launcher, true);
            return;
        }
        // A Start after the last device left can also resume an existing
        // workstation. A fresh Start (generation zero) never inherits state.
        let retained = self.detached_sessions.get(&host_id).is_some_and(|saved| {
            ticket.role == WireRole::Control
                && matches!(action, SessionAction::Start {} | SessionAction::Resume {})
                && ticket.generation == pending.expected_generation
                && saved.matches_owner(&ticket)
                && self
                    .hosts
                    .get(&host_id)
                    .and_then(|entry| entry.latest_status)
                    == Some((pending.expected_generation, pending.expected_revision))
                && hosts
                    .get(host_id)
                    .and_then(|h| h.native.work.as_ref())
                    .is_some_and(|work| {
                        work.grants.can_control()
                            && work.generation == ticket.generation
                            && (work.phase == WorkSessionPhase::Detached
                                || (!resume
                                    && work.phase == WorkSessionPhase::Active
                                    && saved.generation == ticket.generation))
                    })
        });

        // H4: Check whether this Resume ticket completes an automatic file transport reset.
        let completed_reset = self.pending_file_transport_reset.take_if(|r| {
            r.host_id == host_id
                && matches!(
                    r.stage,
                    FileTransportResetStage::Resuming { resume_request_id }
                        if resume_request_id == request_id
                )
        });
        if completed_reset.is_none() {
            self.abort_file_transport_reset(launcher, false);
        }

        // Start, Resume, or Watch: tear down any prior runtime cleanly FIRST (closing open
        // modals B2, releasing GUI textures BEFORE SDL renderers go away H1, and cancelling
        // all prior workers B2).
        launcher.work_ui.close_dialog();
        self.release_toolbar_gui_renderer();
        self.invalidate_active_attachment();
        self.sync_launcher_attachment(launcher);
        if let Some(mut old) = self.runtime.take() {
            let old_host = old.host_id();
            let _ = old.handle_disconnect(&mut self.video_sink);
            if let Some(detached) = old.into_detached_session() {
                self.detached_sessions.insert(old_host, detached);
            }
            self.clear_host_session_ui_snapshots(old_host, hosts);
        }
        self.flush_local_media_teardown();

        let (Some(identity), Some(host)) = (hosts.identity().cloned(), hosts.get(host_id)) else {
            launcher.toast(en("Client identity or paired PC is unavailable."));
            return;
        };
        let record = host.connect_record();
        let connect_result =
            if let Some(detached) = self.detached_sessions.remove(&host_id).filter(|_| retained) {
                WorkSessionRuntime::reattach_from_ticket(
                    host_id,
                    detached,
                    ticket.clone(),
                    &record,
                    &identity,
                    SdlWindowBackend::new(),
                )
            } else {
                WorkSessionRuntime::connect_from_ticket(
                    host_id,
                    ticket.clone(),
                    &record,
                    &identity,
                    SdlWindowBackend::new(),
                )
                .map(|runtime| (runtime, false))
            };
        match connect_result {
            Ok((mut rt, resumed)) => {
                if let Some(entry) = self.hosts.get(&host_id) {
                    rt.set_capabilities(entry.extras.capabilities);
                }
                let role = projection::map_role(ticket.role);
                let can_control = role == WorkRole::Control;
                let initial_presentation = projection::presentation_mode_from_scope(&ticket.scope);
                let can_files = hosts
                    .get(host_id)
                    .and_then(|h| h.native.work.as_ref())
                    .is_some_and(|w| w.grants.can_files_read() || w.grants.can_files_write());
                let entry = self.hosts.entry(host_id).or_default();
                entry.ticket = Some(ticket.clone());
                entry.pending_viewers = None;
                entry.extras.local_role = Some(role);
                entry.extras.ticket_scope = Some(ticket.scope.clone());
                entry.extras.status_notice = None;
                entry.last_video_display_layout = None;
                let mut fetches = build_post_attach_fetches(
                    &mut entry.request_ids,
                    &ticket.attachment_token,
                    ticket.generation,
                    can_control,
                );
                if can_control
                    && can_files
                    && let Ok(req) = build_validated_files_request(
                        &mut entry.request_ids,
                        &ticket.attachment_token,
                        ticket.generation,
                        FilesOperation::ListShares {},
                    )
                {
                    fetches.push(WorkApiRequest::Files(req));
                }
                let epoch = self.attachment_epoch.saturating_add(1);
                self.attachment_epoch = epoch;
                self.active_cancel = Arc::new(AtomicBool::new(false));
                let new_identity = AttachmentIdentity::from_ticket(host_id, epoch, &ticket);
                self.active_identity = Some(new_identity.clone());
                self.runtime = Some(rt);
                self.sync_runtime_capabilities_and_peripherals(host_id, hosts);
                self.sync_clipboard_access(host_id, hosts);
                self.sync_webauthn_access(host_id, hosts);
                if let Some(work) = hosts.get_mut(host_id).and_then(|h| h.native.work.as_mut()) {
                    // B5: Initialize presentation directly from the authoritative ticket scope
                    // ("apps" -> AppWindows, "desktop" -> Desktop), never hardcoding Desktop!
                    work.presentation = initial_presentation;
                    work.local_role = role;
                    work.viewer_choices = Default::default();
                    work.status_notice = None;
                }
                // H4: Rebind queued transfers onto the fresh attachment. Direct shared-folder
                // transfers dispatch immediately; queued clipboard downloads stay pending until the
                // host sends a fresh matching clipboard offer on the new clipboard route (never
                // fabricating a local offer snapshot!).
                if let Some(reset) = completed_reset
                    && resumed
                    && new_identity.host_id == reset.host_id
                    && new_identity.generation == reset.generation
                    && new_identity.role == WorkRole::Control
                {
                    for op in reset.queued_ops.into_iter().rev() {
                        self.pending_file_queue
                            .push_front(op.rebind_identity(new_identity.clone()));
                    }
                    let _ = self.pump_file_transfer_queue(launcher, hosts);
                }
                let _ = self.sync_runtime_ui_snapshots(launcher, hosts);
                self.sync_webauthn_banner(launcher);
                self.sync_launcher_attachment(launcher);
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
        work.local_role = if matches!(
            work.phase,
            WorkSessionPhase::Active | WorkSessionPhase::Detached
        ) {
            entry.extras.local_role.unwrap_or(WorkRole::None)
        } else {
            WorkRole::None
        };
        if let Some(displays) = &entry.extras.displays {
            let single_panel = !work.capabilities.multi_display && displays.displays.len() == 1;
            work.displays = displays
                .displays
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    let mut entry = projection::work_display_to_entry(d, i);
                    if single_panel {
                        entry.normalize_single_panel();
                    } else {
                        entry.ensure_valid_dimensions();
                    }
                    entry
                })
                .collect();
        }
        if let Some(apps) = &entry.extras.apps {
            let existing: BTreeMap<u64, _> = work
                .apps
                .iter()
                .map(|a| (a.app_id, (a.name.clone(), a.category.clone(), a.pinned)))
                .collect();
            let can_shortcuts = work.capabilities.app_shortcuts;
            work.apps = apps
                .apps
                .iter()
                .map(|a| {
                    let (name, category, pinned) = existing
                        .get(&a.app_id)
                        .cloned()
                        .unwrap_or_else(|| (String::new(), String::new(), false));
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
                        handoff:
                            nightjar_desktop_ui::ui::work::AppHandoffPolicy::SeparateInstanceOnly,
                        can_create_shortcut: can_shortcuts,
                    }
                })
                .collect();
        }
        if let Some(viewers) = &entry.extras.viewers
            && match entry.latest_status {
                Some((status_gen, status_rev)) => {
                    viewers.generation == status_gen && viewers.revision >= status_rev
                }
                None => {
                    work.generation == 0
                        || (viewers.generation == work.generation
                            && viewers.revision >= work.revision)
                }
            }
        {
            work.viewers = viewers
                .viewers
                .iter()
                .map(|v| nightjar_desktop_ui::ui::work::WorkMember {
                    visit_id: v.visit,
                    device: v.device.clone(),
                    role: projection::map_role(v.role),
                    // Display labels are neither unique nor stable; the ticket role is the
                    // only authoritative local participant identity.
                    is_self: false,
                    since_label: if v.since_unix_ms == 0 {
                        String::new()
                    } else {
                        en("Connected").to_owned()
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
                        label: String::new(),
                        kind,
                        cpu_pct: None,
                        memory_mib: None,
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
                        name: String::new(),
                        attached: p.attached,
                        active_recording: p.attached && class.is_recording_class(),
                        remembered: false,
                    })
                })
                .collect();
            work.recording_active = work.any_recording_active();
            work.terminal = match manage.terminal {
                Some(t) => nightjar_desktop_ui::ui::work::WorkTerminalState {
                    running: true,
                    app_id: Some(t.app_id),
                    note: None,
                },
                None => Default::default(),
            };
        }
    }

    /// Tears down any active runtime for `host_id` (e.g. host offline, unpaired, or revoked).
    pub fn teardown_host_session(&mut self, host_id: u64, loss: Option<LossReason>) {
        if self
            .runtime
            .as_ref()
            .is_some_and(|rt| rt.host_id() == host_id)
        {
            // H1: Release toolbar GUI textures BEFORE destroying SDL runtime/renderers!
            self.release_toolbar_gui_renderer();
            self.invalidate_active_attachment();
            if let Some(mut rt) = self.runtime.take() {
                if let Some(reason) = loss {
                    let _ = rt.handle_revocation(reason, &mut self.video_sink);
                    self.detached_sessions.remove(&host_id);
                } else {
                    let _ = rt.handle_disconnect(&mut self.video_sink);
                    if let Some(detached) = rt.into_detached_session() {
                        self.detached_sessions.insert(host_id, detached);
                    }
                }
            }
            self.flush_local_media_teardown();
        } else if loss.is_some() {
            self.detached_sessions.remove(&host_id);
        }
        if let Some(entry) = self.hosts.get_mut(&host_id) {
            entry.ticket = None;
            entry.extras.local_role = None;
            entry.extras.ticket_scope = None;
            entry.last_video_display_layout = None;
            entry.pending_session_requests.clear();
            entry.pending_viewers = None;
        }
        if self
            .latest_attach_request
            .is_some_and(|(h, _)| h == host_id)
        {
            self.latest_attach_request = None;
        }
        if self
            .pending_file_transport_reset
            .as_ref()
            .is_some_and(|r| r.host_id == host_id)
        {
            self.pending_file_transport_reset = None;
        }
    }

    /// Like [`Self::poll_runtime`], additionally synchronizing `launcher.work_ui` immediately
    /// so transport loss closes any open launcher confirmation dialog on the exact same tick
    /// before the next launcher UI frame can render or emit a confirmation intent (B2).
    pub fn poll_runtime_with_launcher(&mut self, launcher: &mut Launcher) -> bool {
        let changed = self.poll_runtime();
        self.sync_launcher_attachment(launcher);
        changed
    }

    /// Synchronizes Work UI readiness snapshots and the WebAuthn banner even after
    /// runtime teardown so unfocused launcher windows never show stale session state.
    pub fn sync_post_teardown_ui(&mut self, launcher: &mut Launcher, hosts: &mut Hosts) -> bool {
        let mut changed = self.sync_runtime_ui_snapshots(launcher, hosts);
        if self.sync_webauthn_banner(launcher) {
            changed = true;
        }
        changed
    }

    /// Pumps the live TLS `Channels` non-blockingly each launcher frame when attached:
    /// drains up to `MAX_CHANNEL_POLLS_PER_TICK` records (including `RWVD` video datagrams),
    /// delivers fresh 5 ms playback PCM to the dedicated SDL3 audio stream, synchronizes
    /// live OS clipboard within active grants, and presents dirty/cleared SDL3 windows.
    ///
    /// H1: Passes a `before_destroy` hook into `poll_channels_or_teardown_with_hook` so
    /// renderer-owned toolbar GUI textures are released STRICTLY BEFORE any SDL renderer is
    /// destroyed on transport loss OR video topology removal!
    ///
    /// Returns `true` when session lifecycle state changed (e.g. connection lost teardown).
    pub fn poll_runtime(&mut self) -> bool {
        self.poll_runtime_mode(false).state_changed
    }

    /// Media-only runtime pump for the launcher event loop between UI frames:
    /// drains Work TLS records, playback/microphone audio and decoded video
    /// without re-running slower UI/clipboard/file housekeeping on every tick,
    /// additionally reporting whether record draining stopped at the tick cap
    /// (`progressed`) so the event loop only sleeps when the socket drained empty.
    pub fn poll_runtime_media_step(&mut self) -> WorkMediaPoll {
        self.poll_runtime_mode(true)
    }

    fn poll_runtime_mode(&mut self, media_fast: bool) -> WorkMediaPoll {
        let Some(rt) = self.runtime.as_mut() else {
            return WorkMediaPoll {
                state_changed: if media_fast {
                    self.pending_ui_state_changed
                } else {
                    std::mem::take(&mut self.pending_ui_state_changed)
                },
                progressed: false,
            };
        };
        let has_overlay = self.active_identity.is_some();
        let video_sink = &mut self.video_sink;
        video_sink.set_defer_focused_present(has_overlay);
        let toolbar_gui = &mut self.toolbar_gui;
        let toolbar_window = &mut self.toolbar_window;
        let toolbar_hovered = &mut self.toolbar_hovered;
        let mut release_if_destroyed = |destroying: &[NativeWindowId]| {
            if let Some(tb) = *toolbar_window
                && destroying.contains(&tb)
            {
                if let Some(gui) = toolbar_gui.as_mut() {
                    gui.release_renderer();
                }
                *toolbar_window = None;
                *toolbar_hovered = false;
            }
        };
        let mut state_changed = false;
        let mut torn_down = false;
        let mut polled_records = 0usize;
        let mut hit_drain_cap = false;
        let drain_started = Instant::now();
        for idx in 0..MAX_CHANNEL_POLLS_PER_TICK {
            if polled_records > 0 && drain_started.elapsed() >= MAX_CHANNEL_POLL_BUDGET {
                hit_drain_cap = true;
                break;
            }
            match rt.poll_channels_or_teardown_with_hook(video_sink, &mut release_if_destroyed) {
                Ok(Some(ev)) => {
                    polled_records += 1;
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
                    if idx + 1 == MAX_CHANNEL_POLLS_PER_TICK {
                        hit_drain_cap = true;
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
            self.video_sink.set_defer_focused_present(false);
            let _ = self.video_sink.take_deferred_surfaces();
            let _ = self.video_sink.take_presented_bare_video();
            let _ = self.video_sink.take_cleared_any();
            self.pending_deferred_surfaces.clear();
            // H1: Toolbar GUI textures were already released BEFORE SDL renderer destruction
            // inside `poll_channels_or_teardown_with_hook`; ensure handle is cleared idempotently.
            self.release_toolbar_gui_renderer();
            self.invalidate_active_attachment();
            if let Some(rt) = self.runtime.take() {
                let host_id = rt.host_id();
                if let Some(detached) = rt.into_detached_session() {
                    self.detached_sessions.insert(host_id, detached);
                }
                if let Some(entry) = self.hosts.get_mut(&host_id) {
                    entry.ticket = None;
                    entry.extras.local_role = None;
                    entry.extras.ticket_scope = None;
                    entry.last_video_display_layout = None;
                }
            }
            self.flush_local_media_teardown();
            self.pending_ui_state_changed = media_fast;
            return WorkMediaPoll {
                state_changed: true,
                progressed: false,
            };
        }

        // H1: If a video renegotiation closed the toolbar window, clear stale toolbar handle!
        if let Some(tb_handle) = self.toolbar_window
            && self
                .runtime
                .as_ref()
                .is_none_or(|rt| rt.windows().backend().raw_window(tb_handle).is_none())
        {
            self.toolbar_window = None;
            self.toolbar_hovered = false;
            self.overlay_dirty = true;
        }

        if let Some(rt) = self.runtime.as_mut() {
            if !media_fast && rt.poll_webauthn() {
                state_changed = true;
            }
            let _ = rt.drain_audio_to_sink(Instant::now(), self.audio_sink.as_mut());
            let _ = rt.pump_microphone_from_source(self.mic_source.as_mut());
            if !media_fast {
                rt.pump_file_transfers();
                let local_clip = std::mem::take(&mut self.local_clipboard_dirty);
                rt.sync_clipboard_with_os(self.clipboard_backend.as_mut(), local_clip);
            }
            let _ = rt.drain_decoded_video(&mut self.video_sink);
            let _ = self.video_sink.flush_to_windows(rt.windows_mut());
        }
        self.video_sink.set_defer_focused_present(false);
        let deferred = self.video_sink.take_deferred_surfaces();
        let has_deferred = !deferred.is_empty();
        for surface in deferred {
            if !self.pending_deferred_surfaces.contains(&surface) {
                self.pending_deferred_surfaces.push(surface);
            }
        }
        let bare_video = self.video_sink.take_presented_bare_video();
        if self.video_sink.take_cleared_any() {
            self.overlay_dirty = true;
        }
        if has_deferred || bare_video {
            self.video_overlay_pending = true;
            if media_fast {
                // Composite the newly uploaded video frame and Work toolbar overlay
                // in a single `SDL_RenderPresent` pass.
                self.render_surfaces();
            }
        }
        if !media_fast && self.dispatch_pending_download_publishes() {
            state_changed = true;
        }
        let combined_state_changed = if media_fast {
            if state_changed {
                self.pending_ui_state_changed = true;
            }
            state_changed
        } else {
            state_changed | std::mem::take(&mut self.pending_ui_state_changed)
        };
        WorkMediaPoll {
            state_changed: combined_state_changed,
            progressed: hit_drain_cap,
        }
    }

    /// Whether `render_surfaces` painted recently; launcher frames use this to
    /// avoid double-compositing the toolbar right after a fast media present.
    #[allow(dead_code)]
    pub fn rendered_surfaces_within(&self, age: Duration) -> bool {
        self.surface_render_at.is_some_and(|at| at.elapsed() < age)
    }

    /// Whether the Work surface/toolbar overlay genuinely needs a composite pass
    /// (avoiding unconditional 62–125 Hz idle redraws on static Work sessions).
    pub fn needs_surface_render(&self) -> bool {
        if self.video_overlay_pending || self.overlay_dirty || self.surface_render_at.is_none() {
            return true;
        }
        if let Some(rt) = self.runtime.as_ref() {
            let target = rt
                .windows()
                .focused_visible_surface()
                .and_then(|key| rt.windows().handle_for(key));
            if target.is_some() && target != self.toolbar_window {
                return true;
            }
        }
        if let Some(gui) = self.toolbar_gui.as_ref() {
            if gui.input_pending()
                || gui
                    .repaint_in(Duration::from_millis(16))
                    .is_some_and(|delay| delay.is_zero())
            {
                return true;
            }
            // Keep a slow 2 Hz fallback only while the unpinned toolbar is expanded so
            // its auto-hide timer still closes cleanly on a completely static desktop.
            if self.toolbar_window.is_some()
                && !self.toolbar.has_open_dialog()
                && self.toolbar.is_expanded(gui.ctx.input(|i| i.time))
                && !self.rendered_surfaces_within(Duration::from_millis(500))
            {
                return true;
            }
        }
        false
    }

    /// Flushes any dirty decoded Work frames or pending opaque-black clears onto
    /// the active multi-window SDL3 surfaces, and composites the compact,
    /// auto-hiding opaque [`WorkToolbar`] (zero stream-time blur) on the focused
    /// visible Work window. Returns the count of presented surfaces.
    pub fn render_surfaces(&mut self) -> usize {
        let Some(rt) = self.runtime.as_mut() else {
            return 0;
        };
        let focused_key = rt.windows().focused_visible_surface();
        let handle = focused_key.and_then(|key| rt.windows().handle_for(key));
        let has_overlay = handle.is_some() && self.active_identity.is_some();
        self.video_sink.set_defer_focused_present(has_overlay);
        let mut presented = self.video_sink.flush_to_windows(rt.windows_mut());
        self.video_sink.set_defer_focused_present(false);
        let mut deferred = std::mem::take(&mut self.pending_deferred_surfaces);
        for surface in self.video_sink.take_deferred_surfaces() {
            if !deferred.contains(&surface) {
                deferred.push(surface);
            }
        }
        let _ = self.video_sink.take_presented_bare_video();
        let _ = self.video_sink.take_cleared_any();
        // Present any previously deferred surface whose focus changed before this pass
        // (or all deferred surfaces when no window is focused / no overlay is active)
        // as bare video so no uploaded frame is ever left unpresented.
        let mut presented_handles: Vec<NativeWindowId> = Vec::new();
        for surface in deferred {
            if (Some(surface) != focused_key || !has_overlay)
                && let Some(deferred_handle) = rt.windows().handle_for(surface)
                && rt
                    .windows_mut()
                    .backend_mut()
                    .render_overlay_pass(deferred_handle, |_, _| {})
            {
                presented += 1;
                presented_handles.push(deferred_handle);
            }
        }
        if rt.windows().backend().open_count() == 0 {
            self.video_overlay_pending = false;
            self.overlay_dirty = false;
            self.surface_render_at = Some(Instant::now());
            return presented;
        }
        let Some(handle) = handle else {
            if let Some(prev) = self.toolbar_window.take() {
                let prev_alive = rt.windows().backend().raw_window(prev).is_some();
                if prev_alive
                    && !presented_handles.contains(&prev)
                    && rt
                        .windows_mut()
                        .backend_mut()
                        .render_overlay_pass(prev, |_, _| {})
                {
                    presented += 1;
                }
                if let Some(gui) = self.toolbar_gui.as_mut() {
                    if prev_alive {
                        gui.release_renderer();
                    }
                    gui.renderer_changed();
                }
                self.toolbar_hovered = false;
            }
            self.video_overlay_pending = false;
            self.overlay_dirty = false;
            self.surface_render_at = Some(Instant::now());
            return presented;
        };
        let Some(identity) = self.active_identity.clone() else {
            self.video_overlay_pending = false;
            self.overlay_dirty = false;
            self.surface_render_at = Some(Instant::now());
            return presented;
        };
        if self.toolbar_window != Some(handle) {
            let prev_window = self.toolbar_window.take();
            let prev_alive =
                prev_window.is_some_and(|prev| rt.windows().backend().raw_window(prev).is_some());
            // Re-blit bare video onto the previous window so no toolbar or dialog stays
            // frozen on it after focus switches to `handle`.
            if let Some(prev) = prev_window
                && prev_alive
                && !presented_handles.contains(&prev)
                && rt
                    .windows_mut()
                    .backend_mut()
                    .render_overlay_pass(prev, |_, _| {})
            {
                presented += 1;
            }
            if let Some(gui) = self.toolbar_gui.as_mut() {
                // H1: Release old renderer textures (if previous window is still alive) AND
                // call `renderer_changed()` so egui rebuilds the font atlas on the new renderer!
                if prev_alive {
                    gui.release_renderer();
                }
                gui.renderer_changed();
            }
            self.toolbar_hovered = false;
            self.toolbar_window = Some(handle);
        }
        let gui = self.toolbar_gui.get_or_insert_with(|| {
            let mut g = crate::gui::Gui::new();
            g.set_over_video(false);
            g.set_ignore_synthetic_pen_mouse(true);
            g
        });
        // B2: If an open confirmation dialog does not belong to the live attachment identity,
        // close it and discard any buffered GUI input BEFORE drawing!
        if self.toolbar.has_open_dialog()
            && self.toolbar_dialog_identity.as_ref() != Some(&identity)
        {
            self.toolbar.close_dialog();
            self.toolbar_dialog_identity = None;
            gui.clear_pending_input();
        }
        let toolbar = &mut self.toolbar;
        let toolbar_dialog_identity = &mut self.toolbar_dialog_identity;
        let state = &self.toolbar_state;
        let pending = &mut self.pending_toolbar_intents;
        let mut modal_opened = false;
        let drew =
            rt.windows_mut()
                .backend_mut()
                .render_overlay_pass(handle, |window, renderer| {
                    let (size, _) = gui.surface(window, renderer);
                    if size.0 <= 0 || size.1 <= 0 {
                        return;
                    }
                    let was_open = toolbar.has_open_dialog();
                    let open_identity = toolbar_dialog_identity.clone();
                    let mut emitted = Vec::new();
                    let output = gui.run(window, renderer, |ui| {
                        emitted = toolbar.show(ui.ctx(), state);
                    });
                    let is_open = toolbar.has_open_dialog();
                    if !was_open && is_open {
                        *toolbar_dialog_identity = Some(identity.clone());
                        modal_opened = true;
                    } else if was_open && !is_open {
                        *toolbar_dialog_identity = None;
                    }
                    gui.platform(window, &output.platform_output);
                    gui.overlay_paint(renderer, output, 0);
                    queue_toolbar_intents_inner(
                        pending,
                        &identity,
                        open_identity.as_ref(),
                        emitted,
                    );
                });
        if modal_opened {
            self.suppress_remote_pen_for_modal();
        }
        if drew {
            presented = presented.max(1);
        }
        self.surface_render_at = Some(Instant::now());
        self.video_overlay_pending = false;
        self.overlay_dirty = false;
        presented
    }

    /// Intercepts SDL3 events targeting auxiliary Work surface windows only (plus
    /// non-consuming observation of `SDL_EVENT_CLIPBOARD_UPDATE` and windowless
    /// `SDL_EVENT_PEN_PROXIMITY_OUT` when a Work session is active).
    ///
    /// H3: Emergency `Ctrl+Alt+Shift+R` (`ReleaseInput`) is intercepted BEFORE
    /// toolbar/GUI modal dispatch so no open dialog or text box can ever swallow it.
    pub fn handle_sdl_event(&mut self, event: &SDL_Event) -> bool {
        let Some(rt) = self.runtime.as_mut() else {
            return false;
        };
        // SAFETY: `SDL_Event` union's common `r#type` header is valid for every SDL event.
        let kind = SDL_EventType(unsafe { event.r#type });
        if kind == SDL_EVENT_CLIPBOARD_UPDATE {
            // H5: Record external OS clipboard change even in receive-only mode so a stale
            // inbound clipboard update arriving after a newer local copy can NEVER overwrite
            // the user's newer local clipboard, and so teardown never wipes another app's copy.
            let prev_seq = self.clipboard_backend.local_change_seq();
            self.clipboard_backend.note_external_clipboard_update();
            let external_change = self.clipboard_backend.local_change_seq() != prev_seq
                || !self.clipboard_backend.owns_current_os_clipboard();
            if external_change && rt.is_active() {
                rt.note_external_local_clipboard_change(self.clipboard_backend.as_ref());
                if rt.media_clipboard().access().write {
                    self.local_clipboard_dirty = true;
                }
            }
            return false;
        }

        // H3: Handle windowless `SDL_EVENT_PEN_PROXIMITY_OUT` even when `windowID == 0`
        // or no SDL window is focused! Clear any latched local UI or suppressed contact
        // without leaking into remote pen state.
        if is_sdl_pen_proximity_out(event) {
            match self.pen_contact.take() {
                Some(PenContactTarget::LocalUi { .. }) => {
                    if let Some(gui) = self.toolbar_gui.as_mut() {
                        gui.clear_pending_input();
                    }
                    return true;
                }
                Some(PenContactTarget::Suppressed { .. }) => {
                    return true;
                }
                Some(PenContactTarget::RemoteSurface { .. }) | None => {
                    let lifted = rt.handle_sdl_pen_proximity_out(event);
                    return lifted;
                }
            }
        }

        if rt.windows().backend().open_count() == 0 {
            return false;
        }

        // H3: Intercept `Ctrl+Alt+Shift+R` emergency release BEFORE toolbar/GUI modal
        // dispatch so no confirmation dialog or text input can ever swallow it!
        if kind == SDL_EVENT_KEY_DOWN {
            // SAFETY: `event.key` is the active union member when `kind == SDL_EVENT_KEY_DOWN`.
            let (sdl_id, scancode, mods, repeat) = unsafe {
                (
                    event.key.windowID.0,
                    event.key.scancode,
                    event.key.r#mod,
                    event.key.repeat,
                )
            };
            if !repeat
                && is_release_input_chord(scancode, mods)
                && rt
                    .windows()
                    .backend()
                    .handle_for_sdl_window_id(sdl_id)
                    .is_some()
            {
                self.toolbar.close_dialog();
                self.toolbar_dialog_identity = None;
                self.pen_contact = None;
                self.overlay_dirty = true;
                let _ = rt.handle_release_input(&mut self.video_sink);
                let _ = self.video_sink.flush_to_windows(rt.windows_mut());
                self.flush_local_media_teardown();
                return true;
            }
        }

        // H3: Filter pen-synthesized mouse events (`SDL_PEN_MOUSEID`) on managed Work windows
        // STRICTLY BEFORE toolbar/GUI dispatch so synthetic pen-mouse events NEVER hit local
        // modal/toolbar GUI AND never duplicate native pen events!
        // SAFETY: each branch reads only the union member matching `kind`.
        let synthetic_pen_mouse_on_work = unsafe {
            match kind {
                SDL_EVENT_MOUSE_MOTION => {
                    is_synthetic_pen_mouse(event.motion.which)
                        && rt
                            .windows()
                            .backend()
                            .handle_for_sdl_window_id(event.motion.windowID.0)
                            .is_some()
                }
                SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP => {
                    is_synthetic_pen_mouse(event.button.which)
                        && rt
                            .windows()
                            .backend()
                            .handle_for_sdl_window_id(event.button.windowID.0)
                            .is_some()
                }
                SDL_EVENT_MOUSE_WHEEL => {
                    is_synthetic_pen_mouse(event.wheel.which)
                        && rt
                            .windows()
                            .backend()
                            .handle_for_sdl_window_id(event.wheel.windowID.0)
                            .is_some()
                }
                _ => false,
            }
        };
        if synthetic_pen_mouse_on_work {
            return true;
        }

        // Check whether an incoming pointer/keyboard event should be delivered to the
        // active compact WorkToolbar / confirmation dialog on its focused Work window.
        if let Some(tb_handle) = self.toolbar_window
            && let Some(tb_win) = rt.windows().backend().raw_window(tb_handle)
            && let Some(gui) = self.toolbar_gui.as_mut()
        {
            // SAFETY: `tb_win` is a live main-thread `SDL_Window` owned by `SdlWindowBackend`.
            let tb_sdl_id = unsafe { SDL_GetWindowID(tb_win) }.0;
            // SAFETY: each branch reads only the union field matching `kind`.
            let targets_tb_window = unsafe {
                match kind {
                    SDL_EVENT_MOUSE_MOTION => event.motion.windowID.0 == tb_sdl_id,
                    SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP => {
                        event.button.windowID.0 == tb_sdl_id
                    }
                    SDL_EVENT_MOUSE_WHEEL => event.wheel.windowID.0 == tb_sdl_id,
                    SDL_EVENT_KEY_DOWN | SDL_EVENT_KEY_UP => event.key.windowID.0 == tb_sdl_id,
                    SDL_EVENT_TEXT_INPUT => event.text.windowID.0 == tb_sdl_id,
                    SDL_EVENT_TEXT_EDITING => event.edit.windowID.0 == tb_sdl_id,
                    SDL_EVENT_WINDOW_MOUSE_LEAVE => event.window.windowID.0 == tb_sdl_id,
                    _ => false,
                }
            };
            if targets_tb_window {
                let scale = crate::gui::Scale::of(tb_win);
                if kind == SDL_EVENT_WINDOW_MOUSE_LEAVE {
                    if self.toolbar_hovered || self.toolbar.has_open_dialog() {
                        let _ = gui.handle(event, scale);
                        self.toolbar_hovered = false;
                        self.overlay_dirty = true;
                    }
                } else {
                    let wants_input = self.toolbar.has_open_dialog()
                        || match kind {
                            SDL_EVENT_MOUSE_MOTION => {
                                // SAFETY: `event.motion` is the active union member for `SDL_EVENT_MOUSE_MOTION`.
                                let (x, y) = unsafe { (event.motion.x, event.motion.y) };
                                let pos = gui.sdl_point_to_egui(x, y, scale);
                                self.toolbar.hit_test_point(pos)
                                    || gui.ctx.egui_wants_pointer_input()
                            }
                            SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP => {
                                // SAFETY: `event.button` is the active union member for mouse button events.
                                let (x, y) = unsafe { (event.button.x, event.button.y) };
                                let pos = gui.sdl_point_to_egui(x, y, scale);
                                self.toolbar.hit_test_point(pos)
                                    || gui.ctx.egui_wants_pointer_input()
                            }
                            SDL_EVENT_MOUSE_WHEEL => {
                                // SAFETY: `event.wheel` is the active union member for `SDL_EVENT_MOUSE_WHEEL`.
                                let (x, y) = unsafe { (event.wheel.mouse_x, event.wheel.mouse_y) };
                                let pos = gui.sdl_point_to_egui(x, y, scale);
                                self.toolbar.hit_test_point(pos)
                                    || gui.ctx.egui_wants_pointer_input()
                            }
                            SDL_EVENT_KEY_DOWN
                            | SDL_EVENT_KEY_UP
                            | SDL_EVENT_TEXT_INPUT
                            | SDL_EVENT_TEXT_EDITING => gui.ctx.egui_wants_keyboard_input(),
                            _ => false,
                        };
                    if wants_input {
                        if kind == SDL_EVENT_MOUSE_MOTION {
                            self.toolbar_hovered = true;
                        }
                        let _ = gui.handle(event, scale);
                        self.overlay_dirty = true;
                        if self.toolbar.has_open_dialog()
                            || matches!(
                                kind,
                                SDL_EVENT_MOUSE_BUTTON_DOWN
                                    | SDL_EVENT_MOUSE_BUTTON_UP
                                    | SDL_EVENT_MOUSE_WHEEL
                                    | SDL_EVENT_KEY_DOWN
                                    | SDL_EVENT_KEY_UP
                                    | SDL_EVENT_TEXT_INPUT
                                    | SDL_EVENT_TEXT_EDITING
                            )
                        {
                            return true;
                        }
                    } else if kind == SDL_EVENT_MOUSE_MOTION && self.toolbar_hovered {
                        // Pointer left the top-edge/toolbar into remote content: forward the
                        // motion so egui clears hover state and auto-hide fires cleanly.
                        self.toolbar_hovered = false;
                        let _ = gui.handle(event, scale);
                        self.overlay_dirty = true;
                    }
                }
            }
        }

        // H3: Route native SDL3 pen/stylus events with deterministic scaled hit-testing
        // against the rendered toolbar/modal rect AND contact-locked ownership latched at
        // `PEN_DOWN` (`LocalUi` vs `RemoteSurface`) so a pen contact NEVER leaks across the
        // boundary or flips mid-contact!
        if let Some(pen_win_id) = sdl_pen_window_id(event) {
            let Some(handle) = rt.windows().backend().handle_for_sdl_window_id(pen_win_id) else {
                return false;
            };
            let scale = rt
                .windows()
                .backend()
                .raw_window(handle)
                .map(crate::gui::Scale::of);
            return self.route_sdl_pen_event_with_scale(handle, scale, event);
        }

        // Route drag-and-drop file uploads onto any managed Work window (`SDL_EVENT_DROP_FILE`).
        if kind == SDL_EVENT_DROP_FILE {
            // SAFETY: `event.drop` is the active union member for `SDL_EVENT_DROP_FILE`.
            let (sdl_id, data_ptr) = unsafe { (event.drop.windowID.0, event.drop.data) };
            if rt
                .windows()
                .backend()
                .handle_for_sdl_window_id(sdl_id)
                .is_none()
            {
                return false;
            }
            if !data_ptr.is_null()
                && let Some(identity) = self.active_identity.clone()
            {
                // SAFETY: SDL provides a valid NUL-terminated UTF-8 path string for the duration of the event.
                if let Ok(path_str) = unsafe { CStr::from_ptr(data_ptr) }.to_str()
                    && !path_str.is_empty()
                {
                    self.pending_dropped_uploads
                        .push((identity, PathBuf::from(path_str)));
                }
            }
            return true;
        }

        let mut soft_torn_down = false;
        let mut close_app_id: Option<u64> = None;
        // SAFETY: SDL_Event union fields are accessed strictly under their matching `kind` discriminant.
        let consumed = unsafe {
            match kind {
                SDL_EVENT_WINDOW_MOVED
                | SDL_EVENT_WINDOW_RESIZED
                | SDL_EVENT_WINDOW_DISPLAY_SCALE_CHANGED
                | SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED
                | SDL_EVENT_WINDOW_DISPLAY_CHANGED
                | SDL_EVENT_WINDOW_MINIMIZED
                | SDL_EVENT_WINDOW_RESTORED
                | SDL_EVENT_WINDOW_EXPOSED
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
                    self.overlay_dirty = true;
                    match kind {
                        SDL_EVENT_WINDOW_MOVED => {
                            rt.handle_window_move(surface, event.window.data1, event.window.data2);
                        }
                        SDL_EVENT_WINDOW_RESIZED => {
                            let w = event.window.data1.max(1) as u32;
                            let h = event.window.data2.max(1) as u32;
                            rt.handle_window_resize(surface, w, h);
                        }
                        SDL_EVENT_WINDOW_DISPLAY_SCALE_CHANGED
                        | SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED
                        | SDL_EVENT_WINDOW_DISPLAY_CHANGED => {
                            if let Some(raw_win) = rt.windows().backend().raw_window(handle) {
                                let (mut w, mut h) = (0, 0);
                                let _ = SDL_GetWindowSize(raw_win, &mut w, &mut h);
                                if w > 0 && h > 0 {
                                    rt.handle_window_resize(surface, w as u32, h as u32);
                                }
                            }
                        }
                        SDL_EVENT_WINDOW_MINIMIZED => {
                            rt.handle_window_minimize(surface);
                        }
                        SDL_EVENT_WINDOW_RESTORED => {
                            rt.handle_window_restore(surface);
                        }
                        SDL_EVENT_WINDOW_CLOSE_REQUESTED => {
                            // H8: Use ONLY host-authenticated app IDs (never synthetic window IDs!).
                            close_app_id = rt.handle_window_close(surface);
                        }
                        SDL_EVENT_WINDOW_FOCUS_GAINED => {
                            rt.handle_window_focus(surface);
                        }
                        SDL_EVENT_WINDOW_FOCUS_LOST => {
                            self.toolbar_hovered = false;
                            self.pen_contact = None;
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
                    // H3: Suppress pen-synthesized mouse events UNCONDITIONALLY on Work windows.
                    if is_synthetic_pen_mouse(event.motion.which) {
                        return true;
                    }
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
                    // H3: Suppress pen-synthesized mouse button events UNCONDITIONALLY on Work windows.
                    if is_synthetic_pen_mouse(event.button.which) {
                        return true;
                    }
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
                    // H3: Suppress pen-synthesized wheel events UNCONDITIONALLY on Work windows.
                    if is_synthetic_pen_mouse(event.wheel.which) {
                        return true;
                    }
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
        if let (Some(app_id), Some(identity)) = (close_app_id, self.active_identity.clone()) {
            self.pending_toolbar_intents
                .push((identity, WorkIntent::CloseAppWindow { app_id }));
        }
        if soft_torn_down {
            self.flush_local_media_teardown();
        }
        consumed
    }

    fn pen_hits_local_ui(
        &self,
        handle: NativeWindowId,
        coords: Option<(f32, f32)>,
        scale: Option<crate::gui::Scale>,
    ) -> bool {
        if self.toolbar.has_open_dialog() {
            return true;
        }
        if self.toolbar_window != Some(handle) {
            return false;
        }
        let (Some((x, y)), Some(scale), Some(gui)) = (coords, scale, self.toolbar_gui.as_ref())
        else {
            return false;
        };
        let pos = gui.sdl_point_to_egui(x, y, scale);
        self.toolbar.hit_test_point(pos)
    }

    /// H3: Deterministically routes one native SDL3 pen event for `handle` using scaled
    /// toolbar/modal rect hit-testing and contact-locked `PenContactTarget` ownership
    /// (`PEN_DOWN` -> `PEN_MOTION` -> `PEN_UP`).
    fn route_sdl_pen_event_with_scale(
        &mut self,
        handle: NativeWindowId,
        scale: Option<crate::gui::Scale>,
        event: &SDL_Event,
    ) -> bool {
        // SAFETY: `SDL_Event` union's common `r#type` header is valid for every SDL event.
        let kind = SDL_EventType(unsafe { event.r#type });
        let coords = sdl_pen_coords(event);
        let hits_local = self.pen_hits_local_ui(handle, coords, scale);

        let route_to_local = match kind {
            SDL_EVENT_PEN_DOWN => {
                if hits_local {
                    self.pen_contact = Some(PenContactTarget::LocalUi { window: handle });
                    true
                } else {
                    self.pen_contact = Some(PenContactTarget::RemoteSurface { window: handle });
                    false
                }
            }
            SDL_EVENT_PEN_UP => match self.pen_contact.take() {
                Some(PenContactTarget::LocalUi { .. }) => true,
                Some(PenContactTarget::Suppressed { .. }) => return true,
                Some(PenContactTarget::RemoteSurface { .. }) => {
                    if self.toolbar.has_open_dialog() {
                        if let Some(rt) = self.runtime.as_mut() {
                            rt.release_active_pen();
                        }
                        return true;
                    }
                    false
                }
                None => hits_local,
            },
            SDL_EVENT_PEN_PROXIMITY_OUT => match self.pen_contact.take() {
                Some(PenContactTarget::LocalUi { .. }) => {
                    if let Some(gui) = self.toolbar_gui.as_mut() {
                        gui.clear_pending_input();
                    }
                    return true;
                }
                Some(PenContactTarget::Suppressed { .. }) => {
                    return true;
                }
                Some(PenContactTarget::RemoteSurface { .. }) | None => {
                    if let Some(rt) = self.runtime.as_mut() {
                        return rt.handle_sdl_pen_proximity_out(event);
                    }
                    return false;
                }
            },
            _ => match self.pen_contact {
                Some(PenContactTarget::LocalUi { .. }) => true,
                Some(PenContactTarget::Suppressed { .. }) => return true,
                Some(PenContactTarget::RemoteSurface { .. }) => {
                    if self.toolbar.has_open_dialog() {
                        // H3: Modal opened mid-remote-stroke: release the remote pen and
                        // suppress the remainder of this stroke until lift without transferring
                        // ownership into LocalUi!
                        if let Some(rt) = self.runtime.as_mut() {
                            rt.release_active_pen();
                        }
                        self.pen_contact = Some(PenContactTarget::Suppressed { window: handle });
                        return true;
                    }
                    false
                }
                None => hits_local,
            },
        };

        if route_to_local {
            if let Some(rt) = self.runtime.as_mut() {
                rt.release_active_pen();
            }
            if self.toolbar_window == Some(handle)
                && let (Some(scale), Some(gui)) = (scale, self.toolbar_gui.as_mut())
            {
                let _ = gui.handle_pen_as_pointer(event, scale);
                self.overlay_dirty = true;
            }
            return true;
        }

        if let Some(rt) = self.runtime.as_mut()
            && let Some(surface) = rt.windows().surface_for_handle(handle)
        {
            let _ = rt.handle_sdl_pen(surface, event);
        }
        true
    }

    fn reconcile_work_surfaces(&mut self, host_id: u64, hosts: &Hosts) {
        let has_video_tracks = self
            .runtime
            .as_ref()
            .is_some_and(|r| r.host_id() == host_id && r.is_active() && r.has_host_video_tracks());
        if has_video_tracks {
            // B1: When host-authenticated `work_video` tracks are live, NEVER overwrite
            // them with synthetic `APP_WINDOW_ID_BASE` windows and NEVER issue a duplicate
            // display video renegotiation here (the `Displays` handler already owns display
            // geometry comparison and single-shot renegotiation!). Refresh titles for surfaces
            // with authenticated application identities only.
            if let (Some(rt), Some(work)) = (
                self.runtime.as_mut().filter(|r| r.host_id() == host_id),
                hosts.get(host_id).and_then(|h| h.native.work.as_ref()),
            ) {
                let keys: Vec<_> = rt.windows().surface_keys();
                for key in keys {
                    if let Some(app_id) = rt.authenticated_app_for_surface(key)
                        && let Some(app) = work.apps.iter().find(|a| a.app_id == app_id)
                        && !app.name.is_empty()
                    {
                        rt.windows_mut()
                            .set_surface_title(key, format!("Nightjar Work · {}", app.name));
                    }
                }
            }
            return;
        }

        // H1: Release renderer-owned toolbar GUI textures BEFORE reconciling surfaces that
        // may destroy the toolbar's host SDL window/renderer.
        self.release_toolbar_gui_renderer();

        let Some(rt) = self
            .runtime
            .as_mut()
            .filter(|r| r.host_id() == host_id && r.is_active())
        else {
            return;
        };
        let Some(entry) = self.hosts.get(&host_id) else {
            return;
        };
        let mut surfaces = Vec::new();
        let mut titles = Vec::new();
        let generation = rt.stamp().generation.max(1);

        if let Some(displays) = &entry.extras.displays {
            for d in &displays.displays {
                if d.id == 0 || d.width == 0 || d.height == 0 {
                    continue;
                }
                let key = nightjar_policy::workstation::windows::SurfaceKey::new(
                    nightjar_policy::workstation::windows::WindowId::new(d.id),
                    nightjar_policy::workstation::windows::Incarnation::new(generation),
                );
                surfaces.push(nightjar_policy::workstation::windows::Surface {
                    key,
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
                });
            }
        }

        if let Some(work) = hosts.get(host_id).and_then(|h| h.native.work.as_ref()) {
            let running_apps: Vec<_> = work
                .apps
                .iter()
                .filter(|a| a.app_id != 0 && a.state == AppLaunchState::Running)
                .collect();
            for (idx, app) in running_apps.into_iter().enumerate() {
                let win_id = APP_WINDOW_ID_BASE.saturating_add(app.app_id);
                let key = nightjar_policy::workstation::windows::SurfaceKey::new(
                    nightjar_policy::workstation::windows::WindowId::new(win_id),
                    nightjar_policy::workstation::windows::Incarnation::new(generation),
                );
                let cascade = (idx as i32) * 48;
                surfaces.push(nightjar_policy::workstation::windows::Surface {
                    key,
                    kind: nightjar_policy::workstation::windows::SurfaceKind::Application,
                    parent: None,
                    modal: false,
                    bounds: nightjar_policy::workstation::windows::Rect {
                        x: 96 + cascade,
                        y: 72 + cascade,
                        width: 1280,
                        height: 800,
                    },
                    scale_pct: 100,
                });
                if !app.name.is_empty() {
                    titles.push((key, format!("Nightjar Work · {}", app.name)));
                }
            }
        }

        // B1: Empty inventory MUST clear previous surfaces instead of leaving them intact!
        let prev_rev = rt.controller().snapshot().map_or(0, |s| s.revision);
        let disp_rev = entry.extras.displays.as_ref().map_or(0, |d| d.revision);
        let apps_rev = entry.extras.apps.as_ref().map_or(0, |a| a.revision);
        let revision = disp_rev.max(apps_rev).max(prev_rev.saturating_add(1));
        let focused = rt
            .controller()
            .focused()
            .filter(|k| surfaces.iter().any(|s| s.key == *k))
            .or_else(|| surfaces.first().map(|s| s.key));
        let snapshot = nightjar_policy::workstation::windows::SurfaceSnapshot {
            stamp: rt.stamp(),
            revision,
            surfaces,
            focused,
        };
        let _ = rt.reconcile_snapshot(snapshot, &mut self.video_sink);
        for (key, title) in titles {
            rt.windows_mut().set_surface_title(key, title);
        }
        let _ = self.video_sink.flush_to_windows(rt.windows_mut());
    }

    /// Cleanly shuts down any active Work session runtime, live sinks, and auxiliary
    /// windows before SDL_Quit. Releases renderer-owned GUI textures BEFORE destroying
    /// SDL renderers/windows (H1).
    pub fn shutdown(&mut self) {
        self.latest_attach_request = None;
        self.pending_file_transport_reset = None;
        self.release_toolbar_gui_renderer();
        self.invalidate_active_attachment();
        if let Some(mut rt) = self.runtime.take() {
            rt.shutdown_with_sink(&mut self.video_sink);
        }
        self.detached_sessions.clear();
        self.video_sink.clear_all();
        self.flush_local_media_teardown();
        if let Some(mut gui) = self.toolbar_gui.take() {
            gui.destroy();
        }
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
        hosts.list[0].native.work_offered = with_work_control;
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
        let work = hosts
            .get(id)
            .unwrap()
            .native
            .work
            .as_ref()
            .expect("projected");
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
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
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
        coord.register_pending_session_request_for_test(id, 10, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 10,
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
            resume_binding: None,
            attachment_token: "unreachable_work_token".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: closed_port,
        };
        coord.register_pending_session_request_for_test(id, 2, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 2,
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
            resume_binding: None,
            attachment_token: "live_work_token_1".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "desktop".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: live_port,
        };
        coord.register_pending_session_request_for_test(id, 3, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 3,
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

        // Switching presentation mode requires host capability and updates WorkHostState without ending the session.
        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };
        if let Some(work) = hosts.get_mut(id).and_then(|h| h.native.work.as_mut()) {
            work.capabilities.multi_app = true;
            work.capabilities.desktop_presentation = true;
        }
        coord.dispatch_intent(
            id,
            WorkIntent::SwitchPresentation(PresentationMode::AppWindows),
            &mut launcher,
            &mut hosts,
            client_display,
        );
        let switch_apps_req = coord
            .pending_presentation_switch
            .as_ref()
            .expect("SwitchPresentation(AppWindows) queues host session action")
            .request_id;
        let mut apps_ticket = ticket.clone();
        apps_ticket.scope = "apps".into();
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: switch_apps_req,
                action: SessionAction::SwitchPresentation {
                    target: PresentationTarget::Apps,
                    disconnect_viewers: false,
                    reauthorize_viewers: Vec::new(),
                },
                result: Ok(SessionReply::Ticket {
                    request_id: switch_apps_req,
                    ticket: apps_ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(coord.has_active_session());
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::AppWindows
        );

        // Disconnect tears down the runtime cleanly.
        coord.register_pending_session_request_for_test(id, 4, SessionAction::Disconnect {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 4,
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
            resume_binding: None,
            attachment_token: "handoff_live_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: live_port,
        };
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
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
            resume_binding: None,
            attachment_token: "released".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: 0,
        };
        coord.register_pending_session_request_for_test(id, 2, SessionAction::Handoff {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 2,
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
    fn coordinator_incoming_handoff_ticket_attaches_fresh_controller() {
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
                .accept_transport("incoming_handoff_tok", 7, std::time::Duration::from_secs(5))
                .expect("loopback TLS 1.3 accept");
            let _ = done_rx.recv();
            transport.close();
        });

        let ticket = AttachmentTicket {
            resume_binding: None,
            attachment_token: "incoming_handoff_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "apps".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: live_port,
        };
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Handoff {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Handoff {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );

        assert!(coord.has_active_session());
        let entry = coord.hosts.get(&id).unwrap();
        assert_eq!(
            entry.ticket.as_ref().map(|t| t.attachment_token.as_str()),
            Some("incoming_handoff_tok")
        );
        assert_eq!(entry.extras.ticket_scope.as_deref(), Some("apps"));
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .status_notice,
            None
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
            owned: bool,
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
                g.owned = true;
                Ok(())
            }
            fn note_external_clipboard_update(&mut self) {
                self.0.lock().unwrap().owned = false;
            }
            fn owns_current_os_clipboard(&self) -> bool {
                self.0.lock().unwrap().owned
            }
            fn clear_session_state(&mut self) {
                let mut g = self.0.lock().unwrap();
                g.clears += 1;
                g.owned = false;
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
            resume_binding: None,
            attachment_token: "persistent_sink_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: live_port,
        };
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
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
        assert!(
            coord
                .video_sink
                .inner_mut()
                .decode_bitstream(surf, track, 1, true, h264)
        );
        assert_eq!(coord.video_sink.decoded_surface_count(), 1);

        // SDL_EVENT_CLIPBOARD_UPDATE before a remote item marks local clipboard dirty without
        // consuming the launcher event, and a subsequent newer remote item publishes cleanly.
        {
            let rt = coord.runtime.as_mut().unwrap();
            let now = Instant::now();
            rt.media_audio_mut().set_playback_enabled(true);
            rt.media_audio_mut()
                .push_playback_block(
                    &vec![
                        5i16;
                        nightjar_desktop_media::workstation::audio::WORK_PLAYBACK_BLOCK_SAMPLES
                    ],
                    now,
                    now,
                )
                .unwrap();
            rt.media_clipboard_mut()
                .set_access(nightjar_core::work_clipboard::Access {
                    read: true,
                    write: true,
                    files_read: false,
                    files_write: false,
                });
        }
        // SAFETY: `SDL_Event` is a plain C union; zero-initializing and setting `r#type` is sound.
        let mut clip_ev: SDL_Event = unsafe { std::mem::zeroed() };
        clip_ev.r#type = SDL_EVENT_CLIPBOARD_UPDATE.0;
        assert!(!coord.handle_sdl_event(&clip_ev));
        assert!(coord.local_clipboard_dirty);
        {
            let rt = coord.runtime.as_mut().unwrap();
            let rev = rt.media_clipboard().current_revision();
            rt.media_clipboard_mut()
                .accept_remote_item(
                    rev,
                    nightjar_core::work_clipboard::Item::Text("work-copy".into()),
                )
                .unwrap();
        }
        // Clear dirty flag so the newer inbound remote item publishes to OS cleanly.
        coord.local_clipboard_dirty = false;

        // poll_runtime drains audio block to spy sink and publishes remote clipboard to OS.
        let _ = coord.poll_runtime();
        assert_eq!(audio_state.lock().unwrap().blocks, 1);
        assert!(audio_state.lock().unwrap().active);
        assert_eq!(
            clip_state.lock().unwrap().os_text.as_deref(),
            Some("work-copy")
        );
        assert_eq!(clip_state.lock().unwrap().sets, 1);
        assert!(clip_state.lock().unwrap().owned);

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
        use nightjar_core::work_connection::{
            ALPN, Error as WireError, loopback::LoopbackWorkServer,
        };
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

            // Handle initial video/playback/clipboard/input binds until WebAuthn (RWBN kind 10) arrives.
            let mut ch = None;
            for _ in 0..8 {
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
            resume_binding: None,
            attachment_token: "coord_webauthn_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: live_port,
        };
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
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
        while Instant::now() < deadline && launcher.work_ui.webauthn_state() != &CeremonyState::Idle
        {
            let _ = coord.poll_runtime();
            let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(launcher.work_ui.webauthn_state(), &CeremonyState::Idle);
        server_thread.join().unwrap();
    }

    #[test]
    fn b2_b3_session_replacement_isolates_delayed_disconnect_stale_drops_and_empty_snapshots() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_desktop_ui::ui::work::{
            TransferDirection, TransferStatus, WorkFileOffer, WorkFileTransfer,
        };
        use std::time::Duration;

        let identity = Arc::new(ClientIdentity::generate().unwrap());
        let rec_a = HostRecord {
            unique_id: "work-pc-a".into(),
            name: "HostA".into(),
            address: "127.0.0.1".into(),
            http_port: 47989,
            https_port: 47984,
            server_certificate: Some(identity.certificate_pem().to_owned()),
            ..Default::default()
        };
        let rec_b = HostRecord {
            unique_id: "work-pc-b".into(),
            name: "HostB".into(),
            address: "127.0.0.1".into(),
            http_port: 47989,
            https_port: 47984,
            server_certificate: Some(identity.certificate_pem().to_owned()),
            ..Default::default()
        };
        let mut hosts = Hosts::without_discovery(vec![rec_a, rec_b], Arc::new(|| {}));
        hosts.set_identity(Arc::clone(&identity));
        let id_a = hosts.list[0].id;
        let id_b = hosts.list[1].id;
        for idx in [0usize, 1usize] {
            let uid = if idx == 0 { "work-pc-a" } else { "work-pc-b" };
            let name = if idx == 0 { "HostA" } else { "HostB" };
            let native_caps: NativeCapabilities = serde_json::from_str(&format!(
                r#"{{"api_version":1,"host":{{"name":"{name}","version":"8","unique_id":"{uid}"}},"features":["workstation.control.v1"],"permissions":{{"list":true,"view":true,"launch":true,"host_control":true}}}}"#
            ))
            .unwrap();
            let mut info = ServerInfo::parse(
                include_str!(
                    "../../../app/src/test/resources/protocol/rubylight-30-serverinfo.xml"
                ),
                47989,
            )
            .unwrap();
            info.paired = true;
            info.unique_id = uid.into();
            info.hostname = name.into();
            info.capabilities = HostCapabilities::from_server_info_xml(include_str!(
                "../../../app/src/test/resources/protocol/rubylight-30-serverinfo.xml"
            ))
            .unwrap()
            .with_native(&native_caps);
            hosts.list[idx].reach = Reach::Online;
            hosts.list[idx].info = Some(info);
            hosts.list[idx].native.work_offered = true;
            hosts.list[idx].native.capabilities = Some(native_caps);
        }

        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        coord.handle_event(
            id_a,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );
        coord.handle_event(
            id_b,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );

        let srv_a = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let srv_b = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port_a = srv_a.port();
        let port_b = srv_b.port();
        let (tx_a, rx_a) = std::sync::mpsc::channel::<()>();
        let (tx_b, rx_b) = std::sync::mpsc::channel::<()>();
        let th_a = std::thread::spawn(move || {
            let mut tr = srv_a
                .accept_transport("tok_host_a", 7, Duration::from_secs(5))
                .unwrap();
            let _ = rx_a.recv();
            tr.close();
        });
        let th_b = std::thread::spawn(move || {
            let mut tr = srv_b
                .accept_transport("tok_host_b", 9, Duration::from_secs(5))
                .unwrap();
            let _ = rx_b.recv();
            tr.close();
        });

        // Attach Host A and record its immutable identity + a queued toolbar intent & drop.
        let ticket_a = AttachmentTicket {
            resume_binding: None,
            attachment_token: "tok_host_a".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port_a,
        };
        coord.register_pending_session_request_for_test(id_a, 1, SessionAction::Start {});
        coord.handle_event(
            id_a,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket: ticket_a.clone(),
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        let identity_a = coord.active_identity().cloned().expect("host A identity");
        coord
            .pending_toolbar_intents
            .push((identity_a.clone(), WorkIntent::ReleaseInput));
        coord
            .pending_dropped_uploads
            .push((identity_a.clone(), PathBuf::from("/tmp/stale-drop.txt")));

        // Seed stale UI offers & transfers on Host B before Host B attaches.
        if let Some(work_b) = hosts.get_mut(id_b).and_then(|h| h.native.work.as_mut()) {
            work_b.file_offers.push(WorkFileOffer {
                offer_id: 99,
                name: "stale.pdf".into(),
                size_bytes: 10,
                source_label: String::new(),
                accepted: false,
                state: WorkFileOfferState::Pending,
            });
            work_b.transfers.push(WorkFileTransfer {
                transfer_id: 99,
                name: "stale.pdf".into(),
                direction: TransferDirection::Download,
                origin: nightjar_desktop_ui::ui::work::TransferOrigin::Direct,
                bytes_done: 5,
                bytes_total: 10,
                status: TransferStatus::InProgress,
                integrity_verified: false,
                requires_fresh_consent: false,
                detail: None,
            });
        }

        // Replace active session with Host B.
        let ticket_b = AttachmentTicket {
            resume_binding: None,
            attachment_token: "tok_host_b".into(),
            generation: 9,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port_b,
        };
        coord.register_pending_session_request_for_test(id_b, 2, SessionAction::Start {});
        coord.handle_event(
            id_b,
            WorkstationEvent::Session {
                request_id: 2,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 2,
                    ticket: ticket_b,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(coord.has_active_session());
        assert_eq!(coord.runtime.as_ref().unwrap().host_id(), id_b);
        assert_ne!(coord.active_identity().unwrap(), &identity_a);
        // B2: Host A's queued toolbar intents and drops were cleared on replacement!
        assert!(coord.pending_toolbar_intents.is_empty());
        assert!(coord.pending_dropped_uploads.is_empty());
        // B3: Empty runtime snapshots overwrote stale offers & transfers on Host B!
        let work_b = hosts.get(id_b).unwrap().native.work.as_ref().unwrap();
        assert!(work_b.file_offers.is_empty());
        assert!(work_b.transfers.is_empty());

        // B3: Delayed Disconnect reply for Host A MUST NEVER tear down Host B's live runtime!
        coord.handle_event(
            id_a,
            WorkstationEvent::Session {
                request_id: 3,
                action: SessionAction::Disconnect {},
                result: Ok(SessionReply::Ticket {
                    request_id: 3,
                    ticket: ticket_a,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(
            coord.has_active_session() && coord.runtime.as_ref().unwrap().host_id() == id_b,
            "delayed disconnect for Host A must never touch Host B's active runtime"
        );

        let _ = tx_a.send(());
        let _ = tx_b.send(());
        coord.shutdown();
        th_a.join().unwrap();
        th_b.join().unwrap();
    }

    #[test]
    fn b5_desktop_switch_requires_host_confirmed_viewer_removal_and_refuses_drift() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_desktop_ui::ui::work::WorkMember;
        use std::time::Duration;

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        let mut status = work_status(WorkPhase::Active, true);
        status.capabilities.desktop_presentation = true;
        status.capabilities.multi_app = true;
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
        let port = server.port();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let server_thread = std::thread::spawn(move || {
            let mut tr = server
                .accept_transport("b5_tok", 7, Duration::from_secs(5))
                .unwrap();
            let _ = done_rx.recv();
            tr.close();
        });
        // B5: Attach with a real `"apps"` ticket — NO manual `work.presentation = AppWindows` override!
        let ticket = AttachmentTicket {
            resume_binding: None,
            attachment_token: "b5_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "apps".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port,
        };
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        // Verify BOTH `work.presentation` AND `runtime.windows().presentation_mode()` initialized
        // automatically to `PresentationMode::AppWindows` from `ticket.scope == "apps"`!
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::AppWindows
        );
        assert_eq!(
            coord.runtime.as_ref().unwrap().windows().presentation(),
            PresentationMode::AppWindows
        );

        // Seed one active viewer (visit_id = 42) while keeping AppWindows from the `"apps"` ticket.
        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };
        let initial_epoch = coord.active_identity.as_ref().unwrap().attachment_epoch;
        if let Some(work) = hosts.get_mut(id).and_then(|h| h.native.work.as_mut()) {
            work.viewers = vec![WorkMember {
                visit_id: 42,
                device: "Retroid".into(),
                role: WorkRole::Viewer,
                is_self: false,
                since_label: "Connected".into(),
            }];
            work.sharing_active = true;
        }

        // 1. Unconfirmed Desktop switch OR SelectActiveDisplay while viewers exist MUST stay AppWindows!
        coord.dispatch_intent(
            id,
            WorkIntent::SwitchPresentation(PresentationMode::Desktop),
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert!(coord.pending_presentation_switch.is_none());
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::AppWindows
        );
        coord.dispatch_intent(
            id,
            WorkIntent::SelectActiveDisplay { display_id: 1 },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert!(coord.pending_presentation_switch.is_none());
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::AppWindows
        );

        // 2. Stale revision refuses cleanly without sending or mutating presentation!
        coord.dispatch_intent(
            id,
            WorkIntent::ConfirmDesktopSwitch {
                target: PresentationMode::Desktop,
                expected_generation: 7,
                expected_revision: 999,
                viewer_visit_ids: vec![42],
                reauthorize_viewers: false,
            },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert!(coord.pending_presentation_switch.is_none());
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::AppWindows
        );

        // 3. Confirmed Desktop switch with `disconnect_viewers: true`:
        //    - Keeps AppWindows before host answers.
        //    - Host refusal (`RevisionConflict`) keeps AppWindows AND preserves live runtime/ticket!
        coord.dispatch_intent(
            id,
            WorkIntent::ConfirmDesktopSwitch {
                target: PresentationMode::Desktop,
                expected_generation: 7,
                expected_revision: 3,
                viewer_visit_ids: vec![42],
                reauthorize_viewers: false,
            },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        let pending_disconnect = coord
            .pending_presentation_switch
            .as_ref()
            .expect("atomic SwitchPresentation queued")
            .clone();
        assert_eq!(
            pending_disconnect.action,
            SessionAction::SwitchPresentation {
                target: PresentationTarget::Desktop,
                disconnect_viewers: true,
                reauthorize_viewers: Vec::new(),
            }
        );
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::AppWindows
        );
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: pending_disconnect.request_id,
                action: pending_disconnect.action.clone(),
                result: Ok(SessionReply::Refused {
                    request_id: pending_disconnect.request_id,
                    reason: RefusalReason::RevisionConflict,
                    message: "Audience changed".into(),
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(coord.pending_presentation_switch.is_none());
        assert!(coord.has_active_session());
        assert_eq!(
            coord.active_identity.as_ref().unwrap().attachment_epoch,
            initial_epoch
        );
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::AppWindows
        );

        // 4. Retry `disconnect_viewers: true` -> wrong ticket scope ("apps") is refused, then
        //    authoritative `ticket.scope == "desktop"` commits Desktop WITHOUT tearing down runtime!
        coord.dispatch_intent(
            id,
            WorkIntent::ConfirmDesktopSwitch {
                target: PresentationMode::Desktop,
                expected_generation: 7,
                expected_revision: 3,
                viewer_visit_ids: vec![42],
                reauthorize_viewers: false,
            },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        let wrong_scope_pending = coord.pending_presentation_switch.clone().unwrap();
        let mut wrong_scope_ticket = coord.hosts.get(&id).unwrap().ticket.clone().unwrap();
        wrong_scope_ticket.scope = "apps".into();
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: wrong_scope_pending.request_id,
                action: wrong_scope_pending.action.clone(),
                result: Ok(SessionReply::Ticket {
                    request_id: wrong_scope_pending.request_id,
                    ticket: wrong_scope_ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::AppWindows
        );
        assert!(coord.has_active_session());

        coord.dispatch_intent(
            id,
            WorkIntent::ConfirmDesktopSwitch {
                target: PresentationMode::Desktop,
                expected_generation: 7,
                expected_revision: 3,
                viewer_visit_ids: vec![42],
                reauthorize_viewers: false,
            },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        let ok_disconnect = coord.pending_presentation_switch.clone().unwrap();
        let mut desktop_ticket = coord.hosts.get(&id).unwrap().ticket.clone().unwrap();
        desktop_ticket.scope = "desktop".into();
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: ok_disconnect.request_id,
                action: ok_disconnect.action.clone(),
                result: Ok(SessionReply::Ticket {
                    request_id: ok_disconnect.request_id,
                    ticket: desktop_ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(coord.has_active_session());
        assert_eq!(
            coord.active_identity.as_ref().unwrap().attachment_epoch,
            initial_epoch,
            "SwitchPresentation reply must preserve live runtime and attachment epoch"
        );
        assert_eq!(
            coord.hosts.get(&id).unwrap().ticket.as_ref().unwrap().scope,
            "desktop"
        );
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::Desktop
        );

        // 5. Switch back to AppWindows via `SessionAction::SwitchPresentation { target: Apps }`:
        //    stays Desktop until host confirms `ticket.scope == "apps"`, then commits AppWindows
        //    and preserves live runtime + attachment!
        coord.dispatch_intent(
            id,
            WorkIntent::SwitchPresentation(PresentationMode::AppWindows),
            &mut launcher,
            &mut hosts,
            client_display,
        );
        let pending_apps = coord.pending_presentation_switch.clone().unwrap();
        assert_eq!(
            pending_apps.action,
            SessionAction::SwitchPresentation {
                target: PresentationTarget::Apps,
                disconnect_viewers: false,
                reauthorize_viewers: Vec::new(),
            }
        );
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::Desktop
        );
        let mut apps_ticket = coord.hosts.get(&id).unwrap().ticket.clone().unwrap();
        apps_ticket.scope = "apps".into();
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: pending_apps.request_id,
                action: pending_apps.action.clone(),
                result: Ok(SessionReply::Ticket {
                    request_id: pending_apps.request_id,
                    ticket: apps_ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(coord.has_active_session());
        assert_eq!(
            coord.active_identity.as_ref().unwrap().attachment_epoch,
            initial_epoch
        );
        assert_eq!(
            coord.hosts.get(&id).unwrap().ticket.as_ref().unwrap().scope,
            "apps"
        );
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::AppWindows
        );

        // 6. Explicit `reauthorize_viewers` path with 2 active viewers ([42, 99]):
        //    sends `disconnect_viewers: false, reauthorize_viewers: [42, 99]` and commits Desktop
        //    only on authoritative `ticket.scope == "desktop"`!
        if let Some(work) = hosts.get_mut(id).and_then(|h| h.native.work.as_mut()) {
            work.revision = 4;
            work.viewers = vec![
                WorkMember {
                    visit_id: 99,
                    device: "Phone".into(),
                    role: WorkRole::Viewer,
                    is_self: false,
                    since_label: "Connected".into(),
                },
                WorkMember {
                    visit_id: 42,
                    device: "Retroid".into(),
                    role: WorkRole::Viewer,
                    is_self: false,
                    since_label: "Connected".into(),
                },
            ];
        }
        coord.dispatch_intent(
            id,
            WorkIntent::ConfirmDesktopSwitch {
                target: PresentationMode::Desktop,
                expected_generation: 7,
                expected_revision: 4,
                viewer_visit_ids: vec![99, 42],
                reauthorize_viewers: true,
            },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        let pending_reauth = coord.pending_presentation_switch.clone().unwrap();
        assert_eq!(
            pending_reauth.action,
            SessionAction::SwitchPresentation {
                target: PresentationTarget::Desktop,
                disconnect_viewers: false,
                reauthorize_viewers: vec![42, 99],
            }
        );
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::AppWindows
        );
        let mut reauth_ticket = coord.hosts.get(&id).unwrap().ticket.clone().unwrap();
        reauth_ticket.scope = "desktop".into();
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: pending_reauth.request_id,
                action: pending_reauth.action.clone(),
                result: Ok(SessionReply::Ticket {
                    request_id: pending_reauth.request_id,
                    ticket: reauth_ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(coord.has_active_session());
        assert_eq!(
            coord.active_identity.as_ref().unwrap().attachment_epoch,
            initial_epoch
        );
        assert_eq!(
            coord.hosts.get(&id).unwrap().ticket.as_ref().unwrap().scope,
            "desktop"
        );
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::Desktop
        );

        let _ = done_tx.send(());
        coord.shutdown();
        server_thread.join().unwrap();
    }

    #[test]
    fn clipboard_file_upload_refuses_without_both_grants_or_attachment() {
        let (mut hosts, id, _) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };

        let mut status = work_status(WorkPhase::Active, true);
        status.caller.clipboard_write = false;
        status.caller.files_write = true;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status)),
            &mut launcher,
            &mut hosts,
        );
        coord.dispatch_intent(
            id,
            WorkIntent::UploadClipboardFile,
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .status_notice
                .as_deref()
                .is_some_and(|notice| notice.contains("Clipboard write"))
        );

        let mut status = work_status(WorkPhase::Active, true);
        status.caller.clipboard_write = true;
        status.caller.files_write = false;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status)),
            &mut launcher,
            &mut hosts,
        );
        coord.dispatch_intent(
            id,
            WorkIntent::UploadClipboardFile,
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .status_notice
                .as_deref()
                .is_some_and(|notice| notice.contains("Files write"))
        );

        let mut status = work_status(WorkPhase::Active, true);
        status.caller.clipboard_write = true;
        status.caller.files_write = true;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status)),
            &mut launcher,
            &mut hosts,
        );
        coord.dispatch_intent(
            id,
            WorkIntent::UploadClipboardFile,
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .status_notice
                .as_deref()
                .is_some_and(|notice| notice.contains("Attach to the workstation"))
        );
    }

    #[test]
    fn h7_read_only_active_share_refuses_drop_without_redirecting() {
        use nightjar_desktop_ui::ui::work::WorkSharedFolder;

        let (mut hosts, id, _) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        let mut status = work_status(WorkPhase::Active, true);
        status.caller.files_read = true;
        status.caller.files_write = true;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status)),
            &mut launcher,
            &mut hosts,
        );
        if let Some(work) = hosts.get_mut(id).and_then(|h| h.native.work.as_mut()) {
            work.shared_folders = vec![
                WorkSharedFolder {
                    id: "1".into(),
                    share_id: 1,
                    name: "ReadOnlyDocs".into(),
                    read_only: true,
                    mounted: false,
                },
                WorkSharedFolder {
                    id: "2".into(),
                    share_id: 2,
                    name: "WritableDrop".into(),
                    read_only: false,
                    mounted: false,
                },
            ];
            work.file_browser.active_share_id = Some(1);
            work.file_browser.active_share_name = "ReadOnlyDocs".into();
            work.file_browser.active_share_read_only = true;
        }
        let dummy_ticket = AttachmentTicket {
            resume_binding: None,
            attachment_token: "h7_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "1".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: 47991,
        };
        let identity = AttachmentIdentity::from_ticket(id, 1, &dummy_ticket);
        coord.enqueue_dropped_upload(
            identity,
            PathBuf::from("/tmp/should-not-redirect.txt"),
            &mut launcher,
            &hosts,
        );
        assert!(
            coord.pending_file_queue.is_empty(),
            "dropping onto a read-only active share must refuse rather than silently redirecting to share #2"
        );
    }

    #[test]
    fn b2_b3_attachment_replacement_resets_confirmations_blocks_stale_dialog_and_discards_uncorrelated_attach()
     {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_desktop_ui::ui::work::WorkDialog;
        use std::time::Duration;

        let identity = Arc::new(ClientIdentity::generate().unwrap());
        let make_rec = |uid: &str, name: &str| HostRecord {
            unique_id: uid.into(),
            name: name.into(),
            address: "127.0.0.1".into(),
            http_port: 47989,
            https_port: 47984,
            server_certificate: Some(identity.certificate_pem().to_owned()),
            ..Default::default()
        };
        let mut hosts = Hosts::without_discovery(
            vec![
                make_rec("b2-host-a", "HostA"),
                make_rec("b2-host-b", "HostB"),
            ],
            Arc::new(|| {}),
        );
        hosts.set_identity(Arc::clone(&identity));
        let id_a = hosts.list[0].id;
        let id_b = hosts.list[1].id;
        for (idx, (uid, name)) in [("b2-host-a", "HostA"), ("b2-host-b", "HostB")]
            .into_iter()
            .enumerate()
        {
            let native_caps: NativeCapabilities = serde_json::from_str(&format!(
                r#"{{"api_version":1,"host":{{"name":"{name}","version":"8","unique_id":"{uid}"}},"features":["workstation.control.v1"],"permissions":{{"list":true,"view":true,"launch":true,"host_control":true}}}}"#
            ))
            .unwrap();
            let mut info = ServerInfo::parse(
                include_str!(
                    "../../../app/src/test/resources/protocol/rubylight-30-serverinfo.xml"
                ),
                47989,
            )
            .unwrap();
            info.paired = true;
            info.unique_id = uid.into();
            info.hostname = name.into();
            info.capabilities = HostCapabilities::from_server_info_xml(include_str!(
                "../../../app/src/test/resources/protocol/rubylight-30-serverinfo.xml"
            ))
            .unwrap()
            .with_native(&native_caps);
            hosts.list[idx].reach = Reach::Online;
            hosts.list[idx].info = Some(info);
            hosts.list[idx].native.work_offered = true;
            hosts.list[idx].native.capabilities = Some(native_caps);
        }

        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        coord.handle_event(
            id_a,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );
        coord.handle_event(
            id_b,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );

        let srv_a = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let srv_b = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port_a = srv_a.port();
        let port_b = srv_b.port();
        let (tx_a, rx_a) = std::sync::mpsc::channel::<()>();
        let (tx_b, rx_b) = std::sync::mpsc::channel::<()>();
        let th_a = std::thread::spawn(move || {
            let mut tr = srv_a
                .accept_transport("b2_tok_a", 7, Duration::from_secs(5))
                .unwrap();
            let _ = rx_a.recv();
            tr.close();
        });
        let th_b = std::thread::spawn(move || {
            let mut tr = srv_b
                .accept_transport("b2_tok_b", 7, Duration::from_secs(5))
                .unwrap();
            let _ = rx_b.recv();
            tr.close();
        });

        // 1. Attach Host A (generation 7, revision 3).
        let ticket_a = AttachmentTicket {
            resume_binding: None,
            attachment_token: "b2_tok_a".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "desktop".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port_a,
        };
        coord.register_pending_session_request_for_test(id_a, 1, SessionAction::Start {});
        coord.handle_event(
            id_a,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket: ticket_a.clone(),
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        let id_old = coord.active_identity().cloned().expect("host A attached");

        // Open BOTH a destructive toolbar confirmation dialog AND a launcher modal dialog!
        coord.open_toolbar_dialog_for_active(WorkDialog::EndWorkstation {
            expected_generation: 7,
            expected_revision: 3,
            running_apps: vec!["Code Studio".into()],
        });
        launcher
            .work_ui
            .dialog
            .open(WorkDialog::RestartWorkstation {
                expected_generation: 7,
                expected_revision: 3,
                affected_apps: vec!["Code Studio".into()],
            });
        assert!(coord.toolbar.has_open_dialog());
        assert_eq!(coord.toolbar_dialog_identity.as_ref(), Some(&id_old));
        assert!(launcher.work_ui.has_open_dialog());

        // 2. B3: Uncorrelated `Start` / `Resume` / `Watch` reply (NO pending request!) MUST be
        //    discarded WITHOUT displacing Host A or resetting its state!
        let ticket_b = AttachmentTicket {
            resume_binding: None,
            attachment_token: "b2_tok_b".into(),
            generation: 7, // Intentionally identical generation & revision as Host A!
            role: WireRole::Control,
            scope: "desktop".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port_b,
        };
        for action in [
            SessionAction::Start {},
            SessionAction::Resume {},
            SessionAction::Watch {},
        ] {
            coord.handle_event(
                id_b,
                WorkstationEvent::Session {
                    request_id: 999,
                    action,
                    result: Ok(SessionReply::Ticket {
                        request_id: 999,
                        ticket: ticket_b.clone(),
                    }),
                },
                &mut launcher,
                &mut hosts,
            );
            assert_eq!(
                coord.active_identity(),
                Some(&id_old),
                "uncorrelated Start/Resume/Watch reply must never displace live Host A"
            );
            assert!(coord.toolbar.has_open_dialog());
        }

        // 3. Register a pending Resume on Host A (`req 50`), then supersede with Host B Start (`req 51`)!
        coord.register_pending_session_request_for_test(id_a, 50, SessionAction::Resume {});
        coord.register_pending_session_request_for_test(id_b, 51, SessionAction::Start {});
        coord.handle_event(
            id_b,
            WorkstationEvent::Session {
                request_id: 51,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 51,
                    ticket: ticket_b,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        let id_new = coord.active_identity().cloned().expect("host B attached");
        assert_eq!(id_new.host_id, id_b);
        assert_ne!(id_new, id_old);

        // 4. B2: Both open toolbar & launcher confirmation dialogs were IMMEDIATELY closed!
        assert!(
            !coord.toolbar.has_open_dialog(),
            "open toolbar confirmation dialog must close on attachment replacement"
        );
        assert!(coord.toolbar_dialog_identity.is_none());
        assert!(
            !launcher.work_ui.has_open_dialog(),
            "open launcher confirmation dialog must close on attachment replacement"
        );

        // 5. B2: Even if a stale confirmation intent bound to `id_old` (or None) fires against
        //    Host B with identical (generation=7, revision=3), it MUST be dropped!
        coord.submit_toolbar_emitted_intents(
            Some(id_old.clone()),
            vec![
                WorkIntent::EndConfirmed {
                    expected_generation: 7,
                    expected_revision: 3,
                },
                WorkIntent::RestartConfirmed {
                    expected_generation: 7,
                    expected_revision: 3,
                },
            ],
        );
        assert!(
            coord.pending_toolbar_intents.is_empty(),
            "stale dialog confirmation bound to old AttachmentIdentity must never fire on replacement attachment"
        );
        coord.submit_toolbar_emitted_intents(
            None,
            vec![WorkIntent::EndConfirmed {
                expected_generation: 7,
                expected_revision: 3,
            }],
        );
        assert!(
            coord.pending_toolbar_intents.is_empty(),
            "unbound confirmation intent must never borrow fresh active_identity"
        );

        // 6. B3: Delayed superseded `Resume` reply (`req 50`) for Host A MUST be discarded
        //    without touching live Host B!
        coord.handle_event(
            id_a,
            WorkstationEvent::Session {
                request_id: 50,
                action: SessionAction::Resume {},
                result: Ok(SessionReply::Ticket {
                    request_id: 50,
                    ticket: ticket_a,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert_eq!(
            coord.active_identity(),
            Some(&id_new),
            "delayed superseded Resume reply for Host A must never displace live Host B"
        );
        assert_eq!(coord.runtime.as_ref().unwrap().host_id(), id_b);

        let _ = tx_a.send(());
        let _ = tx_b.send(());
        coord.shutdown();
        th_a.join().unwrap();
        th_b.join().unwrap();
    }

    #[test]
    fn b5_overlapping_switches_empty_or_unresolved_drift_and_authoritative_runtime_viewer_sync() {
        use nightjar_core::http::native_api::workstation::{ViewerEntry, Viewers};
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_desktop_ui::ui::work::WorkMember;
        use std::time::Duration;

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        let mut status = work_status(WorkPhase::Active, true);
        status.capabilities.desktop_presentation = true;
        status.capabilities.multi_app = true;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status.clone())),
            &mut launcher,
            &mut hosts,
        );

        let server = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let server_thread = std::thread::spawn(move || {
            let mut tr = server
                .accept_transport("b5_sync_tok", 7, Duration::from_secs(5))
                .unwrap();
            let _ = done_rx.recv();
            tr.close();
        });

        // Initial `"apps"` attachment initializes BOTH WorkHostState and Runtime windows to AppWindows!
        let ticket = AttachmentTicket {
            resume_binding: None,
            attachment_token: "b5_sync_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "apps".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port,
        };
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .presentation,
            PresentationMode::AppWindows
        );
        assert_eq!(
            coord.runtime.as_ref().unwrap().windows().presentation(),
            PresentationMode::AppWindows
        );
        assert_eq!(coord.runtime.as_ref().unwrap().ticket().scope, "apps");

        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };

        // 1. Audience drift when current live audience became EMPTY after dialog captured [42]:
        //    MUST refuse instead of skipping comparison!
        coord.dispatch_intent(
            id,
            WorkIntent::ConfirmDesktopSwitch {
                target: PresentationMode::Desktop,
                expected_generation: 7,
                expected_revision: 3,
                viewer_visit_ids: vec![42],
                reauthorize_viewers: false,
            },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert!(
            coord.pending_presentation_switch.is_none(),
            "B5: empty current viewer list must refuse confirmation capturing [42] as audience drift"
        );

        // 2. Audience drift when live viewer has unresolved visit_id == 0: MUST refuse!
        if let Some(work) = hosts.get_mut(id).and_then(|h| h.native.work.as_mut()) {
            work.viewers = vec![WorkMember {
                visit_id: 0,
                device: "UnresolvedViewer".into(),
                role: WorkRole::Viewer,
                is_self: false,
                since_label: "Connected".into(),
            }];
            work.sharing_active = true;
        }
        coord.dispatch_intent(
            id,
            WorkIntent::ConfirmDesktopSwitch {
                target: PresentationMode::Desktop,
                expected_generation: 7,
                expected_revision: 3,
                viewer_visit_ids: vec![42],
                reauthorize_viewers: false,
            },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert!(
            coord.pending_presentation_switch.is_none(),
            "B5: unresolved visit_id == 0 must refuse confirmation as audience drift"
        );

        // 3. Seed detailed viewers (`extras.viewers` + `work.viewers = [42]`) and initiate switch #1.
        coord.handle_event(
            id,
            WorkstationEvent::Viewers(Ok(Viewers {
                invitees: None,
                request_id: 99,
                revision: 3,
                generation: 7,
                viewers: vec![ViewerEntry {
                    visit: 42,
                    device: "Retroid".into(),
                    role: WireRole::Viewer,
                    since_unix_ms: 1_700_000_000_000,
                }],
            })),
            &mut launcher,
            &mut hosts,
        );
        coord.dispatch_intent(
            id,
            WorkIntent::ConfirmDesktopSwitch {
                target: PresentationMode::Desktop,
                expected_generation: 7,
                expected_revision: 3,
                viewer_visit_ids: vec![42],
                reauthorize_viewers: false,
            },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        let first_switch = coord
            .pending_presentation_switch
            .clone()
            .expect("first presentation switch pending");

        // 4. B5: Overlapping second switch while first is in flight MUST be refused without
        //    overwriting `pending_presentation_switch`!
        coord.dispatch_intent(
            id,
            WorkIntent::SwitchPresentation(PresentationMode::AppWindows),
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert_eq!(
            coord
                .pending_presentation_switch
                .as_ref()
                .map(|p| p.request_id),
            Some(first_switch.request_id),
            "B5: overlapping presentation switch must not overwrite in-flight PendingPresentationSwitch"
        );

        // 5. Commit switch #1 with authoritative `ticket.scope == "desktop"` -> verify BOTH
        //    runtime cached ticket AND viewer list (`work.viewers` & `extras.viewers`) sync!
        let mut desktop_ticket = coord.hosts.get(&id).unwrap().ticket.clone().unwrap();
        desktop_ticket.scope = "desktop".into();
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: first_switch.request_id,
                action: first_switch.action.clone(),
                result: Ok(SessionReply::Ticket {
                    request_id: first_switch.request_id,
                    ticket: desktop_ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert_eq!(
            coord.runtime.as_ref().unwrap().ticket().scope,
            "desktop",
            "B5: runtime cached ticket scope must update on confirmed SwitchPresentation"
        );
        assert_eq!(
            coord.runtime.as_ref().unwrap().endpoint().scope_label,
            "desktop"
        );
        assert!(
            coord.hosts.get(&id).unwrap().extras.viewers.is_none(),
            "B5: cached detailed viewers must clear immediately when disconnect_viewers succeeds"
        );
        let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
        assert!(work.viewers.is_empty());
        assert!(!work.sharing_active);

        // Subsequent Status update with empty viewers must keep viewers empty AND preserve Desktop!
        let mut next_status = status;
        next_status.revision = 4;
        next_status.viewers.clear();
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(next_status)),
            &mut launcher,
            &mut hosts,
        );
        let work_after = hosts.get(id).unwrap().native.work.as_ref().unwrap();
        assert!(work_after.viewers.is_empty());
        assert_eq!(work_after.presentation, PresentationMode::Desktop);

        let _ = done_tx.send(());
        coord.shutdown();
        server_thread.join().unwrap();
    }

    #[test]
    fn b1_display_geometry_change_renegotiates_video_and_rejected_video_preserves_desired_state() {
        use nightjar_core::http::native_api::workstation::WorkDisplay;
        use nightjar_core::work_connection::{
            ALPN, Error as WireError, loopback::LoopbackWorkServer,
        };
        use nightjar_core::work_video::{Error as VideoError, Track};
        use std::sync::atomic::AtomicUsize;
        use std::time::Duration;

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );

        let server = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let video_attempts = Arc::new(AtomicUsize::new(0));
        let attempts_srv = Arc::clone(&video_attempts);

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport("b1_geom_tok", 7, Duration::from_secs(5))
                .expect("accept");

            // Handle 4 video RWBN requests:
            // Attempt 1 (initial): Ok (1920x1080)
            // Attempt 2..4 (after Displays geometry change): refused -> client auto-retries
            //   MAX_VIDEO_NEGOTIATION_RETRIES (2) times (3 attempts total!), preserves desired_video,
            //   and surfaces explicit terminal error notice!
            while attempts_srv.load(Ordering::SeqCst) < 4 {
                let raw = transport.receive().expect("rwbn");
                if raw.starts_with(b"RWST") {
                    continue;
                }
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(5 | 6)) {
                    let n = attempts_srv.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = transport.respond(|srv, req_raw, send| -> Result<(), WireError> {
                        let verified = srv.receive("b1_geom_tok", 7, req_raw)?;
                        match n {
                            1 => {
                                let track = Track {
                                    window: 1,
                                    incarnation: 1,
                                    base: 1,
                                    x: 0,
                                    y: 0,
                                    width: 1920,
                                    height: 1080,
                                    scale_pct: 100,
                                    video_width: 1920,
                                    video_height: 1080,
                                    format: 0x0001,
                                    colorspace: 1,
                                    hdr: false,
                                    packing: 0,
                                    full_range: false,
                                };
                                let (_v, reply) =
                                    verified.video([0xA1; 16], &[track], &[], None)?;
                                if !send(&reply) {
                                    return Err(WireError::Unavailable);
                                }
                                Ok(())
                            }
                            _ => Err(WireError::Denied),
                        }
                    });
                } else if raw.starts_with(b"RWBN") {
                    let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                        let _ = srv.receive("b1_geom_tok", 7, req_raw)?;
                        Err(WireError::Denied)
                    });
                }
            }
            // Keep transport alive briefly so client reads terminal error cleanly before close.
            std::thread::sleep(Duration::from_millis(200));
            transport.close();
        });

        let ticket = AttachmentTicket {
            resume_binding: None,
            attachment_token: "b1_geom_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "desktop".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port,
        };
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );

        // Wait for initial video tracks (attempt #1) to become live.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && !coord
                .runtime
                .as_ref()
                .is_some_and(WorkSessionRuntime::has_host_video_tracks)
        {
            let _ = coord.poll_runtime();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(coord.runtime.as_ref().unwrap().has_host_video_tracks());

        // Deliver a Displays update changing dimensions, scale_pct, and orientation while video tracks exist!
        coord.handle_event(
            id,
            WorkstationEvent::Displays(Ok(Displays {
                request_id: 100,
                generation: 7,
                revision: 4,
                displays: vec![WorkDisplay {
                    id: 1,
                    x: 0,
                    y: 0,
                    width: 2560,
                    height: 1440,
                    scale_pct: 150,
                    orientation: WorkOrientation::Portrait,
                    primary: true,
                }],
            })),
            &mut launcher,
            &mut hosts,
        );

        // Pump until attempt #2 (Conflict -> auto-retry) and attempt #3 (Denied -> terminal) finish!
        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && coord
                .runtime
                .as_ref()
                .and_then(WorkSessionRuntime::video_negotiation_error)
                .is_none()
        {
            let _ = coord.poll_runtime();
            let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);

        assert_eq!(
            video_attempts.load(Ordering::SeqCst),
            4,
            "B1: display geometry change must renegotiate video AND auto-retry refused negotiations before surfacing terminal error"
        );
        let rt = coord.runtime.as_ref().unwrap();
        assert!(
            rt.desired_video(),
            "B1: rejected video negotiation must preserve desired_video instead of silently dropping it"
        );
        assert_eq!(rt.video_negotiation_error(), Some(VideoError::Denied));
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
            Some("Workstation video negotiation was rejected by the host.")
        );

        coord.shutdown();
        server_thread.join().unwrap();
    }

    #[test]
    fn h3_synthetic_pen_mouse_ignored_by_toolbar_gui_and_native_pen_routed_as_pointer() {
        let mut gui = crate::gui::Gui::new();
        gui.set_ignore_synthetic_pen_mouse(true);
        let scale = crate::gui::Scale {
            pixels_per_point: 1.0,
            density: 1.0,
            size: egui::vec2(1280.0, 720.0),
        };

        // 1. Synthetic pen-mouse (`SDL_PEN_MOUSEID`) motion, button, and wheel are ignored!
        // SAFETY: `SDL_Event` is a plain C union; zero-initializing and setting union fields is sound.
        let mut pen_motion: SDL_Event = unsafe { std::mem::zeroed() };
        pen_motion.motion.r#type = SDL_EVENT_MOUSE_MOTION;
        pen_motion.motion.which = SDL_PEN_MOUSEID;
        pen_motion.motion.x = 120.0;
        pen_motion.motion.y = 8.0;
        assert!(!gui.handle(&pen_motion, scale));

        // SAFETY: `SDL_Event` is a plain C union; zero-initializing and setting `button` is sound.
        let mut pen_btn: SDL_Event = unsafe { std::mem::zeroed() };
        pen_btn.button.r#type = SDL_EVENT_MOUSE_BUTTON_DOWN;
        pen_btn.button.which = SDL_PEN_MOUSEID;
        pen_btn.button.button = SDL_BUTTON_LEFT as u8;
        pen_btn.button.down = true;
        pen_btn.button.x = 120.0;
        pen_btn.button.y = 8.0;
        assert!(!gui.handle(&pen_btn, scale));

        // SAFETY: `SDL_Event` is a plain C union; zero-initializing and setting `wheel` is sound.
        let mut pen_wheel: SDL_Event = unsafe { std::mem::zeroed() };
        pen_wheel.wheel.r#type = SDL_EVENT_MOUSE_WHEEL;
        pen_wheel.wheel.which = SDL_PEN_MOUSEID;
        pen_wheel.wheel.y = 1.0;
        assert!(!gui.handle(&pen_wheel, scale));
        assert!(
            gui.take_events().is_empty(),
            "H3: toolbar GUI must ignore SDL_PEN_MOUSEID synthetic mouse events completely"
        );

        // 2. Native pen events explicitly routed when modal/toolbar captures them produce clean egui pointer events.
        // SAFETY: `SDL_Event` is a plain C union; zero-initializing and setting `ptouch` is sound.
        let mut pen_down: SDL_Event = unsafe { std::mem::zeroed() };
        pen_down.ptouch.r#type = SDL_EVENT_PEN_DOWN;
        pen_down.ptouch.x = 200.0;
        pen_down.ptouch.y = 150.0;
        pen_down.ptouch.down = true;
        assert!(gui.handle_pen_as_pointer(&pen_down, scale));
        let queued = gui.take_events();
        assert_eq!(queued.len(), 2);

        // 3. B2: `clear_pending_input` drains any queued GUI events immediately.
        assert!(gui.handle_pen_as_pointer(&pen_down, scale));
        gui.clear_pending_input();
        assert!(gui.take_events().is_empty());
    }

    #[test]
    fn h4_h8_pending_cancel_bound_cancel_auto_reset_queue_advance_and_offer_rejection_retry() {
        use nightjar_core::work_clipboard::{Access as ClipboardAccess, FileEntry, Item};
        use nightjar_core::work_connection::{
            ALPN, Error as WireError, loopback::LoopbackWorkServer,
        };
        use std::time::Duration;

        fn offer_files(
            transport: &mut nightjar_core::work_connection::ServerTransport,
            token: &str,
            generation: u64,
            count: u8,
            after_bind: impl FnOnce(),
        ) {
            let granted = ClipboardAccess {
                read: true,
                write: false,
                files_read: true,
                files_write: false,
            };
            let mut channel = transport
                .respond(|srv, raw, send| -> Result<_, WireError> {
                    let verified = srv.receive(token, generation, raw)?;
                    let (channel, reply) = verified.clipboard([0xC0 + count; 16], granted)?;
                    if !send(&reply) {
                        return Err(WireError::Unavailable);
                    }
                    Ok(channel)
                })
                .expect("bind the authenticated clipboard");
            after_bind();
            let entries = (1..=count)
                .map(|idx| FileEntry {
                    share: 1,
                    source: 100 + u64::from(idx),
                    version: 1,
                    size: 64,
                    sha256: [idx; 32],
                    name: format!("offer-{idx}.bin"),
                })
                .collect();
            let record = channel
                .seal(&Item::Files(entries))
                .expect("seal file offers");
            let route = transport
                .route(Service::Clipboard)
                .cloned()
                .expect("clipboard route");
            if route.interleaved() {
                let ticket = transport.queue_clipboard(&route, record).unwrap();
                while !transport.flush_clipboard(&route, &ticket).unwrap() {}
            } else {
                transport.send(&record).unwrap();
            }
        }

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        let mut status = work_status(WorkPhase::Active, true);
        status.caller.clipboard_read = true;
        status.caller.files_read = true;
        status.caller.files_write = true;
        status.capabilities.files_download = true;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status)),
            &mut launcher,
            &mut hosts,
        );
        hosts
            .get_mut(id)
            .unwrap()
            .native
            .work
            .as_mut()
            .unwrap()
            .device_settings
            .clipboard_read_enabled = true;

        // Server #1: handles 3 RWBN kind 7 clipboard file negotiations:
        //  #1 (offer 101): Reject (Denied) -> tests H8 offer becomes Failed (Retry & Decline actionable)
        //  #2 (offer 102, cancelled while RWBN in flight): Reject (Denied) -> tests H4 pending cancel
        //     keeps slot reserved until reply, then advances queue immediately without reset!
        //  #3 (offer 103): Accept (Ok) -> client cancels bound transfer while offer 104 is queued ->
        //     triggers automatic Disconnect -> Resume onto Server #2!
        let srv1 = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port1 = srv1.port();
        let srv2 = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port2 = srv2.port();

        let (hold_tx, hold_rx) = std::sync::mpsc::channel::<()>();
        let (srv2_clip_bound_tx, srv2_clip_bound_rx) = std::sync::mpsc::channel::<()>();
        let (srv2_send_offer_tx, srv2_send_offer_rx) = std::sync::mpsc::channel::<()>();
        let (srv2_accepted_tx, srv2_accepted_rx) = std::sync::mpsc::channel::<bool>();
        let srv2_premature_kind7 = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let srv2_premature_srv = Arc::clone(&srv2_premature_kind7);
        let (srv2_done_tx, srv2_done_rx) = std::sync::mpsc::channel::<()>();

        let th1 = std::thread::spawn(move || {
            let mut transport = srv1
                .accept_transport("h4_tok_1", 7, Duration::from_secs(5))
                .expect("accept srv1");
            let mut file_reqs = 0usize;
            let mut _bound_link = None;
            while file_reqs < 3 {
                let raw = transport.receive().expect("srv1 req");
                if raw.starts_with(b"RWST") {
                    continue;
                }
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(3 | 9)) {
                    offer_files(&mut transport, "h4_tok_1", 7, 3, || {});
                    continue;
                }
                if raw.starts_with(b"RWBN") && raw.get(5) == Some(&7) {
                    file_reqs += 1;
                    if file_reqs == 2 {
                        // Hold reply #2 until client cancels transfer #2 while RWBN is in flight!
                        let _ = hold_rx.recv();
                    }
                    let _ = transport.respond(|srv, req_raw, send| -> Result<(), WireError> {
                        let verified = srv.receive("h4_tok_1", 7, req_raw)?;
                        if file_reqs == 3 {
                            let expected_file = nightjar_core::work_files::File {
                                direction: nightjar_core::work_files::Direction::Download,
                                share: 1,
                                source: 103,
                                version: 1,
                                destination: 103,
                                size: 64,
                                sha256: [3u8; 32],
                            };
                            let (_req, ch, reply) =
                                verified.file([0xB3; 16], expected_file, false)?;
                            _bound_link = Some(ch);
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                            Ok(())
                        } else {
                            Err(WireError::Denied)
                        }
                    });
                } else if raw.starts_with(b"RWBN") {
                    let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                        let _ = srv.receive("h4_tok_1", 7, req_raw)?;
                        Err(WireError::Denied)
                    });
                }
            }
            // Wait for client disconnect during auto transport reset.
            let _ = transport.receive();
            transport.close();
        });

        // Server #2 mirrors actual production host semantics (`listener.rs:595`):
        //  1. Binds `Service::Clipboard` cleanly over TLS.
        //  2. Rejects any premature `RWBN` kind 7 arriving BEFORE a fresh matching clipboard
        //     offer has been transmitted on the new clipboard route!
        //  3. Transmits a fresh matching `Item::Files` offer (`offer-1.bin`) over the live
        //     TLS clipboard route, then VALIDATES and ACCEPTS the client's `RWBN` kind 7!
        let th2 = std::thread::spawn(move || {
            let mut transport = srv2
                .accept_transport("h4_tok_2", 8, Duration::from_secs(5))
                .expect("accept srv2");
            let mut fresh_offer_sent = false;
            let mut accepted_kind7 = false;
            let mut _bound_link2 = None;
            while let Ok(raw) = transport.receive() {
                if raw.starts_with(b"RWST") {
                    continue;
                }
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(3 | 9)) {
                    offer_files(&mut transport, "h4_tok_2", 8, 1, || {
                        srv2_clip_bound_tx.send(()).unwrap();
                        srv2_send_offer_rx
                            .recv_timeout(Duration::from_secs(5))
                            .unwrap();
                    });
                    fresh_offer_sent = true;
                } else if raw.starts_with(b"RWBN") && raw.get(5) == Some(&7) {
                    if !fresh_offer_sent {
                        srv2_premature_srv.store(true, Ordering::SeqCst);
                        let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                            let _ = srv.receive("h4_tok_2", 8, req_raw)?;
                            Err(WireError::Denied)
                        });
                        break;
                    }
                    let expected_file = nightjar_core::work_files::File {
                        direction: nightjar_core::work_files::Direction::Download,
                        share: 1,
                        source: 101,
                        version: 1,
                        destination: 101,
                        size: 64,
                        sha256: [1u8; 32],
                    };
                    if let Ok(ch) =
                        transport.respond(|srv, req_raw, send| -> Result<_, WireError> {
                            let verified = srv.receive("h4_tok_2", 8, req_raw)?;
                            let (_req, ch, reply) =
                                verified.file([0xB9; 16], expected_file, false)?;
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                            Ok(ch)
                        })
                    {
                        _bound_link2 = Some(ch);
                        accepted_kind7 = true;
                        break;
                    }
                } else if raw.starts_with(b"RWBN") {
                    let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                        let _ = srv.receive("h4_tok_2", 8, req_raw)?;
                        Err(WireError::Denied)
                    });
                }
            }
            let _ = srv2_accepted_tx.send(accepted_kind7);
            let _ = srv2_done_rx.recv_timeout(Duration::from_secs(3));
            transport.close();
        });

        let ticket1 = AttachmentTicket {
            resume_binding: Some("fee1471200c4413891d90e8c64980b17".into()),
            attachment_token: "h4_tok_1".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "desktop".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port1,
        };
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket: ticket1,
                }),
            },
            &mut launcher,
            &mut hosts,
        );

        let present_test_frame = |rt: &mut WorkSessionRuntime<SdlWindowBackend>| {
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
        };

        // Drain initial non-file RWBN rejections (video retries, clipboard, etc.) until transport is idle.
        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };
        let idle_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < idle_deadline {
            let _ = coord.poll_runtime();
            let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
            let settled = coord.runtime.as_mut().is_some_and(|rt| {
                !rt.has_in_flight_rwbn() && rt.video_negotiation_error().is_some()
            });
            if settled {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        present_test_frame(coord.runtime.as_mut().unwrap());
        let post_frame_idle = Instant::now() + Duration::from_secs(3);
        while Instant::now() < post_frame_idle {
            let _ = coord.poll_runtime();
            let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
            if coord
                .runtime
                .as_mut()
                .is_some_and(|rt| !rt.has_in_flight_rwbn())
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        // A local grant alone is insufficient. Wait for all three authenticated offers.
        let deadline = Instant::now() + Duration::from_secs(3);
        let offer_ids: Vec<u64> = loop {
            let _ = coord.poll_runtime();
            let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
            let rt = coord.runtime.as_ref().unwrap();
            let offers = rt.media_clipboard().pending_file_offers();
            if !offers.is_empty() {
                assert!(rt.clipboard_file_download_ready());
                break offers.into_iter().map(|o| o.offer_id).collect();
            }
            assert!(
                Instant::now() < deadline,
                "initial clipboard offers did not arrive"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(offer_ids.len(), 3);
        let (o1, o2, o3) = (offer_ids[0], offer_ids[1], offer_ids[2]);
        let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);

        // Part A (H8): Accept offer #1 -> IMMEDIATELY enters `Negotiating` (NOT `Accepted`!),
        // then server #1 rejects -> enters `Failed(...)` so Retry & Decline stay actionable!
        coord.dispatch_intent(
            id,
            WorkIntent::AcceptFileOffer { offer_id: o1 },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        let _ = coord.sync_runtime_ui_snapshots(&mut launcher, &mut hosts);
        let o1_snap = hosts
            .get(id)
            .unwrap()
            .native
            .work
            .as_ref()
            .unwrap()
            .file_offers
            .iter()
            .find(|o| o.offer_id == o1)
            .unwrap()
            .clone();
        assert_eq!(o1_snap.state, WorkFileOfferState::Negotiating);
        assert!(!o1_snap.accepted);

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _ = coord.poll_runtime();
            let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
            let st = hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .file_offers
                .iter()
                .find(|o| o.offer_id == o1)
                .unwrap()
                .state
                .clone();
            if matches!(st, WorkFileOfferState::Failed(_)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let o1_after = hosts
            .get(id)
            .unwrap()
            .native
            .work
            .as_ref()
            .unwrap()
            .file_offers
            .iter()
            .find(|o| o.offer_id == o1)
            .unwrap()
            .clone();
        assert!(
            matches!(o1_after.state, WorkFileOfferState::Failed(_)),
            "H8: rejected offer must revert to actionable Failed state, got {:?}",
            o1_after.state
        );
        assert!(!o1_after.accepted);

        // Part B (H4 pending cancel): Accept offer #2 AND queue offer #3 behind it!
        // Cancel transfer #2 WHILE its RWBN negotiation is still held on server #1 -> slot MUST
        // stay reserved (offer #3 does NOT overlap!), and once server #1 sends Denied, offer #3
        // immediately starts and binds!
        coord.dispatch_intent(
            id,
            WorkIntent::AcceptFileOffer { offer_id: o2 },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        coord.dispatch_intent(
            id,
            WorkIntent::AcceptFileOffer { offer_id: o3 },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        let t2_id = coord
            .runtime
            .as_ref()
            .unwrap()
            .file_transfer_snapshots()
            .iter()
            .find(|t| t.name == "offer-2.bin")
            .unwrap()
            .transfer_id;
        coord.dispatch_intent(
            id,
            WorkIntent::CancelTransfer { transfer_id: t2_id },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        // Slot stays reserved while RWBN #2 is in flight; offer #3 stays queued!
        assert!(coord.runtime.as_ref().unwrap().has_active_file_transfer());
        assert_eq!(coord.pending_file_queue.len(), 1);

        // Release server #1 reply #2 (Denied) -> slot clears cleanly without reset, and offer #3 binds!
        let _ = hold_tx.send(());
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _ = coord.poll_runtime();
            let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
            let o3_accepted = hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .file_offers
                .iter()
                .find(|o| o.offer_id == o3)
                .is_some_and(|o| o.state == WorkFileOfferState::Accepted);
            if o3_accepted {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .file_offers
                .iter()
                .find(|o| o.offer_id == o3)
                .unwrap()
                .state,
            WorkFileOfferState::Accepted,
            "H8 + H4: offer #3 must advance cleanly after pending cancel #2 and reach Accepted on host confirm"
        );

        // Part C (H4 bound cancel + automatic transport reset): Queue retry of offer #1 behind
        // bound transfer #3, then cancel bound transfer #3 -> coordinator initiates Disconnect ->
        // Resume transport reset cleanly and advances queued retry onto Server #2!
        coord.dispatch_intent(
            id,
            WorkIntent::AcceptFileOffer { offer_id: o1 },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        // H4: Also verify DeclineFileOffer purges an already-queued offer from BOTH
        // `pending_file_queue` AND `work.file_offers`!
        coord.dispatch_intent(
            id,
            WorkIntent::AcceptFileOffer { offer_id: o2 },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert!(
            coord.pending_file_queue.iter().any(|op| matches!(
                op,
                QueuedFileTransferOp::ClipboardDownload { offer_id, .. } if *offer_id == o2
            )),
            "o2 should be queued behind active transfer #3 before decline"
        );
        coord.dispatch_intent(
            id,
            WorkIntent::DeclineFileOffer { offer_id: o2 },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert!(
            !coord.pending_file_queue.iter().any(|op| matches!(
                op,
                QueuedFileTransferOp::ClipboardDownload { offer_id, .. } if *offer_id == o2
            )),
            "H4: DeclineFileOffer must purge the declined offer from pending_file_queue"
        );
        assert!(
            !hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .file_offers
                .iter()
                .any(|o| o.offer_id == o2),
            "H4: DeclineFileOffer must purge the declined offer from work.file_offers"
        );

        let t3_id = coord
            .runtime
            .as_ref()
            .unwrap()
            .file_transfer_snapshots()
            .iter()
            .find(|t| t.name == "offer-3.bin")
            .unwrap()
            .transfer_id;
        coord.dispatch_intent(
            id,
            WorkIntent::CancelTransfer { transfer_id: t3_id },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        let disconnect_req_id = match coord
            .pending_file_transport_reset
            .as_ref()
            .map(|r| &r.stage)
        {
            Some(FileTransportResetStage::Disconnecting {
                disconnect_request_id,
            }) => *disconnect_request_id,
            other => panic!("expected automatic Disconnect transport reset, got {other:?}"),
        };

        // Host confirms Disconnect -> coordinator MUST enter RefreshingStatus first (NOT send
        // Resume with the stale pre-disconnect revision, because the production host increments
        // revision on visit pruning)!
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: disconnect_req_id,
                action: SessionAction::Disconnect {},
                result: Ok(SessionReply::Ticket {
                    request_id: disconnect_req_id,
                    ticket: AttachmentTicket {
                        resume_binding: None,
                        attachment_token: "released".into(),
                        generation: 7,
                        role: WireRole::Control,
                        scope: "desktop".into(),
                        work_alpn: WORK_ALPN.into(),
                        work_port: 0,
                    },
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(
            matches!(
                coord
                    .pending_file_transport_reset
                    .as_ref()
                    .map(|r| &r.stage),
                Some(FileTransportResetStage::RefreshingStatus)
            ),
            "H4: Disconnect must refresh authoritative status before sending Resume"
        );

        // Last-device detach advances both the host generation and revision.
        let mut post_disconnect_status = work_status(WorkPhase::Detached, false);
        post_disconnect_status.generation = 8;
        post_disconnect_status.revision = 11;
        post_disconnect_status.caller.clipboard_read = true;
        post_disconnect_status.caller.files_read = true;
        post_disconnect_status.caller.files_write = true;
        post_disconnect_status.capabilities.files_download = true;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(post_disconnect_status)),
            &mut launcher,
            &mut hosts,
        );
        let resume_req_id = match coord
            .pending_file_transport_reset
            .as_ref()
            .map(|r| &r.stage)
        {
            Some(FileTransportResetStage::Resuming { resume_request_id }) => *resume_request_id,
            other => panic!("expected automatic Resume after Status refresh, got {other:?}"),
        };
        let pending_resume = coord
            .hosts
            .get(&id)
            .unwrap()
            .pending_session_requests
            .get(&resume_req_id)
            .expect("pending Resume request");
        assert_eq!(pending_resume.expected_generation, 8);
        assert_eq!(
            pending_resume.expected_revision, 11,
            "H4: Resume must send the refreshed post-disconnect host revision (11), not stale pre-disconnect revision"
        );

        // Host answers Resume with fresh ticket pointing to Server #2 -> rebinds queued offer #1
        // WITHOUT fabricating a local offer snapshot on the fresh clipboard adapter!
        let ticket2 = AttachmentTicket {
            resume_binding: Some("fee1471200c4413891d90e8c64980b17".into()),
            attachment_token: "h4_tok_2".into(),
            generation: 8,
            role: WireRole::Control,
            scope: "desktop".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port2,
        };
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: resume_req_id,
                action: SessionAction::Resume {},
                result: Ok(SessionReply::Ticket {
                    request_id: resume_req_id,
                    ticket: ticket2,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert_eq!(
            coord.pending_file_queue.len(),
            1,
            "H4: queued clipboard download must survive automatic Disconnect -> Status -> Resume"
        );
        assert!(
            coord
                .runtime
                .as_ref()
                .unwrap()
                .media_clipboard()
                .pending_file_offers()
                .is_empty(),
            "H4: coordinator must NEVER fabricate a local pre-disconnect clipboard offer before host re-offers"
        );

        // Establish presentation receipt AND wait for clipboard channel to bind on Server #2.
        // Even with frame presented, coordinator MUST wait for a fresh matching host clipboard
        // offer before sending RWBN kind 7!
        present_test_frame(coord.runtime.as_mut().unwrap());
        let bind_deadline = Instant::now() + Duration::from_secs(3);
        let mut clip_bound = false;
        while Instant::now() < bind_deadline {
            let _ = coord.poll_runtime();
            let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
            if !clip_bound && srv2_clip_bound_rx.try_recv().is_ok() {
                clip_bound = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            clip_bound,
            "H4: clipboard route must bind on reattached Server #2"
        );
        for _ in 0..10 {
            let _ = coord.poll_runtime();
            let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            !srv2_premature_kind7.load(Ordering::SeqCst),
            "H4: coordinator must NEVER send RWBN kind 7 before a fresh matching host clipboard offer arrives"
        );
        assert_eq!(
            coord.pending_file_queue.len(),
            1,
            "H4: queued clipboard consent stays armed waiting for the fresh matching host offer"
        );

        // Now Server #2 sends the fresh matching clipboard offer over TLS -> coordinator MUST
        // automatically match it, send RWBN kind 7, and Server #2 MUST accept it!
        let _ = srv2_send_offer_tx.send(());
        let negotiate_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < negotiate_deadline {
            let _ = coord.poll_runtime();
            let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
            let accepted = coord.runtime.as_ref().is_some_and(|rt| {
                rt.media_clipboard()
                    .pending_file_offers()
                    .iter()
                    .any(|o| o.name == "offer-1.bin" && o.state == FileOfferState::Accepted)
                    && rt.has_active_file_transfer()
            });
            if accepted {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            srv2_accepted_rx
                .recv_timeout(Duration::from_secs(3))
                .unwrap(),
            "H4: Server #2 must validate the active fresh clipboard offer and ACCEPT RWBN kind 7"
        );
        assert!(
            !srv2_premature_kind7.load(Ordering::SeqCst),
            "H4: zero premature RWBN kind 7 requests before fresh offer"
        );
        assert!(
            coord
                .runtime
                .as_ref()
                .unwrap()
                .media_clipboard()
                .pending_file_offers()
                .iter()
                .any(|o| o.name == "offer-1.bin" && o.state == FileOfferState::Accepted),
            "H4: offer-1.bin must reach Accepted after Server #2 confirms RWBN kind 7"
        );
        assert!(
            coord.runtime.as_ref().unwrap().has_active_file_transfer(),
            "H4: reattached active RWFT file transfer must be live on Server #2"
        );
        let _ = srv2_done_tx.send(());

        coord.shutdown();
        th1.join().unwrap();
        th2.join().unwrap();
    }

    #[test]
    fn h7_out_of_order_share_a_pagination_discarded_after_switching_to_share_b_same_policy_revision()
     {
        use nightjar_core::http::native_api::workstation::{FileEntrySummary, FilesReply};
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_desktop_ui::ui::work::WorkSharedFolder;
        use std::time::Duration;

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        let mut status = work_status(WorkPhase::Active, true);
        status.caller.files_read = true;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status)),
            &mut launcher,
            &mut hosts,
        );

        let srv = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = srv.port();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let th = std::thread::spawn(move || {
            let mut tr = srv
                .accept_transport("h7_page_tok", 7, Duration::from_secs(5))
                .unwrap();
            let _ = rx.recv();
            tr.close();
        });
        let ticket = AttachmentTicket {
            resume_binding: None,
            attachment_token: "h7_page_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "desktop".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port,
        };
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        let active_id = coord.active_identity().cloned().unwrap();

        if let Some(work) = hosts.get_mut(id).and_then(|h| h.native.work.as_mut()) {
            work.shared_folders = vec![
                WorkSharedFolder {
                    id: "1".into(),
                    share_id: 1,
                    name: "ShareA".into(),
                    read_only: false,
                    mounted: false,
                },
                WorkSharedFolder {
                    id: "2".into(),
                    share_id: 2,
                    name: "ShareB".into(),
                    read_only: false,
                    mounted: false,
                },
            ];
        }

        // User requests page 2 of Share A (op_a = 10, policy_revision = 5), then immediately
        // switches to Share B (op_b = 11, policy_revision = 5) and loads Share B page 1!
        let op_a = 10u64;
        let op_b = 11u64;
        coord.pending_file_ops.insert(
            op_a,
            ExpectedFileOp::ListDirectory {
                identity: active_id.clone(),
                share_id: 1,
                parent_entry: None,
                cursor: Some("page-2".into()),
                expected_policy_revision: Some(5),
            },
        );
        coord.pending_file_ops.insert(
            op_b,
            ExpectedFileOp::ListDirectory {
                identity: active_id.clone(),
                share_id: 2,
                parent_entry: None,
                cursor: None,
                expected_policy_revision: Some(5),
            },
        );
        coord.active_browse_op_id = Some(op_b);
        coord.active_browse_target = Some((2, None, None));

        // Share B reply arrives first with policy_revision = 5.
        coord
            .files_worker
            .inject_event_for_test(WorkFilesWorkerEvent::DirectoryListed {
                identity: active_id.clone(),
                operation_id: op_b,
                share_id: 2,
                parent_entry: None,
                cursor: None,
                expected_policy_revision: Some(5),
                result: Ok(FilesReply {
                    request_id: 200,
                    generation: 7,
                    revision: 3,
                    policy_revision: 5,
                    shares: Vec::new(),
                    entries: vec![FileEntrySummary {
                        entry_id: 201,
                        name: "share-b-doc.txt".into(),
                        is_dir: false,
                        size: 128,
                        modified_unix_ms: 0,
                        version: 1,
                        sha256: None,
                    }],
                    next_cursor: Some("page-2".into()),
                    entry: None,
                    upload: None,
                }),
            });

        // Delayed Share A page-2 reply arrives OUT OF ORDER with IDENTICAL policy_revision = 5!
        coord
            .files_worker
            .inject_event_for_test(WorkFilesWorkerEvent::DirectoryListed {
                identity: active_id,
                operation_id: op_a,
                share_id: 1,
                parent_entry: None,
                cursor: Some("page-2".into()),
                expected_policy_revision: Some(5),
                result: Ok(FilesReply {
                    request_id: 201,
                    generation: 7,
                    revision: 3,
                    policy_revision: 5,
                    shares: Vec::new(),
                    entries: vec![FileEntrySummary {
                        entry_id: 102,
                        name: "stale-share-a-file.txt".into(),
                        is_dir: false,
                        size: 256,
                        modified_unix_ms: 0,
                        version: 1,
                        sha256: None,
                    }],
                    next_cursor: None,
                    entry: None,
                    upload: None,
                }),
            });

        let _ = coord.drain_files_worker_events(&mut launcher, &mut hosts);
        let browser = &hosts
            .get(id)
            .unwrap()
            .native
            .work
            .as_ref()
            .unwrap()
            .file_browser;
        assert_eq!(browser.active_share_id, Some(2));
        let names: Vec<&str> = browser.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["share-b-doc.txt"],
            "H7: delayed Share A pagination reply must NEVER append onto Share B even when policy_revision matches"
        );

        let _ = tx.send(());
        coord.shutdown();
        th.join().unwrap();
    }

    #[test]
    fn m3_publish_queue_saturation_cleans_up_staging_file_and_budget_zero_orphans() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_desktop_ui::ui::work::TransferStatus;
        use std::io::Write;
        use std::time::Duration;

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        coord.files_worker = WorkFilesWorker::disconnected_for_test();
        let mut launcher = test_launcher();
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );

        let srv = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = srv.port();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let th = std::thread::spawn(move || {
            let mut tr = srv
                .accept_transport("m3_sat_tok", 7, Duration::from_secs(5))
                .unwrap();
            let _ = rx.recv();
            tr.close();
        });
        let ticket = AttachmentTicket {
            resume_binding: None,
            attachment_token: "m3_sat_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "desktop".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port,
        };
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );

        // Create a real verified staging file & reservation, then stage it on the runtime.
        let payload = b"orphan-check-verified-payload";
        let mut hasher = files::StreamingSha256::new();
        hasher.update(payload);
        let digest = hasher.finalize();
        let (staging_path, mut handle, reservation) =
            files::create_private_staging_file(777, payload.len() as u64).unwrap();
        handle.write_all(payload).unwrap();
        handle.sync_all().unwrap();
        assert!(staging_path.exists());

        coord
            .runtime
            .as_mut()
            .unwrap()
            .stage_pending_download_publish_for_test(runtime::PendingDownloadPublish {
                transfer_id: 777,
                handle,
                staging_path: staging_path.clone(),
                staging_reservation: Some(reservation),
                expected_sha256: digest,
                expected_size: payload.len() as u64,
                display_name: "report.bin".into(),
                dest_dir: None,
                force_cross_fs: false,
                on_chunk: None,
            });

        // Dispatch into saturated/disconnected publish queue -> MUST clean up staging file immediately!
        assert!(coord.dispatch_pending_download_publishes());
        assert!(
            !staging_path.exists(),
            "M3: failed publish queue send must immediately unlink staging file with zero orphans"
        );
        let snap = coord
            .runtime
            .as_ref()
            .unwrap()
            .file_transfer_snapshots()
            .into_iter()
            .find(|t| t.transfer_id == 777)
            .expect("transfer snapshot exists");
        assert_eq!(snap.status, TransferStatus::FailedIntegrity);

        let _ = tx.send(());
        coord.shutdown();
        th.join().unwrap();
    }

    #[test]
    fn b1_displays_single_renegotiation_preserves_retries_and_no_app_only_perpetual_diff() {
        use nightjar_core::http::native_api::workstation::WorkDisplay;
        use nightjar_core::work_connection::{
            ALPN, Error as WireError, loopback::LoopbackWorkServer,
        };
        use nightjar_core::work_video::Track;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        fn track(window: u64, incarnation: u64, width: u32, height: u32) -> Track {
            Track {
                window,
                incarnation,
                base: 1,
                x: 0,
                y: 0,
                width,
                height,
                scale_pct: 100,
                video_width: width,
                video_height: height,
                format: 0x0100,
                colorspace: 1,
                hdr: false,
                packing: 0,
                full_range: false,
            }
        }

        // Part A: Desktop mode -> single renegotiation per Displays geometry change,
        // zero duplicate renegotiation from `reconcile_work_surfaces`, and retry counter
        // preserved across redundant unchanged Displays refreshes!
        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );

        let srv = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = srv.port();
        let video_binds = Arc::new(AtomicUsize::new(0));
        let video_binds_srv = Arc::clone(&video_binds);
        let (release_retry_tx, release_retry_rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();

        let th = std::thread::spawn(move || {
            let mut tr = srv
                .accept_transport("b1_desk_tok", 7, Duration::from_secs(5))
                .expect("accept");
            while let Ok(raw) = tr.receive() {
                if raw.starts_with(b"RWST") {
                    continue;
                }
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(5 | 6)) {
                    let n = video_binds_srv.fetch_add(1, Ordering::SeqCst) + 1;
                    match n {
                        1 => {
                            tr.respond(|s, req, send| -> Result<(), WireError> {
                                let v = s.receive("b1_desk_tok", 7, req)?;
                                let (_vid, reply) =
                                    v.video([0xC1; 16], &[track(1, 1, 1920, 1080)], &[], None)?;
                                if !send(&reply) {
                                    return Err(WireError::Unavailable);
                                }
                                Ok(())
                            })
                            .expect("accept initial desktop video");
                        }
                        2 => {
                            tr.respond(|s, req, send| -> Result<(), WireError> {
                                let v = s.receive("b1_desk_tok", 7, req)?;
                                let (_vid, reply) =
                                    v.video([0xC2; 16], &[track(1, 2, 2560, 1440)], &[], None)?;
                                if !send(&reply) {
                                    return Err(WireError::Unavailable);
                                }
                                Ok(())
                            })
                            .expect("accept first display renegotiation");
                        }
                        3 => {
                            // Refuse once so client bumps `video_retry_attempts` to 1!
                            let _ = tr.respond(|s, req, _send| -> Result<(), WireError> {
                                let _ = s.receive("b1_desk_tok", 7, req)?;
                                Err(WireError::Denied)
                            });
                        }
                        _ => {
                            // Hold retry #1 until client has processed redundant unchanged Displays!
                            let _ = release_retry_rx.recv();
                            let _ = tr.respond(|s, req, send| -> Result<(), WireError> {
                                let v = s.receive("b1_desk_tok", 7, req)?;
                                let (_vid, reply) =
                                    v.video([0xC3; 16], &[track(1, 3, 3840, 2160)], &[], None)?;
                                if !send(&reply) {
                                    return Err(WireError::Unavailable);
                                }
                                Ok(())
                            });
                            break;
                        }
                    }
                } else if raw.starts_with(b"RWBN") {
                    let _ = tr.respond(|s, req, _send| -> Result<(), WireError> {
                        let _ = s.receive("b1_desk_tok", 7, req)?;
                        Err(WireError::Denied)
                    });
                }
            }
            let _ = done_rx.recv();
            tr.close();
        });

        let ticket = AttachmentTicket {
            resume_binding: None,
            attachment_token: "b1_desk_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "desktop".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port,
        };
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _ = coord.poll_runtime();
            if coord
                .runtime
                .as_ref()
                .is_some_and(|rt| rt.has_host_video_tracks() && !rt.pending_video_negotiation())
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(coord.runtime.as_ref().unwrap().video_request_gen(), 1);
        assert!(!coord.runtime.as_ref().unwrap().desired_video());

        let make_displays = |rev: u64, width: u32, height: u32| Displays {
            revision: rev,
            generation: 7,
            request_id: rev,
            displays: vec![WorkDisplay {
                id: 1,
                x: 0,
                y: 0,
                width,
                height,
                scale_pct: 100,
                orientation: WorkOrientation::Landscape,
                primary: true,
            }],
        };

        // Unchanged initial & repeat Displays -> ZERO renegotiation!
        coord.handle_event(
            id,
            WorkstationEvent::Displays(Ok(make_displays(1, 1920, 1080))),
            &mut launcher,
            &mut hosts,
        );
        coord.handle_event(
            id,
            WorkstationEvent::Displays(Ok(make_displays(2, 1920, 1080))),
            &mut launcher,
            &mut hosts,
        );
        assert_eq!(
            coord.runtime.as_ref().unwrap().video_request_gen(),
            1,
            "B1: unchanged Displays refresh must NOT request video renegotiation"
        );
        assert!(!coord.runtime.as_ref().unwrap().desired_video());

        // Single Displays geometry change -> EXACTLY ONE renegotiation (NOT two!), and settles cleanly!
        coord.handle_event(
            id,
            WorkstationEvent::Displays(Ok(make_displays(3, 2560, 1440))),
            &mut launcher,
            &mut hosts,
        );
        assert_eq!(
            coord.runtime.as_ref().unwrap().video_request_gen(),
            2,
            "B1: single Displays change must request video renegotiation exactly once (not duplicated by reconcile_work_surfaces)"
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _ = coord.poll_runtime();
            if coord
                .runtime
                .as_ref()
                .is_some_and(|rt| !rt.desired_video() && !rt.pending_video_negotiation())
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(video_binds.load(Ordering::SeqCst), 2);
        assert!(!coord.runtime.as_ref().unwrap().desired_video());
        assert_eq!(coord.runtime.as_ref().unwrap().video_retry_attempts(), 0);

        // Second Displays geometry change refused once -> retry counter bumps to 1!
        coord.handle_event(
            id,
            WorkstationEvent::Displays(Ok(make_displays(4, 3840, 2160))),
            &mut launcher,
            &mut hosts,
        );
        assert_eq!(coord.runtime.as_ref().unwrap().video_request_gen(), 3);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _ = coord.poll_runtime();
            if coord
                .runtime
                .as_ref()
                .is_some_and(|rt| rt.video_retry_attempts() >= 1)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(coord.runtime.as_ref().unwrap().video_retry_attempts(), 1);

        // Redundant unchanged Displays refresh while retrying -> MUST preserve retry counter & gen!
        coord.handle_event(
            id,
            WorkstationEvent::Displays(Ok(make_displays(5, 3840, 2160))),
            &mut launcher,
            &mut hosts,
        );
        assert_eq!(
            coord.runtime.as_ref().unwrap().video_request_gen(),
            3,
            "B1: redundant unchanged Displays refresh must NOT bump video_request_gen"
        );
        assert_eq!(
            coord.runtime.as_ref().unwrap().video_retry_attempts(),
            1,
            "B1: redundant unchanged Displays refresh must NEVER reset video_retry_attempts"
        );

        let _ = release_retry_tx.send(());
        let _ = done_tx.send(());
        coord.shutdown();
        th.join().unwrap();

        // Part B: App-only tracks (`scope: "apps"`) -> non-empty monitor list causes ZERO
        // perpetual diff and ZERO spurious video renegotiations!
        let (mut hosts_b, id_b, id_cert_b) = setup_host(true);
        let mut coord_b = WorkCoordinator::new();
        let mut launcher_b = test_launcher();
        coord_b.handle_event(
            id_b,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher_b,
            &mut hosts_b,
        );
        let srv_b = LoopbackWorkServer::bind(
            &id_cert_b,
            id_cert_b.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port_b = srv_b.port();
        let app_video_binds = Arc::new(AtomicUsize::new(0));
        let app_video_binds_srv = Arc::clone(&app_video_binds);
        let (done_b_tx, done_b_rx) = std::sync::mpsc::channel::<()>();
        let th_b = std::thread::spawn(move || {
            let mut tr = srv_b
                .accept_transport("b1_apps_tok", 7, Duration::from_secs(5))
                .expect("accept apps");
            while let Ok(raw) = tr.receive() {
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(5 | 6)) {
                    app_video_binds_srv.fetch_add(1, Ordering::SeqCst);
                    tr.respond(|s, req, send| -> Result<(), WireError> {
                        let v = s.receive("b1_apps_tok", 7, req)?;
                        let (_vid, reply) =
                            v.video([0xC4; 16], &[track(500, 1, 1024, 768)], &[], None)?;
                        if !send(&reply) {
                            return Err(WireError::Unavailable);
                        }
                        Ok(())
                    })
                    .expect("accept apps video");
                    break;
                }
            }
            let _ = done_b_rx.recv();
            tr.close();
        });

        let ticket_b = AttachmentTicket {
            resume_binding: None,
            attachment_token: "b1_apps_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "apps".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port_b,
        };
        coord_b.register_pending_session_request_for_test(id_b, 1, SessionAction::Start {});
        coord_b.handle_event(
            id_b,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket: ticket_b,
                }),
            },
            &mut launcher_b,
            &mut hosts_b,
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _ = coord_b.poll_runtime();
            if coord_b
                .runtime
                .as_ref()
                .is_some_and(|rt| rt.has_host_video_tracks() && !rt.pending_video_negotiation())
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(coord_b.runtime.as_ref().unwrap().video_request_gen(), 1);
        for rev in 1..=3 {
            coord_b.handle_event(
                id_b,
                WorkstationEvent::Displays(Ok(Displays {
                    revision: rev,
                    generation: 7,
                    request_id: rev,
                    displays: vec![
                        WorkDisplay {
                            id: 1,
                            x: 0,
                            y: 0,
                            width: 1920,
                            height: 1080,
                            scale_pct: 100,
                            orientation: WorkOrientation::Landscape,
                            primary: true,
                        },
                        WorkDisplay {
                            id: 2,
                            x: 1920,
                            y: 0,
                            width: 2560,
                            height: 1440,
                            scale_pct: 125,
                            orientation: WorkOrientation::Landscape,
                            primary: false,
                        },
                    ],
                })),
                &mut launcher_b,
                &mut hosts_b,
            );
        }
        assert_eq!(
            coord_b.runtime.as_ref().unwrap().video_request_gen(),
            1,
            "B1: app-only tracks must NEVER perpetually diff against non-empty monitor list"
        );
        assert!(!coord_b.runtime.as_ref().unwrap().desired_video());
        assert_eq!(app_video_binds.load(Ordering::SeqCst), 1);

        let _ = done_b_tx.send(());
        coord_b.shutdown();
        th_b.join().unwrap();
    }

    #[test]
    fn b2_transport_loss_closes_launcher_confirmation_dialog_and_blocks_stale_attachment_intents() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_desktop_ui::ui::work::WorkDialog;
        use std::time::Duration;

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );

        let spawn_live_server = |token: &'static str| {
            let srv = LoopbackWorkServer::bind(
                &identity,
                identity.certificate_der().to_vec(),
                vec![ALPN.to_vec()],
            )
            .unwrap();
            let port = srv.port();
            let (drop_tx, drop_rx) = std::sync::mpsc::channel::<()>();
            let th = std::thread::spawn(move || {
                let mut tr = srv
                    .accept_transport(token, 7, Duration::from_secs(5))
                    .expect("accept");
                let _ = drop_rx.recv();
                tr.close();
            });
            (port, drop_tx, th)
        };

        // Attachment #1: open EndConfirm dialog on launcher, then kill transport ->
        // `poll_runtime_with_launcher` MUST close the launcher dialog immediately!
        let (port1, drop1, th1) = spawn_live_server("b2_tok_1");
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket: AttachmentTicket {
                        resume_binding: None,
                        attachment_token: "b2_tok_1".into(),
                        generation: 7,
                        role: WireRole::Control,
                        scope: "desktop".into(),
                        work_alpn: WORK_ALPN.into(),
                        work_port: port1,
                    },
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        let tag1 = coord.current_attachment_tag().expect("attachment tag #1");
        assert_eq!(launcher.work_ui.active_attachment(), Some(tag1));

        launcher.work_ui.open_dialog(WorkDialog::EndWorkstation {
            expected_generation: 7,
            expected_revision: 1,
            running_apps: Vec::new(),
        });
        assert!(launcher.work_ui.dialog.is_open());
        assert_eq!(launcher.work_ui.dialog_attachment(), Some(tag1));

        let _ = drop1.send(());
        th1.join().unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && coord.has_active_session() {
            let _ = coord.poll_runtime_with_launcher(&mut launcher);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!coord.has_active_session());
        assert!(
            !launcher.work_ui.dialog.is_open(),
            "B2: transport loss via poll_runtime_with_launcher must close open launcher confirmation dialog"
        );

        // Attachment #2: SAME (host_id, generation=7), new attachment_epoch ->
        // kill transport via `poll_runtime()` (without launcher) and prove `drain_intents`
        // closes the dialog BEFORE any queued stale confirmation intent can fire!
        let (port2, drop2, th2) = spawn_live_server("b2_tok_2");
        coord.register_pending_session_request_for_test(id, 2, SessionAction::Resume {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 2,
                action: SessionAction::Resume {},
                result: Ok(SessionReply::Ticket {
                    request_id: 2,
                    ticket: AttachmentTicket {
                        resume_binding: None,
                        attachment_token: "b2_tok_2".into(),
                        generation: 7,
                        role: WireRole::Control,
                        scope: "desktop".into(),
                        work_alpn: WORK_ALPN.into(),
                        work_port: port2,
                    },
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        let tag2 = coord.current_attachment_tag().expect("attachment tag #2");
        assert_ne!(tag1.attachment_epoch, tag2.attachment_epoch);
        launcher
            .work_ui
            .open_dialog(WorkDialog::RestartWorkstation {
                expected_generation: 7,
                expected_revision: 1,
                affected_apps: Vec::new(),
            });
        assert!(launcher.work_ui.dialog.is_open());

        let _ = drop2.send(());
        th2.join().unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && coord.has_active_session() {
            let _ = coord.poll_runtime();
            std::thread::sleep(Duration::from_millis(5));
        }
        // Queue stale confirmation intents bound to tag2 and None (untagged) right before drain!
        launcher.push_work_intent(HostWorkIntent {
            host: id,
            intent: WorkIntent::RestartConfirmed {
                expected_generation: 7,
                expected_revision: 1,
            },
            attachment: Some(tag2),
        });
        launcher.push_work_intent(HostWorkIntent {
            host: id,
            intent: WorkIntent::EndConfirmed {
                expected_generation: 7,
                expected_revision: 1,
            },
            attachment: None,
        });
        let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
        assert!(
            !launcher.work_ui.dialog.is_open(),
            "B2: drain_intents must close launcher confirmation dialog after transport loss"
        );
        assert!(
            coord
                .hosts
                .get(&id)
                .is_none_or(|e| e.pending_session_requests.is_empty()),
            "B2: stale confirmation intents after transport loss must NEVER dispatch"
        );

        // Attachment #3: live session with SAME (host_id, generation=7), newer epoch ->
        // stale confirmation intent carrying old tag1 MUST be rejected while live session stays intact!
        let (port3, drop3, th3) = spawn_live_server("b2_tok_3");
        coord.register_pending_session_request_for_test(id, 3, SessionAction::Resume {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 3,
                action: SessionAction::Resume {},
                result: Ok(SessionReply::Ticket {
                    request_id: 3,
                    ticket: AttachmentTicket {
                        resume_binding: None,
                        attachment_token: "b2_tok_3".into(),
                        generation: 7,
                        role: WireRole::Control,
                        scope: "desktop".into(),
                        work_alpn: WORK_ALPN.into(),
                        work_port: port3,
                    },
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        launcher.push_work_intent(HostWorkIntent {
            host: id,
            intent: WorkIntent::EndConfirmed {
                expected_generation: 7,
                expected_revision: 1,
            },
            attachment: Some(tag1),
        });
        let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
        assert!(
            coord.has_active_session(),
            "B2: stale tag1 EndConfirmed must NOT disturb newer live attachment"
        );
        assert!(
            coord
                .hosts
                .get(&id)
                .is_none_or(|e| e.pending_session_requests.is_empty()),
            "B2: stale tag1 confirmation intent must NEVER dispatch on replacement attachment"
        );

        let _ = drop3.send(());
        coord.shutdown();
        th3.join().unwrap();
    }

    #[test]
    fn b3_invalidation_clears_pending_attach_and_superseded_refusals_cannot_block_live_session() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::time::Duration;

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );

        let srv1 = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port1 = srv1.port();
        let (drop1_tx, drop1_rx) = std::sync::mpsc::channel::<()>();
        let th1 = std::thread::spawn(move || {
            let mut tr = srv1
                .accept_transport("b3_tok_1", 7, Duration::from_secs(5))
                .expect("accept 1");
            let _ = drop1_rx.recv();
            tr.close();
        });

        // 1. Open active session, queue an in-flight attach request, then lose transport ->
        //    `invalidate_active_attachment()` MUST clear pending & latest attach records so a
        //    delayed ticket can NEVER silently reattach!
        coord.register_pending_session_request_for_test(id, 10, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 10,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 10,
                    ticket: AttachmentTicket {
                        resume_binding: None,
                        attachment_token: "b3_tok_1".into(),
                        generation: 7,
                        role: WireRole::Control,
                        scope: "desktop".into(),
                        work_alpn: WORK_ALPN.into(),
                        work_port: port1,
                    },
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(coord.has_active_session());

        coord.register_pending_session_request_for_test(id, 11, SessionAction::Resume {});
        assert_eq!(coord.latest_attach_request, Some((id, 11)));

        // 3. Delayed `Err` and `SessionReply::Unknown` carrying invalidated request IDs (11, 12)
        //    must NEVER consume a newer same-action pending request (#30) registered after attach!
        coord.register_pending_session_request_for_test(id, 30, SessionAction::Disconnect {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 11,
                action: SessionAction::Disconnect {},
                result: Err("stale network timeout".into()),
            },
            &mut launcher,
            &mut hosts,
        );
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 12,
                action: SessionAction::Disconnect {},
                result: Ok(SessionReply::Unknown),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(
            coord
                .hosts
                .get(&id)
                .unwrap()
                .pending_session_requests
                .contains_key(&30),
            "B3: delayed Err/Unknown for old request IDs must NEVER consume a fresh same-action request"
        );
        assert_ne!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .status_notice
                .as_deref(),
            Some("stale network timeout")
        );

        let _ = drop1_tx.send(());
        th1.join().unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && coord.has_active_session() {
            let _ = coord.poll_runtime_with_launcher(&mut launcher);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            coord.latest_attach_request.is_none(),
            "B3: invalidate_active_attachment must clear latest_attach_request"
        );
        assert!(
            coord
                .hosts
                .get(&id)
                .unwrap()
                .pending_session_requests
                .is_empty(),
            "B3: invalidate_active_attachment must clear pending_session_requests"
        );

        // Delayed ticket for invalidated request #11 MUST be ignored cleanly!
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 11,
                action: SessionAction::Resume {},
                result: Ok(SessionReply::Ticket {
                    request_id: 11,
                    ticket: AttachmentTicket {
                        resume_binding: None,
                        attachment_token: "b3_stale_tok".into(),
                        generation: 7,
                        role: WireRole::Control,
                        scope: "desktop".into(),
                        work_alpn: WORK_ALPN.into(),
                        work_port: port1,
                    },
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(
            !coord.has_active_session(),
            "B3: delayed ticket after invalidation must NOT reattach"
        );

        // 2. Register request #20, supersede it with request #21, attach #21 live, then deliver
        //    delayed `SessionReply::Refused` for superseded #20 AND invalidated #11 ->
        //    NEITHER refusal may disturb or transition the live Active session to Blocked!
        let srv2 = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port2 = srv2.port();
        let (drop2_tx, drop2_rx) = std::sync::mpsc::channel::<()>();
        let th2 = std::thread::spawn(move || {
            let mut tr = srv2
                .accept_transport("b3_tok_2", 7, Duration::from_secs(5))
                .expect("accept 2");
            let _ = drop2_rx.recv();
            tr.close();
        });

        coord.register_pending_session_request_for_test(id, 20, SessionAction::Start {});
        coord.register_pending_session_request_for_test(id, 21, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 21,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 21,
                    ticket: AttachmentTicket {
                        resume_binding: None,
                        attachment_token: "b3_tok_2".into(),
                        generation: 7,
                        role: WireRole::Control,
                        scope: "desktop".into(),
                        work_alpn: WORK_ALPN.into(),
                        work_port: port2,
                    },
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        assert!(coord.has_active_session());
        assert_eq!(
            hosts.get(id).unwrap().native.work.as_ref().unwrap().phase,
            WorkSessionPhase::Active
        );

        // Deliver superseded refusal #20 (RefusalReason::NotActive — exact projection.rs:466 Blocked trigger!) + stale #11!
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 20,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Refused {
                    request_id: 20,
                    reason: RefusalReason::NotActive,
                    message: "superseded refusal".into(),
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 11,
                action: SessionAction::Resume {},
                result: Ok(SessionReply::Refused {
                    request_id: 11,
                    reason: RefusalReason::StaleAttachment,
                    message: "post-invalidation refusal".into(),
                }),
            },
            &mut launcher,
            &mut hosts,
        );

        assert!(
            coord.has_active_session(),
            "B3: superseded/stale refusals must NEVER tear down the live attachment"
        );
        let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
        assert_eq!(
            work.phase,
            WorkSessionPhase::Active,
            "B3: superseded refusal must NEVER transition live Active session to Blocked"
        );
        assert_ne!(work.status_notice.as_deref(), Some("superseded refusal"));
        assert_ne!(
            work.status_notice.as_deref(),
            Some("post-invalidation refusal")
        );

        let _ = drop2_tx.send(());
        coord.shutdown();
        th2.join().unwrap();
    }

    #[test]
    fn b4_coordinator_cancel_aborts_mid_copy_worker_publish_leaving_zero_files() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_desktop_ui::ui::work::TransferStatus;
        use std::io::Write;
        use std::time::Duration;

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );

        let srv = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = srv.port();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let th = std::thread::spawn(move || {
            let mut tr = srv
                .accept_transport("b4_cancel_tok", 7, Duration::from_secs(5))
                .expect("accept");
            let _ = done_rx.recv();
            tr.close();
        });
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket: AttachmentTicket {
                        resume_binding: None,
                        attachment_token: "b4_cancel_tok".into(),
                        generation: 7,
                        role: WireRole::Control,
                        scope: "desktop".into(),
                        work_alpn: WORK_ALPN.into(),
                        work_port: port,
                    },
                }),
            },
            &mut launcher,
            &mut hosts,
        );

        // Create isolated temp destination dir & 256 KiB verified staging payload (> 1 copy chunk).
        let dest_dir = std::env::temp_dir().join(format!(
            "nightjar-b4-cancel-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dest_dir).unwrap();
        let payload = vec![0x5Au8; 256 * 1024];
        let mut hasher = files::StreamingSha256::new();
        hasher.update(&payload);
        let digest = hasher.finalize();
        let (staging_path, mut handle, reservation) =
            files::create_private_staging_file(888, payload.len() as u64).unwrap();
        handle.write_all(&payload).unwrap();
        handle.sync_all().unwrap();

        let (mid_copy_tx, mid_copy_rx) = std::sync::mpsc::channel::<usize>();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel::<()>();
        let dest_for_hook = dest_dir.clone();
        let mut paused_once = false;

        coord
            .runtime
            .as_mut()
            .unwrap()
            .stage_pending_download_publish_for_test(runtime::PendingDownloadPublish {
                transfer_id: 888,
                handle,
                staging_path: staging_path.clone(),
                staging_reservation: Some(reservation),
                expected_sha256: digest,
                expected_size: payload.len() as u64,
                display_name: "cross-fs-large.bin".into(),
                dest_dir: Some(dest_dir.clone()),
                force_cross_fs: true,
                on_chunk: Some(Box::new(move |_written| {
                    if !paused_once {
                        paused_once = true;
                        let part_files = std::fs::read_dir(&dest_for_hook)
                            .unwrap()
                            .filter_map(|e| e.ok())
                            .count();
                        let _ = mid_copy_tx.send(part_files);
                        let _ = resume_rx.recv_timeout(Duration::from_secs(5));
                    }
                })),
            });

        assert!(coord.dispatch_pending_download_publishes());
        let active_id = coord.active_identity.clone().unwrap();
        assert!(
            coord
                .active_publish_cancels
                .iter()
                .any(|((ident, _), (tid, _))| *ident == active_id && *tid == 888)
        );

        // B4: A CancelTransfer for another host with the SAME transfer_id (888) must NEVER
        // cancel or remove the active host's publication token!
        coord.dispatch_intent(
            id + 99,
            WorkIntent::CancelTransfer { transfer_id: 888 },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert!(
            coord
                .active_publish_cancels
                .iter()
                .any(|((ident, _), (tid, flag))| *ident == active_id
                    && *tid == 888
                    && !flag.load(Ordering::SeqCst)),
            "B4: reused transfer_id on another host must NEVER cancel active host's publication"
        );

        // Wait until worker is actively mid-copy with a live `.part` temp file in `dest_dir`!
        let part_count = mid_copy_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("worker entered cross-fs copy chunk loop");
        assert_eq!(
            part_count, 1,
            "B4: temporary .part file must exist mid-copy before coordinator cancel"
        );

        // Cancel through the ACTUAL coordinator while worker is actively copying!
        coord.dispatch_intent(
            id,
            WorkIntent::CancelTransfer { transfer_id: 888 },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        let _ = resume_tx.send(());

        // Drain worker completion event cleanly.
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if coord.drain_files_worker_events(&mut launcher, &mut hosts) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        let remaining_entries: Vec<_> = std::fs::read_dir(&dest_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name())
            .collect();
        assert!(
            remaining_entries.is_empty(),
            "B4: neither destination file nor temp .part file may survive coordinator cancel, found: {remaining_entries:?}"
        );
        assert!(
            !staging_path.exists(),
            "B4: staging file must be unlinked after cancelled worker publish"
        );
        assert!(
            !coord
                .active_publish_cancels
                .iter()
                .any(|(_, (tid, _))| *tid == 888)
        );
        let snap = coord
            .runtime
            .as_ref()
            .unwrap()
            .file_transfer_snapshots()
            .into_iter()
            .find(|t| t.transfer_id == 888)
            .expect("transfer snapshot exists");
        assert_eq!(snap.status, TransferStatus::Cancelled);

        let _ = std::fs::remove_dir_all(&dest_dir);
        let _ = done_tx.send(());
        coord.shutdown();
        th.join().unwrap();
    }

    #[test]
    fn b5_empty_status_clears_cached_viewers_and_rejects_older_viewer_reply() {
        use nightjar_core::http::native_api::workstation::{
            AppState, Apps, MemberSummary, ViewerEntry, Viewers, WorkApp,
        };

        let (mut hosts, id, _) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();

        // 1. Active status at rev 3 with 1 viewer + matching detailed Viewers reply at rev 3.
        let mut status_rev3 = work_status(WorkPhase::Active, true);
        status_rev3.generation = 7;
        status_rev3.revision = 3;
        status_rev3.viewers = vec![MemberSummary {
            role: WireRole::Viewer,
            device: "Tablet".into(),
            since_unix_ms: 1_700_000_000_000,
        }];
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status_rev3)),
            &mut launcher,
            &mut hosts,
        );
        let viewers_rev3 = Viewers {
            invitees: None,
            revision: 3,
            generation: 7,
            request_id: 1,
            viewers: vec![ViewerEntry {
                visit: 42,
                role: WireRole::Viewer,
                device: "Tablet".into(),
                since_unix_ms: 1_700_000_000_000,
            }],
        };
        coord.handle_event(
            id,
            WorkstationEvent::Viewers(Ok(viewers_rev3.clone())),
            &mut launcher,
            &mut hosts,
        );
        {
            let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
            assert_eq!(work.viewers.len(), 1);
            assert_eq!(work.viewers[0].visit_id, 42);
            assert!(work.sharing_active);
        }

        // 2. Newer authoritative Status at rev 4 with EMPTY viewers -> MUST clear cached detailed viewers!
        let mut status_rev4 = work_status(WorkPhase::Active, true);
        status_rev4.generation = 7;
        status_rev4.revision = 4;
        status_rev4.viewers = Vec::new();
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status_rev4)),
            &mut launcher,
            &mut hosts,
        );
        {
            let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
            assert!(work.viewers.is_empty());
            assert!(!work.sharing_active);
        }

        // 3. Unrelated Apps reply triggers `reproject_from_extras` -> viewers MUST stay empty!
        coord.handle_event(
            id,
            WorkstationEvent::Apps(Ok(Apps {
                revision: 4,
                generation: 7,
                request_id: 2,
                apps: vec![WorkApp {
                    app_id: 100,
                    state: AppState::Running,
                    presentation: Some(1),
                }],
            })),
            &mut launcher,
            &mut hosts,
        );
        {
            let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
            assert!(
                work.viewers.is_empty(),
                "B5: unrelated Apps reply must NEVER resurrect cleared detailed viewers"
            );
            assert!(!work.sharing_active);
        }

        // 4. Older delayed detailed Viewers reply (rev 3 < status rev 4) and wrong-generation
        //    Viewers reply -> BOTH must be discarded; viewers stay empty!
        coord.handle_event(
            id,
            WorkstationEvent::Viewers(Ok(viewers_rev3)),
            &mut launcher,
            &mut hosts,
        );
        coord.handle_event(
            id,
            WorkstationEvent::Viewers(Ok(Viewers {
                invitees: None,
                revision: 99,
                generation: 6,
                request_id: 3,
                viewers: vec![ViewerEntry {
                    visit: 77,
                    role: WireRole::Viewer,
                    device: "OldGen".into(),
                    since_unix_ms: 1_700_000_000_000,
                }],
            })),
            &mut launcher,
            &mut hosts,
        );
        let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
        assert!(
            work.viewers.is_empty(),
            "B5: older delayed or stale-generation Viewers reply must NEVER overwrite empty audience status"
        );
        assert!(!work.sharing_active);

        // 5. Authoritative zero-generation ended Status (`generation == 0, revision == 5`) MUST
        //    still be distinguished from an unknown baseline and reject delayed detailed Viewers
        //    from the old active generation (gen 7) AND older zero-gen revisions (rev 4)!
        let mut status_ended = work_status(WorkPhase::Ended, false);
        status_ended.generation = 0;
        status_ended.revision = 5;
        status_ended.viewers = Vec::new();
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status_ended)),
            &mut launcher,
            &mut hosts,
        );
        coord.handle_event(
            id,
            WorkstationEvent::Viewers(Ok(Viewers {
                invitees: None,
                revision: 99,
                generation: 7,
                request_id: 4,
                viewers: vec![ViewerEntry {
                    visit: 88,
                    role: WireRole::Viewer,
                    device: "GhostViewer".into(),
                    since_unix_ms: 1_700_000_000_000,
                }],
            })),
            &mut launcher,
            &mut hosts,
        );
        coord.handle_event(
            id,
            WorkstationEvent::Viewers(Ok(Viewers {
                invitees: None,
                revision: 4,
                generation: 0,
                request_id: 5,
                viewers: vec![ViewerEntry {
                    visit: 89,
                    role: WireRole::Viewer,
                    device: "OlderZeroGen".into(),
                    since_unix_ms: 1_700_000_000_000,
                }],
            })),
            &mut launcher,
            &mut hosts,
        );
        let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
        assert!(
            work.viewers.is_empty(),
            "B5: zero-generation authoritative ended status must reject delayed detailed viewers"
        );
        assert!(!work.sharing_active);
    }

    #[test]
    fn h1_fallback_drop_releases_toolbar_gui_before_destroying_runtime_windows() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::sync::Mutex;
        use std::time::Duration;

        let (mut hosts, id, identity) = setup_host(true);
        let trace = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let mut coord = WorkCoordinator::new();
        coord.drop_trace = Some(Arc::clone(&trace));
        let mut launcher = test_launcher();
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );

        let srv = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = srv.port();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let th = std::thread::spawn(move || {
            let mut tr = srv
                .accept_transport("h1_drop_tok", 7, Duration::from_secs(5))
                .expect("accept");
            let _ = done_rx.recv();
            tr.close();
        });

        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket: AttachmentTicket {
                        resume_binding: None,
                        attachment_token: "h1_drop_tok".into(),
                        generation: 7,
                        role: WireRole::Control,
                        scope: "desktop".into(),
                        work_alpn: WORK_ALPN.into(),
                        work_port: port,
                    },
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        coord.toolbar_gui = Some(crate::gui::Gui::new());
        coord
            .runtime
            .as_mut()
            .unwrap()
            .set_drop_trace_for_test(Arc::clone(&trace));

        // Exercise fallback Drop directly WITHOUT calling `coord.shutdown()`!
        drop(coord);

        let order = trace.lock().unwrap().clone();
        assert_eq!(
            order,
            vec![
                "gui_release_renderer_before_runtime",
                "runtime_destroy_windows",
                "gui_destroy",
            ],
            "H1: fallback Drop must release toolbar GUI textures strictly BEFORE runtime destroys SDL renderers"
        );

        let _ = done_tx.send(());
        th.join().unwrap();
    }

    #[test]
    fn h3_native_pen_contact_locked_to_scaled_expanded_toolbar_and_remote_surface() {
        use nightjar_core::http::native_api::workstation::WorkstationCapabilities;
        use nightjar_core::work_connection::{
            ALPN, Error as WireError, loopback::LoopbackWorkServer,
        };
        use nightjar_core::work_video::Track;
        use nightjar_policy::workstation::windows::{
            Incarnation, Rect, Surface, SurfaceFrame, SurfaceKey, SurfaceKind, SurfaceSnapshot,
            WindowId,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(work_status(WorkPhase::Active, true))),
            &mut launcher,
            &mut hosts,
        );

        let srv = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = srv.port();
        let remote_pen_packets = Arc::new(AtomicUsize::new(0));
        let remote_pen_srv = Arc::clone(&remote_pen_packets);

        let th = std::thread::spawn(move || {
            let mut tr = srv
                .accept_transport("h3_pen_tok", 7, Duration::from_secs(5))
                .expect("accept");
            let mut input_ch = None;
            while let Ok(raw) = tr.receive() {
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(5 | 6)) {
                    tr.respond(|s, req, send| -> Result<(), WireError> {
                        let v = s.receive("h3_pen_tok", 7, req)?;
                        let (_vid, reply) = v.video(
                            [0xD1; 16],
                            &[Track {
                                window: 10,
                                incarnation: 1,
                                base: 1,
                                x: 0,
                                y: 0,
                                width: 1280,
                                height: 720,
                                scale_pct: 100,
                                video_width: 1280,
                                video_height: 720,
                                format: 0x0100,
                                colorspace: 1,
                                hdr: false,
                                packing: 0,
                                full_range: false,
                            }],
                            &[],
                            None,
                        )?;
                        if !send(&reply) {
                            return Err(WireError::Unavailable);
                        }
                        Ok(())
                    })
                    .expect("accept video");
                } else if raw.starts_with(b"RWBN") && raw.get(5) == Some(&4) {
                    tr.respond(|s, req, send| -> Result<(), WireError> {
                        let v = s.receive("h3_pen_tok", 7, req)?;
                        let (ch, reply) = v.input([0xD2; 16])?;
                        input_ch = Some(ch);
                        if !send(&reply) {
                            return Err(WireError::Unavailable);
                        }
                        Ok(())
                    })
                    .expect("accept input");
                } else if raw.starts_with(b"RWBN") {
                    let _ = tr.respond(|s, req, _send| -> Result<(), WireError> {
                        let _ = s.receive("h3_pen_tok", 7, req)?;
                        Err(WireError::Denied)
                    });
                } else if let Some(ch) = input_ch.as_mut()
                    && ch.open(&raw).is_ok()
                {
                    remote_pen_srv.fetch_add(1, Ordering::SeqCst);
                }
            }
            tr.close();
        });

        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket: AttachmentTicket {
                        resume_binding: None,
                        attachment_token: "h3_pen_tok".into(),
                        generation: 7,
                        role: WireRole::Control,
                        scope: "desktop".into(),
                        work_alpn: WORK_ALPN.into(),
                        work_port: port,
                    },
                }),
            },
            &mut launcher,
            &mut hosts,
        );

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _ = coord.poll_runtime();
            if coord
                .runtime
                .as_ref()
                .is_some_and(|rt| rt.has_host_video_tracks() && !rt.pending_video_negotiation())
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        let surface = Surface {
            key: SurfaceKey::new(WindowId::new(10), Incarnation::new(1)),
            kind: SurfaceKind::Application,
            parent: None,
            modal: false,
            bounds: Rect {
                x: 0,
                y: 0,
                width: 1280,
                height: 720,
            },
            scale_pct: 100,
        };
        let handle = {
            let rt = coord.runtime.as_mut().unwrap();
            let mut noop_sink =
                nightjar_desktop_media::workstation::video::NoopVideoSink::default();
            let _ = rt.reconcile_snapshot(
                SurfaceSnapshot {
                    stamp: rt.stamp(),
                    revision: 2,
                    surfaces: vec![surface],
                    focused: Some(surface.key),
                },
                &mut noop_sink,
            );
            let handle = rt
                .windows_mut()
                .register_headless_surface_for_test(&surface, true);
            rt.accept_surface_frame(SurfaceFrame {
                stamp: rt.stamp(),
                surface: surface.key,
                revision: 2,
                snapshot_revision: 2,
            })
            .unwrap();
            rt.set_capabilities(WorkstationCapabilities {
                pen_input: true,
                ..Default::default()
            });
            rt.sync_peripheral_grants(false, false, true);
            rt.handle_window_focus(surface.key);
            handle
        };

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _ = coord.poll_runtime();
            if coord
                .runtime
                .as_ref()
                .is_some_and(|rt| rt.has_input_route())
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(coord.runtime.as_ref().unwrap().has_input_route());

        // Render one real headless egui frame of the EXPANDED toolbar (ZERO prior hover/pointer!)
        // for a 1280x720 SDL window at HiDPI `pixels_per_point = 2.0` (`640x360` egui logical pts),
        // so `last_area_rect()` holds the authentic expanded button bar rect well below 14pt!
        let gui = crate::gui::Gui::new();
        coord.toolbar.toggle_pin();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 360.0),
            )),
            ..Default::default()
        };
        let mut out = gui.ctx().run_ui(raw_input, |ui| {
            let _ = coord.toolbar.show(ui.ctx(), &coord.toolbar_state);
        });
        out.textures_delta.clear();
        assert!(
            !gui.ctx().egui_wants_pointer_input(),
            "H3: fresh pen contact test must start with zero previous-frame egui pointer state"
        );
        let toolbar_rect = coord
            .toolbar
            .last_area_rect()
            .expect("expanded toolbar area rect");
        let button_pt = toolbar_rect.center();
        assert!(
            button_pt.y > WorkToolbar::top_edge_hotzone_pts(),
            "H3: expanded toolbar button center ({}) must be below the {}pt top-edge hotzone",
            button_pt.y,
            WorkToolbar::top_edge_hotzone_pts()
        );

        // HiDPI scale (pixels_per_point = 2.0, density = 1.0): SDL window coords are 2x egui points!
        let scale = crate::gui::Scale {
            pixels_per_point: 2.0,
            density: 1.0,
            size: egui::vec2(1280.0, 720.0),
        };
        let sdl_btn_x = button_pt.x * 2.0;
        let sdl_btn_y = button_pt.y * 2.0;

        coord.toolbar_gui = Some(gui);
        coord.toolbar_window = Some(handle);

        let make_pen_touch = |kind: SDL_EventType, x: f32, y: f32, down: bool| -> SDL_Event {
            // SAFETY: `SDL_Event` is a C union; zero-initializing and setting `ptouch` fields is sound.
            let mut ev: SDL_Event = unsafe { std::mem::zeroed() };
            ev.ptouch.r#type = kind;
            ev.ptouch.windowID = SDL_WindowID(1);
            ev.ptouch.which = SDL_PenID(7);
            ev.ptouch.pen_state = if down {
                SDL_PEN_INPUT_DOWN
            } else {
                SDL_PenInputFlags(0)
            };
            ev.ptouch.x = x;
            ev.ptouch.y = y;
            ev.ptouch.down = down;
            ev
        };
        let make_pen_motion = |x: f32, y: f32| -> SDL_Event {
            // SAFETY: `SDL_Event` is a C union; zero-initializing and setting `pmotion` fields is sound.
            let mut ev: SDL_Event = unsafe { std::mem::zeroed() };
            ev.pmotion.r#type = SDL_EVENT_PEN_MOTION;
            ev.pmotion.windowID = SDL_WindowID(1);
            ev.pmotion.which = SDL_PenID(7);
            ev.pmotion.pen_state = SDL_PEN_INPUT_DOWN;
            ev.pmotion.x = x;
            ev.pmotion.y = y;
            ev
        };

        // Contact 1: PEN_DOWN directly on expanded toolbar button -> drag far onto remote surface -> PEN_UP.
        // Ownership MUST latch to LocalUi for the entire contact with ZERO remote pen events!
        let down_ui = make_pen_touch(SDL_EVENT_PEN_DOWN, sdl_btn_x, sdl_btn_y, true);
        let drag_off = make_pen_motion(sdl_btn_x, 600.0);
        let up_off = make_pen_touch(SDL_EVENT_PEN_UP, sdl_btn_x, 600.0, false);

        assert!(coord.route_sdl_pen_event_with_scale(handle, Some(scale), &down_ui));
        assert_eq!(
            coord.pen_contact,
            Some(PenContactTarget::LocalUi { window: handle })
        );
        assert!(coord.route_sdl_pen_event_with_scale(handle, Some(scale), &drag_off));
        assert_eq!(
            coord.pen_contact,
            Some(PenContactTarget::LocalUi { window: handle }),
            "H3: LocalUi pen contact must stay locked even when dragged outside toolbar"
        );
        assert!(coord.route_sdl_pen_event_with_scale(handle, Some(scale), &up_off));
        assert!(coord.pen_contact.is_none());
        assert!(
            coord.toolbar_gui.as_ref().unwrap().pending_events_len() >= 3,
            "H3: LocalUi pen contact must deliver pointer events to local egui"
        );
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(
            remote_pen_packets.load(Ordering::SeqCst),
            0,
            "H3: pen contact starting directly on expanded toolbar button must leak ZERO remote pen events"
        );

        // Contact 2: PEN_DOWN on remote surface -> drag directly over expanded toolbar -> PEN_UP.
        // Ownership MUST stay locked to RemoteSurface for the entire contact (never flipping mid-contact!).
        let gui_events_before = coord.toolbar_gui.as_ref().unwrap().pending_events_len();
        let down_remote = make_pen_touch(SDL_EVENT_PEN_DOWN, 400.0, 500.0, true);
        let drag_over_tb = make_pen_motion(sdl_btn_x, sdl_btn_y);
        let up_over_tb = make_pen_touch(SDL_EVENT_PEN_UP, sdl_btn_x, sdl_btn_y, false);

        assert!(coord.route_sdl_pen_event_with_scale(handle, Some(scale), &down_remote));
        assert_eq!(
            coord.pen_contact,
            Some(PenContactTarget::RemoteSurface { window: handle })
        );
        assert!(coord.route_sdl_pen_event_with_scale(handle, Some(scale), &drag_over_tb));
        assert_eq!(
            coord.pen_contact,
            Some(PenContactTarget::RemoteSurface { window: handle }),
            "H3: RemoteSurface pen contact must NOT flip to LocalUi mid-contact when crossing toolbar"
        );
        assert!(coord.route_sdl_pen_event_with_scale(handle, Some(scale), &up_over_tb));
        assert!(coord.pen_contact.is_none());
        assert_eq!(
            coord.toolbar_gui.as_ref().unwrap().pending_events_len(),
            gui_events_before,
            "H3: RemoteSurface pen contact crossing toolbar must NOT inject events into local egui"
        );

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && remote_pen_packets.load(Ordering::SeqCst) < 3 {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            remote_pen_packets.load(Ordering::SeqCst) >= 3,
            "H3: RemoteSurface pen contact (down -> motion -> up) must deliver all remote pen events"
        );

        // Contact 3: Opening a modal mid-remote-stroke MUST immediately release the remote pen and
        // suppress the remainder of the stroke until lift (NEVER transferring ownership into LocalUi!).
        let gui_events_before_modal = coord.toolbar_gui.as_ref().unwrap().pending_events_len();
        let packets_before_c3 = remote_pen_packets.load(Ordering::SeqCst);
        let down_remote_2 = make_pen_touch(SDL_EVENT_PEN_DOWN, 400.0, 500.0, true);
        let motion_mid_modal = make_pen_motion(sdl_btn_x, sdl_btn_y);
        let up_mid_modal = make_pen_touch(SDL_EVENT_PEN_UP, sdl_btn_x, sdl_btn_y, false);
        assert!(coord.route_sdl_pen_event_with_scale(handle, Some(scale), &down_remote_2));
        assert_eq!(
            coord.pen_contact,
            Some(PenContactTarget::RemoteSurface { window: handle })
        );
        let wait_down = Instant::now() + Duration::from_secs(3);
        while Instant::now() < wait_down
            && remote_pen_packets.load(Ordering::SeqCst) < packets_before_c3 + 1
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            remote_pen_packets.load(Ordering::SeqCst),
            packets_before_c3 + 1,
            "H3: remote PEN_DOWN must reach host before modal opens"
        );
        coord.open_toolbar_dialog_for_active(
            nightjar_desktop_ui::ui::work::WorkDialog::EndWorkstation {
                expected_generation: 7,
                expected_revision: 1,
                running_apps: Vec::new(),
            },
        );
        assert_eq!(
            coord.pen_contact,
            Some(PenContactTarget::Suppressed { window: handle }),
            "H3: opening a modal mid-remote-stroke must IMMEDIATELY latch Suppressed without waiting for motion"
        );
        let wait_release = Instant::now() + Duration::from_secs(3);
        while Instant::now() < wait_release
            && remote_pen_packets.load(Ordering::SeqCst) < packets_before_c3 + 2
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            remote_pen_packets.load(Ordering::SeqCst),
            packets_before_c3 + 2,
            "H3: modal opening must immediately deliver the remote pen release packet"
        );
        let packets_after_modal_release = remote_pen_packets.load(Ordering::SeqCst);
        assert!(coord.route_sdl_pen_event_with_scale(handle, Some(scale), &motion_mid_modal));
        assert_eq!(
            coord.pen_contact,
            Some(PenContactTarget::Suppressed { window: handle }),
            "H3: opening a modal mid-remote-stroke must suppress the stroke, never switch it to LocalUi"
        );
        assert!(coord.route_sdl_pen_event_with_scale(handle, Some(scale), &up_mid_modal));
        assert!(coord.pen_contact.is_none());
        assert_eq!(
            coord.toolbar_gui.as_ref().unwrap().pending_events_len(),
            gui_events_before_modal,
            "H3: suppressed remote stroke after modal opens must inject ZERO events into local egui"
        );

        // Contact 3b: Early windowless proximity-out while Suppressed must consume without leaking!
        coord.pen_contact = Some(PenContactTarget::Suppressed { window: handle });
        // SAFETY: `SDL_Event` is a C union; zero-initializing and setting `pproximity` fields is sound.
        let mut prox_out: SDL_Event = unsafe { std::mem::zeroed() };
        prox_out.pproximity.r#type = SDL_EVENT_PEN_PROXIMITY_OUT;
        prox_out.pproximity.windowID = SDL_WindowID(0);
        prox_out.pproximity.which = SDL_PenID(7);
        assert!(coord.handle_sdl_event(&prox_out));
        assert!(coord.pen_contact.is_none());
        assert_eq!(
            coord.toolbar_gui.as_ref().unwrap().pending_events_len(),
            gui_events_before_modal,
            "H3: suppressed proximity-out must not leak into local egui"
        );

        // Contact 3c: Even if toolbar dialog opened directly without going through open_toolbar_dialog_for_active,
        // an immediate PEN_UP while RemoteSurface is latched releases remote pen and suppresses raw PEN_UP & LocalUi!
        coord.pen_contact = Some(PenContactTarget::RemoteSurface { window: handle });
        assert!(coord.route_sdl_pen_event_with_scale(handle, Some(scale), &up_mid_modal));
        assert!(coord.pen_contact.is_none());
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(
            coord.toolbar_gui.as_ref().unwrap().pending_events_len(),
            gui_events_before_modal
        );
        assert_eq!(
            remote_pen_packets.load(Ordering::SeqCst),
            packets_after_modal_release,
            "H3: suppressed motion, proximity-out, and immediate modal PEN_UP must produce ZERO extra remote packets"
        );

        // Fresh contact AFTER lift interacts with the open modal cleanly as LocalUi with ZERO remote packets!
        let fresh_modal_down = make_pen_touch(SDL_EVENT_PEN_DOWN, sdl_btn_x, sdl_btn_y, true);
        assert!(coord.route_sdl_pen_event_with_scale(handle, Some(scale), &fresh_modal_down));
        assert_eq!(
            coord.pen_contact,
            Some(PenContactTarget::LocalUi { window: handle })
        );
        let fresh_modal_up = make_pen_touch(SDL_EVENT_PEN_UP, sdl_btn_x, sdl_btn_y, false);
        assert!(coord.route_sdl_pen_event_with_scale(handle, Some(scale), &fresh_modal_up));
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(
            remote_pen_packets.load(Ordering::SeqCst),
            packets_after_modal_release,
            "H3: post-lift LocalUi modal contact must emit ZERO remote packets"
        );

        coord.shutdown();
        th.join().unwrap();
    }

    #[test]
    fn h4_reset_aborts_on_generation_mismatch_and_fresh_offer_ids_match_by_wire_tuple() {
        use nightjar_core::work_clipboard::{Access as ClipboardAccess, FileEntry, Item};
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::time::Duration;

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        let mut status = work_status(WorkPhase::Active, true);
        status.generation = 7;
        status.revision = 10;
        status.caller.clipboard_read = true;
        status.caller.files_read = true;
        status.capabilities.files_download = true;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status)),
            &mut launcher,
            &mut hosts,
        );

        let old_identity = AttachmentIdentity {
            host_id: id,
            attachment_epoch: 1,
            generation: 7,
            role: WorkRole::Control,
            token_digest: [0x11; 32],
        };
        let old_offer = nightjar_desktop_media::workstation::clipboard::PendingFileOffer {
            offer_id: 1,
            share: 1,
            source: 101,
            version: 1,
            size: 64,
            sha256: [0x11; 32],
            name: "old-offer.bin".into(),
            accepted: false,
            state: FileOfferState::Pending,
        };
        let mut queued_ops = VecDeque::new();
        queued_ops.push_back(QueuedFileTransferOp::ClipboardDownload {
            identity: old_identity.clone(),
            offer_id: 1,
            offer: old_offer.clone(),
            requires_fresh_host_offer: false,
        });
        // A reset revision, a generation gap, or withdrawn control each retire
        // saved state even when the pending operation still has a file grant.
        for (generation, revision, control) in [(8, 1, true), (9, 11, true), (8, 11, false)] {
            coord.hosts.get_mut(&id).unwrap().latest_status = Some((7, 10));
            let mut rt = WorkSessionRuntime::open_from_ticket(
                id,
                AttachmentTicket {
                    resume_binding: None,
                    attachment_token: "before_reset".into(),
                    generation: 7,
                    role: WireRole::Control,
                    scope: "desktop".into(),
                    work_alpn: WORK_ALPN.into(),
                    work_port: 47991,
                },
                &hosts.get(id).unwrap().connect_record(),
                &identity,
                SdlWindowBackend::new(),
            )
            .unwrap();
            rt.handle_disconnect(&mut coord.video_sink);
            coord
                .detached_sessions
                .insert(id, rt.into_detached_session().unwrap());
            coord.pending_file_transport_reset = Some(PendingFileTransportReset {
                host_id: id,
                generation: 7,
                revision: 10,
                stage: FileTransportResetStage::RefreshingStatus,
                queued_ops: queued_ops.clone(),
            });
            let mut status = work_status(WorkPhase::Detached, false);
            status.generation = generation;
            status.revision = revision;
            status.caller.control = control;
            status.caller.files_read = true;
            coord.handle_event(
                id,
                WorkstationEvent::Status(Ok(status)),
                &mut launcher,
                &mut hosts,
            );
            assert!(coord.pending_file_transport_reset.is_none());
            assert!(!coord.detached_sessions.contains_key(&id));
            assert!(coord.hosts[&id].pending_session_requests.is_empty());
        }

        // 2. Reused numeric offer_id == 1 on a reattached adapter must NEVER collide with a
        //    rebound queued ClipboardDownload (`requires_fresh_host_offer: true`) of another file!
        let mut status = work_status(WorkPhase::Detached, false);
        status.caller.files_read = true;
        status.capabilities.files_download = true;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status)),
            &mut launcher,
            &mut hosts,
        );
        let srv = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = srv.port();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let th = std::thread::spawn(move || {
            let mut transport = srv
                .accept_transport("h4_reuse_tok", 7, Duration::from_secs(5))
                .expect("accept");
            let _ = done_rx.recv_timeout(Duration::from_secs(3));
            transport.close();
        });
        let ticket = AttachmentTicket {
            resume_binding: None,
            attachment_token: "h4_reuse_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "desktop".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port,
        };
        coord.register_pending_session_request_for_test(id, 90, SessionAction::Resume {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 90,
                action: SessionAction::Resume {},
                result: Ok(SessionReply::Ticket {
                    request_id: 90,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        let new_identity = coord.active_identity.clone().unwrap();
        // Queue rebound old offer (`offer_id: 1`, `source: 101`, `requires_fresh_host_offer: true`).
        coord.pending_file_queue.push_back(
            QueuedFileTransferOp::ClipboardDownload {
                identity: old_identity,
                offer_id: 1,
                offer: old_offer,
                requires_fresh_host_offer: false,
            }
            .rebind_identity(new_identity.clone()),
        );
        // Fresh clipboard adapter assigns reused `offer_id == 1` to an UNRELATED file (`source: 999`)!
        let fresh_id = {
            let rt = coord.runtime.as_mut().unwrap();
            rt.media_clipboard_mut().set_access(ClipboardAccess {
                read: true,
                write: false,
                files_read: true,
                files_write: false,
            });
            let rev = rt.media_clipboard().current_revision();
            let _ = rt.media_clipboard_mut().accept_remote_item(
                rev,
                Item::Files(vec![FileEntry {
                    share: 1,
                    source: 999,
                    version: 1,
                    size: 128,
                    sha256: [0x99; 32],
                    name: "fresh-unrelated.bin".into(),
                }]),
            );
            rt.media_clipboard().pending_file_offers()[0].offer_id
        };
        assert_eq!(fresh_id, 1);

        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };
        // Accepting fresh offer `id == 1` (`source: 999`) must NOT be blocked by rebound `source: 101`!
        coord.dispatch_intent(
            id,
            WorkIntent::AcceptFileOffer { offer_id: fresh_id },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert_eq!(
            coord.pending_file_queue.len(),
            2,
            "H4: unrelated fresh offer with reused numeric offer_id 1 must NOT be deduplicated against pre-reconnect offer 1"
        );
        // Declining fresh offer `id == 1` (`source: 999`) must purge ONLY `source: 999`, preserving `source: 101`!
        coord.dispatch_intent(
            id,
            WorkIntent::DeclineFileOffer { offer_id: fresh_id },
            &mut launcher,
            &mut hosts,
            client_display,
        );
        assert_eq!(coord.pending_file_queue.len(), 1);
        assert!(matches!(
            coord.pending_file_queue.front(),
            Some(QueuedFileTransferOp::ClipboardDownload { offer, requires_fresh_host_offer: true, .. })
                if offer.source == 101
        ));

        let _ = done_tx.send(());
        coord.shutdown();
        th.join().unwrap();
    }

    #[test]
    fn non_session_reply_revisions_advance_monotonically_and_authorize_next_session_action() {
        use nightjar_core::http::native_api::workstation::{
            Apps, Displays, Manage, MemberSummary, ViewerEntry, Viewers, WorkDisplay,
        };

        let (mut hosts, id, _) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };
        let mut status = work_status(WorkPhase::Active, true);
        status.generation = 7;
        status.revision = 3;
        status.viewers = vec![MemberSummary {
            role: WireRole::Viewer,
            device: "Tablet".into(),
            since_unix_ms: 1_700_000_000_000,
        }];
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status)),
            &mut launcher,
            &mut hosts,
        );
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .revision,
            3
        );
        assert_eq!(coord.hosts[&id].latest_status, Some((7, 3)));

        // Invite/Remove answer with the host's updated Book revision.
        let viewers_rev5 = Viewers {
            revision: 5,
            generation: 7,
            request_id: 1,
            viewers: vec![ViewerEntry {
                visit: 42,
                role: WireRole::Viewer,
                device: "Tablet".into(),
                since_unix_ms: 1_700_000_000_000,
            }],
            invitees: None,
        };
        coord.handle_event(
            id,
            WorkstationEvent::Viewers(Ok(viewers_rev5.clone())),
            &mut launcher,
            &mut hosts,
        );
        {
            let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
            assert_eq!(work.revision, 5);
            assert_eq!(work.viewers.len(), 1);
            assert_eq!(work.viewers[0].visit_id, 42);
        }
        assert_eq!(coord.hosts[&id].latest_status, Some((7, 5)));

        coord.handle_event(
            id,
            WorkstationEvent::Displays(Ok(Displays {
                revision: 6,
                generation: 7,
                request_id: 2,
                displays: vec![WorkDisplay {
                    id: 1,
                    x: 0,
                    y: 0,
                    width: 2560,
                    height: 1440,
                    scale_pct: 100,
                    orientation: WorkOrientation::Landscape,
                    primary: true,
                }],
            })),
            &mut launcher,
            &mut hosts,
        );
        {
            let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
            assert_eq!(work.revision, 6);
            assert_eq!(work.displays.len(), 1);
            assert_eq!(work.displays[0].width, 2560);
        }
        coord.handle_event(
            id,
            WorkstationEvent::Apps(Ok(Apps {
                revision: 7,
                generation: 7,
                request_id: 3,
                apps: vec![],
            })),
            &mut launcher,
            &mut hosts,
        );
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .revision,
            7
        );
        coord.handle_event(
            id,
            WorkstationEvent::Manage(Ok(Manage {
                revision: 8,
                generation: 7,
                request_id: 4,
                processes: vec![],
                peripherals: vec![],
                terminal: None,
            })),
            &mut launcher,
            &mut hosts,
        );
        assert_eq!(
            hosts
                .get(id)
                .unwrap()
                .native
                .work
                .as_ref()
                .unwrap()
                .revision,
            8
        );
        assert_eq!(coord.hosts[&id].latest_status, Some((7, 8)));

        // Delayed stale same-generation route replies/status and wrong-generation replies are
        // ignored without lowering the monotonic revision or overwriting newer snapshots.
        coord.handle_event(
            id,
            WorkstationEvent::Viewers(Ok(Viewers {
                revision: 4,
                generation: 7,
                request_id: 5,
                viewers: vec![ViewerEntry {
                    visit: 99,
                    role: WireRole::Viewer,
                    device: "StaleViewer".into(),
                    since_unix_ms: 1_700_000_000_000,
                }],
                invitees: None,
            })),
            &mut launcher,
            &mut hosts,
        );
        coord.handle_event(
            id,
            WorkstationEvent::Displays(Ok(Displays {
                revision: 7,
                generation: 7,
                request_id: 6,
                displays: vec![],
            })),
            &mut launcher,
            &mut hosts,
        );
        coord.handle_event(
            id,
            WorkstationEvent::Apps(Ok(Apps {
                revision: 99,
                generation: 8,
                request_id: 7,
                apps: vec![],
            })),
            &mut launcher,
            &mut hosts,
        );
        let mut stale_status = work_status(WorkPhase::Active, true);
        stale_status.generation = 7;
        stale_status.revision = 7;
        stale_status.ready = false;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(stale_status)),
            &mut launcher,
            &mut hosts,
        );
        {
            let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
            assert_eq!(work.revision, 8);
            assert_eq!(work.viewers.len(), 1);
            assert_eq!(work.viewers[0].visit_id, 42);
            assert_eq!(work.displays.len(), 1);
            assert_eq!(work.displays[0].width, 2560);
        }
        assert_eq!(coord.hosts[&id].latest_status, Some((7, 8)));

        // The very next session action uses the adopted revision with no manual status refresh.
        coord.dispatch_intent(
            id,
            WorkIntent::Start,
            &mut launcher,
            &mut hosts,
            client_display,
        );
        let pending = coord.hosts[&id]
            .pending_session_requests
            .values()
            .find(|pending| matches!(pending.action, SessionAction::Start {}))
            .expect("Start session request queued");
        assert_eq!(pending.expected_generation, 7);
        assert_eq!(pending.expected_revision, 8);
        coord.shutdown();
    }

    #[test]
    fn clipboard_files_picked_queue_until_route_ready_and_honor_revocation_and_refusal() {
        use nightjar_core::work_clipboard::Access as ClipboardAccess;
        use nightjar_core::work_connection::{
            ALPN, Error as WireError, loopback::LoopbackWorkServer,
        };
        use nightjar_core::work_video::Track;
        use std::time::Duration;

        let (mut hosts, id, identity) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        let client_display = ClientDisplay {
            width: 1920,
            height: 1080,
            refresh_millihz: 60_000,
            hdr: false,
        };
        let status = |revision: u64, clipboard_write: bool, files_write: bool| {
            let mut status = work_status(WorkPhase::Active, true);
            status.generation = 7;
            status.revision = revision;
            status.caller.clipboard_write = clipboard_write;
            status.caller.files_write = files_write;
            status.caller.clipboard_read = true;
            status.caller.files_read = true;
            status
        };
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status(3, true, true))),
            &mut launcher,
            &mut hosts,
        );
        let server = LoopbackWorkServer::bind(
            &identity,
            identity.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport("clip_queue_tok", 7, Duration::from_secs(5))
                .expect("accept");
            let raw = transport.receive().expect("initial video request");
            assert!(raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(5 | 6)));
            transport
                .respond(|srv, req_raw, send| -> Result<(), WireError> {
                    let verified = srv.receive("clip_queue_tok", 7, req_raw)?;
                    let track = Track {
                        window: 1,
                        incarnation: 1,
                        base: 1,
                        x: 0,
                        y: 0,
                        width: 1280,
                        height: 720,
                        scale_pct: 100,
                        video_width: 1280,
                        video_height: 720,
                        format: 0x0100,
                        colorspace: 1,
                        hdr: false,
                        packing: 0,
                        full_range: false,
                    };
                    let (_streams, reply) = verified.video([0xC4; 16], &[track], &[], None)?;
                    if !send(&reply) {
                        return Err(WireError::Unavailable);
                    }
                    Ok(())
                })
                .expect("initial video bind");
            let _ = done_rx.recv_timeout(Duration::from_secs(3));
            transport.close();
        });
        let ticket = AttachmentTicket {
            resume_binding: None,
            attachment_token: "clip_queue_tok".into(),
            generation: 7,
            role: WireRole::Control,
            scope: "desktop".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: port,
        };
        coord.register_pending_session_request_for_test(id, 1, SessionAction::Start {});
        coord.handle_event(
            id,
            WorkstationEvent::Session {
                request_id: 1,
                action: SessionAction::Start {},
                result: Ok(SessionReply::Ticket {
                    request_id: 1,
                    ticket,
                }),
            },
            &mut launcher,
            &mut hosts,
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && !coord
                .runtime
                .as_ref()
                .is_some_and(|rt| rt.has_host_video_tracks() && !rt.pending_video_negotiation())
        {
            let _ = coord.poll_runtime();
            std::thread::sleep(Duration::from_millis(5));
        }
        // Keep the runtime soft-suspended so the clipboard bind stays pending without an in-flight
        // RWBN packet, letting the queue pump exercise revocation/refusal deterministically.
        {
            let rt = coord.runtime.as_mut().unwrap();
            rt.handle_focus_loss(&mut coord.video_sink);
        }
        let active = coord.active_identity.clone().expect("attached");

        // Stale attachment epoch cannot queue a picker result onto the live attachment.
        let mut stale = active.clone();
        stale.attachment_epoch = stale.attachment_epoch.saturating_add(1);
        coord
            .files_worker
            .inject_event_for_test(WorkFilesWorkerEvent::ClipboardFilesPicked {
                identity: stale,
                operation_id: 699,
                paths: vec![PathBuf::from("/tmp/stale-clipboard-upload.bin")],
            });
        let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
        assert!(coord.pending_file_queue.is_empty());

        // An explicit selection queues while the upload route is still negotiating; the file is
        // never hashed or exported before `clipboard_file_upload_ready()`.
        let op_id = coord.alloc_file_op_id();
        coord.pending_file_ops.insert(
            op_id,
            ExpectedFileOp::ClipboardFilePicker {
                identity: active.clone(),
            },
        );
        coord.sync_clipboard_access(id, &hosts);
        coord
            .files_worker
            .inject_event_for_test(WorkFilesWorkerEvent::ClipboardFilesPicked {
                identity: active.clone(),
                operation_id: op_id,
                paths: vec![PathBuf::from("/definitely/not/a/real/clipboard-upload.bin")],
            });
        let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
        assert!(
            coord
                .runtime
                .as_ref()
                .unwrap()
                .clipboard_file_upload_negotiating()
        );
        assert!(
            !coord
                .runtime
                .as_ref()
                .unwrap()
                .clipboard_file_upload_ready()
        );
        assert_eq!(coord.pending_file_queue.len(), 1);
        assert!(matches!(
            coord.pending_file_queue.front(),
            Some(QueuedFileTransferOp::ClipboardUpload { identity, .. }) if identity == &active
        ));
        assert!(!coord.pending_file_ops.values().any(|op| matches!(
            op,
            ExpectedFileOp::ClipboardFilePicker { .. }
                | ExpectedFileOp::PrepareClipboardUpload { .. }
        )));
        assert!(coord.in_flight_file_prep_op.is_none());

        // Revoking either live grant cancels the queued selection loudly without reading it.
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status(4, false, true))),
            &mut launcher,
            &mut hosts,
        );
        let _ = coord.pump_file_transfer_queue(&mut launcher, &mut hosts);
        assert!(coord.pending_file_queue.is_empty());
        assert!(!coord.pending_file_ops.values().any(|op| matches!(
            op,
            ExpectedFileOp::ClipboardFilePicker { .. }
                | ExpectedFileOp::PrepareClipboardUpload { .. }
        )));
        assert!(coord.in_flight_file_prep_op.is_none());
        let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
        assert!(
            work.status_notice
                .as_deref()
                .is_some_and(|notice| notice.contains("revoked"))
        );

        // Restore grants, queue again, then emulate a host clipboard-route refusal clearing
        // `desired.clipboard`: the queued selection is dropped loudly, never silently exported.
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status(5, true, true))),
            &mut launcher,
            &mut hosts,
        );
        let op_id = coord.alloc_file_op_id();
        coord.pending_file_ops.insert(
            op_id,
            ExpectedFileOp::ClipboardFilePicker {
                identity: active.clone(),
            },
        );
        coord.sync_clipboard_access(id, &hosts);
        coord
            .files_worker
            .inject_event_for_test(WorkFilesWorkerEvent::ClipboardFilesPicked {
                identity: active.clone(),
                operation_id: op_id,
                paths: vec![PathBuf::from("/definitely/not/a/real/refused-upload.bin")],
            });
        let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
        assert_eq!(coord.pending_file_queue.len(), 1);
        assert!(
            coord
                .runtime
                .as_ref()
                .unwrap()
                .clipboard_file_upload_negotiating()
        );
        coord
            .runtime
            .as_mut()
            .unwrap()
            .sync_clipboard_grant(ClipboardAccess::default());
        assert!(
            !coord
                .runtime
                .as_ref()
                .unwrap()
                .clipboard_file_upload_negotiating()
        );
        let _ = coord.drain_intents(&mut launcher, &mut hosts, client_display);
        assert!(coord.pending_file_queue.is_empty());
        assert!(!coord.pending_file_ops.values().any(|op| matches!(
            op,
            ExpectedFileOp::ClipboardFilePicker { .. }
                | ExpectedFileOp::PrepareClipboardUpload { .. }
        )));
        assert!(coord.in_flight_file_prep_op.is_none());
        let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
        assert!(
            work.status_notice
                .as_deref()
                .is_some_and(|notice| notice.contains("unavailable"))
        );

        let _ = done_tx.send(());
        coord.shutdown();
        server_thread.join().unwrap();
    }

    #[test]
    fn viewer_list_updates_use_local_ticket_role_not_device_labels() {
        use nightjar_core::http::native_api::workstation::{ViewerEntry, Viewers};

        let (mut hosts, id, _) = setup_host(true);
        let mut coord = WorkCoordinator::new();
        let mut launcher = test_launcher();
        let mut status = work_status(WorkPhase::Active, true);
        status.generation = 7;
        status.revision = 3;
        coord.handle_event(
            id,
            WorkstationEvent::Status(Ok(status)),
            &mut launcher,
            &mut hosts,
        );
        if let Some(entry) = coord.hosts.get_mut(&id) {
            entry.extras.local_role = Some(WorkRole::Viewer);
        }
        if let Some(work) = hosts.get_mut(id).and_then(|h| h.native.work.as_mut()) {
            work.local_role = WorkRole::Viewer;
        }
        coord.handle_event(
            id,
            WorkstationEvent::Viewers(Ok(Viewers {
                revision: 3,
                generation: 7,
                request_id: 1,
                invitees: None,
                viewers: vec![
                    ViewerEntry {
                        visit: 41,
                        role: WireRole::Viewer,
                        device: "Shared label".into(),
                        since_unix_ms: 1_700_000_000_000,
                    },
                    ViewerEntry {
                        visit: 42,
                        role: WireRole::Viewer,
                        device: "Shared label".into(),
                        since_unix_ms: 1_700_000_005_000,
                    },
                ],
            })),
            &mut launcher,
            &mut hosts,
        );
        let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
        assert_eq!(work.local_role, WorkRole::Viewer);
        assert!(work.self_is_viewer());
        assert_eq!(work.viewers.len(), 2);
        assert!(work.viewers.iter().all(|viewer| !viewer.is_self));

        // Clearing the ticket role removes viewer identity even before the next status reply.
        coord.hosts.get_mut(&id).unwrap().extras.local_role = None;
        coord.reproject_from_extras(id, &mut hosts);
        let work = hosts.get(id).unwrap().native.work.as_ref().unwrap();
        assert!(!work.self_is_viewer());
        assert!(work.viewers.iter().all(|viewer| !viewer.is_self));
    }
}
