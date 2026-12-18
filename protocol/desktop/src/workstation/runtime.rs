//! Live Work session runtime binding an `AttachmentTicket`, TLS 1.3 ALPN
//! `rubylight-work/1` endpoint specification, `WindowController`,
//! [`MultiWindowManager`], `nightjar_core::work_*` channels, and
//! `nightjar_desktop_media::workstation` adapters.
//!
//! Enforces immediate frame clear, held-key release, and audio/clipboard
//! teardown on focus loss, `ReleaseInput` (`Ctrl+Alt+Shift+R`), disconnect,
//! handoff, connection loss, host end, or revocation.

use std::collections::BTreeMap;
use std::fs::File as FsFile;
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use nightjar_core::http::native_api::workstation::{
    AttachmentTicket, FileEntrySummary, PreparedUpload, WORK_ALPN, WorkRole as WireRole,
    WorkstationCapabilities,
};
use nightjar_core::http::{ClientIdentity, pem_decode_certificate};
use nightjar_core::video::Frame;
use nightjar_core::work_audio::{Block, Direction as AudioDirection, Error as AudioError};
use nightjar_core::work_clipboard::{
    Access as ClipboardAccess, Error as ClipboardError, FileEntry, OfferId,
};
use nightjar_core::work_connection::{
    Channels, Error as WireError, Event as ChannelEvent, Route, Service, WorkTlsConfig,
    connect as connect_work_channels,
};
use nightjar_core::work_files::{
    self, Direction as FileDirection, Pending as PendingFile, Transfer,
};
use nightjar_core::work_input::Error as InputError;
use nightjar_core::work_video::{
    self, Error as VideoError, Negotiation as VideoNegotiation, Picture, Track, Video,
};
use nightjar_core::work_webauthn::{CancelReason as WebAuthnCancelReason, Error as WebAuthnError};
use nightjar_desktop_config::strings::{en, trf};
use nightjar_desktop_media::workstation::{
    audio::{WorkAudioAdapter, WorkAudioSink, WorkMicSource},
    clipboard::{
        DesktopClipboardPayload, FileOfferState, PendingFileOffer, WorkClipboardAdapter,
        WorkClipboardBackend,
    },
    input::{TranslatedKey, TranslatedPen, WorkInputTranslator, is_sdl_pen_proximity_out},
    video::{NoopVideoSink, WorkVideoAdapter, WorkVideoSink},
};
use nightjar_desktop_ui::ui::work::{PresentationMode, TransferStatus, WorkFileTransfer};
use nightjar_policy::workstation::{
    AttachmentResponse, AttachmentResult, FrameStamp, InputId, LossReason, Phase, PresentationId,
    Role, Scope, WorkOffer,
    webauthn::CeremonyState,
    windows::{
        Error as WindowError, Incarnation, PointerAction, ReleaseReport, SurfaceFrame, SurfaceKey,
        SurfaceSnapshot, WindowController, WindowId,
    },
};
use sdl3_sys::everything::{SDL_Event, SDL_Keymod, SDL_Scancode};

use crate::config::HostRecord;

#[cfg(test)]
use super::files::publish_verified_download;
use super::files::{
    ManagedFileTransfer, PendingFileNegotiation, StagingReservation, StreamingSha256,
    TransferOrigin, cleanup_verified_staging_handle, clipboard_download_file,
    clipboard_upload_file, create_private_staging_file, direct_download_file, direct_upload_file,
    remove_staging_file,
};
use super::present::WindowedWorkVideoSink;
use super::webauthn::{
    WebAuthnOutbound, WorkWebAuthnBackend, WorkWebAuthnBridge, platform_webauthn_backend,
};
use super::windows::{
    MultiWindowManager, NativeWindowBackend, NativeWindowId, ReconcileReport, SdlWindowBackend,
};

/// Maximum automatic retries for transient `work_video` negotiation failures (`Denied`/`Conflict`/`Unavailable`)
/// before surfacing an explicit terminal video negotiation error without starving other channels (B1).
const MAX_VIDEO_NEGOTIATION_RETRIES: u8 = 2;

/// Validated TLS 1.3 ALPN `rubylight-work/1` endpoint specification bound to one
/// [`AttachmentTicket`] and paired host/client certificates.
///
/// Resumption and 0-RTT early data are always disabled; `Debug` redacts all
/// secret key and attachment token material.
#[derive(Clone)]
#[allow(dead_code)]
pub struct WorkTlsEndpoint {
    pub host_address: String,
    pub work_port: u16,
    pub alpn: String,
    pub generation: u64,
    pub role: Role,
    pub scope_label: String,
    pub tls_1_3_only: bool,
    pub resumption_disabled: bool,
    pub early_data_disabled: bool,
    pinned_host_cert_der: Vec<u8>,
    pinned_host_cert_sha256: [u8; 32],
    client_cert_der: Vec<u8>,
    client_key_pkcs8: Vec<u8>,
    attachment_token: String,
}

impl std::fmt::Debug for WorkTlsEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkTlsEndpoint")
            .field("host_address", &self.host_address)
            .field("work_port", &self.work_port)
            .field("alpn", &self.alpn)
            .field("generation", &self.generation)
            .field("role", &self.role)
            .field("tls_1_3_only", &self.tls_1_3_only)
            .field("resumption_disabled", &self.resumption_disabled)
            .field("early_data_disabled", &self.early_data_disabled)
            .finish_non_exhaustive()
    }
}

#[allow(dead_code)]
impl WorkTlsEndpoint {
    /// Validates `ticket`, decodes the paired host leaf certificate DER, and binds
    /// the client certificate/key from `identity` for TLS 1.3 ALPN `rubylight-work/1`.
    pub fn prepare(
        ticket: &AttachmentTicket,
        record: &HostRecord,
        identity: &ClientIdentity,
    ) -> Result<Self, String> {
        if ticket.work_alpn != WORK_ALPN {
            return Err(trf(
                "Unsupported Work ALPN ({0}); expected {1}.",
                &[&ticket.work_alpn, &WORK_ALPN],
            ));
        }
        if ticket.work_port == 0 {
            return Err(en("Attachment ticket named port 0.").to_owned());
        }
        if ticket.generation == 0 {
            return Err(en("Attachment ticket named generation 0.").to_owned());
        }
        if ticket.attachment_token.is_empty()
            || ticket.attachment_token.len() > 128
            || !ticket
                .attachment_token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(en("Attachment ticket carried an invalid attachment token.").to_owned());
        }
        let role = match ticket.role {
            WireRole::Control => Role::Control,
            WireRole::Viewer => Role::Viewer,
            WireRole::Unknown => {
                return Err(en("Attachment ticket carried an unknown Work role.").to_owned());
            }
        };
        let host_pem = record.server_certificate.as_deref().ok_or_else(|| {
            en("This PC is not paired with a pinned host certificate.").to_owned()
        })?;
        let pinned_host_cert_der = pem_decode_certificate(host_pem)
            .map_err(|e| trf("Invalid host certificate: {}", &[&e.to_string()]))?;
        if pinned_host_cert_der.is_empty() {
            return Err(en("Pinned host certificate is empty.").to_owned());
        }
        if record.address.trim().is_empty() {
            return Err(en("Paired PC has no address for Work TLS transport.").to_owned());
        }
        let mut cert_hasher = StreamingSha256::new();
        cert_hasher.update(&pinned_host_cert_der);
        let pinned_host_cert_sha256 = cert_hasher.finalize();
        Ok(Self {
            host_address: record.address.clone(),
            work_port: ticket.work_port,
            alpn: ticket.work_alpn.clone(),
            generation: ticket.generation,
            role,
            scope_label: ticket.scope.clone(),
            tls_1_3_only: true,
            resumption_disabled: true,
            early_data_disabled: true,
            pinned_host_cert_der,
            pinned_host_cert_sha256,
            client_cert_der: identity.certificate_der().to_vec(),
            client_key_pkcs8: identity.private_key_pkcs8().to_vec(),
            attachment_token: ticket.attachment_token.clone(),
        })
    }

    pub fn pinned_host_cert_der(&self) -> &[u8] {
        &self.pinned_host_cert_der
    }

    pub fn pinned_host_cert_sha256(&self) -> [u8; 32] {
        self.pinned_host_cert_sha256
    }

    pub fn client_cert_der(&self) -> &[u8] {
        &self.client_cert_der
    }

    pub fn client_key_pkcs8(&self) -> &[u8] {
        &self.client_key_pkcs8
    }

    pub fn attachment_token(&self) -> &str {
        &self.attachment_token
    }

    /// Builds a [`WorkTlsConfig`] ready to dial this endpoint over mutual-TLS 1.3
    /// with ALPN `rubylight-work/1`.
    pub fn to_tls_config(&self, identity: &ClientIdentity) -> WorkTlsConfig {
        WorkTlsConfig::new(
            self.host_address.clone(),
            self.work_port,
            self.pinned_host_cert_der.clone(),
            identity.clone(),
            self.attachment_token.clone(),
            self.generation,
            self.role,
        )
    }
}

/// Reason a local safety/privacy teardown ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeardownReason {
    FocusLoss,
    ReleaseInput,
    Disconnect,
    Handoff,
    ConnectionLost,
    HostEnded,
    Revoked(LossReason),
}

/// Audit summary returned whenever safety/privacy teardown executes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeardownReport {
    pub reason: TeardownReason,
    pub release: ReleaseReport,
    pub frames_cleared: bool,
    pub audio_torn_down: bool,
    pub clipboard_torn_down: bool,
    pub windows_destroyed: bool,
}

#[derive(Default)]
struct ActiveRoutes {
    playback: Option<Route>,
    microphone: Option<Route>,
    clipboard: Option<Route>,
    input: Option<Route>,
    input_surface: Option<SurfaceKey>,
    webauthn: Option<Route>,
}

impl ActiveRoutes {
    fn clear(&mut self) {
        self.playback = None;
        self.microphone = None;
        self.clipboard = None;
        self.input = None;
        self.input_surface = None;
        self.webauthn = None;
    }

    fn set(&mut self, route: Route, input_surface: Option<SurfaceKey>) {
        match route.service() {
            Service::Playback => self.playback = Some(route),
            Service::Microphone => self.microphone = Some(route),
            Service::Clipboard => self.clipboard = Some(route),
            Service::Input => {
                self.input = Some(route);
                self.input_surface = input_surface;
            }
            Service::WebAuthn => self.webauthn = Some(route),
        }
    }

    fn clear_matching(&mut self, route: &Route) {
        let slot = match route.service() {
            Service::Playback => &mut self.playback,
            Service::Microphone => &mut self.microphone,
            Service::Clipboard => &mut self.clipboard,
            Service::Input => {
                if self.input.as_ref() == Some(route) {
                    self.input = None;
                    self.input_surface = None;
                }
                return;
            }
            Service::WebAuthn => &mut self.webauthn,
        };
        if slot.as_ref() == Some(route) {
            *slot = None;
        }
    }
}

/// Desired vs confirmed Work channel state (H2) so negotiations serialize cleanly
/// (one `RWBN` in flight at a time) and automatically reconcile after presentation
/// receipts, replies, focus switches, and soft teardown.
#[derive(Clone, Debug, Default)]
struct DesiredChannels {
    video: bool,
    playback: bool,
    microphone: bool,
    clipboard: Option<(ClipboardAccess, bool)>,
    input: Option<SurfaceKey>,
    webauthn: bool,
}

struct PendingVideoNegotiation {
    revision: u64,
    request_gen: u64,
    negotiation: VideoNegotiation,
}

/// Verified committed download handle handed off from the SDL main thread to
/// `WorkFilesWorker` for non-blocking, handle-preserving atomic publication (B4 + M3).
pub struct PendingDownloadPublish {
    pub transfer_id: u64,
    pub handle: FsFile,
    pub staging_path: PathBuf,
    pub staging_reservation: Option<StagingReservation>,
    pub expected_sha256: [u8; 32],
    pub expected_size: u64,
    pub display_name: String,
    pub dest_dir: Option<PathBuf>,
    #[cfg(test)]
    pub force_cross_fs: bool,
    #[cfg(test)]
    pub on_chunk: Option<Box<dyn FnMut(u64) + Send>>,
}

/// Bridge ensuring `work_video::Video::present` records a `WindowController`
/// presentation receipt ONLY after `WindowedWorkVideoSink` actually decodes and
/// renders onto `MultiWindowManager` (B1).
struct NativePresentBridge<'a, B: NativeWindowBackend, S: WindowedWorkVideoSink> {
    sink: &'a mut S,
    windows: &'a mut MultiWindowManager<B>,
}

impl<B: NativeWindowBackend, S: WindowedWorkVideoSink> WorkVideoSink
    for NativePresentBridge<'_, B, S>
{
    fn present_frame(&mut self, surface: SurfaceKey, track: Track, frame: &Frame) -> bool {
        self.sink
            .present_frame_to_windows(surface, track, frame, self.windows)
    }

    fn clear_surface(&mut self, surface: SurfaceKey) {
        self.sink.clear_surface(surface);
        self.windows.clear_surface_frame(surface);
    }

    fn clear_all(&mut self) {
        self.sink.clear_all();
        self.windows.clear_all_frames();
    }
}

/// Preserved [`WindowController`] and eligible paused resumable transfers captured
/// on a clean disconnect or connection loss so a subsequent reconnect on the EXACT
/// same paired host identity, pinned host certificate, controller role, and
/// Workstation generation can resume interrupted transfers over `RWBN` kind `8` (B3).
pub struct DetachedWorkSession {
    pub host_id: u64,
    pub host_unique_id: String,
    pub pinned_host_cert_sha256: [u8; 32],
    pub generation: u64,
    pub role: Role,
    pub controller: WindowController,
    pub transfers: BTreeMap<u64, ManagedFileTransfer>,
    pub next_transfer_id: u64,
}

/// Magic prefix for host-to-Nightjar `RWVD` video datagram records carried on the
/// authenticated `rubylight-work/1` mTLS 1.3 stream (`ChannelEvent::Other`).
pub const RWVD_MAGIC: &[u8; 4] = b"RWVD";
/// Exact byte length of the `RWVD` video datagram header.
pub const RWVD_HEADER_LEN: usize = 32;
/// Wire version for `RWVD` video datagram records.
pub const RWVD_VERSION: u8 = 1;

/// Validated 32-byte `RWVD` video datagram header + sealed `RWVS` payload slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedRwvdRecord<'a> {
    pub generation: u64,
    pub window: u64,
    pub incarnation: u64,
    pub payload: &'a [u8],
}

/// Validates and parses a host-to-Nightjar `RWVD` video datagram record:
/// - `0..4`: `b"RWVD"`
/// - `4`: `1u8` (version)
/// - `5..8`: `[0u8; 3]` (reserved zeroes)
/// - `8..16`: `generation` (`u64` LE; nonzero and equal to `expected_generation`)
/// - `16..24`: `window` (`u64` LE; nonzero)
/// - `24..32`: `incarnation` (`u64` LE; nonzero)
/// - `32..`: non-empty sealed AES-GCM `RWVS`-keyed video datagram
pub fn parse_rwvd_record<'a>(
    bytes: &'a [u8],
    expected_generation: u64,
) -> Option<ParsedRwvdRecord<'a>> {
    if expected_generation == 0 || bytes.len() <= RWVD_HEADER_LEN {
        return None;
    }
    if &bytes[0..4] != RWVD_MAGIC || bytes[4] != RWVD_VERSION || bytes[5..8] != [0u8; 3] {
        return None;
    }
    let generation = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let window = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
    let incarnation = u64::from_le_bytes(bytes[24..32].try_into().ok()?);
    if generation == 0 || generation != expected_generation || window == 0 || incarnation == 0 {
        return None;
    }
    Some(ParsedRwvdRecord {
        generation,
        window,
        incarnation,
        payload: &bytes[RWVD_HEADER_LEN..],
    })
}

/// Live workstation session runtime bound to one exact [`AttachmentTicket`].
#[allow(dead_code)]
pub struct WorkSessionRuntime<B: NativeWindowBackend = SdlWindowBackend> {
    host_id: u64,
    host_unique_id: String,
    ticket: AttachmentTicket,
    endpoint: WorkTlsEndpoint,
    controller: WindowController,
    windows: MultiWindowManager<B>,
    channels: Option<Channels>,
    routes: ActiveRoutes,
    desired: DesiredChannels,
    soft_suspended: bool,
    /// H2: Set when video packets/frames were dropped while `soft_suspended`, so refocus
    /// triggers a fresh keyframe / video renegotiation cleanly.
    video_keyframe_needed_on_resume: bool,
    has_presented_frame: bool,
    confirmed_clipboard_access: Option<ClipboardAccess>,
    pending_clipboard_bind: Option<(ClipboardAccess, bool)>,
    last_observed_local_clipboard_seq: u64,
    local_outbound_sync_pending: bool,
    pending_service_bind: Option<Service>,
    pending_input_surface: Option<SurfaceKey>,
    pending_video: Option<PendingVideoNegotiation>,
    video: Option<Video>,
    video_revision: u64,
    video_request_gen: u64,
    video_retry_attempts: u8,
    video_terminal_error: Option<VideoError>,
    pending_video_error_notice: Option<&'static str>,
    video_workspace: bool,
    has_host_video_tracks: bool,
    authenticated_window_apps: BTreeMap<SurfaceKey, u64>,
    transfers: BTreeMap<u64, Transfer>,
    next_transfer_id: u64,
    pending_file: Option<PendingFileNegotiation>,
    active_transfer_id: Option<u64>,
    needs_transport_reset: bool,
    transport_failed: bool,
    pending_download_publishes: Vec<PendingDownloadPublish>,
    file_transfers: BTreeMap<u64, ManagedFileTransfer>,
    capabilities: WorkstationCapabilities,
    playback_granted: bool,
    mic_granted: bool,
    tablet_granted: bool,
    files_read_granted: bool,
    files_write_granted: bool,
    media_video: WorkVideoAdapter,
    media_audio: WorkAudioAdapter,
    media_clipboard: WorkClipboardAdapter,
    media_input: WorkInputTranslator,
    webauthn: WorkWebAuthnBridge,
    webauthn_granted: bool,
    webauthn_capability: bool,
    stamp: FrameStamp,
    started_at: Instant,
    active: bool,
    #[cfg(test)]
    drop_trace: Option<Arc<std::sync::Mutex<Vec<&'static str>>>>,
}

#[allow(dead_code)]
impl<B: NativeWindowBackend> WorkSessionRuntime<B> {
    /// Opens a live Work session runtime bound to `ticket`, validating the TLS 1.3
    /// ALPN `rubylight-work/1` endpoint and pinning the [`WindowController`] to the
    /// exact host-issued generation and role.
    pub fn open_from_ticket(
        host_id: u64,
        ticket: AttachmentTicket,
        record: &HostRecord,
        identity: &ClientIdentity,
        backend: B,
    ) -> Result<Self, String> {
        let endpoint = WorkTlsEndpoint::prepare(&ticket, record, identity)?;
        let presentation_raw = parse_presentation_id(&ticket.scope);
        let scope = Scope {
            presentation: PresentationId::new(presentation_raw),
            role: endpoint.role,
        };
        let mut controller = WindowController::new();
        controller.negotiate(WorkOffer::Compatible);
        let begin = controller.begin_attach(scope).map_err(|refusal| {
            trf(
                "Work session attach refused locally: {}",
                &[&format!("{refusal:?}")],
            )
        })?;
        let accepted = controller
            .receive_attachment(AttachmentResponse {
                request: begin.request.request,
                selection_revision: begin.request.selection_revision,
                result: AttachmentResult::Affirmative {
                    generation: ticket.generation,
                    isolation_verified: true,
                    scope,
                },
            })
            .map_err(|refusal| {
                trf(
                    "Work attachment rejected locally: {}",
                    &[&format!("{refusal:?}")],
                )
            })?;
        let stamp = FrameStamp {
            generation: accepted.generation,
            selection_revision: accepted.selection_revision,
            presentation: accepted.scope.presentation,
        };

        let initial_presentation = super::projection::presentation_mode_from_scope(&ticket.scope);
        Ok(Self {
            host_id,
            host_unique_id: record.unique_id.clone(),
            ticket,
            endpoint,
            controller,
            windows: MultiWindowManager::with_presentation(backend, initial_presentation),
            channels: None,
            routes: ActiveRoutes::default(),
            desired: DesiredChannels::default(),
            soft_suspended: false,
            video_keyframe_needed_on_resume: false,
            has_presented_frame: false,
            confirmed_clipboard_access: None,
            pending_clipboard_bind: None,
            last_observed_local_clipboard_seq: 0,
            local_outbound_sync_pending: false,
            pending_service_bind: None,
            pending_input_surface: None,
            pending_video: None,
            video: None,
            video_revision: 0,
            video_request_gen: 0,
            video_retry_attempts: 0,
            video_terminal_error: None,
            pending_video_error_notice: None,
            video_workspace: false,
            has_host_video_tracks: false,
            authenticated_window_apps: BTreeMap::new(),
            transfers: BTreeMap::new(),
            next_transfer_id: 1,
            pending_file: None,
            active_transfer_id: None,
            needs_transport_reset: false,
            transport_failed: false,
            pending_download_publishes: Vec::new(),
            file_transfers: BTreeMap::new(),
            capabilities: WorkstationCapabilities::default(),
            playback_granted: false,
            mic_granted: false,
            tablet_granted: false,
            files_read_granted: false,
            files_write_granted: false,
            media_video: WorkVideoAdapter::new(),
            media_audio: WorkAudioAdapter::new(),
            media_clipboard: WorkClipboardAdapter::new(),
            media_input: WorkInputTranslator::new(),
            webauthn: WorkWebAuthnBridge::new(record.name.clone(), platform_webauthn_backend()),
            webauthn_granted: false,
            webauthn_capability: false,
            stamp,
            started_at: Instant::now(),
            active: true,
            #[cfg(test)]
            drop_trace: None,
        })
    }

    /// Re-attaches a previously [`DetachedWorkSession`] (preserving its same
    /// [`WindowController`] and eligible paused resumable file transfers) ONLY when
    /// pairing identity, pinned host certificate, controller role, and Workstation
    /// generation match exactly (B3). Incompatible detached state is discarded
    /// immediately before connecting fresh.
    pub fn reattach_from_ticket(
        mut detached: DetachedWorkSession,
        ticket: AttachmentTicket,
        record: &HostRecord,
        identity: &ClientIdentity,
        backend: B,
    ) -> Result<Self, String> {
        let endpoint = WorkTlsEndpoint::prepare(&ticket, record, identity)?;
        let compatible = detached.host_unique_id == record.unique_id
            && detached.pinned_host_cert_sha256 == endpoint.pinned_host_cert_sha256()
            && detached.generation == ticket.generation
            && detached.role == Role::Control
            && endpoint.role == Role::Control;
        if !compatible {
            let host_id = detached.host_id;
            for transfer in detached.transfers.values_mut() {
                transfer.cancel();
            }
            drop(detached);
            return Self::connect_from_ticket(host_id, ticket, record, identity, backend);
        }
        let presentation_raw = parse_presentation_id(&ticket.scope);
        let scope = Scope {
            presentation: PresentationId::new(presentation_raw),
            role: endpoint.role,
        };
        let begin = detached.controller.begin_attach(scope).map_err(|refusal| {
            trf(
                "Work session reattach refused locally: {}",
                &[&format!("{refusal:?}")],
            )
        })?;
        let accepted = detached
            .controller
            .receive_attachment(AttachmentResponse {
                request: begin.request.request,
                selection_revision: begin.request.selection_revision,
                result: AttachmentResult::Affirmative {
                    generation: ticket.generation,
                    isolation_verified: true,
                    scope,
                },
            })
            .map_err(|refusal| {
                trf(
                    "Work reattachment rejected locally: {}",
                    &[&format!("{refusal:?}")],
                )
            })?;
        let stamp = FrameStamp {
            generation: accepted.generation,
            selection_revision: accepted.selection_revision,
            presentation: accepted.scope.presentation,
        };
        // Retain only eligible resumable transfers carrying a live `Transfer` handle.
        detached.transfers.retain(|_, t| t.transfer.is_some());
        let initial_presentation = super::projection::presentation_mode_from_scope(&ticket.scope);
        let mut runtime = Self {
            host_id: detached.host_id,
            host_unique_id: record.unique_id.clone(),
            ticket,
            endpoint,
            controller: detached.controller,
            windows: MultiWindowManager::with_presentation(backend, initial_presentation),
            channels: None,
            routes: ActiveRoutes::default(),
            desired: DesiredChannels::default(),
            soft_suspended: false,
            video_keyframe_needed_on_resume: false,
            has_presented_frame: false,
            confirmed_clipboard_access: None,
            pending_clipboard_bind: None,
            last_observed_local_clipboard_seq: 0,
            local_outbound_sync_pending: false,
            pending_service_bind: None,
            pending_input_surface: None,
            pending_video: None,
            video: None,
            video_revision: 0,
            video_request_gen: 0,
            video_retry_attempts: 0,
            video_terminal_error: None,
            pending_video_error_notice: None,
            video_workspace: false,
            has_host_video_tracks: false,
            authenticated_window_apps: BTreeMap::new(),
            transfers: BTreeMap::new(),
            next_transfer_id: detached.next_transfer_id.max(1),
            pending_file: None,
            active_transfer_id: None,
            needs_transport_reset: false,
            transport_failed: false,
            pending_download_publishes: Vec::new(),
            file_transfers: detached.transfers,
            capabilities: WorkstationCapabilities::default(),
            playback_granted: false,
            mic_granted: false,
            tablet_granted: false,
            files_read_granted: false,
            files_write_granted: false,
            media_video: WorkVideoAdapter::new(),
            media_audio: WorkAudioAdapter::new(),
            media_clipboard: WorkClipboardAdapter::new(),
            media_input: WorkInputTranslator::new(),
            webauthn: WorkWebAuthnBridge::new(record.name.clone(), platform_webauthn_backend()),
            webauthn_granted: false,
            webauthn_capability: false,
            stamp,
            started_at: Instant::now(),
            active: true,
            #[cfg(test)]
            drop_trace: None,
        };
        if let Err(err) = runtime.dial_and_attach(identity) {
            runtime.shutdown_now();
            return Err(err);
        }
        Ok(runtime)
    }

    /// Consumes a disconnected/connection-lost controller runtime and extracts its
    /// preserved [`WindowController`] + ONLY eligible paused resumable file transfers
    /// keyed to verified pairing and ownership continuity (B3).
    pub fn into_detached_session(mut self) -> Option<DetachedWorkSession> {
        if self.active
            || self.endpoint.role != Role::Control
            || self.controller.session().phase() != Phase::Detached
        {
            return None;
        }
        let mut transfers = std::mem::take(&mut self.file_transfers);
        // Drop completed, failed, or cancelled transfers so stale filenames never leak.
        transfers.retain(|_, t| t.transfer.is_some() && t.requires_fresh_consent);
        if transfers.is_empty() {
            return None;
        }
        let controller = std::mem::replace(&mut self.controller, WindowController::new());
        Some(DetachedWorkSession {
            host_id: self.host_id,
            host_unique_id: self.host_unique_id.clone(),
            pinned_host_cert_sha256: self.endpoint.pinned_host_cert_sha256(),
            generation: self.stamp.generation,
            role: self.endpoint.role,
            controller,
            transfers,
            next_transfer_id: self.next_transfer_id,
        })
    }

    /// Opens a Work session runtime from `ticket` and immediately dials the
    /// paired host's mutual-TLS 1.3 ALPN `rubylight-work/1` endpoint, attaching
    /// the live [`Channels`] and starting authenticated `work_video` negotiation.
    /// On dial failure, tears down locally and returns a truthful error without
    /// falling back to GameStream.
    pub fn connect_from_ticket(
        host_id: u64,
        ticket: AttachmentTicket,
        record: &HostRecord,
        identity: &ClientIdentity,
        backend: B,
    ) -> Result<Self, String> {
        let mut runtime = Self::open_from_ticket(host_id, ticket, record, identity, backend)?;
        if let Err(err) = runtime.dial_and_attach(identity) {
            runtime.shutdown_now();
            return Err(err);
        }
        Ok(runtime)
    }

    /// Dials the validated mutual-TLS 1.3 ALPN `rubylight-work/1` endpoint,
    /// attaches the resulting [`Channels`], and initiates real `work_video`
    /// negotiation (`RWBN` kind 5/6) so authenticated tracks and `RWVD` decryptors
    /// come live immediately (B1).
    pub fn dial_and_attach(&mut self, identity: &ClientIdentity) -> Result<(), String> {
        let config = self.endpoint.to_tls_config(identity);
        let channels = connect_work_channels(&config, &self.controller, self.stamp)
            .map_err(|err| trf("Work TLS 1.3 connection failed: {}", &[&err.to_string()]))?;
        self.attach_channels(channels);
        self.video_request_gen = self.video_request_gen.saturating_add(1).max(1);
        self.video_retry_attempts = 0;
        self.video_terminal_error = None;
        self.pending_video_error_notice = None;
        self.desired.video = true;
        self.begin_video_negotiation()
            .map_err(|err| trf("Work video negotiation failed: {}", &[&format!("{err:?}")]))?;
        Ok(())
    }

    pub fn host_id(&self) -> u64 {
        self.host_id
    }

    pub fn ticket(&self) -> &AttachmentTicket {
        &self.ticket
    }

    pub fn endpoint(&self) -> &WorkTlsEndpoint {
        &self.endpoint
    }

    pub fn stamp(&self) -> FrameStamp {
        self.stamp
    }

    pub fn phase(&self) -> Phase {
        self.controller.session().phase()
    }

    pub fn is_active(&self) -> bool {
        self.active && self.phase() == Phase::Attached
    }

    pub fn has_live_channels(&self) -> bool {
        self.channels.is_some()
    }

    pub fn controller(&self) -> &WindowController {
        &self.controller
    }

    pub fn controller_mut(&mut self) -> &mut WindowController {
        &mut self.controller
    }

    pub fn windows(&self) -> &MultiWindowManager<B> {
        &self.windows
    }

    pub fn windows_mut(&mut self) -> &mut MultiWindowManager<B> {
        &mut self.windows
    }

    pub fn media_video(&self) -> &WorkVideoAdapter {
        &self.media_video
    }

    pub fn media_video_mut(&mut self) -> &mut WorkVideoAdapter {
        &mut self.media_video
    }

    pub fn media_audio(&self) -> &WorkAudioAdapter {
        &self.media_audio
    }

    pub fn media_audio_mut(&mut self) -> &mut WorkAudioAdapter {
        &mut self.media_audio
    }

    pub fn media_clipboard(&self) -> &WorkClipboardAdapter {
        &self.media_clipboard
    }

    pub fn media_clipboard_mut(&mut self) -> &mut WorkClipboardAdapter {
        &mut self.media_clipboard
    }

    pub fn media_input(&self) -> &WorkInputTranslator {
        &self.media_input
    }

    pub fn media_input_mut(&mut self) -> &mut WorkInputTranslator {
        &mut self.media_input
    }

    pub fn webauthn_state(&self) -> &CeremonyState {
        self.webauthn.state()
    }

    pub fn has_webauthn_route(&self) -> bool {
        self.routes.webauthn.is_some()
    }

    pub fn has_input_route(&self) -> bool {
        self.routes.input.is_some()
    }

    pub fn input_surface(&self) -> Option<SurfaceKey> {
        self.routes.input_surface
    }

    pub fn has_microphone_route(&self) -> bool {
        self.routes.microphone.is_some()
    }

    pub fn has_video_receiver(&self) -> bool {
        self.video.is_some()
    }

    pub fn has_host_video_tracks(&self) -> bool {
        self.has_host_video_tracks
    }

    pub fn has_authenticated_app_tracks(&self) -> bool {
        !self.authenticated_window_apps.is_empty()
    }

    pub fn video_retry_attempts(&self) -> u8 {
        self.video_retry_attempts
    }

    #[cfg(test)]
    pub(crate) fn video_request_gen(&self) -> u64 {
        self.video_request_gen
    }

    #[cfg(test)]
    pub(crate) fn set_drop_trace_for_test(
        &mut self,
        trace: Arc<std::sync::Mutex<Vec<&'static str>>>,
    ) {
        self.drop_trace = Some(trace);
    }

    pub fn pending_video_negotiation(&self) -> bool {
        self.pending_video.is_some()
    }

    pub fn desired_video(&self) -> bool {
        self.desired.video
    }

    pub fn video_negotiation_error(&self) -> Option<VideoError> {
        self.video_terminal_error
    }

    pub fn take_video_negotiation_notice(&mut self) -> Option<&'static str> {
        self.pending_video_error_notice.take()
    }

    pub fn is_soft_suspended(&self) -> bool {
        self.soft_suspended
    }

    pub fn has_presented_frame(&self) -> bool {
        self.has_presented_frame
    }

    pub fn confirmed_clipboard_access(&self) -> Option<ClipboardAccess> {
        self.confirmed_clipboard_access
    }

    pub fn authenticated_app_for_surface(&self, surface: SurfaceKey) -> Option<u64> {
        self.authenticated_window_apps.get(&surface).copied()
    }

    pub fn has_active_file_transfer(&self) -> bool {
        self.active_transfer_id.is_some() || self.pending_file.is_some()
    }

    pub fn needs_transport_reset(&self) -> bool {
        self.needs_transport_reset
    }

    pub fn has_transport_failed(&self) -> bool {
        self.transport_failed
    }

    /// Drains verified download handles ready for off-thread atomic publication on `WorkFilesWorker` (B4 + M3).
    pub fn take_pending_download_publishes(&mut self) -> Vec<PendingDownloadPublish> {
        std::mem::take(&mut self.pending_download_publishes)
    }

    #[cfg(test)]
    pub(crate) fn stage_pending_download_publish_for_test(
        &mut self,
        publish: PendingDownloadPublish,
    ) {
        self.file_transfers.insert(
            publish.transfer_id,
            ManagedFileTransfer {
                transfer_id: publish.transfer_id,
                display_name: publish.display_name.clone(),
                origin: TransferOrigin::DirectDownload,
                wire_file: work_files::File {
                    direction: FileDirection::Download,
                    share: 1,
                    source: 1,
                    version: 1,
                    destination: 1,
                    size: publish.expected_size,
                    sha256: publish.expected_sha256,
                },
                transfer: None,
                staging_path: None,
                staging_reservation: None,
                download_dest_dir: None,
                status: TransferStatus::VerifyingIntegrity,
                bytes_done: publish.expected_size,
                bytes_total: publish.expected_size,
                awaiting_ack: false,
                awaiting_commit: false,
                publishing_in_background: true,
                pending_download_ack: None,
                user_paused: false,
                requires_fresh_consent: false,
                integrity_verified: false,
                detail: None,
            },
        );
        self.pending_download_publishes.push(publish);
    }

    /// Synchronizes live `files_read` / `files_write` grants for resumable transfer checks (B3).
    pub fn sync_file_grants(&mut self, files_read: bool, files_write: bool) {
        self.files_read_granted = self.endpoint.role == Role::Control && files_read;
        self.files_write_granted = self.endpoint.role == Role::Control && files_write;
    }

    pub fn capabilities(&self) -> WorkstationCapabilities {
        self.capabilities
    }

    /// Updates host-advertised [`WorkstationCapabilities`] across `Channels`,
    /// clipboard image gating, pen/stylus lift safety, and microphone policy.
    pub fn set_capabilities(&mut self, capabilities: WorkstationCapabilities) {
        let had_pen = self.capabilities.pen_input;
        let prev_clip_img = self.capabilities.clipboard_image;
        self.capabilities = capabilities;
        if let Some(channels) = self.channels.as_mut() {
            channels.set_capabilities(capabilities);
        }
        self.media_clipboard
            .set_clipboard_image_capability(capabilities.clipboard_image);
        if had_pen && !capabilities.pen_input {
            self.release_active_pen();
        }
        if prev_clip_img != capabilities.clipboard_image
            && let Some((access, _)) = self.desired.clipboard
        {
            self.desired.clipboard = Some((access, capabilities.clipboard_image));
        }
        self.sync_microphone_channel();
        self.reconcile_channels();
    }

    /// Synchronizes live peripheral grants (`Playback`, `Microphone`, `Tablet`) from
    /// host `Status`/`Manage` updates, negotiating or stopping channels immediately.
    pub fn sync_peripheral_grants(
        &mut self,
        playback_granted: bool,
        mic_granted: bool,
        tablet_granted: bool,
    ) {
        self.playback_granted = playback_granted;
        self.mic_granted = mic_granted;
        if self.tablet_granted && !tablet_granted {
            self.release_active_pen();
        }
        self.tablet_granted = tablet_granted;
        self.desired.playback = self.is_active() && playback_granted;
        if !playback_granted {
            self.media_audio.set_playback_enabled(false);
            self.controller
                .stop_audio(nightjar_policy::workstation::AudioDirection::Playback);
            self.routes.playback = None;
            self.sync_channels();
        }
        self.sync_microphone_channel();
        self.reconcile_channels();
    }

    fn sync_microphone_channel(&mut self) {
        let allowed = self.is_active()
            && self.endpoint.role == Role::Control
            && self.mic_granted
            && self.capabilities.microphone;
        self.desired.microphone = allowed;
        if !allowed {
            self.media_audio.set_mic_enabled(false);
            self.controller
                .stop_audio(nightjar_policy::workstation::AudioDirection::Microphone);
            self.routes.microphone = None;
            self.sync_channels();
        }
    }

    /// Synchronously applies a user mute/unmute toggle on `mic_source` and
    /// adapter buffers (H6): mute immediately stops capture and zeroizes all
    /// staged/ring PCM; unmute revalidates active session, controller role,
    /// capability, grant, host attachment, and live microphone route.
    pub fn set_microphone_muted<M: WorkMicSource + ?Sized>(
        &mut self,
        mic_source: &mut M,
        muted: bool,
        mic_attached: bool,
    ) -> Result<bool, String> {
        if muted {
            self.media_audio.set_mic_muted_with_source(mic_source, true);
            return Ok(true);
        }
        let allowed = self.is_active()
            && self.endpoint.role == Role::Control
            && self.capabilities.microphone
            && self.mic_granted
            && mic_attached
            && self.routes.microphone.is_some();
        if !allowed {
            self.media_audio.set_mic_muted_with_source(mic_source, true);
            return Err(
                en("Microphone cannot be unmuted until active controller consent, capability, and host attachment are live.")
                    .to_owned(),
            );
        }
        // H6: Explicitly restore `mic_enabled = true` before unmuting so `mute -> poll -> unmute`
        // resumes live microphone capture immediately!
        self.media_audio.set_mic_enabled(true);
        self.media_audio
            .set_mic_muted_with_source(mic_source, false);
        Ok(false)
    }

    /// Emits a clean zero-pressure pen-lift on the active input route if pen contact is held (H3).
    pub fn release_active_pen(&mut self) {
        let lift = self.media_input.take_pen_lift_sample();
        if let (Some(channels), Some(route)) = (self.channels.as_mut(), self.routes.input.as_ref())
        {
            if channels.pen_held(route) {
                let _ = channels.release_pen(&mut self.controller, route);
            } else if let Some(sample) = lift {
                let _ = channels.send_pen(&mut self.controller, route, sample);
            }
        }
    }

    pub fn set_webauthn_backend(&mut self, backend: Arc<dyn WorkWebAuthnBackend>) {
        self.webauthn.set_backend(backend);
    }

    /// Binds an established `nightjar_core::work_connection::Channels` (opened over
    /// TLS 1.3 ALPN `rubylight-work/1`) into this session runtime.
    #[allow(dead_code)]
    pub fn attach_channels(&mut self, mut channels: Channels) {
        channels.set_capabilities(self.capabilities);
        if let Some(mut old) = self.channels.replace(channels) {
            old.close(&mut self.controller);
        }
        self.routes.clear();
        self.confirmed_clipboard_access = None;
        self.pending_clipboard_bind = None;
        self.pending_service_bind = None;
        self.pending_input_surface = None;
        self.pending_video = None;
        self.pending_file = None;
        self.transport_failed = false;
    }

    /// Binds a negotiated `nightjar_core::work_video::Video` receiver into this runtime.
    #[allow(dead_code)]
    pub fn attach_video(&mut self, video: Video) {
        self.video = Some(video);
        self.has_host_video_tracks = true;
    }

    /// Returns true if any `RWBN` negotiation or blocking interleaved clipboard
    /// write is currently in flight on the transport (H2 + H4).
    pub fn has_in_flight_rwbn(&mut self) -> bool {
        self.pending_video.is_some()
            || self.pending_file.is_some()
            || self.pending_service_bind.is_some()
            || self.channels.as_mut().is_some_and(|c| {
                c.transport().awaiting_reply() || c.transport().clipboard_write_pending()
            })
    }

    /// Negotiates a fresh authenticated `work_video` track set (`RWBN` kind 5/6)
    /// against the host listener (B1). Caller must have no `Service::Input` bound
    /// and no other `RWBN` in flight.
    fn begin_video_negotiation(&mut self) -> Result<(), VideoError> {
        if !self.is_active() || self.routes.input.is_some() || self.has_in_flight_rwbn() {
            return Err(VideoError::Conflict);
        }
        let next_rev = self.video_revision.saturating_add(1).max(1);
        let pending = work_video::Pending::new(&mut self.controller, self.stamp, next_rev)?;
        let workspace = self.video_workspace;
        let Some(channels) = self.channels.as_mut() else {
            return Err(VideoError::Unavailable);
        };
        let tls = channels
            .transport()
            .binding()
            .map_err(|_| VideoError::Unavailable)?;
        let (negotiation, bytes) = pending.negotiate(&self.controller, tls, workspace)?;
        if channels.transport().send(&bytes).is_err() {
            self.transport_failed = true;
            return Err(VideoError::Unavailable);
        }
        self.pending_video = Some(PendingVideoNegotiation {
            revision: next_rev,
            request_gen: self.video_request_gen.max(1),
            negotiation,
        });
        // B1: Keep `self.desired.video = true` until host replies `Ok(...)` so rejected or
        // interrupted video negotiation never silently drops the desired video request!
        Ok(())
    }

    fn stop_input_route(&mut self) {
        self.release_active_pen();
        self.routes.input_surface = None;
        if let Some(route) = self.routes.input.take()
            && let Some(channels) = self.channels.as_mut()
            && channels.stop(&mut self.controller, &route).is_err()
        {
            self.transport_failed = true;
        }
    }

    /// Requests a fresh host-authenticated `work_video` layout/track subscription
    /// (`RWBN` kind 5/6) after display geometry, app launch/close/transfer, or presentation
    /// changes (B1). Retires `Service::Input` first to satisfy host `listener.rs:551`.
    pub fn request_video_renegotiation(&mut self) {
        if !self.is_active() || self.channels.is_none() {
            return;
        }
        self.video_request_gen = self.video_request_gen.saturating_add(1).max(1);
        self.video_retry_attempts = 0;
        self.video_terminal_error = None;
        self.pending_video_error_notice = None;
        self.desired.video = true;
        if self.routes.input.is_some() {
            self.stop_input_route();
            if self.transport_failed {
                return;
            }
        }
        self.reconcile_channels();
    }

    /// Consumes a host `RWBN` kind 5/6 video reply, installs the authenticated
    /// tracks into `WindowController`, reconciles native windows (releasing overlay GUI
    /// textures BEFORE any renderer destruction, H1, and clearing all surfaces if empty),
    /// and retries or surfaces explicit failure on rejection instead of dropping `desired.video` (B1).
    fn handle_video_negotiation_reply_with_hook<S: WindowedWorkVideoSink>(
        &mut self,
        reply: &[u8],
        sink: &mut S,
        before_destroy: impl FnMut(&[NativeWindowId]),
    ) -> bool {
        let Some(pending) = self.pending_video.take() else {
            return false;
        };
        let accept_result = {
            let Some(channels) = self.channels.as_mut() else {
                return false;
            };
            match channels.transport().binding() {
                Ok(tls) => pending.negotiation.accept(&mut self.controller, tls, reply),
                Err(_) => Err(VideoError::Unavailable),
            }
        };
        match accept_result {
            Ok((video, _release_report)) => {
                self.video = Some(video);
                self.video_revision = pending.revision;
                self.video_retry_attempts = 0;
                self.video_terminal_error = None;
                self.pending_video_error_notice = None;
                self.video_keyframe_needed_on_resume = false;
                if pending.request_gen >= self.video_request_gen {
                    self.desired.video = false;
                }
                self.has_host_video_tracks = true;
                self.authenticated_window_apps.clear();
                let _ = self
                    .windows
                    .sync_from_controller_with_hook(&self.controller, before_destroy);
                if self.soft_suspended {
                    // H2: If a previously in-flight video reply arrived while soft-suspended,
                    // keep windows cleared and mark every surface as needing a fresh keyframe!
                    self.media_video.clear_all(sink);
                    self.windows.clear_all_frames();
                    self.mark_all_surfaces_idr_needed(None);
                    self.video_keyframe_needed_on_resume = true;
                } else if let Some(applied) = self.controller.snapshot() {
                    if applied.surfaces.is_empty() {
                        self.media_video.clear_all(sink);
                    } else {
                        let live: Vec<SurfaceKey> =
                            applied.surfaces.iter().map(|s| s.key).collect();
                        self.media_video.retain_surfaces(&live, sink);
                    }
                    if self.endpoint.role == Role::Control
                        && self
                            .desired
                            .input
                            .is_none_or(|key| !applied.surfaces.iter().any(|s| s.key == key))
                    {
                        self.desired.input = applied.focused;
                    }
                } else {
                    self.media_video.clear_all(sink);
                }
                self.refresh_authenticated_window_apps();
                self.reconcile_channels();
                true
            }
            Err(err) => {
                // B1: Preserve `self.desired.video = true`; retry wire refusals / transient
                // failures up to MAX_VIDEO_NEGOTIATION_RETRIES (wire REFUSED maps to `Denied`),
                // then surface explicit terminal error without starving other channels.
                self.desired.video = true;
                if matches!(
                    err,
                    VideoError::Denied | VideoError::Conflict | VideoError::Unavailable
                ) && self.video_retry_attempts < MAX_VIDEO_NEGOTIATION_RETRIES
                {
                    self.video_retry_attempts = self.video_retry_attempts.saturating_add(1);
                } else {
                    self.video_terminal_error = Some(err);
                    self.pending_video_error_notice = Some(en(
                        "Workstation video negotiation was rejected by the host.",
                    ));
                }
                self.reconcile_channels();
                false
            }
        }
    }

    fn refresh_authenticated_window_apps(&mut self) {
        let Some(video) = self.video.as_ref() else {
            return;
        };
        let Ok((_, scene)) = video.workspace_scene(&self.controller) else {
            return;
        };
        let Some(snapshot) = self.controller.snapshot() else {
            return;
        };
        let mut keys: Vec<SurfaceKey> = snapshot.surfaces.iter().map(|s| s.key).collect();
        keys.sort();
        if keys.len() == scene.applications.len() {
            self.authenticated_window_apps.clear();
            for (key, app) in keys.into_iter().zip(scene.applications.iter()) {
                self.authenticated_window_apps.insert(key, app.id);
            }
        }
    }

    /// Serializes single-in-flight `RWBN` negotiations between desired and confirmed
    /// channel state (H2). Safe to invoke after presentation receipts, replies, focus
    /// changes, grant updates, and soft teardown recovery.
    pub fn reconcile_channels(&mut self) {
        if !self.is_active() || self.channels.is_none() || self.transport_failed {
            return;
        }
        if self.has_in_flight_rwbn() {
            return;
        }

        // H2: While soft-teardown (focus loss or local input release) is active, NEVER start
        // video negotiation or reopen input, playback, microphone, clipboard, or WebAuthn
        // channels until explicit refocus!
        if self.soft_suspended {
            return;
        }

        // 1. Video renegotiation takes priority (requires Service::Input retired first).
        if self.desired.video && self.video_terminal_error.is_none() {
            if self.routes.input.is_some() {
                self.stop_input_route();
                if self.transport_failed {
                    return;
                }
            }
            if self.begin_video_negotiation().is_ok() {
                return;
            }
        }

        // 2. Focused-surface input route (controller-only).
        if self.endpoint.role == Role::Control
            && let Some(target) = self.desired.input
            && self.routes.input_surface != Some(target)
        {
            if self.routes.input.is_some() {
                self.stop_input_route();
                if self.transport_failed {
                    return;
                }
                let _ = self.windows.focus_surface(&mut self.controller, target);
            }
            if self.begin_input(target).is_ok() {
                return;
            }
        }

        // 3. Playback audio route.
        if self.desired.playback
            && self.routes.playback.is_none()
            && self.begin_audio(AudioDirection::Playback).is_ok()
        {
            return;
        }

        // 4. Isolated microphone route (controller-only).
        if self.desired.microphone
            && self.endpoint.role == Role::Control
            && self.routes.microphone.is_none()
            && self.begin_audio(AudioDirection::Microphone).is_ok()
        {
            return;
        }

        // 5. Clipboard route (controller-only).
        if let Some((access, interleaved)) = self.desired.clipboard
            && (access.read || access.write)
            && self.routes.clipboard.is_none()
            && self.begin_clipboard(access, interleaved).is_ok()
        {
            return;
        }

        // 6. WebAuthn security key route (controller-only).
        if self.desired.webauthn
            && self.endpoint.role == Role::Control
            && self.routes.webauthn.is_none()
        {
            let _ = self.begin_webauthn();
        }
    }

    /// Registers an active `nightjar_core::work_files::Transfer` by transfer id.
    #[allow(dead_code)]
    pub fn register_transfer(&mut self, transfer_id: u64, transfer: Transfer) {
        self.transfers.insert(transfer_id, transfer);
    }

    /// Reconciles a new host [`SurfaceSnapshot`] across `WindowController`,
    /// `MultiWindowManager`, and `WorkVideoAdapter`. Empty inventories clear
    /// all previous surfaces and cached video frames cleanly (B1).
    pub fn reconcile_snapshot<S: WorkVideoSink>(
        &mut self,
        snapshot: SurfaceSnapshot,
        sink: &mut S,
    ) -> Result<ReconcileReport, WindowError> {
        self.reconcile_snapshot_with_hook(snapshot, sink, |_| {})
    }

    /// Reconciles a new host [`SurfaceSnapshot`], invoking `before_destroy` STRICTLY BEFORE
    /// destroying any managed window or SDL renderer (H1).
    pub fn reconcile_snapshot_with_hook<S: WorkVideoSink>(
        &mut self,
        snapshot: SurfaceSnapshot,
        sink: &mut S,
        before_destroy: impl FnMut(&[NativeWindowId]),
    ) -> Result<ReconcileReport, WindowError> {
        let report = self.windows.reconcile_snapshot_with_hook(
            &mut self.controller,
            snapshot,
            before_destroy,
        )?;
        if let Some(applied) = self.controller.snapshot() {
            if applied.surfaces.is_empty() {
                self.media_video.clear_all(sink);
            } else {
                let live: Vec<SurfaceKey> = applied.surfaces.iter().map(|s| s.key).collect();
                self.media_video.retain_surfaces(&live, sink);
            }
        } else {
            self.media_video.clear_all(sink);
        }
        self.sync_channels();
        Ok(report)
    }

    /// Accepts a presented frame for one surface and advances `WindowController`.
    pub fn accept_surface_frame(&mut self, frame: SurfaceFrame) -> Result<(), WindowError> {
        self.windows
            .accept_surface_frame(&mut self.controller, frame)?;
        self.has_presented_frame = true;
        self.reconcile_channels();
        Ok(())
    }

    /// Decodes and renders an authenticated `work_video::Picture` onto native
    /// managed windows BEFORE `work_video::Video::present` records a presentation
    /// receipt on `WindowController` (B1). Never fabricates a receipt when
    /// decode or presentation fails.
    pub fn present_video_picture<S: WindowedWorkVideoSink>(
        &mut self,
        picture: Picture,
        sink: &mut S,
    ) -> Result<(), VideoError> {
        if self.soft_suspended {
            // H2: Drop incoming decoded video frames while soft-suspended so cleared windows
            // are never repainted after focus loss, and demand a fresh keyframe on resume!
            self.media_video.mark_idr_needed(picture.surface());
            self.video_keyframe_needed_on_resume = true;
            return Ok(());
        }
        let Some(video) = self.video.as_mut() else {
            return Err(VideoError::Unavailable);
        };
        let surface = picture.surface();
        let revision = picture.revision();
        {
            let mut bridge = NativePresentBridge {
                sink,
                windows: &mut self.windows,
            };
            self.media_video
                .present_picture(video, &mut self.controller, picture, &mut bridge)?;
        }
        self.windows.mark_presented_revision(surface, revision);
        self.has_presented_frame = true;
        self.refresh_authenticated_window_apps();
        self.reconcile_channels();
        Ok(())
    }

    /// Switches presentation mode seamlessly (`Desktop` <-> `AppWindows` <-> `SingleMonitor`)
    /// without ending the Work session.
    pub fn switch_presentation(&mut self, mode: PresentationMode) {
        self.windows.set_presentation_mode(mode);
    }

    /// Commits a host-confirmed `SessionAction::SwitchPresentation` reply, synchronizing BOTH
    /// the cached attachment ticket/endpoint scope AND the multi-window presentation mode (B5).
    pub fn apply_confirmed_presentation_switch(
        &mut self,
        mode: PresentationMode,
        ticket: AttachmentTicket,
    ) {
        self.endpoint.scope_label = ticket.scope.clone();
        self.ticket = ticket;
        self.windows.set_presentation_mode(mode);
    }

    /// Requests audio binding (Playback or Microphone) on the live TLS `Channels`.
    #[allow(dead_code)]
    pub fn begin_audio(&mut self, direction: AudioDirection) -> Result<(), AudioError> {
        if self.has_in_flight_rwbn() {
            return Err(AudioError::Conflict);
        }
        let Some(channels) = self.channels.as_mut() else {
            return Err(AudioError::Unavailable);
        };
        channels.begin_audio(&mut self.controller, direction)?;
        self.pending_service_bind = Some(match direction {
            AudioDirection::Playback => Service::Playback,
            AudioDirection::Microphone => Service::Microphone,
        });
        Ok(())
    }

    /// Requests clipboard binding on the live TLS `Channels` with host-bounded `access`.
    #[allow(dead_code)]
    pub fn begin_clipboard(
        &mut self,
        access: ClipboardAccess,
        interleaved: bool,
    ) -> Result<(), ClipboardError> {
        if self.has_in_flight_rwbn() {
            return Err(ClipboardError::Conflict);
        }
        let Some(channels) = self.channels.as_mut() else {
            return Err(ClipboardError::Unavailable);
        };
        let baseline = self.media_clipboard.current_revision();
        if interleaved {
            channels.begin_interleaved_clipboard(&mut self.controller, access, baseline)?;
        } else {
            channels.begin_clipboard(&mut self.controller, access, baseline)?;
        }
        self.pending_service_bind = Some(Service::Clipboard);
        // H5: Snapshot the exact permissions & interleaved mode sent in this pending bind!
        self.pending_clipboard_bind = Some((access, interleaved));
        self.media_clipboard.set_access(access);
        Ok(())
    }

    /// Requests focused-surface input binding on the live TLS `Channels`.
    #[allow(dead_code)]
    pub fn begin_input(&mut self, surface: SurfaceKey) -> Result<(), InputError> {
        if self.has_in_flight_rwbn() {
            return Err(InputError::Conflict);
        }
        let Some(channels) = self.channels.as_mut() else {
            return Err(InputError::Unavailable);
        };
        channels.begin_input(&mut self.controller, surface)?;
        self.pending_service_bind = Some(Service::Input);
        self.pending_input_surface = Some(surface);
        Ok(())
    }

    /// Requests controller-only `Service::WebAuthn` (`RWWA` v1) channel binding
    /// on the live TLS `Channels`. Requires `Role::Control`, a live
    /// `security_key` peripheral grant, and verified host `capabilities.security_key`.
    pub fn begin_webauthn(&mut self) -> Result<(), WebAuthnError> {
        if self.endpoint.role != Role::Control
            || !self.webauthn_granted
            || !self.webauthn_capability
        {
            return Err(WebAuthnError::Denied);
        }
        if self.has_in_flight_rwbn() {
            return Err(WebAuthnError::Conflict);
        }
        let Some(channels) = self.channels.as_mut() else {
            return Err(WebAuthnError::Unavailable);
        };
        channels.begin_webauthn(&mut self.controller)?;
        self.pending_service_bind = Some(Service::WebAuthn);
        Ok(())
    }

    /// Synchronizes live `security_key` grant and host capability flags.
    /// Negotiates `Service::WebAuthn` when `Role::Control` + `granted` + `capability`
    /// are all active; revoking either immediately cancels any in-flight ceremony,
    /// clears the banner, and stops `Service::WebAuthn`.
    pub fn sync_webauthn_policy(&mut self, granted: bool, capability: bool) {
        self.webauthn_granted = granted;
        self.webauthn_capability = capability;
        let allowed = self.endpoint.role == Role::Control && granted && capability;
        self.desired.webauthn = allowed;
        if !allowed {
            if let Some(cancel_out) = self.webauthn.set_grant_live(false) {
                self.send_webauthn_outbound(cancel_out);
            }
            self.controller.stop_webauthn();
            self.routes.webauthn = None;
            self.sync_channels();
        } else {
            let _ = self.webauthn.set_grant_live(true);
            self.reconcile_channels();
        }
    }

    /// Handles explicit user approval from the RP ID confirmation banner.
    pub fn handle_webauthn_approve(&mut self, ceremony_id: [u8; 16]) -> bool {
        let before = self.webauthn.state().clone();
        if let Some(out) = self.webauthn.approve(ceremony_id, Instant::now()) {
            self.send_webauthn_outbound(out);
        }
        self.webauthn.state() != &before
    }

    /// Handles explicit user cancellation from the RP ID confirmation banner.
    pub fn handle_webauthn_cancel(&mut self, ceremony_id: [u8; 16]) -> bool {
        let before = self.webauthn.state().clone();
        if let Some(out) = self.webauthn.cancel(Some(ceremony_id)) {
            self.send_webauthn_outbound(out);
        }
        self.webauthn.state() != &before
    }

    /// Non-blocking WebAuthn bridge tick: enforces ceremony timeouts and seals
    /// any completed background authenticator response over `RWWA`.
    pub fn poll_webauthn(&mut self) -> bool {
        let before = self.webauthn.state().clone();
        let outbound = self.webauthn.poll(Instant::now());
        let sent_any = !outbound.is_empty();
        for item in outbound {
            self.send_webauthn_outbound(item);
        }
        sent_any || self.webauthn.state() != &before
    }

    fn send_webauthn_outbound(&mut self, out: WebAuthnOutbound) {
        let (Some(channels), Some(route)) = (self.channels.as_mut(), self.routes.webauthn.as_ref())
        else {
            return;
        };
        match out {
            WebAuthnOutbound::Version { api_version } => {
                let _ = channels.send_webauthn_version(&mut self.controller, route, api_version);
            }
            WebAuthnOutbound::Response {
                ceremony_id,
                status,
                cbor,
            } => {
                let _ = channels.send_webauthn_response(
                    &mut self.controller,
                    route,
                    ceremony_id,
                    status,
                    &cbor,
                );
            }
            WebAuthnOutbound::Cancel {
                ceremony_id,
                reason,
            } => {
                let _ =
                    channels.send_webauthn_cancel(&mut self.controller, route, ceremony_id, reason);
            }
        }
    }

    /// Validates and ingests one `RWVD` video datagram record received on the
    /// authenticated `rubylight-work/1` TLS stream (`ChannelEvent::Other`), feeding
    /// the sealed AES-GCM `RWVS` payload into `self.video` and presenting any
    /// completed [`Picture`] through `sink` (B1).
    pub fn ingest_rwvd_record<S: WindowedWorkVideoSink>(
        &mut self,
        bytes: &[u8],
        sink: &mut S,
    ) -> bool {
        let Some(record) = parse_rwvd_record(bytes, self.stamp.generation) else {
            return false;
        };
        let surface = SurfaceKey::new(
            WindowId::new(record.window),
            Incarnation::new(record.incarnation),
        );
        // H2: While soft-suspended (focus loss / ReleaseInput), drop/ignore incoming video
        // datagrams instead of decoding or repainting cleared windows, and mark IDR needed
        // so refocus requests a fresh keyframe cleanly!
        if self.soft_suspended {
            self.media_video.mark_idr_needed(surface);
            self.video_keyframe_needed_on_resume = true;
            return false;
        }
        let Some(video) = self.video.as_mut() else {
            return false;
        };
        let now_us = self.started_at.elapsed().as_micros() as u64;
        let received = match video.receive(&self.controller, surface, record.payload, now_us) {
            Ok(received) => received,
            Err(_) => return false,
        };
        if received.request_keyframe {
            self.media_video.mark_idr_needed(surface);
        }
        if let Some(picture) = received.picture {
            return self.present_video_picture(picture, sink).is_ok();
        }
        true
    }

    /// Polls incoming framed records on the live TLS `Channels` non-blockingly and
    /// routes clipboard pastes, audio blocks, and route lifecycle transitions (H2).
    pub fn poll_channels(&mut self) -> Result<Option<ChannelEvent>, WireError> {
        if self.transport_failed {
            return Err(WireError::Unavailable);
        }
        let Some(channels) = self.channels.as_mut() else {
            return Ok(None);
        };
        let expected = self
            .media_clipboard
            .access()
            .read
            .then(|| self.media_clipboard.current_revision());
        let clipboard = &mut self.media_clipboard;
        let event = channels.receive(
            &mut self.controller,
            expected,
            |rev, item| {
                clipboard
                    .accept_remote_item(rev, item)
                    .map(|(next, _)| next)
            },
            false,
        )?;
        let mut webauthn_records = Vec::new();
        let mut reconcile_after = false;
        let mut retire_stale_routes: Vec<Route> = Vec::new();
        if let Some(ev) = &event {
            match ev {
                ChannelEvent::Bound(route) => {
                    if self.pending_service_bind == Some(route.service()) {
                        self.pending_service_bind = None;
                    }
                    let bound_surface = if route.service() == Service::Input {
                        self.pending_input_surface
                            .take()
                            .or_else(|| self.controller.focused())
                    } else {
                        None
                    };
                    let negotiated_clipboard = if route.service() == Service::Clipboard {
                        self.pending_clipboard_bind.take()
                    } else {
                        None
                    };
                    // H2 + H5: Reject/retire late or superseded binds immediately!
                    // - Any channel bound while `soft_suspended` (focus loss / ReleaseInput)
                    // - Late Input bind when `desired.input` is `None` OR points to another surface
                    // - Late Playback / Microphone / WebAuthn bind whose grant/desire was revoked
                    // - Late Clipboard bind whose negotiated permissions differ from live `desired`
                    let stale_bind = self.soft_suspended
                        || match route.service() {
                            Service::Input => {
                                self.desired.input.is_none() || bound_surface != self.desired.input
                            }
                            Service::Playback => !self.desired.playback,
                            Service::Microphone => !self.desired.microphone,
                            Service::Clipboard => {
                                negotiated_clipboard.is_none()
                                    || negotiated_clipboard != self.desired.clipboard
                            }
                            Service::WebAuthn => !self.desired.webauthn,
                        };
                    if stale_bind {
                        retire_stale_routes.push(route.clone());
                        match route.service() {
                            Service::Playback => self.media_audio.set_playback_enabled(false),
                            Service::Microphone => self.media_audio.set_mic_enabled(false),
                            Service::Clipboard => {
                                self.confirmed_clipboard_access = None;
                                self.media_clipboard.teardown();
                                if let Some((desired_access, _)) = self.desired.clipboard {
                                    self.media_clipboard.set_access(desired_access);
                                }
                            }
                            Service::Input | Service::WebAuthn => {}
                        }
                    } else {
                        self.routes.set(route.clone(), bound_surface);
                        match route.service() {
                            Service::Playback => self.media_audio.set_playback_enabled(true),
                            Service::Microphone => self.media_audio.set_mic_enabled(true),
                            Service::Clipboard => {
                                // H5: Record the ACTUALLY NEGOTIATED permissions snapshot, never
                                // blindly copying `self.desired.clipboard`.
                                if let Some((negotiated_access, _)) = negotiated_clipboard {
                                    self.confirmed_clipboard_access = Some(negotiated_access);
                                    self.media_clipboard.set_access(negotiated_access);
                                }
                            }
                            Service::Input | Service::WebAuthn => {}
                        }
                    }
                    reconcile_after = true;
                }
                ChannelEvent::Stopped(route) => {
                    if self.pending_service_bind == Some(route.service()) {
                        self.pending_service_bind = None;
                    }
                    self.routes.clear_matching(route);
                    match route.service() {
                        Service::Playback => self.media_audio.set_playback_enabled(false),
                        Service::Microphone => self.media_audio.set_mic_enabled(false),
                        Service::Clipboard => {
                            self.pending_clipboard_bind = None;
                            self.confirmed_clipboard_access = None;
                            self.media_clipboard.teardown();
                        }
                        Service::Input => {
                            self.pending_input_surface = None;
                            let _ = self.media_input.release_all_held(&mut self.controller);
                        }
                        Service::WebAuthn => self.webauthn.on_channel_stopped(),
                    }
                    reconcile_after = true;
                }
                ChannelEvent::Refused(service) => {
                    if self.pending_service_bind == Some(*service) {
                        self.pending_service_bind = None;
                    }
                    match service {
                        Service::Playback => {
                            self.desired.playback = false;
                            self.media_audio.set_playback_enabled(false);
                        }
                        Service::Microphone => {
                            self.desired.microphone = false;
                            self.media_audio.set_mic_enabled(false);
                        }
                        Service::Clipboard => {
                            let refused_bind = self.pending_clipboard_bind.take();
                            self.confirmed_clipboard_access = None;
                            // H5: Compare the refused pending bind against live `desired.clipboard`.
                            // If the refused bind was obsolete (e.g. old read/write bind refused
                            // after grants narrowed to read-only), keep the newer `desired.clipboard`
                            // so `reconcile_channels` immediately renegotiates it!
                            let refused_is_obsolete = self.desired.clipboard.is_some()
                                && refused_bind != self.desired.clipboard;
                            if refused_is_obsolete {
                                self.media_clipboard.teardown();
                                if let Some((desired_access, _)) = self.desired.clipboard {
                                    self.media_clipboard.set_access(desired_access);
                                }
                            } else {
                                self.desired.clipboard = None;
                                self.media_clipboard.teardown();
                            }
                        }
                        Service::Input => {
                            self.pending_input_surface = None;
                            // Clear desired input on refusal so we do not tight-loop until next focus.
                            self.desired.input = None;
                        }
                        Service::WebAuthn => {
                            self.desired.webauthn = false;
                            self.webauthn.on_channel_stopped();
                        }
                    }
                    reconcile_after = true;
                }
                ChannelEvent::Received(route) if route.service() == Service::Playback => {
                    let now = Instant::now();
                    let audio = &mut self.media_audio;
                    let _ = channels.play(&self.controller, route, |pcm| {
                        audio.push_playback_block(pcm, now, now)
                    });
                }
                ChannelEvent::Received(route) if route.service() == Service::WebAuthn => {
                    while let Ok(Some(record)) = channels.take_webauthn(&self.controller, route) {
                        webauthn_records.push(record);
                    }
                }
                _ => {}
            }
        }
        for stale_route in retire_stale_routes {
            if let Some(channels) = self.channels.as_mut()
                && channels.stop(&mut self.controller, &stale_route).is_err()
            {
                self.transport_failed = true;
            }
            self.routes.clear_matching(&stale_route);
        }
        for record in webauthn_records {
            let outbound = self.webauthn.handle_incoming(record, Instant::now());
            for item in outbound {
                self.send_webauthn_outbound(item);
            }
        }
        if reconcile_after {
            self.reconcile_channels();
        }
        if self.transport_failed {
            return Err(WireError::Unavailable);
        }
        Ok(event)
    }

    /// Polls the live TLS `Channels` non-blockingly, routing `RWVD` video datagrams,
    /// `RWBN` video and file negotiation replies, and `RWFT` bidirectional file transfer
    /// records, and immediately triggers [`Self::handle_connection_lost`] if the peer
    /// closed the socket or a fatal transport sync error occurred (B1 + H2).
    pub fn poll_channels_or_teardown<S: WindowedWorkVideoSink>(
        &mut self,
        sink: &mut S,
    ) -> Result<Option<ChannelEvent>, TeardownReport> {
        self.poll_channels_or_teardown_with_hook(sink, |_| {})
    }

    /// Like [`Self::poll_channels_or_teardown`], invoking `before_destroy` STRICTLY BEFORE
    /// any window/SDL renderer is destroyed on transport loss OR video topology removal (H1).
    pub fn poll_channels_or_teardown_with_hook<S: WindowedWorkVideoSink>(
        &mut self,
        sink: &mut S,
        mut before_destroy: impl FnMut(&[NativeWindowId]),
    ) -> Result<Option<ChannelEvent>, TeardownReport> {
        if self.transport_failed {
            return Err(self.handle_connection_lost_with_hook(sink, &mut before_destroy));
        }
        match self.poll_channels() {
            Ok(event) => {
                if let Some(ChannelEvent::Other(ref bytes)) = event {
                    if bytes.starts_with(RWVD_MAGIC) {
                        let _ = self.ingest_rwvd_record(bytes, sink);
                    } else if bytes.starts_with(b"RWBN") && self.pending_video.is_some() {
                        let _ = self.handle_video_negotiation_reply_with_hook(
                            bytes,
                            sink,
                            &mut before_destroy,
                        );
                    } else if bytes.starts_with(b"RWBN") && self.pending_file.is_some() {
                        self.handle_file_negotiation_reply(bytes);
                    } else if bytes.starts_with(b"RWFT") {
                        self.handle_rwft_record(bytes);
                    }
                }
                self.reconcile_channels();
                self.pump_file_transfers();
                if self.transport_failed {
                    return Err(self.handle_connection_lost_with_hook(sink, &mut before_destroy));
                }
                Ok(event)
            }
            Err(_) => Err(self.handle_connection_lost_with_hook(sink, &mut before_destroy)),
        }
    }

    /// Drains all currently queued fresh 5 ms playback PCM blocks into `audio_sink`,
    /// or flushes and stops `audio_sink` immediately if playback consent is inactive.
    pub fn drain_audio_to_sink<A: WorkAudioSink + ?Sized>(
        &mut self,
        now: Instant,
        audio_sink: &mut A,
    ) -> usize {
        self.media_audio.drain_playback_to_sink(now, audio_sink)
    }

    /// Captures fresh 5 ms 48 kHz mono PCM frames from `mic_source` and sends them
    /// over the live TLS microphone route when `capabilities.microphone` and
    /// `PeripheralClass::Microphone` are active. Immediately flushes, zeroizes, and
    /// stops `mic_source` when microphone consent, capability, mute, or send fails (H6).
    pub fn pump_microphone_from_source<M: WorkMicSource + ?Sized>(
        &mut self,
        mic_source: &mut M,
    ) -> usize {
        let route_allowed = self.is_active()
            && !self.soft_suspended
            && self.endpoint.role == Role::Control
            && self.mic_granted
            && self.capabilities.microphone
            && self.routes.microphone.is_some();
        if !route_allowed {
            self.media_audio.set_mic_enabled(false);
            self.media_audio.wipe_mic_buffers();
            mic_source.flush_and_stop();
            return 0;
        }
        // H6: While locally muted, wipe buffers and stop capture WITHOUT clearing `mic_enabled`
        // so `mute -> poll -> unmute` resumes live microphone capture cleanly!
        if self.media_audio.mic_muted() {
            self.media_audio.wipe_mic_buffers();
            mic_source.set_muted(true);
            mic_source.flush_and_stop();
            return 0;
        }
        if !self.media_audio.mic_enabled() {
            self.media_audio.set_mic_enabled(true);
        }
        let blocks = self.media_audio.drain_mic_from_source(mic_source);
        let mut sent = 0usize;
        for block in blocks {
            if self.send_microphone_block(block).is_ok() {
                sent += 1;
            } else {
                self.media_audio.wipe_mic_buffers();
                mic_source.flush_and_stop();
                break;
            }
        }
        sent
    }

    /// Records an external OS clipboard update observed on the SDL event loop at the exact
    /// moment it arrives, discarding any older staged inbound clipboard payload even in
    /// receive-only mode (`access.write == false`) so a newer local copy is never clobbered (H5).
    pub fn note_external_local_clipboard_change<C: WorkClipboardBackend + ?Sized>(
        &mut self,
        backend: &C,
    ) {
        self.last_observed_local_clipboard_seq = backend.local_change_seq();
        self.media_clipboard.note_local_clipboard_change();
        self.local_outbound_sync_pending = true;
    }

    /// Synchronizes local OS clipboard and inbound remote clipboard pastes (H5):
    /// tracks local clipboard ordering even in receive-only mode (`access.write == false`)
    /// so a stale inbound update arriving before a newer local copy can NEVER overwrite
    /// the user's newer local clipboard, and reads/sends outbound changes first when
    /// `access.write` is active.
    pub fn sync_clipboard_with_os<C: WorkClipboardBackend + ?Sized>(
        &mut self,
        backend: &mut C,
        local_changed: bool,
    ) {
        let backend_seq = backend.local_change_seq();
        if local_changed || backend_seq != self.last_observed_local_clipboard_seq {
            self.last_observed_local_clipboard_seq = backend_seq;
            self.media_clipboard.note_local_clipboard_change();
            self.local_outbound_sync_pending = true;
        }
        if std::mem::take(&mut self.local_outbound_sync_pending)
            && self.media_clipboard.access().write
            && self.routes.clipboard.is_some()
            && let Ok(Some(payload)) = self.media_clipboard.read_outbound_from_os(backend)
        {
            if self.send_clipboard_copy(payload.clone()).is_ok() {
                self.media_clipboard.note_outbound_payload_synced(&payload);
            }
            self.flush_interleaved_clipboard();
            return;
        }
        let _ = self.media_clipboard.publish_inbound_to_os(backend);
        self.flush_interleaved_clipboard();
    }

    /// Tears down clipboard buffers and clears the local OS clipboard ONLY if
    /// Nightjar still owns the active OS clipboard selection (H5).
    pub fn teardown_os_clipboard<C: WorkClipboardBackend + ?Sized>(&mut self, backend: &mut C) {
        self.media_clipboard.teardown_with_backend(backend);
    }

    /// Advances an in-flight interleaved outbound clipboard copy on the TLS channel.
    pub fn flush_interleaved_clipboard(&mut self) {
        if let (Some(channels), Some(route)) =
            (self.channels.as_mut(), self.routes.clipboard.as_ref())
            && route.interleaved()
        {
            let _ = channels.flush_clipboard(&mut self.controller, route);
        }
    }

    /// Updates local clipboard grants on `WorkClipboardAdapter` and negotiates or
    /// immediately retires and renegotiates the live TLS clipboard route whenever
    /// EITHER read or write (or file offer) permissions change or are reduced (H5).
    pub fn sync_clipboard_grant(&mut self, access: ClipboardAccess) {
        let interleaved = self.capabilities.clipboard_image;
        let any_direction = access.read || access.write;
        self.desired.clipboard = any_direction.then_some((access, interleaved));

        let must_retire = !any_direction
            || (self.routes.clipboard.is_some()
                && (self.confirmed_clipboard_access != Some(access)
                    || self
                        .routes
                        .clipboard
                        .as_ref()
                        .is_some_and(|r| r.interleaved() != interleaved)));
        if must_retire {
            self.controller.stop_clipboard();
            self.routes.clipboard = None;
            self.confirmed_clipboard_access = None;
            self.media_clipboard.teardown();
            // `sync_channels` immediately retires `Active::Clipboard` and drops any queued
            // interleaved fragments on `Channels` before sending `RWST`.
            self.sync_channels();
        }
        self.media_clipboard.set_access(access);
        if any_direction {
            self.reconcile_channels();
        }
    }

    // -----------------------------------------------------------------------
    // Bidirectional resumable file transfers (RWBN kind 11, 7, 8 + RWFT)
    // -----------------------------------------------------------------------

    fn alloc_transfer_id(&mut self) -> u64 {
        let id = self.next_transfer_id.max(1);
        self.next_transfer_id = id.saturating_add(1);
        id
    }

    /// Projects all active, paused/resumable, and completed transfers into UI models.
    pub fn file_transfer_snapshots(&self) -> Vec<WorkFileTransfer> {
        self.file_transfers
            .values()
            .map(ManagedFileTransfer::to_ui_model)
            .collect()
    }

    /// Starts a direct shared-folder download over `RWBN` kind `11` using the exact
    /// Wave 19A host convention (`source_id = entry_id`, `destination_id = entry_id`,
    /// plus `share`, `version`, `size`, `sha256`, `policy_revision` from `Stat`).
    /// Enforces strict single-active-transfer serialization per controller transport (H4).
    pub fn start_direct_download(
        &mut self,
        share_id: u64,
        stat: &FileEntrySummary,
        policy_revision: u64,
        dest_dir: Option<PathBuf>,
    ) -> Result<u64, String> {
        self.ensure_file_transfer_slot_available()?;
        let wire_file = direct_download_file(share_id, stat)?;
        let transfer_id = self.alloc_transfer_id();
        let (staging_path, handle, reservation) =
            create_private_staging_file(transfer_id, wire_file.size)?;
        let pending = PendingFile::new(self.controller.session(), self.stamp, wire_file, handle)
            .map_err(|_| {
                remove_staging_file(&staging_path);
                en("Could not bind local download consent.").to_owned()
            })?;
        let Some(channels) = self.channels.as_mut() else {
            remove_staging_file(&staging_path);
            return Err(en("Workstation transport is not connected.").to_owned());
        };
        let pending_direct = channels
            .begin_direct_file(&mut self.controller, pending, policy_revision)
            .map_err(|_| {
                remove_staging_file(&staging_path);
                en("Direct download negotiation was refused.").to_owned()
            })?;
        self.active_transfer_id = Some(transfer_id);
        self.pending_file = Some(PendingFileNegotiation::Direct {
            transfer_id,
            pending: pending_direct,
            cancelled: false,
        });
        self.file_transfers.insert(
            transfer_id,
            ManagedFileTransfer {
                transfer_id,
                display_name: stat.name.clone(),
                origin: TransferOrigin::DirectDownload,
                wire_file,
                transfer: None,
                staging_path: Some(staging_path),
                staging_reservation: Some(reservation),
                download_dest_dir: dest_dir,
                status: TransferStatus::InProgress,
                bytes_done: 0,
                bytes_total: wire_file.size,
                awaiting_ack: false,
                awaiting_commit: false,
                publishing_in_background: false,
                pending_download_ack: None,
                user_paused: false,
                requires_fresh_consent: false,
                integrity_verified: false,
                detail: Some(en("Negotiating direct download…").to_owned()),
            },
        );
        Ok(transfer_id)
    }

    /// Starts a direct shared-folder upload over `RWBN` kind `11` using the exact
    /// Wave 19A host convention (`PreparedUpload` reservation IDs) and an already-open,
    /// pre-hashed `FsFile` handle (B2 + H4 + M3).
    pub fn start_direct_upload(
        &mut self,
        prep: &PreparedUpload,
        display_name: String,
        handle: FsFile,
        size: u64,
        sha256: [u8; 32],
    ) -> Result<u64, String> {
        self.ensure_file_transfer_slot_available()?;
        let wire_file = direct_upload_file(prep, size, sha256)?;
        let transfer_id = self.alloc_transfer_id();
        let pending = PendingFile::new(self.controller.session(), self.stamp, wire_file, handle)
            .map_err(|_| en("Could not bind local upload consent.").to_owned())?;
        let Some(channels) = self.channels.as_mut() else {
            return Err(en("Workstation transport is not connected.").to_owned());
        };
        let pending_direct = channels
            .begin_direct_file(&mut self.controller, pending, prep.policy_revision)
            .map_err(|_| en("Direct upload negotiation was refused.").to_owned())?;
        self.active_transfer_id = Some(transfer_id);
        self.pending_file = Some(PendingFileNegotiation::Direct {
            transfer_id,
            pending: pending_direct,
            cancelled: false,
        });
        self.file_transfers.insert(
            transfer_id,
            ManagedFileTransfer {
                transfer_id,
                display_name,
                origin: TransferOrigin::DirectUpload,
                wire_file,
                transfer: None,
                staging_path: None,
                staging_reservation: None,
                download_dest_dir: None,
                status: TransferStatus::InProgress,
                bytes_done: 0,
                bytes_total: wire_file.size,
                awaiting_ack: false,
                awaiting_commit: false,
                publishing_in_background: false,
                pending_download_ack: None,
                user_paused: false,
                requires_fresh_consent: false,
                integrity_verified: false,
                detail: Some(en("Negotiating direct upload…").to_owned()),
            },
        );
        Ok(transfer_id)
    }

    /// Starts a clipboard file-offer download over `RWBN` kind `7` using Wave 19A
    /// convention #3 (`destination_id = entry.source`) under single-active-transfer
    /// serialization (H4).
    pub fn start_clipboard_download(
        &mut self,
        offer: &PendingFileOffer,
        dest_dir: Option<PathBuf>,
    ) -> Result<u64, String> {
        self.ensure_file_transfer_slot_available()?;
        let entry = FileEntry {
            share: offer.share,
            source: offer.source,
            version: offer.version,
            size: offer.size,
            sha256: offer.sha256,
            name: offer.name.clone(),
        };
        let wire_file = clipboard_download_file(&entry)?;
        let transfer_id = self.alloc_transfer_id();
        let (staging_path, handle, reservation) =
            create_private_staging_file(transfer_id, wire_file.size)?;
        let pending = PendingFile::new(self.controller.session(), self.stamp, wire_file, handle)
            .map_err(|_| {
                remove_staging_file(&staging_path);
                en("Could not bind clipboard download consent.").to_owned()
            })?;
        let Some(channels) = self.channels.as_mut() else {
            remove_staging_file(&staging_path);
            return Err(en("Workstation transport is not connected.").to_owned());
        };
        let (negotiation, bytes) = pending
            .negotiate(
                self.controller.session(),
                channels
                    .transport()
                    .binding()
                    .map_err(|_| en("Workstation TLS binding is unavailable.").to_owned())?,
            )
            .map_err(|_| {
                remove_staging_file(&staging_path);
                en("Clipboard download negotiation failed.").to_owned()
            })?;
        if channels.transport().send(&bytes).is_err() {
            self.transport_failed = true;
            remove_staging_file(&staging_path);
            let msg = en("Failed sending clipboard download negotiation.").to_owned();
            self.media_clipboard.set_file_offer_state(
                offer.offer_id,
                FileOfferState::Failed {
                    detail: msg.clone(),
                },
            );
            return Err(msg);
        }
        // H8: Keep offer in explicit `Negotiating` state until the host confirms `RWBN` kind 7!
        self.media_clipboard
            .set_file_offer_state(offer.offer_id, FileOfferState::Negotiating);
        self.active_transfer_id = Some(transfer_id);
        self.pending_file = Some(PendingFileNegotiation::Clipboard {
            transfer_id,
            offer_id: Some(offer.offer_id),
            negotiation,
            cancelled: false,
        });
        self.file_transfers.insert(
            transfer_id,
            ManagedFileTransfer {
                transfer_id,
                display_name: offer.name.clone(),
                origin: TransferOrigin::ClipboardDownload,
                wire_file,
                transfer: None,
                staging_path: Some(staging_path),
                staging_reservation: Some(reservation),
                download_dest_dir: dest_dir,
                status: TransferStatus::InProgress,
                bytes_done: 0,
                bytes_total: wire_file.size,
                awaiting_ack: false,
                awaiting_commit: false,
                publishing_in_background: false,
                pending_download_ack: None,
                user_paused: false,
                requires_fresh_consent: false,
                integrity_verified: false,
                detail: Some(en("Negotiating clipboard file download…").to_owned()),
            },
        );
        Ok(transfer_id)
    }

    /// Starts a clipboard file upload over `RWBN` kind `7` using Wave 19A
    /// convention #4 (`destination_id = 1`, private Workstation downloads folder)
    /// from an already-open local file handle (H4 + H8).
    #[allow(dead_code)]
    pub fn start_clipboard_upload(
        &mut self,
        entry: &FileEntry,
        handle: FsFile,
    ) -> Result<u64, String> {
        self.ensure_file_transfer_slot_available()?;
        let wire_file = clipboard_upload_file(entry)?;
        let transfer_id = self.alloc_transfer_id();
        let pending = PendingFile::new(self.controller.session(), self.stamp, wire_file, handle)
            .map_err(|_| en("Could not bind clipboard upload consent.").to_owned())?;
        let Some(channels) = self.channels.as_mut() else {
            return Err(en("Workstation transport is not connected.").to_owned());
        };
        let (negotiation, bytes) = pending
            .negotiate(
                self.controller.session(),
                channels
                    .transport()
                    .binding()
                    .map_err(|_| en("Workstation TLS binding is unavailable.").to_owned())?,
            )
            .map_err(|_| en("Clipboard upload negotiation failed.").to_owned())?;
        if channels.transport().send(&bytes).is_err() {
            self.transport_failed = true;
            return Err(en("Failed sending clipboard upload negotiation.").to_owned());
        }
        self.active_transfer_id = Some(transfer_id);
        self.pending_file = Some(PendingFileNegotiation::Clipboard {
            transfer_id,
            offer_id: None,
            negotiation,
            cancelled: false,
        });
        self.file_transfers.insert(
            transfer_id,
            ManagedFileTransfer {
                transfer_id,
                display_name: entry.name.clone(),
                origin: TransferOrigin::ClipboardUpload,
                wire_file,
                transfer: None,
                staging_path: None,
                staging_reservation: None,
                download_dest_dir: None,
                status: TransferStatus::InProgress,
                bytes_done: 0,
                bytes_total: wire_file.size,
                awaiting_ack: false,
                awaiting_commit: false,
                publishing_in_background: false,
                pending_download_ack: None,
                user_paused: false,
                requires_fresh_consent: false,
                integrity_verified: false,
                detail: Some(en("Negotiating clipboard file upload…").to_owned()),
            },
        );
        Ok(transfer_id)
    }

    fn ensure_file_transfer_slot_available(&mut self) -> Result<(), String> {
        if !self.is_active() || self.endpoint.role != Role::Control {
            return Err(
                en("An active controller attachment is required for file transfers.").to_owned(),
            );
        }
        if self.needs_transport_reset {
            return Err(
                en("Previous file transfer was cancelled mid-flight; reattach before starting another transfer.")
                    .to_owned(),
            );
        }
        if self.has_active_file_transfer() {
            return Err(
                en("Another file transfer is already active on this connection.").to_owned(),
            );
        }
        if self.has_in_flight_rwbn() {
            return Err(
                en("Another workstation channel negotiation is still in flight.").to_owned(),
            );
        }
        Ok(())
    }

    /// Locally pauses an in-progress transfer at a protocol-safe boundary without
    /// discarding staged bytes or dropping outstanding `Ack`/`Commit` replies (H4).
    pub fn pause_file_transfer(&mut self, transfer_id: u64) -> bool {
        let Some(managed) = self.file_transfers.get_mut(&transfer_id) else {
            return false;
        };
        if managed.status != TransferStatus::InProgress {
            return false;
        }
        managed.user_paused = true;
        managed.status = TransferStatus::PausedResumable;
        managed.detail = Some(en("Paused locally.").to_owned());
        true
    }

    /// Resumes either a locally paused active transfer or an interrupted post-reconnect
    /// transfer over `RWBN` kind `8` (`Transfer::resume` + `Channels::begin_resume_file`),
    /// enforcing fresh consent, controller role, live grants, capabilities, and
    /// single-active-transfer serialization (B3 + H4).
    pub fn resume_file_transfer(
        &mut self,
        transfer_id: u64,
        fresh_consent: bool,
    ) -> Result<(), String> {
        if !self.is_active() || self.endpoint.role != Role::Control {
            return Err(
                en("An active controller attachment is required to resume transfers.").to_owned(),
            );
        }
        let (direction, origin, is_local_pause, requires_fresh) = {
            let Some(managed) = self.file_transfers.get(&transfer_id) else {
                return Err(en("Transfer not found.").to_owned());
            };
            (
                managed.wire_file.direction,
                managed.origin,
                managed.user_paused
                    && !managed.requires_fresh_consent
                    && managed.transfer.is_some(),
                managed.requires_fresh_consent,
            )
        };
        if requires_fresh && !fresh_consent {
            return Err(
                en("Explicit confirmation is required before resuming after reconnect.").to_owned(),
            );
        }
        match direction {
            FileDirection::Download => {
                if !self.files_read_granted {
                    return Err(en("Files read grant is required to resume downloads.").to_owned());
                }
                if origin == TransferOrigin::DirectDownload && !self.capabilities.files_download {
                    return Err(en("Host no longer advertises direct file downloads.").to_owned());
                }
            }
            FileDirection::Upload => {
                if !self.files_write_granted {
                    return Err(en("Files write grant is required to resume uploads.").to_owned());
                }
            }
        }

        if is_local_pause {
            if self.active_transfer_id != Some(transfer_id) {
                return Err(en("Paused transfer is no longer the active wire transfer.").to_owned());
            }
            if let Some(managed) = self.file_transfers.get_mut(&transfer_id) {
                managed.user_paused = false;
                managed.status = TransferStatus::InProgress;
                managed.detail = Some(en("Resumed.").to_owned());
            }
            self.pump_file_transfers();
            return Ok(());
        }

        self.ensure_file_transfer_slot_available()?;
        let Some(managed) = self.file_transfers.get_mut(&transfer_id) else {
            return Err(en("Transfer not found.").to_owned());
        };
        let Some(transfer) = managed.transfer.take() else {
            return Err(en("This transfer can no longer be resumed.").to_owned());
        };
        let pending = match transfer.resume(self.controller.session(), self.stamp) {
            Ok(p) => p,
            Err(_) => {
                let msg = en("Resume consent was refused.").to_owned();
                managed.status = TransferStatus::FailedIntegrity;
                managed.detail = Some(msg.clone());
                return Err(msg);
            }
        };
        let Some(channels) = self.channels.as_mut() else {
            return Err(en("Workstation transport is not connected.").to_owned());
        };
        let pending_direct = channels
            .begin_resume_file(&mut self.controller, pending)
            .map_err(|_| en("Resume negotiation was refused.").to_owned())?;
        managed.status = TransferStatus::InProgress;
        managed.requires_fresh_consent = false;
        managed.user_paused = false;
        managed.awaiting_ack = false;
        managed.awaiting_commit = false;
        managed.pending_download_ack = None;
        managed.detail = Some(en("Resuming from verified offset…").to_owned());
        self.active_transfer_id = Some(transfer_id);
        self.pending_file = Some(PendingFileNegotiation::Resume {
            transfer_id,
            pending: pending_direct,
            cancelled: false,
        });
        Ok(())
    }

    /// Cancels a file transfer immediately and removes any uncommitted staging file.
    /// - H4 (pending negotiation): if `RWBN` kind 7/8/11 is STILL in flight on the wire,
    ///   marks it cancelled while KEEPING `pending_file` and `active_transfer_id` reserved
    ///   until the host's `RWBN` reply arrives, preventing an overlapping second transfer!
    /// - H4 (wire-bound transfer): if the transfer was already bound on the host, marks
    ///   `needs_transport_reset = true` so the coordinator performs a clean transport reset
    ///   and advances queued transfers without colliding with host `Error::Conflict`.
    pub fn cancel_file_transfer(&mut self, transfer_id: u64) -> bool {
        if let Some(pending) = self.pending_file.as_mut()
            && pending.transfer_id() == transfer_id
        {
            pending.mark_cancelled();
            if let Some(offer_id) = pending.clipboard_offer_id() {
                self.media_clipboard
                    .set_file_offer_state(offer_id, FileOfferState::Pending);
            }
            if let Some(managed) = self.file_transfers.get_mut(&transfer_id) {
                managed.cancel();
                return true;
            }
            return false;
        }
        let was_wire_active = self.active_transfer_id == Some(transfer_id);
        if self.active_transfer_id == Some(transfer_id) {
            self.active_transfer_id = None;
        }
        // M3: Discard any queued background publish for this transfer, cleaning up the open
        // handle + staging path BEFORE dropping its staging budget reservation.
        let mut remaining = Vec::with_capacity(self.pending_download_publishes.len());
        for job in self.pending_download_publishes.drain(..) {
            if job.transfer_id == transfer_id {
                cleanup_verified_staging_handle(Some(job.handle), Some(&job.staging_path));
                drop(job.staging_reservation);
            } else {
                remaining.push(job);
            }
        }
        self.pending_download_publishes = remaining;
        let Some(managed) = self.file_transfers.get_mut(&transfer_id) else {
            return false;
        };
        let had_live_wire_transfer =
            was_wire_active && (managed.transfer.is_some() || managed.awaiting_commit);
        managed.cancel();
        if had_live_wire_transfer {
            self.needs_transport_reset = true;
        }
        true
    }

    /// Applies the background `WorkFilesWorker` atomic publication result for a
    /// verified download (B4 + M3).
    pub fn complete_download_publish(&mut self, transfer_id: u64, result: Result<PathBuf, String>) {
        let Some(managed) = self.file_transfers.get_mut(&transfer_id) else {
            return;
        };
        managed.publishing_in_background = false;
        if managed.status == TransferStatus::Cancelled {
            if let Ok(published_path) = result {
                // B4: Close the tiny race where worker finished renaming right as Cancel ran.
                remove_staging_file(&published_path);
            }
            return;
        }
        match result {
            Ok(_) => {
                managed.integrity_verified = true;
                managed.status = TransferStatus::CompletedVerified;
                managed.detail = Some(en("SHA-256 verified and saved to Downloads.").to_owned());
            }
            Err(err) => {
                managed.integrity_verified = false;
                managed.status = TransferStatus::FailedIntegrity;
                managed.detail = Some(err);
            }
        }
    }

    /// Synchronous helper for standalone unit tests without a coordinator worker pool:
    /// executes any queued verified download publishes via `publish_verified_download`.
    #[cfg(test)]
    pub fn flush_pending_download_publishes_sync(&mut self) {
        let cancel = AtomicBool::new(false);
        for job in self.take_pending_download_publishes() {
            let res = publish_verified_download(
                job.handle,
                Some(job.staging_path.as_path()),
                job.expected_sha256,
                job.expected_size,
                &job.display_name,
                job.dest_dir.as_deref(),
                &cancel,
            );
            drop(job.staging_reservation);
            self.complete_download_publish(job.transfer_id, res);
        }
    }

    fn handle_file_negotiation_reply(&mut self, reply: &[u8]) {
        let Some(pending) = self.pending_file.take() else {
            return;
        };
        let transfer_id = pending.transfer_id();
        let was_cancelled = pending.is_cancelled();
        let offer_id = pending.clipboard_offer_id();
        let result = {
            let Some(channels) = self.channels.as_mut() else {
                if self.active_transfer_id == Some(transfer_id) {
                    self.active_transfer_id = None;
                }
                return;
            };
            match pending {
                PendingFileNegotiation::Direct { pending, .. } => {
                    channels.finish_direct_file(&mut self.controller, pending, reply)
                }
                PendingFileNegotiation::Resume { pending, .. } => {
                    channels.finish_resume_file(&mut self.controller, pending, reply)
                }
                PendingFileNegotiation::Clipboard { negotiation, .. } => {
                    match channels.transport().binding() {
                        Ok(tls) => negotiation.accept(self.controller.session(), tls, reply),
                        Err(_) => Err(work_files::Error::Unavailable),
                    }
                }
            }
        };
        // H4: If the user cancelled while `RWBN` was in flight, we kept the slot reserved until
        // this reply arrived so no second `RWBN` overlapped. Now release the slot cleanly:
        // - If host also rejected (`Err`), host never bound a transfer -> queue advances immediately!
        // - If host accepted (`Ok`), drop the live transfer and require transport reset so host
        //   and client never desync on a subsequent `RWBN`.
        if was_cancelled {
            if self.active_transfer_id == Some(transfer_id) {
                self.active_transfer_id = None;
            }
            if let Ok(transfer) = result {
                drop(transfer);
                self.needs_transport_reset = true;
            }
            return;
        }
        let Some(managed) = self.file_transfers.get_mut(&transfer_id) else {
            if self.active_transfer_id == Some(transfer_id) {
                self.active_transfer_id = None;
            }
            return;
        };
        match result {
            Ok(transfer) => {
                managed.bytes_done = transfer.offset();
                managed.transfer = Some(transfer);
                managed.status = TransferStatus::InProgress;
                managed.requires_fresh_consent = false;
                managed.detail = Some(en("Transfer active").to_owned());
                // H8: Mark inbound clipboard file offer Accepted ONLY after host confirms `RWBN`!
                if let Some(offer_id) = offer_id {
                    self.media_clipboard
                        .set_file_offer_state(offer_id, FileOfferState::Accepted);
                }
            }
            Err(err) => {
                if self.active_transfer_id == Some(transfer_id) {
                    self.active_transfer_id = None;
                }
                managed.transfer = None;
                managed.staging_reservation = None;
                managed.status = TransferStatus::FailedIntegrity;
                managed.detail =
                    Some(en("File channel negotiation was rejected by the host.").to_owned());
                let _ = err;
                if let Some(path) = managed.staging_path.take() {
                    remove_staging_file(&path);
                }
                // H8: Revert clipboard file offer to actionable Failed state (Retry & Decline + detail)!
                if let Some(offer_id) = offer_id {
                    self.media_clipboard.set_file_offer_state(
                        offer_id,
                        FileOfferState::Failed {
                            detail: en("Host rejected the file offer negotiation.").to_owned(),
                        },
                    );
                }
            }
        }
    }

    fn handle_rwft_record(&mut self, record: &[u8]) {
        // H4: Bind incoming RWFT records STRICTLY to the single active transfer identity.
        let Some(target_id) = self.active_transfer_id else {
            return;
        };
        let Some(channels) = self.channels.as_mut() else {
            return;
        };
        let Some(managed) = self.file_transfers.get_mut(&target_id) else {
            self.active_transfer_id = None;
            return;
        };
        let session = self.controller.session();

        // Always consume an awaited commit reply even if locally paused.
        if managed.awaiting_commit {
            let Some(transfer) = managed.transfer.take() else {
                self.active_transfer_id = None;
                return;
            };
            match transfer.commit(session, record) {
                Ok(maybe_handle) => {
                    managed.awaiting_commit = false;
                    self.active_transfer_id = None;
                    if managed.wire_file.direction == FileDirection::Download {
                        match (maybe_handle, managed.staging_path.take()) {
                            (Some(handle), Some(staging_path)) => {
                                // B4 + M3: Retain verified `FsFile` handle and hand off atomic
                                // fsync/re-hash/publish to `WorkFilesWorker` off the SDL event loop.
                                managed.publishing_in_background = true;
                                managed.status = TransferStatus::VerifyingIntegrity;
                                managed.detail =
                                    Some(en("Finalizing verified download…").to_owned());
                                self.pending_download_publishes
                                    .push(PendingDownloadPublish {
                                        transfer_id: target_id,
                                        handle,
                                        staging_path,
                                        staging_reservation: managed.staging_reservation.take(),
                                        expected_sha256: managed.wire_file.sha256,
                                        expected_size: managed.wire_file.size,
                                        display_name: managed.display_name.clone(),
                                        dest_dir: managed.download_dest_dir.clone(),
                                        #[cfg(test)]
                                        force_cross_fs: false,
                                        #[cfg(test)]
                                        on_chunk: None,
                                    });
                            }
                            (handle, staging_path) => {
                                cleanup_verified_staging_handle(handle, staging_path.as_deref());
                                managed.staging_reservation = None;
                                managed.integrity_verified = true;
                                managed.status = TransferStatus::CompletedVerified;
                                managed.detail = Some(en("SHA-256 verified.").to_owned());
                            }
                        }
                    } else {
                        managed.integrity_verified = true;
                        managed.status = TransferStatus::CompletedVerified;
                        managed.detail = Some(en("Upload verified and committed.").to_owned());
                    }
                }
                Err(_) => {
                    self.active_transfer_id = None;
                    managed.awaiting_commit = false;
                    managed.staging_reservation = None;
                    managed.status = TransferStatus::FailedIntegrity;
                    managed.detail = Some(en("Integrity verification failed.").to_owned());
                    if let Some(path) = managed.staging_path.take() {
                        remove_staging_file(&path);
                    }
                }
            }
            return;
        }

        let Some(transfer) = managed.transfer.as_mut() else {
            self.active_transfer_id = None;
            return;
        };
        match managed.wire_file.direction {
            FileDirection::Download => match transfer.download(session, record) {
                Ok(ack) => {
                    managed.bytes_done = transfer.offset();
                    if managed.user_paused {
                        // H4: Hold sending the next Ack until user resumes so host pauses cleanly.
                        managed.pending_download_ack = Some(ack);
                        return;
                    }
                    if channels.transport().send(&ack).is_err() {
                        self.transport_failed = true;
                        managed.mark_disconnected_resumable();
                        return;
                    }
                    if managed.bytes_done == managed.bytes_total {
                        match transfer.finish(session) {
                            Ok(fin) => {
                                managed.awaiting_commit = true;
                                managed.status = TransferStatus::VerifyingIntegrity;
                                managed.detail = Some(en("Verifying SHA-256…").to_owned());
                                if channels.transport().send(&fin).is_err() {
                                    self.transport_failed = true;
                                    managed.mark_disconnected_resumable();
                                }
                            }
                            Err(_) => {
                                self.active_transfer_id = None;
                                managed.transfer = None;
                                managed.staging_reservation = None;
                                managed.status = TransferStatus::FailedIntegrity;
                                managed.detail = Some(en("Integrity check failed.").to_owned());
                                if let Some(path) = managed.staging_path.take() {
                                    remove_staging_file(&path);
                                }
                            }
                        }
                    }
                }
                Err(_) => {
                    self.active_transfer_id = None;
                    self.needs_transport_reset = true;
                    managed.transfer = None;
                    managed.staging_reservation = None;
                    managed.status = TransferStatus::FailedIntegrity;
                    managed.detail = Some(en("Download chunk was rejected.").to_owned());
                    if let Some(path) = managed.staging_path.take() {
                        remove_staging_file(&path);
                    }
                }
            },
            FileDirection::Upload => match transfer.acknowledge(session, record) {
                Ok(()) => {
                    // Always consume an in-flight upload ack even when paused locally (H4).
                    managed.awaiting_ack = false;
                    managed.bytes_done = transfer.offset();
                }
                Err(_) => {
                    self.active_transfer_id = None;
                    self.needs_transport_reset = true;
                    managed.transfer = None;
                    managed.awaiting_ack = false;
                    managed.status = TransferStatus::FailedIntegrity;
                    managed.detail = Some(en("Upload acknowledgement was rejected.").to_owned());
                }
            },
        }
    }

    /// Advances the single active transfer (queued upload chunk, resumed download ack,
    /// or zero-byte finish) without overlapping multiple transfers on the wire (H4).
    pub fn pump_file_transfers(&mut self) {
        let Some(target_id) = self.active_transfer_id else {
            return;
        };
        let Some(channels) = self.channels.as_mut() else {
            return;
        };
        let Some(managed) = self.file_transfers.get_mut(&target_id) else {
            self.active_transfer_id = None;
            return;
        };
        if managed.user_paused
            || managed.awaiting_ack
            || managed.awaiting_commit
            || managed.status != TransferStatus::InProgress
        {
            return;
        }
        let session = self.controller.session();
        if let Some(ack) = managed.pending_download_ack.take()
            && channels.transport().send(&ack).is_err()
        {
            self.transport_failed = true;
            managed.mark_disconnected_resumable();
            return;
        }
        let Some(transfer) = managed.transfer.as_mut() else {
            return;
        };
        if managed.bytes_done == managed.bytes_total {
            match transfer.finish(session) {
                Ok(fin) => {
                    managed.awaiting_commit = true;
                    managed.status = TransferStatus::VerifyingIntegrity;
                    managed.detail = Some(en("Verifying SHA-256…").to_owned());
                    if channels.transport().send(&fin).is_err() {
                        self.transport_failed = true;
                        managed.mark_disconnected_resumable();
                    }
                }
                Err(_) => {
                    self.active_transfer_id = None;
                    managed.transfer = None;
                    managed.staging_reservation = None;
                    managed.status = TransferStatus::FailedIntegrity;
                    managed.detail = Some(en("Transfer finish check failed.").to_owned());
                    if let Some(path) = managed.staging_path.take() {
                        remove_staging_file(&path);
                    }
                }
            }
            return;
        }
        if managed.wire_file.direction == FileDirection::Upload {
            match transfer.upload(session) {
                Ok(chunk) => {
                    managed.awaiting_ack = true;
                    if channels.transport().send(&chunk).is_err() {
                        self.transport_failed = true;
                        managed.mark_disconnected_resumable();
                    }
                }
                Err(_) => {
                    self.active_transfer_id = None;
                    self.needs_transport_reset = true;
                    managed.transfer = None;
                    managed.status = TransferStatus::FailedIntegrity;
                    managed.detail = Some(en("Reading the local upload file failed.").to_owned());
                }
            }
        }
    }

    /// Sends one captured 5 ms microphone [`Block`] over the live TLS audio route.
    #[allow(dead_code)]
    pub fn send_microphone_block(&mut self, block: Block) -> Result<(), AudioError> {
        let (Some(channels), Some(route)) =
            (self.channels.as_mut(), self.routes.microphone.as_ref())
        else {
            return Err(AudioError::Unavailable);
        };
        channels.microphone(&mut self.controller, route, || Ok(block))
    }

    /// Seals and sends one local clipboard payload over the live TLS clipboard route.
    #[allow(dead_code)]
    pub fn send_clipboard_copy(
        &mut self,
        payload: DesktopClipboardPayload,
    ) -> Result<(), ClipboardError> {
        let (Some(channels), Some(route)) =
            (self.channels.as_mut(), self.routes.clipboard.as_ref())
        else {
            return Err(ClipboardError::Unavailable);
        };
        let item = self.media_clipboard.prepare_outbound_item(payload)?;
        let format = item.format();
        let revision = self.media_clipboard.bump_revision()?;
        let mut slot = Some(item);
        if route.interleaved() {
            channels.queue_copy(&mut self.controller, route, revision, format, |_, _| {
                slot.take().ok_or(ClipboardError::Unavailable)
            })
        } else {
            channels.copy(&mut self.controller, route, revision, format, |_, _| {
                slot.take().ok_or(ClipboardError::Unavailable)
            })
        }
    }

    /// Reads the latest file offer id bound to the current clipboard revision.
    #[allow(dead_code)]
    pub fn active_clipboard_file_offer(&mut self) -> Result<OfferId, ClipboardError> {
        let (Some(channels), Some(route)) =
            (self.channels.as_mut(), self.routes.clipboard.as_ref())
        else {
            return Err(ClipboardError::Unavailable);
        };
        let rev = self.media_clipboard.current_revision();
        channels.file_offer(&self.controller, route, rev)
    }

    /// Dispatches one queued [`InputId`] over the live TLS input route if bound.
    pub fn dispatch_input(&mut self, id: InputId) -> Result<(), InputError> {
        let (Some(channels), Some(route)) = (self.channels.as_mut(), self.routes.input.as_ref())
        else {
            // When running locally before the host TLS listener is attached, consume
            // via WindowController so held-input tracking stays accurate.
            self.controller
                .dispatch(id)
                .map(|_| ())
                .map_err(|_| InputError::Stale)?;
            return Ok(());
        };
        channels.dispatch(&mut self.controller, route, id)
    }

    /// Handles an SDL keyboard event on a managed Work window. Intercepts
    /// `Ctrl+Alt+Shift+R` (`ReleaseInput`) before any key can reach the host and
    /// immediately triggers full input release, frame clear, and audio/clipboard teardown.
    pub fn handle_sdl_key<S: WorkVideoSink>(
        &mut self,
        scancode: SDL_Scancode,
        modifiers: SDL_Keymod,
        down: bool,
        repeat: bool,
        sink: &mut S,
    ) -> Option<TeardownReport> {
        match self
            .media_input
            .translate_key(scancode, modifiers, down, repeat)
        {
            TranslatedKey::ReleaseInput => Some(self.handle_release_input(sink)),
            TranslatedKey::HidKey { code, down } => {
                if let Ok(id) = self.controller.queue_key(u32::from(code), down) {
                    let _ = self.dispatch_input(id);
                }
                None
            }
            TranslatedKey::Ignored => None,
        }
    }

    /// Handles a pointer event targeting one managed surface window.
    pub fn handle_sdl_pointer(
        &mut self,
        surface: SurfaceKey,
        x: f32,
        y: f32,
        action: PointerAction,
    ) {
        if self.media_input.is_released_locally() {
            if matches!(action, PointerAction::Down(_)) {
                self.media_input.engage();
                if self.soft_suspended {
                    self.resume_from_soft_suspend(surface);
                    if self.endpoint.role == Role::Control {
                        self.desired.input = Some(surface);
                    }
                    self.reconcile_channels();
                }
            } else {
                return;
            }
        }
        if let Ok(id) = self
            .windows
            .queue_pointer(&mut self.controller, surface, x, y, action)
        {
            let _ = self.dispatch_input(id);
        }
    }

    /// Handles a native mouse wheel event (`SDL_EVENT_MOUSE_WHEEL`) targeting one
    /// managed surface window: verifies confirmed focused surface route (H3), drops
    /// black-bar hits, scales `(dx, dy)` to canonical `i16` wheel ticks, and forwards
    /// over `Channels::send_wheel` (gated by `capabilities.wheel_input`, NEVER retiring
    /// the input channel on `Denied`).
    pub fn handle_sdl_wheel(
        &mut self,
        surface: SurfaceKey,
        mouse_x: f32,
        mouse_y: f32,
        dx: f32,
        dy: f32,
        flipped: bool,
    ) -> usize {
        if self.media_input.is_released_locally() {
            return 0;
        }
        // H3: Require the wheel event's SDL surface to match the confirmed focused route.
        if self.controller.focused() != Some(surface) {
            return 0;
        }
        if self.channels.is_some() && self.routes.input_surface != Some(surface) {
            return 0;
        }
        let Ok(Some(pt)) = self
            .windows
            .map_pointer(&self.controller, surface, mouse_x, mouse_y)
        else {
            return 0;
        };
        let (Ok(px), Ok(py)) = (u32::try_from(pt.physical_x), u32::try_from(pt.physical_y)) else {
            return 0;
        };
        let Some((tick_x, tick_y)) = self.media_input.translate_wheel_ticks(dx, dy, flipped) else {
            return 0;
        };
        if let (Some(channels), Some(route)) = (self.channels.as_mut(), self.routes.input.as_ref())
        {
            match channels.send_wheel(&mut self.controller, route, px, py, tick_x, tick_y) {
                Ok(()) => 1,
                // Gated cleanly by capabilities.wheel_input: never retire input channel on Denied!
                Err(InputError::Denied) => 0,
                Err(_) => 0,
            }
        } else {
            1
        }
    }

    /// Handles a windowless or cross-surface `SDL_EVENT_PEN_PROXIMITY_OUT` (H3),
    /// emitting a terminal zero-pressure lift at the last valid coordinates even
    /// when `windowID == 0` or no Work window currently holds focus.
    pub fn handle_sdl_pen_proximity_out(&mut self, event: &SDL_Event) -> bool {
        if !is_sdl_pen_proximity_out(event) {
            return false;
        }
        if !self.media_input.has_active_pen() {
            return false;
        }
        self.release_active_pen();
        true
    }

    /// Handles an SDL3 pen/stylus event targeting one managed surface window.
    /// Strictly gated by `Role::Control`, `capabilities.pen_input`, `PeripheralClass::Tablet`,
    /// and confirmed focused surface matching (H3). Never retires the input channel on
    /// `Denied` and always emits clean zero-pressure pen-lift on proximity out or release.
    pub fn handle_sdl_pen(&mut self, surface: SurfaceKey, event: &SDL_Event) -> bool {
        if is_sdl_pen_proximity_out(event) {
            return self.handle_sdl_pen_proximity_out(event);
        }
        if self.endpoint.role != Role::Control
            || !self.tablet_granted
            || !self.capabilities.pen_input
        {
            if self.media_input.has_active_pen() {
                self.release_active_pen();
            }
            return false;
        }
        // H3: Require pen target surface to match the confirmed focused route.
        if self.controller.focused() != Some(surface)
            || (self.channels.is_some() && self.routes.input_surface != Some(surface))
        {
            return false;
        }
        let windows = &self.windows;
        let controller = &self.controller;
        let translated = self.media_input.translate_sdl_pen(event, |x, y| {
            let pt = windows.map_pointer(controller, surface, x, y).ok()??;
            Some((
                u32::try_from(pt.physical_x).ok()?,
                u32::try_from(pt.physical_y).ok()?,
            ))
        });
        match translated {
            TranslatedPen::Sample(sample) => {
                if let (Some(channels), Some(route)) =
                    (self.channels.as_mut(), self.routes.input.as_ref())
                {
                    channels
                        .send_pen(&mut self.controller, route, sample)
                        .is_ok()
                } else {
                    true
                }
            }
            TranslatedPen::ProximityOut { .. } => {
                self.release_active_pen();
                true
            }
            TranslatedPen::Ignored => false,
        }
    }

    /// Records a local window move/snap position on `surface`.
    pub fn handle_window_move(&mut self, surface: SurfaceKey, x: i32, y: i32) {
        self.windows.handle_move(surface, x, y);
    }

    /// Marks a minimized surface window as restored.
    pub fn handle_window_restore(&mut self, surface: SurfaceKey) {
        self.windows.handle_restore(surface);
    }

    /// Updates local viewport geometry and letterbox layout for `surface` WITHOUT
    /// sending `QueuedEvent::Action` through `work_input` (which rejects actions, H8).
    pub fn handle_window_resize(&mut self, surface: SurfaceKey, width: u32, height: u32) {
        self.windows.update_local_viewport(surface, width, height);
    }

    /// Updates local minimized state for `surface` WITHOUT sending `QueuedEvent::Action`
    /// through `work_input` (H8).
    pub fn handle_window_minimize(&mut self, surface: SurfaceKey) {
        self.windows.set_local_minimized(surface, true);
    }

    /// Resolves the host-authenticated application ID bound to `surface` (when negotiated
    /// via workspace video) so the caller can issue a real `AppsOperation::CloseWindow`
    /// without sending `QueuedEvent::Action` to `work_input` or guessing synthetic IDs (H8).
    pub fn handle_window_close(&mut self, surface: SurfaceKey) -> Option<u64> {
        self.authenticated_app_for_surface(surface)
    }

    fn mark_all_surfaces_idr_needed(&mut self, extra_surface: Option<SurfaceKey>) {
        if let Some(snapshot) = self.controller.snapshot() {
            for s in &snapshot.surfaces {
                self.media_video.mark_idr_needed(s.key);
            }
        }
        if let Some(surface) = extra_surface {
            self.media_video.mark_idr_needed(surface);
        }
    }

    fn resume_from_soft_suspend(&mut self, focused_surface: SurfaceKey) {
        self.soft_suspended = false;
        if let Some((access, _)) = self.desired.clipboard {
            self.media_clipboard.set_access(access);
        }
        // H2: Demand a fresh keyframe on resume after focus-loss clearing; if incoming video
        // packets/frames were dropped while suspended, schedule video renegotiation so the host
        // encoder emits a clean IDR frame.
        self.mark_all_surfaces_idr_needed(Some(focused_surface));
        if std::mem::take(&mut self.video_keyframe_needed_on_resume)
            && self.has_host_video_tracks
            && self.channels.is_some()
        {
            self.video_request_gen = self.video_request_gen.saturating_add(1).max(1);
            self.video_retry_attempts = 0;
            self.video_terminal_error = None;
            self.pending_video_error_notice = None;
            self.desired.video = true;
        }
    }

    /// Routes native window focus through `MultiWindowManager`, releases held pen on the
    /// previous surface on `A -> B` switches, re-engages local input, updates `desired.input`,
    /// retires the previous surface's input route, and reconciles live TLS channels (H2).
    pub fn handle_window_focus(&mut self, surface: SurfaceKey) {
        let switched_surface = self
            .routes
            .input_surface
            .is_some_and(|prev| prev != surface);
        if switched_surface {
            self.release_active_pen();
        }
        self.media_input.engage();
        if self.soft_suspended {
            self.resume_from_soft_suspend(surface);
        } else if let Some((access, _)) = self.desired.clipboard {
            self.media_clipboard.set_access(access);
        }
        let _ = self.webauthn.set_focused(true);
        let _ = self.windows.focus_surface(&mut self.controller, surface);
        if self.endpoint.role == Role::Control {
            self.desired.input = Some(surface);
        }
        self.sync_channels();
        if switched_surface {
            self.routes.input = None;
            self.routes.input_surface = None;
        }
        self.reconcile_channels();
    }

    /// Immediate safety & privacy teardown on window focus loss: clears frames,
    /// releases all held keys/buttons, and tears down audio & clipboard channels.
    pub fn handle_focus_loss<S: WorkVideoSink>(&mut self, sink: &mut S) -> TeardownReport {
        self.soft_teardown(TeardownReason::FocusLoss, sink)
    }

    /// Immediate safety & privacy teardown on `ReleaseInput` (`Ctrl+Alt+Shift+R`
    /// or toolbar Release Input): releases held keys/buttons, clears frames, and
    /// tears down audio & clipboard channels while keeping the workstation alive.
    pub fn handle_release_input<S: WorkVideoSink>(&mut self, sink: &mut S) -> TeardownReport {
        self.soft_teardown(TeardownReason::ReleaseInput, sink)
    }

    /// Clean user disconnect (leaves the workstation running on the PC): tears down
    /// frames, held inputs, audio, clipboard, TLS channels, and auxiliary windows.
    pub fn handle_disconnect<S: WorkVideoSink>(&mut self, sink: &mut S) -> TeardownReport {
        self.release_active_pen();
        self.abort_webauthn_before_teardown(WebAuthnCancelReason::Disconnected);
        let release = self.media_input.release_all_held(&mut self.controller);
        let _ = self.controller.disconnect();
        self.hard_teardown(TeardownReason::Disconnect, release, sink)
    }

    /// Handoff teardown (releases control so another granted device can take it):
    /// tears down frames, held inputs, audio, clipboard, TLS channels, and windows.
    pub fn handle_handoff<S: WorkVideoSink>(&mut self, sink: &mut S) -> TeardownReport {
        self.release_active_pen();
        self.abort_webauthn_before_teardown(WebAuthnCancelReason::Disconnected);
        let release = self.media_input.release_all_held(&mut self.controller);
        let _ = self
            .controller
            .handoff(self.stamp.generation, self.stamp.selection_revision);
        self.hard_teardown(TeardownReason::Handoff, release, sink)
    }

    /// Immediate teardown on host revocation, isolation loss, or identity change.
    pub fn handle_revocation<S: WorkVideoSink>(
        &mut self,
        reason: LossReason,
        sink: &mut S,
    ) -> TeardownReport {
        self.release_active_pen();
        let wa_reason = if reason == LossReason::IsolationLost {
            WebAuthnCancelReason::IsolationLost
        } else {
            WebAuthnCancelReason::GrantRevoked
        };
        self.abort_webauthn_before_teardown(wa_reason);
        let release = self.media_input.release_all_held(&mut self.controller);
        let _ = self.controller.lose(reason);
        self.hard_teardown(TeardownReason::Revoked(reason), release, sink)
    }

    /// Immediate teardown on unexpected TLS/network connection loss.
    pub fn handle_connection_lost<S: WorkVideoSink>(&mut self, sink: &mut S) -> TeardownReport {
        self.handle_connection_lost_with_hook(sink, |_| {})
    }

    /// Immediate teardown on unexpected TLS/network connection loss, invoking `before_destroy`
    /// STRICTLY BEFORE any managed window or SDL renderer is destroyed (H1).
    pub fn handle_connection_lost_with_hook<S: WorkVideoSink>(
        &mut self,
        sink: &mut S,
        before_destroy: impl FnMut(&[NativeWindowId]),
    ) -> TeardownReport {
        self.media_input.clear_pen();
        self.abort_webauthn_before_teardown(WebAuthnCancelReason::Disconnected);
        let release = self.media_input.release_all_held(&mut self.controller);
        let _ = self.controller.connection_lost();
        self.hard_teardown_with_hook(
            TeardownReason::ConnectionLost,
            release,
            sink,
            before_destroy,
        )
    }

    /// Immediate teardown when the host reports the workstation ended/signed out.
    pub fn handle_host_ended<S: WorkVideoSink>(&mut self, sink: &mut S) -> TeardownReport {
        self.release_active_pen();
        self.abort_webauthn_before_teardown(WebAuthnCancelReason::Disconnected);
        let release = self.media_input.release_all_held(&mut self.controller);
        let _ = self.controller.host_ended();
        self.hard_teardown(TeardownReason::HostEnded, release, sink)
    }

    fn abort_webauthn_before_teardown(&mut self, reason: WebAuthnCancelReason) {
        if let Some(out) = self.webauthn.abort_with_reason(reason) {
            self.send_webauthn_outbound(out);
        }
    }

    fn soft_teardown<S: WorkVideoSink>(
        &mut self,
        reason: TeardownReason,
        sink: &mut S,
    ) -> TeardownReport {
        self.release_active_pen();
        let release = self.media_input.release_all_held(&mut self.controller);
        self.media_video.clear_all(sink);
        self.windows.clear_all_frames();
        self.mark_all_surfaces_idr_needed(None);
        if self.has_host_video_tracks {
            // H2: Clearing live video decoders discards reference state even when zero
            // intervening packets arrive before refocus, so always schedule a fresh IDR
            // renegotiation on resume!
            self.video_keyframe_needed_on_resume = true;
        }
        self.media_audio.teardown();
        self.media_clipboard.teardown();
        let webauthn_cancel = match reason {
            TeardownReason::FocusLoss => self.webauthn.on_focus_lost(),
            _ => self.webauthn.cancel(None),
        };
        if let Some(out) = webauthn_cancel {
            self.send_webauthn_outbound(out);
        }
        self.controller
            .stop_audio(nightjar_policy::workstation::AudioDirection::Playback);
        self.controller
            .stop_audio(nightjar_policy::workstation::AudioDirection::Microphone);
        self.controller.stop_clipboard();
        // H2: Suspend channel reconciliation until explicit refocus AND clear ALL routes
        // retired above (`playback`, `microphone`, `clipboard`, and `input` retired by
        // `release_all_held`) so subsequent `poll()` ticks CANNOT reopen playback, microphone,
        // clipboard, or input before refocus! Keep an already-bound `routes.webauthn` handle
        // intact because `self.controller` keeps `Service::WebAuthn` alive across focus loss
        // (only aborting any in-flight ceremony above via `on_focus_lost`).
        self.soft_suspended = true;
        self.routes.playback = None;
        self.routes.microphone = None;
        self.routes.clipboard = None;
        self.routes.input = None;
        self.routes.input_surface = None;
        self.confirmed_clipboard_access = None;
        self.pending_clipboard_bind = None;
        self.desired.input = None;
        self.sync_channels();
        TeardownReport {
            reason,
            release,
            frames_cleared: true,
            audio_torn_down: true,
            clipboard_torn_down: true,
            windows_destroyed: false,
        }
    }

    fn hard_teardown<S: WorkVideoSink>(
        &mut self,
        reason: TeardownReason,
        release: ReleaseReport,
        sink: &mut S,
    ) -> TeardownReport {
        self.hard_teardown_with_hook(reason, release, sink, |_| {})
    }

    fn hard_teardown_with_hook<S: WorkVideoSink>(
        &mut self,
        reason: TeardownReason,
        release: ReleaseReport,
        sink: &mut S,
        before_destroy: impl FnMut(&[NativeWindowId]),
    ) -> TeardownReport {
        self.release_active_pen();
        self.active = false;
        self.soft_suspended = false;
        self.video_keyframe_needed_on_resume = false;
        self.has_presented_frame = false;
        self.media_video.clear_all(sink);
        self.media_audio.teardown();
        self.media_clipboard.teardown();
        let webauthn_reason = match reason {
            TeardownReason::Revoked(LossReason::IsolationLost) => {
                WebAuthnCancelReason::IsolationLost
            }
            TeardownReason::Revoked(_) => WebAuthnCancelReason::GrantRevoked,
            _ => WebAuthnCancelReason::Disconnected,
        };
        if let Some(out) = self.webauthn.abort_with_reason(webauthn_reason) {
            self.send_webauthn_outbound(out);
        }
        self.controller
            .stop_audio(nightjar_policy::workstation::AudioDirection::Playback);
        self.controller
            .stop_audio(nightjar_policy::workstation::AudioDirection::Microphone);
        self.controller.stop_clipboard();
        self.controller.stop_webauthn();
        self.pending_file = None;
        self.pending_video = None;
        self.pending_service_bind = None;
        self.pending_clipboard_bind = None;
        self.local_outbound_sync_pending = false;
        self.active_transfer_id = None;
        self.needs_transport_reset = false;
        self.desired = DesiredChannels::default();
        self.confirmed_clipboard_access = None;
        self.video_retry_attempts = 0;
        self.video_terminal_error = None;
        self.pending_video_error_notice = None;
        // M3: Truncate & unlink open verified staging handles BEFORE releasing reservations.
        for job in self.pending_download_publishes.drain(..) {
            cleanup_verified_staging_handle(Some(job.handle), Some(&job.staging_path));
            drop(job.staging_reservation);
        }
        let preserve_resumable = matches!(
            reason,
            TeardownReason::Disconnect | TeardownReason::ConnectionLost
        ) && self.endpoint.role == Role::Control;
        if preserve_resumable {
            // Preserve paused FileBindings & staging handles so a subsequent reconnect on
            // the same WindowController can resume over RWBN kind 8 with fresh consent.
            for transfer in self.file_transfers.values_mut() {
                transfer.mark_disconnected_resumable();
            }
        } else {
            self.controller.stop_files();
            self.transfers.clear();
            self.file_transfers.clear();
        }
        self.video = None;
        self.has_host_video_tracks = false;
        self.authenticated_window_apps.clear();
        if let Some(mut channels) = self.channels.take() {
            channels.close(&mut self.controller);
        }
        self.routes.clear();
        self.pending_input_surface = None;
        #[cfg(test)]
        if let Some(trace) = self.drop_trace.as_ref()
            && let Ok(mut guard) = trace.lock()
        {
            guard.push("runtime_destroy_windows");
        }
        self.windows.destroy_all_with_hook(before_destroy);
        TeardownReport {
            reason,
            release,
            frames_cleared: true,
            audio_torn_down: true,
            clipboard_torn_down: true,
            windows_destroyed: true,
        }
    }

    fn sync_channels(&mut self) {
        if let Some(channels) = self.channels.as_mut()
            && channels.sync(&mut self.controller).is_err()
        {
            // H2: Escalate fatal transport sync failure into full connection-loss teardown.
            channels.close(&mut self.controller);
            self.channels = None;
            self.routes.clear();
            self.confirmed_clipboard_access = None;
            self.pending_clipboard_bind = None;
            self.pending_service_bind = None;
            self.pending_input_surface = None;
            self.pending_video = None;
            self.pending_file = None;
            self.transport_failed = true;
        }
    }

    /// Clean teardown using the caller's live [`WorkVideoSink`] (for coordinator shutdown).
    pub fn shutdown_with_sink<S: WorkVideoSink>(&mut self, sink: &mut S) {
        let _ = self.handle_disconnect(sink);
    }

    /// Fallback teardown using a [`NoopVideoSink`] (for last-resort `Drop`).
    pub fn shutdown_now(&mut self) {
        let mut sink = NoopVideoSink::default();
        let _ = self.handle_disconnect(&mut sink);
    }
}

impl<B: NativeWindowBackend> Drop for WorkSessionRuntime<B> {
    fn drop(&mut self) {
        if self.active || self.windows.surface_count() > 0 || self.channels.is_some() {
            self.shutdown_now();
        }
    }
}

fn parse_presentation_id(scope: &str) -> u64 {
    if let Ok(parsed) = scope.trim().parse::<u64>()
        && parsed != 0
    {
        return parsed;
    }
    // Deterministic nonzero fallback when the host supplies an opaque non-numeric scope token.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in scope.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workstation::windows::test_backend::FakeWindowBackend;
    use nightjar_core::work_clipboard::Item;
    use nightjar_desktop_media::workstation::audio::WORK_PLAYBACK_BLOCK_SAMPLES;
    use nightjar_policy::workstation::windows::{
        Incarnation, Rect, Surface, SurfaceKind, WindowId,
    };
    use sdl3_sys::everything::*;

    fn test_identity() -> ClientIdentity {
        ClientIdentity::generate().unwrap()
    }

    fn test_record(cert_pem: &str) -> HostRecord {
        HostRecord {
            unique_id: "pc-work-1".into(),
            name: "WorkstationPC".into(),
            address: "127.0.0.1".into(),
            http_port: 47989,
            https_port: 47984,
            server_certificate: Some(cert_pem.to_owned()),
            ..Default::default()
        }
    }

    fn test_ticket() -> AttachmentTicket {
        AttachmentTicket {
            attachment_token: "work_tok_abc123".into(),
            generation: 11,
            role: WireRole::Control,
            scope: "7".into(),
            work_alpn: WORK_ALPN.into(),
            work_port: 47991,
        }
    }

    fn sample_surface(window: u64, kind: SurfaceKind, parent: Option<SurfaceKey>) -> Surface {
        Surface {
            key: SurfaceKey::new(WindowId::new(window), Incarnation::new(1)),
            kind,
            parent,
            modal: kind == SurfaceKind::Dialog,
            bounds: Rect {
                x: 0,
                y: 0,
                width: 1280,
                height: 720,
            },
            scale_pct: 100,
        }
    }

    fn sample_video_track(window: u64, width: u32, height: u32) -> Track {
        Track {
            window,
            incarnation: 1,
            base: 1,
            x: 0,
            y: 0,
            width,
            height,
            scale_pct: 100,
            video_width: width,
            video_height: height,
            format: 0x0100, // HEVC
            colorspace: 1,
            hdr: false,
            packing: 0,
            full_range: false,
        }
    }

    /// Consumes the initial `RWBN` kind 5/6 video bind sent by `dial_and_attach` on a
    /// loopback `ServerTransport` without sending frames yet, returning the derived
    /// AES-128-GCM track keys.
    fn server_accept_video_bind_only(
        transport: &mut nightjar_core::work_connection::ServerTransport,
        token: &str,
        generation: u64,
        id: [u8; 16],
        tracks: &[Track],
    ) -> Vec<[u8; 16]> {
        let raw = transport.receive().expect("initial RWBN video bind");
        assert!(
            raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(5 | 6)),
            "expected RWBN video bind (kind 5/6), got {:?}",
            raw.get(..6)
        );
        let mut keys = Vec::new();
        transport
            .respond(|srv, req_raw, send| -> Result<(), WireError> {
                let verified = srv.receive(token, generation, req_raw)?;
                let (streams, reply) = verified.video(id, tracks, &[], None)?;
                for s in streams {
                    keys.push(*s.key);
                }
                if !send(&reply) {
                    return Err(WireError::Unavailable);
                }
                Ok(())
            })
            .expect("respond video bind");
        keys
    }

    /// Consumes the initial `RWBN` kind 5/6 video bind AND immediately delivers one
    /// real AES-128-GCM sealed `RWVD` HEVC IDR keyframe per track so every loopback
    /// test establishes presentation receipts through the authentic `work_video` path.
    fn server_accept_video_bind(
        transport: &mut nightjar_core::work_connection::ServerTransport,
        token: &str,
        generation: u64,
        id: [u8; 16],
        tracks: &[Track],
    ) -> Vec<[u8; 16]> {
        const HEVC_IDR: &[u8] =
            include_bytes!("../../../desktop-media/tests/fixtures/hevc-420-8.bin");
        let keys = server_accept_video_bind_only(transport, token, generation, id, tracks);
        for (track, key) in tracks.iter().zip(keys.iter()) {
            for rec in test_aes_gcm::build_rwvd_idr_records(
                generation,
                track.window,
                track.incarnation,
                key,
                1,
                HEVC_IDR,
            ) {
                transport.send(&rec).expect("send initial RWVD IDR");
            }
        }
        keys
    }

    /// Drains until `work_video` binds AND every host-authenticated surface has
    /// decoded and presented a real `RWVD` frame through the native sink.
    fn drain_video_bind<S: WindowedWorkVideoSink>(
        runtime: &mut WorkSessionRuntime<FakeWindowBackend>,
        sink: &mut S,
    ) {
        let deadline = Instant::now() + std::time::Duration::from_secs(3);
        while Instant::now() < deadline {
            let ready = !runtime.pending_video_negotiation()
                && runtime.has_video_receiver()
                && runtime.windows().surface_count() > 0
                && runtime.windows().surface_keys().into_iter().all(|k| {
                    runtime
                        .windows()
                        .descriptor(k)
                        .is_some_and(|d| d.presented_revision.is_some())
                });
            if ready {
                break;
            }
            let _ = runtime.poll_channels_or_teardown(sink);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            !runtime.pending_video_negotiation() && runtime.has_video_receiver(),
            "video RWBN bind should complete"
        );
        assert!(
            runtime.windows().surface_count() > 0
                && runtime.windows().surface_keys().into_iter().all(|k| runtime
                    .windows()
                    .descriptor(k)
                    .is_some_and(|d| d.presented_revision.is_some())),
            "initial RWVD frames should establish real presentation receipts"
        );
    }

    // Minimal pure-Rust AES-128-GCM + Moonlight RTP/NV video packetizer for the
    // B1 listener-to-render loopback test (avoids adding dev-dependencies).
    mod test_aes_gcm {
        const SBOX: [u8; 256] = [
            0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7,
            0xab, 0x76, 0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf,
            0x9c, 0xa4, 0x72, 0xc0, 0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5,
            0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15, 0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a,
            0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75, 0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e,
            0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84, 0x53, 0xd1, 0x00, 0xed,
            0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf, 0xd0, 0xef,
            0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
            0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff,
            0xf3, 0xd2, 0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d,
            0x64, 0x5d, 0x19, 0x73, 0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee,
            0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb, 0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c,
            0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79, 0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5,
            0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08, 0xba, 0x78, 0x25, 0x2e,
            0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a, 0x70, 0x3e,
            0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
            0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55,
            0x28, 0xdf, 0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f,
            0xb0, 0x54, 0xbb, 0x16,
        ];
        const RCON: [u8; 10] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];

        fn xtime(a: u8) -> u8 {
            (a << 1) ^ if (a & 0x80) != 0 { 0x1b } else { 0 }
        }

        fn expand_key(key: &[u8; 16]) -> [[u8; 16]; 11] {
            let mut rk = [[0u8; 16]; 11];
            rk[0] = *key;
            for r in 1..=10 {
                let prev = rk[r - 1];
                let mut t = [
                    SBOX[prev[13] as usize] ^ RCON[r - 1],
                    SBOX[prev[14] as usize],
                    SBOX[prev[15] as usize],
                    SBOX[prev[12] as usize],
                ];
                for c in 0..4 {
                    for i in 0..4 {
                        t[i] ^= prev[c * 4 + i];
                        rk[r][c * 4 + i] = t[i];
                    }
                }
            }
            rk
        }

        fn aes128_encrypt_block(rk: &[[u8; 16]; 11], input: &[u8; 16]) -> [u8; 16] {
            let mut s = *input;
            for i in 0..16 {
                s[i] ^= rk[0][i];
            }
            for (round, round_key) in rk.iter().enumerate().skip(1) {
                for b in &mut s {
                    *b = SBOX[*b as usize];
                }
                s = [
                    s[0], s[5], s[10], s[15], s[4], s[9], s[14], s[3], s[8], s[13], s[2], s[7],
                    s[12], s[1], s[6], s[11],
                ];
                if round < 10 {
                    for c in 0..4 {
                        let i = c * 4;
                        let (a0, a1, a2, a3) = (s[i], s[i + 1], s[i + 2], s[i + 3]);
                        let t = a0 ^ a1 ^ a2 ^ a3;
                        s[i] ^= t ^ xtime(a0 ^ a1);
                        s[i + 1] ^= t ^ xtime(a1 ^ a2);
                        s[i + 2] ^= t ^ xtime(a2 ^ a3);
                        s[i + 3] ^= t ^ xtime(a3 ^ a0);
                    }
                }
                for (slot, &key_byte) in s.iter_mut().zip(round_key.iter()) {
                    *slot ^= key_byte;
                }
            }
            s
        }

        fn gf_mul(x: u128, y: u128) -> u128 {
            let mut z = 0u128;
            let mut v = y;
            for i in (0..128).rev() {
                if (x >> i) & 1 != 0 {
                    z ^= v;
                }
                let lsb = v & 1;
                v >>= 1;
                if lsb != 0 {
                    v ^= 0xe100_0000_0000_0000_0000_0000_0000_0000;
                }
            }
            z
        }

        pub fn seal_aes128_gcm(
            key: &[u8; 16],
            iv: &[u8; 12],
            plaintext: &[u8],
        ) -> (Vec<u8>, [u8; 16]) {
            let rk = expand_key(key);
            let h = u128::from_be_bytes(aes128_encrypt_block(&rk, &[0u8; 16]));
            let mut j0 = [0u8; 16];
            j0[..12].copy_from_slice(iv);
            j0[15] = 1;
            let s0 = aes128_encrypt_block(&rk, &j0);

            let mut out = plaintext.to_vec();
            let mut ctr = 2u32;
            for chunk in out.chunks_mut(16) {
                let mut block = j0;
                block[12..16].copy_from_slice(&ctr.to_be_bytes());
                let ks = aes128_encrypt_block(&rk, &block);
                for (b, k) in chunk.iter_mut().zip(ks.iter()) {
                    *b ^= *k;
                }
                ctr = ctr.wrapping_add(1);
            }

            let mut y = 0u128;
            for chunk in out.chunks(16) {
                let mut blk = [0u8; 16];
                blk[..chunk.len()].copy_from_slice(chunk);
                y = gf_mul(y ^ u128::from_be_bytes(blk), h);
            }
            let mut len_blk = [0u8; 16];
            let bit_len = (out.len() as u64) * 8;
            len_blk[8..16].copy_from_slice(&bit_len.to_be_bytes());
            y = gf_mul(y ^ u128::from_be_bytes(len_blk), h);
            let tag = (y ^ u128::from_be_bytes(s0)).to_be_bytes();
            (out, tag)
        }

        /// Builds real AES-128-GCM encrypted `RWVD` datagrams for one HEVC/H264 IDR frame.
        pub fn build_rwvd_idr_records(
            generation: u64,
            window: u64,
            incarnation: u64,
            key: &[u8; 16],
            frame_num: u32,
            bitstream: &[u8],
        ) -> Vec<Vec<u8>> {
            const PACKET_SIZE: usize = 1392;
            let slice = PACKET_SIZE - 16;
            let mut data = vec![1, 0, 0, 2]; // FrameType::Idr = 2
            let total = bitstream.len() + 8;
            let last = if total.is_multiple_of(slice) {
                slice
            } else {
                total % slice
            };
            data.extend_from_slice(&(last as u16).to_le_bytes());
            data.extend_from_slice(&[0, 0]);
            data.extend_from_slice(bitstream);
            let count = total.div_ceil(slice);
            let mut records = Vec::with_capacity(count);
            for i in 0..count {
                let mut pkt = vec![0u8; PACKET_SIZE + 16];
                pkt[16..20].copy_from_slice(&((i as u32) << 8).to_le_bytes());
                pkt[24] = 1 | if i == 0 { 4 } else { 0 } | if i == count - 1 { 2 } else { 0 };
                pkt[26] = 0x10;
                let chunk = &data[(i * slice).min(data.len())..((i + 1) * slice).min(data.len())];
                pkt[32..32 + chunk.len()].copy_from_slice(chunk);
                pkt[0] = 0x90;
                pkt[2..4].copy_from_slice(&((100 + i) as u16).to_be_bytes());
                pkt[4..8].copy_from_slice(&(frame_num * 1500).to_be_bytes());
                pkt[20..24].copy_from_slice(&frame_num.to_le_bytes());
                let info = ((i as u32) << 12) | ((count as u32) << 22);
                pkt[28..32].copy_from_slice(&info.to_le_bytes());

                let mut iv = [0u8; 12];
                iv[..8].copy_from_slice(&(((frame_num as u64) << 16) | (i as u64)).to_le_bytes());
                let (ct, tag) = seal_aes128_gcm(key, &iv, &pkt);
                let mut rec = Vec::with_capacity(32 + 32 + ct.len());
                rec.extend_from_slice(b"RWVD\x01\0\0\0");
                rec.extend_from_slice(&generation.to_le_bytes());
                rec.extend_from_slice(&window.to_le_bytes());
                rec.extend_from_slice(&incarnation.to_le_bytes());
                rec.extend_from_slice(&iv);
                rec.extend_from_slice(&frame_num.to_le_bytes());
                rec.extend_from_slice(&tag);
                rec.extend_from_slice(&ct);
                records.push(rec);
            }
            records
        }
    }

    #[test]
    fn tls_endpoint_enforces_alpn_pinned_cert_and_redacts_secrets() {
        let id = test_identity();
        let record = test_record(id.certificate_pem());
        let mut ticket = test_ticket();

        let ep = WorkTlsEndpoint::prepare(&ticket, &record, &id).unwrap();
        assert_eq!(ep.alpn, WORK_ALPN);
        assert_eq!(ep.work_port, 47991);
        assert!(ep.tls_1_3_only);
        assert!(ep.resumption_disabled);
        assert!(ep.early_data_disabled);
        assert!(!format!("{ep:?}").contains("work_tok_abc123"));

        // Wrong ALPN rejected.
        ticket.work_alpn = "h2".into();
        assert!(WorkTlsEndpoint::prepare(&ticket, &record, &id).is_err());

        // Missing host cert rejected.
        ticket.work_alpn = WORK_ALPN.into();
        let mut unpaired = record.clone();
        unpaired.server_certificate = None;
        assert!(WorkTlsEndpoint::prepare(&ticket, &unpaired, &id).is_err());
    }

    #[test]
    fn focus_loss_release_input_handoff_and_revocation_clear_frames_keys_audio_and_clipboard() {
        let id = test_identity();
        let record = test_record(id.certificate_pem());
        let ticket = test_ticket();
        let mut runtime = WorkSessionRuntime::open_from_ticket(
            1,
            ticket,
            &record,
            &id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();

        let app = sample_surface(10, SurfaceKind::Application, None);
        runtime.switch_presentation(PresentationMode::AppWindows);
        runtime
            .reconcile_snapshot(
                SurfaceSnapshot {
                    stamp: runtime.stamp(),
                    revision: 1,
                    surfaces: vec![app],
                    focused: Some(app.key),
                },
                &mut sink,
            )
            .unwrap();
        runtime
            .accept_surface_frame(SurfaceFrame {
                stamp: runtime.stamp(),
                snapshot_revision: 1,
                surface: app.key,
                revision: 1,
            })
            .unwrap();

        // Populate frame, held key, audio block, and clipboard item.
        runtime.media_video_mut().record_presented_frame(
            nightjar_desktop_media::workstation::video::PresentedSurfaceFrame {
                surface: app.key,
                revision: 1,
                width: 1280,
                height: 720,
                format: 0x0100,
                hdr: false,
                full_range: false,
                frame_number: 1,
                is_idr: true,
                payload: vec![0xFF; 64],
            },
        );
        runtime.media_audio_mut().set_playback_enabled(true);
        let now = Instant::now();
        runtime
            .media_audio_mut()
            .push_playback_block(&vec![9i16; WORK_PLAYBACK_BLOCK_SAMPLES], now, now)
            .unwrap();
        runtime.media_clipboard_mut().set_access(ClipboardAccess {
            read: true,
            write: true,
            files_read: false,
            files_write: false,
        });
        let rev = runtime.media_clipboard().current_revision();
        runtime
            .media_clipboard_mut()
            .accept_remote_item(rev, Item::Text("secret".into()))
            .unwrap();
        let k_id = runtime.controller_mut().queue_key(0x04, true).unwrap();
        runtime.dispatch_input(k_id).unwrap();
        assert_eq!(runtime.controller().held_inputs().len(), 1);
        assert_eq!(runtime.media_video().presented_surface_count(), 1);
        assert_eq!(runtime.media_audio().queued_playback_blocks(), 1);
        assert!(runtime.media_clipboard().last_received().is_some());

        // Focus loss clears frames, releases held keys, and tears down audio & clipboard.
        let report = runtime.handle_focus_loss(&mut sink);
        assert_eq!(report.reason, TeardownReason::FocusLoss);
        assert_eq!(report.release.released.len(), 1);
        assert!(runtime.controller().held_inputs().is_empty());
        assert_eq!(runtime.media_video().presented_surface_count(), 0);
        assert_eq!(runtime.media_audio().queued_playback_blocks(), 0);
        assert!(!runtime.media_audio().playback_enabled());
        assert!(runtime.media_clipboard().last_received().is_none());

        // Re-engage, hold a key, and trigger Ctrl+Alt+Shift+R ReleaseInput shortcut.
        runtime.media_input_mut().engage();
        runtime
            .accept_surface_frame(SurfaceFrame {
                stamp: runtime.stamp(),
                snapshot_revision: 1,
                surface: app.key,
                revision: 2,
            })
            .unwrap();
        runtime.media_video_mut().record_presented_frame(
            nightjar_desktop_media::workstation::video::PresentedSurfaceFrame {
                surface: app.key,
                revision: 2,
                width: 1280,
                height: 720,
                format: 0x0100,
                hdr: false,
                full_range: false,
                frame_number: 2,
                is_idr: true,
                payload: vec![0xEE; 64],
            },
        );
        let k2 = runtime.controller_mut().queue_key(0x05, true).unwrap();
        runtime.dispatch_input(k2).unwrap();
        let mods = SDL_KMOD_LCTRL | SDL_KMOD_LALT | SDL_KMOD_LSHIFT;
        let rel_report = runtime
            .handle_sdl_key(SDL_SCANCODE_R, mods, true, false, &mut sink)
            .expect("ReleaseInput chord must trigger teardown");
        assert_eq!(rel_report.reason, TeardownReason::ReleaseInput);
        assert_eq!(rel_report.release.released.len(), 1);
        assert_eq!(runtime.media_video().presented_surface_count(), 0);

        // Revocation transitions phase to Blocked and destroys auxiliary windows.
        let rev_report = runtime.handle_revocation(LossReason::Revoked, &mut sink);
        assert_eq!(
            rev_report.reason,
            TeardownReason::Revoked(LossReason::Revoked)
        );
        assert!(rev_report.windows_destroyed);
        assert_eq!(runtime.phase(), Phase::Blocked);
        assert!(!runtime.is_active());
        assert_eq!(runtime.windows().surface_count(), 0);
    }

    #[test]
    fn loopback_tls13_runtime_attaches_and_tears_down_immediately_on_server_disconnect() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::time::Duration;

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();

        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());

        let (close_tx, close_rx) = std::sync::mpsc::channel::<()>();
        let server_token = ticket.attachment_token.clone();
        let server_gen = ticket.generation;
        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&server_token, server_gen, Duration::from_secs(5))
                .expect("loopback TLS 1.3 ServerTransport");
            assert!(transport.matches(&server_token, server_gen));

            // Accept initial RWBN kind 5 video bind sent by dial_and_attach (B1).
            let _ = server_accept_video_bind(
                &mut transport,
                &server_token,
                server_gen,
                [0x50; 16],
                &[sample_video_track(10, 1280, 720)],
            );

            // Accept one input bind request so the runtime dispatches a real key over TLS 1.3.
            let _ = transport.delivery(true).unwrap().expect("input bind");
            transport
                .respond(|srv, raw, send| -> Result<(), WireError> {
                    let verified = srv.receive(&server_token, server_gen, raw)?;
                    let (_channel, reply) = verified.input([0x5A; 16])?;
                    if !send(&reply) {
                        return Err(WireError::Unavailable);
                    }
                    Ok(())
                })
                .expect("respond input bind");

            // Read one input record, then wait for close signal and close the socket.
            let _ = transport.delivery(true).unwrap().expect("input key record");
            let _ = close_rx.recv();
            transport.close();
        });

        let mut runtime = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .expect("live loopback connect_from_ticket");
        assert!(runtime.is_active());
        assert!(runtime.has_live_channels());

        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut runtime, &mut sink);
        assert!(runtime.has_video_receiver());
        runtime.switch_presentation(PresentationMode::AppWindows);

        // Input route negotiates automatically via reconcile_channels after real RWVD presentation!
        let mut bound = runtime.has_input_route();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !bound {
            if let Ok(Some(ChannelEvent::Bound(route))) = runtime.poll_channels()
                && route.service() == Service::Input
            {
                bound = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(bound, "input route must bind over loopback TLS 1.3");

        let key_id = runtime.controller_mut().queue_key(0x04, true).unwrap();
        runtime.dispatch_input(key_id).unwrap();
        assert_eq!(runtime.controller().held_inputs().len(), 1);
        assert_eq!(runtime.media_video().presented_surface_count(), 1);

        // Trigger server disconnect and wait for server thread to close the socket.
        close_tx.send(()).unwrap();
        server_thread.join().unwrap();

        // Polling must observe disconnect and tear down frames, held keys, and windows immediately.
        let mut teardown = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Err(report) = runtime.poll_channels_or_teardown(&mut sink) {
                teardown = Some(report);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let report = teardown.expect("server disconnect must trigger immediate teardown");
        assert_eq!(report.reason, TeardownReason::ConnectionLost);
        assert!(report.frames_cleared);
        assert!(report.windows_destroyed);
        assert_eq!(runtime.media_video().presented_surface_count(), 0);
        assert!(runtime.controller().held_inputs().is_empty());
        assert!(!runtime.is_active());
        assert!(!runtime.has_live_channels());
        assert_eq!(runtime.phase(), Phase::Detached);
        assert_eq!(runtime.windows().surface_count(), 0);
    }

    #[test]
    fn rwvd_header_parser_enforces_exact_32_byte_wire_contract() {
        let mut valid = Vec::new();
        valid.extend_from_slice(RWVD_MAGIC);
        valid.push(RWVD_VERSION);
        valid.extend_from_slice(&[0u8; 3]);
        valid.extend_from_slice(&11u64.to_le_bytes());
        valid.extend_from_slice(&42u64.to_le_bytes());
        valid.extend_from_slice(&3u64.to_le_bytes());
        valid.extend_from_slice(&[0xAA, 0xBB, 0xCC]);

        let parsed = parse_rwvd_record(&valid, 11).expect("valid RWVD header");
        assert_eq!(parsed.generation, 11);
        assert_eq!(parsed.window, 42);
        assert_eq!(parsed.incarnation, 3);
        assert_eq!(parsed.payload, &[0xAA, 0xBB, 0xCC]);

        // Mismatched generation rejected.
        assert!(parse_rwvd_record(&valid, 12).is_none());
        assert!(parse_rwvd_record(&valid, 0).is_none());

        // Wrong magic rejected.
        let mut bad_magic = valid.clone();
        bad_magic[0] = b'X';
        assert!(parse_rwvd_record(&bad_magic, 11).is_none());

        // Wrong version rejected.
        let mut bad_ver = valid.clone();
        bad_ver[4] = 2;
        assert!(parse_rwvd_record(&bad_ver, 11).is_none());

        // Nonzero reserved byte rejected.
        let mut bad_res = valid.clone();
        bad_res[6] = 1;
        assert!(parse_rwvd_record(&bad_res, 11).is_none());

        // Zero window or incarnation rejected.
        let mut zero_win = valid.clone();
        zero_win[16..24].copy_from_slice(&0u64.to_le_bytes());
        assert!(parse_rwvd_record(&zero_win, 11).is_none());
        let mut zero_inc = valid.clone();
        zero_inc[24..32].copy_from_slice(&0u64.to_le_bytes());
        assert!(parse_rwvd_record(&zero_inc, 11).is_none());

        // Empty payload rejected.
        assert!(parse_rwvd_record(&valid[..RWVD_HEADER_LEN], 11).is_none());
    }

    #[test]
    fn runtime_wheel_dispatches_without_held_keys_and_drops_when_released() {
        let id = test_identity();
        let record = test_record(id.certificate_pem());
        let ticket = test_ticket();
        let mut runtime = WorkSessionRuntime::open_from_ticket(
            1,
            ticket,
            &record,
            &id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = crate::workstation::present::SdlWorkVideoSink::new();
        let app = sample_surface(10, SurfaceKind::Application, None);
        runtime.switch_presentation(PresentationMode::AppWindows);
        runtime
            .reconcile_snapshot(
                SurfaceSnapshot {
                    stamp: runtime.stamp(),
                    revision: 1,
                    surfaces: vec![app],
                    focused: Some(app.key),
                },
                &mut sink,
            )
            .unwrap();
        runtime
            .accept_surface_frame(SurfaceFrame {
                stamp: runtime.stamp(),
                snapshot_revision: 1,
                surface: app.key,
                revision: 1,
            })
            .unwrap();

        let steps = runtime.handle_sdl_wheel(app.key, 640.0, 360.0, 0.0, -2.0, false);
        assert_eq!(steps, 1);
        assert!(
            runtime.controller().held_inputs().is_empty(),
            "native wheel events must never leave keys held"
        );

        // After Ctrl+Alt+Shift+R release, wheel events are suppressed.
        let _ = runtime.handle_release_input(&mut sink);
        assert_eq!(
            runtime.handle_sdl_wheel(app.key, 640.0, 360.0, 0.0, 1.0, false),
            0
        );
    }

    #[test]
    fn loopback_webauthn_negotiation_explicit_approval_cancel_and_revocation_abort() {
        use crate::workstation::webauthn::{
            AuthenticatorRequest, BackendOutcome, CTAP2_CMD_GET_ASSERTION, CancelHandle, CborValue,
            WorkWebAuthnBackend, encode_cbor, encode_ctap2_get_assertion_response,
        };
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_core::work_webauthn::{CancelReason, Record};
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::Duration;

        struct ScriptedBackend {
            invocations: Arc<AtomicUsize>,
            cancel_seen: Arc<AtomicBool>,
            outcomes: Arc<Mutex<Vec<Option<BackendOutcome>>>>,
            late_rx: Arc<Mutex<Option<std::sync::mpsc::Receiver<BackendOutcome>>>>,
        }
        impl WorkWebAuthnBackend for ScriptedBackend {
            fn api_version(&self) -> u32 {
                7
            }
            fn execute(&self, _req: AuthenticatorRequest, cancel: CancelHandle) -> BackendOutcome {
                self.invocations.fetch_add(1, Ordering::SeqCst);
                let flag = Arc::clone(&self.cancel_seen);
                cancel.set_hook(move || {
                    flag.store(true, Ordering::SeqCst);
                });
                let next = self.outcomes.lock().unwrap().remove(0);
                if let Some(outcome) = next {
                    return outcome;
                }
                let rx = self.late_rx.lock().unwrap().take().unwrap();
                loop {
                    if cancel.is_cancelled() {
                        return BackendOutcome::Cancelled(
                            cancel.reason().unwrap_or(CancelReason::UserCancelled),
                        );
                    }
                    match rx.recv_timeout(Duration::from_millis(5)) {
                        Ok(o) => return o,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(_) => return BackendOutcome::Cancelled(CancelReason::Disconnected),
                    }
                }
            }
        }

        let mut ctap2_req = vec![CTAP2_CMD_GET_ASSERTION];
        encode_cbor(
            &CborValue::Map(vec![
                (CborValue::Unsigned(1), CborValue::Text("github.com".into())),
                (CborValue::Unsigned(2), CborValue::Bytes(vec![0x42; 32])),
            ]),
            &mut ctap2_req,
        );
        let ctap2_resp =
            encode_ctap2_get_assertion_response(&[1, 2, 3], &[0xAA; 37], &[0xBB; 64], &[]);

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();

        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;
        let cid1 = [0xA1; 16];
        let cid2 = [0xA2; 16];
        let cid3 = [0xA3; 16];
        let ctap2_req_srv = ctap2_req.clone();
        let ctap2_resp_srv = ctap2_resp.clone();

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("loopback accept");

            // 0. Accept initial RWBN kind 5 video bind from dial_and_attach (B1).
            let _ = server_accept_video_bind(
                &mut transport,
                &token,
                generation,
                [0x54; 16],
                &[sample_video_track(10, 1280, 720)],
            );

            // 1. Accept Service::Input (auto-requested on presentation) + Service::WebAuthn (RWBN kind 10).
            let mut wa_channel = None;
            while wa_channel.is_none() {
                let bind_bytes = transport.receive().expect("service bind");
                assert!(bind_bytes.starts_with(b"RWBN"));
                let kind = bind_bytes.get(5).copied();
                transport
                    .respond(|srv, raw, send| -> Result<(), WireError> {
                        let verified = srv.receive(&token, generation, raw)?;
                        if kind == Some(10) {
                            let (ch, reply) = verified.webauthn([0x55; 16])?;
                            wa_channel = Some(ch);
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                        } else {
                            let (_in_ch, reply) = verified.input([0x56; 16])?;
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                        }
                        Ok(())
                    })
                    .expect("respond bind");
            }
            let mut ch = wa_channel.expect("channel");

            // 2. Send Version -> expect Version(7) immediately.
            let ver_wire = ch.seal(&Record::version(3).unwrap()).unwrap();
            transport.send(&ver_wire).unwrap();
            let ver_bytes = transport.receive().expect("version reply");
            assert!(ver_bytes.starts_with(b"RWWA"));
            assert_eq!(ch.open(&ver_bytes).unwrap(), Record::version(7).unwrap());

            // 3. Send Request 1 -> expect signed Response after explicit user approval.
            let req1_wire = ch
                .seal(&Record::request(cid1, "github.com", 30_000, &ctap2_req_srv).unwrap())
                .unwrap();
            transport.send(&req1_wire).unwrap();
            let resp1_bytes = transport.receive().expect("response 1");
            assert!(resp1_bytes.starts_with(b"RWWA"));
            assert_eq!(
                ch.open(&resp1_bytes).unwrap(),
                Record::response(cid1, 0, &ctap2_resp_srv).unwrap()
            );

            // 4. Send Request 2 -> expect UserCancelled on explicit Cancel.
            let req2_wire = ch
                .seal(&Record::request(cid2, "github.com", 30_000, &ctap2_req_srv).unwrap())
                .unwrap();
            transport.send(&req2_wire).unwrap();
            let cancel2_bytes = transport.receive().expect("cancel 2");
            assert!(cancel2_bytes.starts_with(b"RWWA"));
            assert_eq!(
                ch.open(&cancel2_bytes).unwrap(),
                Record::cancel(cid2, CancelReason::UserCancelled).unwrap()
            );

            // 5. Send Request 3 -> mid-ceremony revoke expects GrantRevoked + RWST(WebAuthn).
            let req3_wire = ch
                .seal(&Record::request(cid3, "github.com", 30_000, &ctap2_req_srv).unwrap())
                .unwrap();
            transport.send(&req3_wire).unwrap();
            let cancel3_bytes = transport.receive().expect("cancel 3");
            assert!(cancel3_bytes.starts_with(b"RWWA"));
            assert_eq!(
                ch.open(&cancel3_bytes).unwrap(),
                Record::cancel(cid3, CancelReason::GrantRevoked).unwrap()
            );
            let stopped = transport.receive().expect("stop webauthn");
            assert!(stopped.starts_with(b"RWST") && stopped.get(5) == Some(&10));
            transport.close();
        });

        let mut runtime = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let invocations = Arc::new(AtomicUsize::new(0));
        let cancel_seen = Arc::new(AtomicBool::new(false));
        let (late_tx, late_rx) = std::sync::mpsc::channel();
        runtime.set_webauthn_backend(Arc::new(ScriptedBackend {
            invocations: Arc::clone(&invocations),
            cancel_seen: Arc::clone(&cancel_seen),
            outcomes: Arc::new(Mutex::new(vec![
                Some(BackendOutcome::Signed(ctap2_resp.clone())),
                None,
            ])),
            late_rx: Arc::new(Mutex::new(Some(late_rx))),
        }));

        // Present first frame via real RWVD so owner consent is live.
        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut runtime, &mut sink);
        runtime.switch_presentation(PresentationMode::AppWindows);

        // Denied until both grant AND host capability are active.
        assert_eq!(runtime.begin_webauthn(), Err(WebAuthnError::Denied));
        runtime.sync_webauthn_policy(true, false);
        assert_eq!(runtime.begin_webauthn(), Err(WebAuthnError::Denied));

        // Enabling both negotiates Service::WebAuthn.
        runtime.sync_webauthn_policy(true, true);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !runtime.has_webauthn_route() {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runtime.has_webauthn_route());

        // Drain Version + Request 1 -> banner appears without auto-approving.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && !matches!(runtime.webauthn_state(), CeremonyState::AwaitingApproval(_))
        {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(
            runtime.webauthn_state(),
            CeremonyState::AwaitingApproval(p) if p.ceremony_id == cid1 && p.rp_id == "github.com"
        ));
        assert_eq!(
            invocations.load(Ordering::SeqCst),
            0,
            "no silent background signing"
        );

        // Explicit approve -> signed response sent.
        assert!(runtime.handle_webauthn_approve(cid1));
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && runtime.webauthn_state() != &CeremonyState::Idle {
            let _ = runtime.poll_webauthn();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(runtime.webauthn_state(), &CeremonyState::Idle);
        assert_eq!(invocations.load(Ordering::SeqCst), 1);

        // Request 2 -> explicit cancel.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && !matches!(runtime.webauthn_state(), CeremonyState::AwaitingApproval(_))
        {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runtime.handle_webauthn_cancel(cid2));
        assert_eq!(runtime.webauthn_state(), &CeremonyState::Idle);
        assert_eq!(invocations.load(Ordering::SeqCst), 1);

        // Request 3 -> approve -> revoke grant mid-ceremony -> immediate abort + late response dropped.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && !matches!(runtime.webauthn_state(), CeremonyState::AwaitingApproval(_))
        {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runtime.handle_webauthn_approve(cid3));
        runtime.sync_webauthn_policy(false, true);
        assert_eq!(runtime.webauthn_state(), &CeremonyState::Idle);
        let _ = late_tx.send(BackendOutcome::Signed(ctap2_resp));
        std::thread::sleep(Duration::from_millis(20));
        assert!(cancel_seen.load(Ordering::SeqCst));
        assert!(!runtime.poll_webauthn());

        server_thread.join().unwrap();
    }

    #[test]
    fn webauthn_handoff_and_focus_loss_abort_ceremony_immediately() {
        use crate::workstation::webauthn::{
            AuthenticatorRequest, BackendOutcome, CTAP2_CMD_GET_ASSERTION, CancelHandle, CborValue,
            WorkWebAuthnBackend, encode_cbor,
        };
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_core::work_webauthn::{CancelReason, Record};
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        struct HoldingBackend(Arc<AtomicBool>);
        impl WorkWebAuthnBackend for HoldingBackend {
            fn api_version(&self) -> u32 {
                7
            }
            fn execute(&self, _req: AuthenticatorRequest, cancel: CancelHandle) -> BackendOutcome {
                let flag = Arc::clone(&self.0);
                cancel.set_hook(move || flag.store(true, Ordering::SeqCst));
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline {
                    if cancel.is_cancelled() {
                        return BackendOutcome::Cancelled(
                            cancel.reason().unwrap_or(CancelReason::Disconnected),
                        );
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                BackendOutcome::Error(0x8009_0036)
            }
        }

        let mut ctap2_req = vec![CTAP2_CMD_GET_ASSERTION];
        encode_cbor(
            &CborValue::Map(vec![
                (
                    CborValue::Unsigned(1),
                    CborValue::Text("sso.corp.test".into()),
                ),
                (CborValue::Unsigned(2), CborValue::Bytes(vec![0x19; 32])),
            ]),
            &mut ctap2_req,
        );

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();

        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;
        let cid1 = [0xB1; 16];
        let cid2 = [0xB2; 16];
        let req_bytes = ctap2_req.clone();

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("loopback accept");
            let _ = server_accept_video_bind(
                &mut transport,
                &token,
                generation,
                [0x65; 16],
                &[sample_video_track(10, 1280, 720)],
            );
            let mut ch = None;
            while ch.is_none() {
                let raw_bind = transport.receive().expect("bind");
                let kind = raw_bind.get(5).copied();
                transport
                    .respond(|srv, raw, send| -> Result<(), WireError> {
                        let verified = srv.receive(&token, generation, raw)?;
                        if kind == Some(10) {
                            let (wa, reply) = verified.webauthn([0x66; 16])?;
                            ch = Some(wa);
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                        } else {
                            let (_in_ch, reply) = verified.input([0x67; 16])?;
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                        }
                        Ok(())
                    })
                    .unwrap();
            }
            let mut ch = ch.unwrap();

            // Request 1 aborted by focus loss -> expects UserCancelled (skip RWST input stop).
            let wire1 = ch
                .seal(&Record::request(cid1, "sso.corp.test", 30_000, &req_bytes).unwrap())
                .unwrap();
            transport.send(&wire1).unwrap();
            let cancel1_bytes = loop {
                let raw = transport.receive().expect("focus-loss cancel");
                if raw.starts_with(b"RWST") {
                    continue;
                }
                break raw;
            };
            assert!(cancel1_bytes.starts_with(b"RWWA"));
            assert_eq!(
                ch.open(&cancel1_bytes).unwrap(),
                Record::cancel(cid1, CancelReason::UserCancelled).unwrap()
            );

            // Request 2 aborted by handoff -> expects Disconnected (skip any RWBN/RWST input bind from refocus).
            let wire2 = ch
                .seal(&Record::request(cid2, "sso.corp.test", 30_000, &req_bytes).unwrap())
                .unwrap();
            transport.send(&wire2).unwrap();
            let cancel2_bytes = loop {
                let raw = transport.receive().expect("handoff cancel");
                if raw.starts_with(b"RWBN") {
                    let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                        let _ = srv.receive(&token, generation, req_raw)?;
                        Err(WireError::Denied)
                    });
                    continue;
                }
                if raw.starts_with(b"RWST") {
                    continue;
                }
                break raw;
            };
            assert!(cancel2_bytes.starts_with(b"RWWA"));
            assert_eq!(
                ch.open(&cancel2_bytes).unwrap(),
                Record::cancel(cid2, CancelReason::Disconnected).unwrap()
            );
            transport.close();
        });

        let mut runtime = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        runtime.set_webauthn_backend(Arc::new(HoldingBackend(Arc::clone(&cancel_flag))));

        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut runtime, &mut sink);
        let app = sample_surface(10, SurfaceKind::Application, None);
        runtime.switch_presentation(PresentationMode::AppWindows);
        runtime.sync_webauthn_policy(true, true);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !runtime.has_webauthn_route() {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }

        // Wait for Request 1, approve, then trigger focus loss.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && !matches!(runtime.webauthn_state(), CeremonyState::AwaitingApproval(_))
        {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runtime.handle_webauthn_approve(cid1));
        let _ = runtime.handle_focus_loss(&mut sink);
        assert_eq!(runtime.webauthn_state(), &CeremonyState::Idle);
        std::thread::sleep(Duration::from_millis(20));
        assert!(cancel_flag.load(Ordering::SeqCst));

        // Regain focus, wait for Request 2, approve, then trigger handoff.
        cancel_flag.store(false, Ordering::SeqCst);
        runtime.handle_window_focus(app.key);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && !matches!(runtime.webauthn_state(), CeremonyState::AwaitingApproval(_))
        {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runtime.handle_webauthn_approve(cid2));
        let _ = runtime.handle_handoff(&mut sink);
        assert_eq!(runtime.webauthn_state(), &CeremonyState::Idle);
        std::thread::sleep(Duration::from_millis(20));
        assert!(cancel_flag.load(Ordering::SeqCst));

        server_thread.join().unwrap();
    }

    #[test]
    fn loopback_wheel_pen_capability_gating_and_focus_loss_pen_lift() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_core::work_input::{
            Event as WireInputEvent, PEN_BUTTON_TIP, PEN_FLAG_IN_RANGE, PEN_MAX_PRESSURE,
            PEN_MAX_TILT,
        };
        use std::time::Duration;

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();

        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("accept");

            // Accept initial RWBN kind 5 video bind from dial_and_attach (B1).
            let _ = server_accept_video_bind(
                &mut transport,
                &token,
                generation,
                [0x30; 16],
                &[sample_video_track(10, 1280, 720)],
            );

            // Bind Service::Input for app window 10.
            let bind_raw = transport.receive().expect("input bind");
            assert!(bind_raw.starts_with(b"RWBN"));
            let mut input_ch = None;
            transport
                .respond(|srv, raw, send| -> Result<(), WireError> {
                    let verified = srv.receive(&token, generation, raw)?;
                    let (ch, reply) = verified.input([0x31; 16])?;
                    input_ch = Some(ch);
                    if !send(&reply) {
                        return Err(WireError::Unavailable);
                    }
                    Ok(())
                })
                .expect("accept input");
            let mut ch = input_ch.unwrap();

            // 1. Native wheel record (RWIP kind 7) with both dx and dy ticks.
            let wheel_raw = transport.receive().expect("wheel record");
            assert!(wheel_raw.starts_with(b"RWIP"));
            assert!(
                ch.open(&wheel_raw).unwrap().1
                    == WireInputEvent::Wheel {
                        x: 640,
                        y: 360,
                        dx: 120,
                        dy: -240,
                    }
            );

            // 2. Native pen down record (RWIP kind 8).
            let pen_down_raw = transport.receive().expect("pen down");
            assert!(
                ch.open(&pen_down_raw).unwrap().1
                    == WireInputEvent::Pen {
                        x: 400,
                        y: 300,
                        pressure: PEN_MAX_PRESSURE / 2,
                        tilt_x: 0,
                        tilt_y: 0,
                        buttons: PEN_BUTTON_TIP,
                        flags: PEN_FLAG_IN_RANGE,
                    }
            );

            // 3. Pen pressure + tilt axis record.
            let pen_axis_raw = transport.receive().expect("pen axis");
            assert!(
                ch.open(&pen_axis_raw).unwrap().1
                    == WireInputEvent::Pen {
                        x: 410,
                        y: 310,
                        pressure: PEN_MAX_PRESSURE,
                        tilt_x: 0,
                        tilt_y: 0,
                        buttons: PEN_BUTTON_TIP,
                        flags: PEN_FLAG_IN_RANGE,
                    }
            );
            let pen_tilt_raw = transport.receive().expect("pen tilt");
            assert!(
                ch.open(&pen_tilt_raw).unwrap().1
                    == WireInputEvent::Pen {
                        x: 410,
                        y: 310,
                        pressure: PEN_MAX_PRESSURE,
                        tilt_x: PEN_MAX_TILT,
                        tilt_y: 0,
                        buttons: PEN_BUTTON_TIP,
                        flags: PEN_FLAG_IN_RANGE,
                    }
            );

            // 4. Focus loss must emit clean zero-pressure pen-lift before stopping.
            let lift_raw = transport.receive().expect("pen lift");
            assert!(
                ch.open(&lift_raw).unwrap().1
                    == WireInputEvent::Pen {
                        x: 410,
                        y: 310,
                        pressure: 0,
                        tilt_x: 0,
                        tilt_y: 0,
                        buttons: 0,
                        flags: 0,
                    }
            );
            transport.close();
        });

        let mut runtime = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut runtime, &mut sink);
        let app = sample_surface(10, SurfaceKind::Application, None);
        runtime.switch_presentation(PresentationMode::AppWindows);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !runtime.has_input_route() {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runtime.has_input_route());

        // Capabilities default to false: wheel & pen are denied cleanly WITHOUT retiring input!
        assert_eq!(
            runtime.handle_sdl_wheel(app.key, 640.0, 360.0, 1.0, -2.0, false),
            0
        );
        assert!(
            runtime.has_input_route(),
            "denied wheel must never retire the input channel"
        );
        // SAFETY: `SDL_Event` is a plain C union; zero-initializing and setting `ptouch` fields is sound.
        let mut pen_down: SDL_Event = unsafe { std::mem::zeroed() };
        pen_down.ptouch.r#type = SDL_EVENT_PEN_DOWN;
        pen_down.ptouch.windowID = SDL_WindowID(1);
        pen_down.ptouch.which = SDL_PenID(7);
        pen_down.ptouch.pen_state = SDL_PEN_INPUT_DOWN;
        pen_down.ptouch.x = 400.0;
        pen_down.ptouch.y = 300.0;
        pen_down.ptouch.down = true;
        assert!(!runtime.handle_sdl_pen(app.key, &pen_down));
        assert!(
            runtime.has_input_route(),
            "denied pen must never retire the input channel"
        );

        // Advertise wheel_input + pen_input + grant Tablet -> native wheel + pen flow live!
        runtime.set_capabilities(WorkstationCapabilities {
            wheel_input: true,
            pen_input: true,
            ..Default::default()
        });
        runtime.sync_peripheral_grants(false, false, true);

        assert_eq!(
            runtime.handle_sdl_wheel(app.key, 640.0, 360.0, 1.0, -2.0, false),
            1
        );
        assert!(runtime.handle_sdl_pen(app.key, &pen_down));

        // SAFETY: `SDL_Event` is a plain C union; zero-initializing and setting `paxis` fields is sound.
        let mut pen_pressure: SDL_Event = unsafe { std::mem::zeroed() };
        pen_pressure.paxis.r#type = SDL_EVENT_PEN_AXIS;
        pen_pressure.paxis.windowID = SDL_WindowID(1);
        pen_pressure.paxis.which = SDL_PenID(7);
        pen_pressure.paxis.pen_state = SDL_PEN_INPUT_DOWN;
        pen_pressure.paxis.x = 410.0;
        pen_pressure.paxis.y = 310.0;
        pen_pressure.paxis.axis = SDL_PEN_AXIS_PRESSURE;
        pen_pressure.paxis.value = 1.0;
        assert!(runtime.handle_sdl_pen(app.key, &pen_pressure));

        let mut pen_tilt = pen_pressure;
        pen_tilt.paxis.axis = SDL_PEN_AXIS_XTILT;
        pen_tilt.paxis.value = 90.0;
        assert!(runtime.handle_sdl_pen(app.key, &pen_tilt));

        // Focus loss sends clean zero-pressure pen lift over TLS!
        let _ = runtime.handle_focus_loss(&mut sink);
        assert!(!runtime.media_input().has_active_pen());

        server_thread.join().unwrap();
    }

    #[test]
    fn loopback_multi_window_a_to_b_focus_switch_rebinds_input() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::time::Duration;

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();

        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("accept");

            // 0. Accept initial RWBN kind 5 video bind with two app windows (101 & 102).
            let _ = server_accept_video_bind(
                &mut transport,
                &token,
                generation,
                [0x40; 16],
                &[
                    sample_video_track(101, 1280, 720),
                    sample_video_track(102, 1280, 720),
                ],
            );

            // 1. Bind input for window A.
            let raw_a = transport.receive().expect("bind A");
            assert!(raw_a.starts_with(b"RWBN"));
            transport
                .respond(|srv, raw, send| -> Result<(), WireError> {
                    let verified = srv.receive(&token, generation, raw)?;
                    let (_ch, reply) = verified.input([0x41; 16])?;
                    if !send(&reply) {
                        return Err(WireError::Unavailable);
                    }
                    Ok(())
                })
                .expect("reply A");

            // 2. Expect RWST stopping window A input, then fresh RWBN binding window B!
            let stop_a = transport.receive().expect("stop A");
            assert!(stop_a.starts_with(b"RWST"));
            let raw_b = transport.receive().expect("bind B");
            assert!(raw_b.starts_with(b"RWBN"));
            transport
                .respond(|srv, raw, send| -> Result<(), WireError> {
                    let verified = srv.receive(&token, generation, raw)?;
                    let (_ch, reply) = verified.input([0x42; 16])?;
                    if !send(&reply) {
                        return Err(WireError::Unavailable);
                    }
                    Ok(())
                })
                .expect("reply B");
            transport.close();
        });

        let mut runtime = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut runtime, &mut sink);
        let app_a = sample_surface(101, SurfaceKind::Application, None);
        let app_b = sample_surface(102, SurfaceKind::Application, None);
        runtime.switch_presentation(PresentationMode::AppWindows);
        assert_eq!(runtime.windows().surface_count(), 2);

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && runtime.input_surface() != Some(app_a.key) {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(runtime.input_surface(), Some(app_a.key));

        // Switch focus A -> B: retires A's input route and binds B's live input route!
        runtime.handle_window_focus(app_b.key);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && runtime.input_surface() != Some(app_b.key) {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(runtime.input_surface(), Some(app_b.key));

        server_thread.join().unwrap();
    }

    #[test]
    fn loopback_clipboard_rgba_image_large_text_and_isolated_microphone() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_desktop_media::workstation::audio::{
            NoopWorkMicSource, WORK_MIC_BLOCK_SAMPLES,
        };
        use std::time::Duration;

        #[derive(Default)]
        struct FakeOsClip {
            text: Option<String>,
            image: Option<(u32, u32, Vec<u8>)>,
        }
        impl WorkClipboardBackend for FakeOsClip {
            fn get_text(&self) -> Result<Option<String>, String> {
                Ok(self.text.clone())
            }
            fn set_text(&mut self, text: &str) -> Result<(), String> {
                self.text = Some(text.to_owned());
                self.image = None;
                Ok(())
            }
            fn get_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
                Ok(self.image.clone())
            }
            fn set_image_rgba(&mut self, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
                self.image = Some((w, h, rgba.to_vec()));
                self.text = None;
                Ok(())
            }
        }

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();

        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;
        let rgba = vec![0x7Fu8; 32 * 32 * 4];
        let rgba_expected = rgba.clone();
        let big_inbound_text = "Workstation-Line-".repeat(1500); // > 25 KiB (> 8 KiB!)
        let big_inbound_srv = big_inbound_text.clone();

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("accept");

            // 0. Accept initial RWBN kind 5 video bind from dial_and_attach (B1).
            let _ = server_accept_video_bind(
                &mut transport,
                &token,
                generation,
                [0x50; 16],
                &[sample_video_track(10, 1280, 720)],
            );

            // 1. Accept Service::Input (auto-bound after presentation), Clipboard, and Microphone.
            let mut clip_ch = None;
            let mut mic_ch = None;
            while clip_ch.is_none() || mic_ch.is_none() {
                let raw_bind = transport.receive().expect("service bind");
                let kind = raw_bind.get(5).copied();
                transport
                    .respond(|srv, raw, send| -> Result<(), WireError> {
                        let verified = srv.receive(&token, generation, raw)?;
                        match kind {
                            Some(3 | 9) => {
                                let (ch, reply) = verified.clipboard(
                                    [0x51; 16],
                                    ClipboardAccess {
                                        read: true,
                                        write: true,
                                        files_read: false,
                                        files_write: false,
                                    },
                                )?;
                                clip_ch = Some(ch);
                                if !send(&reply) {
                                    return Err(WireError::Unavailable);
                                }
                            }
                            Some(1 | 2) => {
                                let (ch, reply) = verified.audio([0x52; 16])?;
                                mic_ch = Some(ch);
                                if !send(&reply) {
                                    return Err(WireError::Unavailable);
                                }
                            }
                            _ => {
                                let (_in_ch, reply) = verified.input([0x53; 16])?;
                                if !send(&reply) {
                                    return Err(WireError::Unavailable);
                                }
                            }
                        }
                        Ok(())
                    })
                    .expect("reply bind");
            }
            let mut clip_ch = clip_ch.unwrap();
            let mut mic_ch = mic_ch.unwrap();

            // 3. Receive outbound RGBA image over interleaved clipboard!
            let img_raw = transport.receive().expect("outbound rgba image");
            let opened = clip_ch.open(&img_raw).expect("open rgba item");
            assert_eq!(
                opened,
                Item::Image {
                    width: 32,
                    height: 32,
                    rgba: rgba_expected,
                }
            );

            // 4. Send large (> 8 KiB) inbound text from host to client over interleaved clipboard.
            let text_wire = clip_ch.seal(&Item::Text(big_inbound_srv)).unwrap();
            let clip_route = transport.route(Service::Clipboard).unwrap().clone();
            let send_ticket = transport.queue_clipboard(&clip_route, text_wire).unwrap();
            while !transport
                .flush_clipboard(&clip_route, &send_ticket)
                .unwrap()
            {}

            // 5. Receive isolated microphone 5 ms 240-sample block!
            let mic_raw = transport.receive().expect("mic pcm block");
            let mic_block = mic_ch.open(&mic_raw).expect("open mic block");
            assert_eq!(mic_block.direction(), AudioDirection::Microphone);
            assert_eq!(mic_block.samples().len(), WORK_MIC_BLOCK_SAMPLES);
            assert_eq!(mic_block.samples()[0], 4321);

            // 6. Revoking capabilities.microphone sends RWST stopping mic channel.
            let stop_mic = transport.receive().expect("stop mic");
            assert!(stop_mic.starts_with(b"RWST"));
            transport.close();
        });

        let mut runtime = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut runtime, &mut sink);
        runtime.switch_presentation(PresentationMode::AppWindows);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !runtime.has_input_route() {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }

        runtime.set_capabilities(WorkstationCapabilities {
            clipboard_image: true,
            microphone: true,
            ..Default::default()
        });
        runtime.sync_clipboard_grant(ClipboardAccess {
            read: true,
            write: true,
            files_read: false,
            files_write: false,
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && runtime.routes.clipboard.is_none() {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runtime.routes.clipboard.as_ref().unwrap().interleaved());

        runtime.sync_peripheral_grants(false, true, false);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !runtime.has_microphone_route() {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runtime.has_microphone_route());

        // Outbound RGBA image sync from OS clipboard (interleaved chunks flushed).
        let mut os_clip = FakeOsClip {
            text: None,
            image: Some((32, 32, rgba)),
        };
        runtime.sync_clipboard_with_os(&mut os_clip, true);
        for _ in 0..8 {
            runtime.flush_interleaved_clipboard();
        }

        // Inbound > 8 KiB text arrives and publishes cleanly to OS clipboard.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && os_clip.text.as_deref() != Some(big_inbound_text.as_str())
        {
            let _ = runtime.poll_channels();
            runtime.sync_clipboard_with_os(&mut os_clip, false);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(os_clip.text.as_deref(), Some(big_inbound_text.as_str()));

        // Isolated mic capture sends 240-sample block; mute sends 0; revoke stops route.
        let mut mic = NoopWorkMicSource::default();
        mic.push_scripted_samples(&vec![4321i16; WORK_MIC_BLOCK_SAMPLES]);
        assert_eq!(runtime.pump_microphone_from_source(&mut mic), 1);

        mic.set_muted(true);
        mic.push_scripted_samples(&vec![999i16; WORK_MIC_BLOCK_SAMPLES]);
        assert_eq!(runtime.pump_microphone_from_source(&mut mic), 0);

        runtime.set_capabilities(WorkstationCapabilities {
            clipboard_image: true,
            microphone: false,
            ..Default::default()
        });
        assert!(!runtime.has_microphone_route());

        server_thread.join().unwrap();
    }

    #[test]
    fn loopback_direct_file_download_disconnect_resume_and_direct_upload_wire_contract() {
        use crate::workstation::files::{StreamingSha256, open_and_hash_local_file, sha256_to_hex};
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::io::Write;
        use std::time::Duration;

        let server_id = test_identity();
        let client_id = test_identity();
        let server1 = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let server2 = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let server3 = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port1 = server1.port();
        let port2 = server2.port();
        let port3 = server3.port();

        let dl_payload = b"wave19c-direct-download-payload".to_vec();
        let mut hasher = StreamingSha256::new();
        hasher.update(&dl_payload);
        let dl_sha = hasher.finalize();

        let ul_payload = b"wave19c-direct-upload-payload-bytes".to_vec();
        let mut ul_hasher = StreamingSha256::new();
        ul_hasher.update(&ul_payload);
        let ul_sha = ul_hasher.finalize();

        let expected_dl_file = work_files::File {
            direction: FileDirection::Download,
            share: 7,
            source: 501,
            version: 4,
            destination: 501,
            size: dl_payload.len() as u64,
            sha256: dl_sha,
        };
        let prep = PreparedUpload {
            share_id: 7,
            source_id: 801,
            destination_id: 901,
            version: 2,
            policy_revision: 12,
        };
        let expected_ul_file = work_files::File {
            direction: FileDirection::Upload,
            share: prep.share_id,
            source: prep.source_id,
            version: prep.version,
            destination: prep.destination_id,
            size: ul_payload.len() as u64,
            sha256: ul_sha,
        };

        let token1 = "work_tok_file_1".to_owned();
        let token2 = "work_tok_file_2".to_owned();
        let token3 = "work_tok_file_3".to_owned();
        let token1_srv = token1.clone();
        let token2_srv = token2.clone();
        let token3_srv = token3.clone();
        let generation = 11u64;

        // Server enforces the REAL host single-active-transfer state machine (`transfer: Option<...>`).
        let server_thread = std::thread::spawn(move || {
            // Connection 1: initial video bind, optional input bind, then RWBN kind 11 download.
            let mut t1 = server1
                .accept_transport(&token1_srv, generation, Duration::from_secs(5))
                .expect("accept 1");
            let _ = server_accept_video_bind(
                &mut t1,
                &token1_srv,
                generation,
                [0x60; 16],
                &[sample_video_track(10, 1280, 720)],
            );
            loop {
                let raw1 = t1.receive().expect("c1 frame");
                if raw1.starts_with(b"RWBN") && raw1.get(5) == Some(&11) {
                    t1.respond(|srv, raw, send| -> Result<(), WireError> {
                        let verified = srv.receive(&token1_srv, generation, raw)?;
                        let (_req, _ch, reply) =
                            verified.direct_file([0x61; 16], expected_dl_file, 12)?;
                        if !send(&reply) {
                            return Err(WireError::Unavailable);
                        }
                        Ok(())
                    })
                    .expect("verify kind 11 download");
                    break;
                } else if raw1.starts_with(b"RWBN") {
                    t1.respond(|srv, raw, send| -> Result<(), WireError> {
                        let verified = srv.receive(&token1_srv, generation, raw)?;
                        let (_in_ch, reply) = verified.input([0x64; 16])?;
                        if !send(&reply) {
                            return Err(WireError::Unavailable);
                        }
                        Ok(())
                    })
                    .expect("c1 input");
                }
            }
            let _ = t1.receive();
            t1.close();

            // Connection 2: initial video bind, then RWBN kind 8 resume for the SAME transfer.
            let mut t2 = server2
                .accept_transport(&token2_srv, generation, Duration::from_secs(5))
                .expect("accept 2");
            let _ = server_accept_video_bind(
                &mut t2,
                &token2_srv,
                generation,
                [0x65; 16],
                &[sample_video_track(10, 1280, 720)],
            );
            loop {
                let raw_res = t2.receive().expect("c2 frame");
                if raw_res.starts_with(b"RWBN") && raw_res.get(5) == Some(&8) {
                    t2.respond(|srv, raw, send| -> Result<(), WireError> {
                        let verified = srv.receive(&token2_srv, generation, raw)?;
                        let (_req, _ch, reply) =
                            verified.file([0x62; 16], expected_dl_file, true)?;
                        if !send(&reply) {
                            return Err(WireError::Unavailable);
                        }
                        Ok(())
                    })
                    .expect("verify kind 8 resume");
                    break;
                } else if raw_res.starts_with(b"RWBN") {
                    t2.respond(|srv, raw, send| -> Result<(), WireError> {
                        let verified = srv.receive(&token2_srv, generation, raw)?;
                        let (_in_ch, reply) = verified.input([0x66; 16])?;
                        if !send(&reply) {
                            return Err(WireError::Unavailable);
                        }
                        Ok(())
                    })
                    .expect("c2 input");
                }
            }
            let _ = t2.receive();
            t2.close();

            // Connection 3: fresh transport after cancel reset accepts RWBN kind 11 upload + RWFT chunk.
            let mut t3 = server3
                .accept_transport(&token3_srv, generation, Duration::from_secs(5))
                .expect("accept 3");
            let _ = server_accept_video_bind(
                &mut t3,
                &token3_srv,
                generation,
                [0x67; 16],
                &[sample_video_track(10, 1280, 720)],
            );
            loop {
                let raw_ul = t3.receive().expect("c3 frame");
                if raw_ul.starts_with(b"RWBN") && raw_ul.get(5) == Some(&11) {
                    t3.respond(|srv, raw, send| -> Result<(), WireError> {
                        let verified = srv.receive(&token3_srv, generation, raw)?;
                        let (_req, _ch, reply) =
                            verified.direct_file([0x63; 16], expected_ul_file, 12)?;
                        if !send(&reply) {
                            return Err(WireError::Unavailable);
                        }
                        Ok(())
                    })
                    .expect("verify kind 11 upload");
                    break;
                } else if raw_ul.starts_with(b"RWBN") {
                    t3.respond(|srv, raw, send| -> Result<(), WireError> {
                        let verified = srv.receive(&token3_srv, generation, raw)?;
                        let (_in_ch, reply) = verified.input([0x68; 16])?;
                        if !send(&reply) {
                            return Err(WireError::Unavailable);
                        }
                        Ok(())
                    })
                    .expect("c3 input");
                }
            }
            let chunk = t3.receive().expect("rwft upload chunk");
            assert!(chunk.starts_with(b"RWFT"));
            t3.close();
        });

        let record = test_record(server_id.certificate_pem());
        let mut ticket1 = test_ticket();
        ticket1.attachment_token = token1;
        ticket1.work_port = port1;

        let mut rt1 = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket1,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut rt1, &mut sink);
        rt1.switch_presentation(PresentationMode::AppWindows);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !rt1.has_input_route() {
            let _ = rt1.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        rt1.set_capabilities(WorkstationCapabilities {
            files_download: true,
            ..Default::default()
        });
        rt1.sync_file_grants(true, true);

        let stat = FileEntrySummary {
            entry_id: 501,
            name: "spec.bin".into(),
            is_dir: false,
            size: dl_payload.len() as u64,
            version: 4,
            modified_unix_ms: 1_766_000_000_000,
            sha256: Some(sha256_to_hex(&dl_sha)),
        };
        let dl_id = rt1.start_direct_download(7, &stat, 12, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && rt1.pending_file.is_some() {
            let _ = rt1.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt1.pending_file.is_none());
        assert!(rt1.has_active_file_transfer());

        // Disconnect preserves WindowController + paused resumable transfer!
        let _ = rt1.handle_disconnect(&mut sink);
        let detached = rt1
            .into_detached_session()
            .expect("detached session should preserve resumable download");
        assert_eq!(detached.transfers.len(), 1);
        assert!(detached.transfers[&dl_id].requires_fresh_consent);

        // Reconnect with fresh ticket2 and verify fresh-consent + single-active-transfer rules!
        let mut ticket2 = test_ticket();
        ticket2.attachment_token = token2;
        ticket2.work_port = port2;
        let mut rt2 = WorkSessionRuntime::reattach_from_ticket(
            detached,
            ticket2,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        drain_video_bind(&mut rt2, &mut sink);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !rt2.has_input_route() {
            let _ = rt2.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        rt2.set_capabilities(WorkstationCapabilities {
            files_download: true,
            ..Default::default()
        });
        rt2.sync_file_grants(true, true);

        // B3: Resume refused without explicit fresh consent!
        assert!(rt2.resume_file_transfer(dl_id, false).is_err());
        rt2.resume_file_transfer(dl_id, true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && rt2.pending_file.is_some() {
            let _ = rt2.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt2.pending_file.is_none());
        assert!(rt2.has_active_file_transfer());

        // Local pause/resume toggles cleanly while keeping single-active-transfer slot occupied.
        assert!(rt2.pause_file_transfer(dl_id));
        assert_eq!(
            rt2.file_transfers[&dl_id].status,
            TransferStatus::PausedResumable
        );

        let ul_path =
            std::env::temp_dir().join(format!("nightjar-work-ul-test-{}.bin", std::process::id()));
        {
            let mut f = std::fs::File::create(&ul_path).unwrap();
            f.write_all(&ul_payload).unwrap();
        }
        let cancel_flag = AtomicBool::new(false);
        let (ul_handle, ul_hash, ul_sz) = open_and_hash_local_file(&ul_path, &cancel_flag).unwrap();
        assert_eq!(ul_sz, ul_payload.len() as u64);
        assert_eq!(ul_hash, ul_sha);

        // H4: Overlapping upload while download is active (even paused) MUST be refused!
        assert!(
            rt2.start_direct_upload(&prep, "upload.bin".into(), ul_handle, ul_sz, ul_hash)
                .is_err(),
            "overlapping transfer while active transfer exists must be refused"
        );

        // H4: Cancelling a wire-bound transfer requires transport reset before starting another!
        assert!(rt2.cancel_file_transfer(dl_id));
        assert!(rt2.needs_transport_reset());
        let (ul_handle2, _, _) = open_and_hash_local_file(&ul_path, &cancel_flag).unwrap();
        assert!(
            rt2.start_direct_upload(&prep, "upload.bin".into(), ul_handle2, ul_sz, ul_hash)
                .is_err(),
            "transport reset required after cancelling wire-bound transfer"
        );
        let _ = rt2.handle_disconnect(&mut sink);

        // Fresh transport 3 starts direct upload cleanly over RWBN kind 11 + sends RWFT chunk!
        let mut ticket3 = test_ticket();
        ticket3.attachment_token = token3;
        ticket3.work_port = port3;
        let mut rt3 = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket3,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        drain_video_bind(&mut rt3, &mut sink);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !rt3.has_input_route() {
            let _ = rt3.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        rt3.sync_file_grants(true, true);
        let (ul_handle3, _, _) = open_and_hash_local_file(&ul_path, &cancel_flag).unwrap();
        let ul_id = rt3
            .start_direct_upload(&prep, "upload.bin".into(), ul_handle3, ul_sz, ul_hash)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !rt3.file_transfers[&ul_id].awaiting_ack {
            let _ = rt3.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt3.file_transfers[&ul_id].awaiting_ack);
        let _ = std::fs::remove_file(&ul_path);

        server_thread.join().unwrap();
    }

    #[test]
    fn loopback_video_negotiation_rwvd_decode_and_native_present_establishes_receipt() {
        use crate::workstation::present::SdlWorkVideoSink;
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::time::Duration;

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();

        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;
        let hevc: &'static [u8] =
            include_bytes!("../../../desktop-media/tests/fixtures/hevc-420-8.bin");
        let track_44 = sample_video_track(44, 256, 256);
        let track_45 = sample_video_track(45, 320, 240);
        let mut track_45_resized = sample_video_track(45, 640, 480);
        track_45_resized.incarnation = 2;

        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("accept");

            // 1. Accept initial RWBN kind 5 video bind with two tracks and derive real AES-128-GCM keys!
            let keys = server_accept_video_bind_only(
                &mut transport,
                &token,
                generation,
                [0x71; 16],
                &[track_44, track_45],
            );
            assert_eq!(keys.len(), 2);

            // 2. Deliver real encrypted RWVD records for frame 1 (HEVC IDR) on window 44!
            let records =
                test_aes_gcm::build_rwvd_idr_records(generation, 44, 1, &keys[0], 1, hevc);
            for rec in &records {
                transport.send(rec).expect("send RWVD packet");
            }

            // 3. Once the frame renders on FakeWindowBackend, the client establishes a REAL
            //    presentation receipt and automatically negotiates Service::Input!
            let raw_in = transport
                .receive()
                .expect("auto input bind after real render");
            assert!(raw_in.starts_with(b"RWBN"));
            transport
                .respond(|srv, raw, send| -> Result<(), WireError> {
                    let verified = srv.receive(&token, generation, raw)?;
                    let (_ch, reply) = verified.input([0x72; 16])?;
                    if !send(&reply) {
                        return Err(WireError::Unavailable);
                    }
                    Ok(())
                })
                .expect("accept input after presentation");

            // 4. Renegotiate video: client MUST stop input (RWST) first, then host removes window 44
            //    and resizes window 45 to 640x480!
            let mut saw_input_stop = false;
            let next_raw = loop {
                let raw = transport.receive().expect("stop or video renegotiate");
                if raw.starts_with(b"RWST") {
                    saw_input_stop = true;
                    continue;
                }
                break raw;
            };
            assert!(
                saw_input_stop,
                "video renegotiation must stop Service::Input first"
            );
            assert!(next_raw.starts_with(b"RWBN") && matches!(next_raw.get(5), Some(5 | 6)));
            transport
                .respond(|srv, raw, send| -> Result<(), WireError> {
                    let verified = srv.receive(&token, generation, raw)?;
                    let (_streams, reply) =
                        verified.video([0x73; 16], &[track_45_resized], &[], None)?;
                    if !send(&reply) {
                        return Err(WireError::Unavailable);
                    }
                    Ok(())
                })
                .expect("respond updated video inventory");
            let _ = done_rx.recv_timeout(Duration::from_secs(5));
            transport.close();
        });

        let mut runtime = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = SdlWorkVideoSink::new();
        let surface_44 = SurfaceKey::new(WindowId::new(44), Incarnation::new(1));
        let surface_45_v1 = SurfaceKey::new(WindowId::new(45), Incarnation::new(1));
        let surface_45_v2 = SurfaceKey::new(WindowId::new(45), Incarnation::new(2));

        // ZERO manual reconcile_snapshot, ZERO manual accept_surface_frame!
        // Poll until video binds, RWVD decodes & renders onto FakeWindowBackend, and input auto-binds.
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && !runtime.has_input_route() {
            let _ = runtime.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }

        assert!(runtime.has_video_receiver());
        assert_eq!(runtime.windows().surface_count(), 2);
        let desc = runtime
            .windows()
            .descriptor(surface_44)
            .expect("host-authenticated window 44 must exist");
        assert!(
            desc.presented_revision.is_some(),
            "real native render must establish presentation receipt"
        );
        let handle = runtime.windows().handle_for(surface_44).unwrap();
        let rendered_win = &runtime.windows().backend().windows[&handle];
        assert_eq!(rendered_win.presented_frames.len(), 1);
        assert!(
            runtime.has_input_route(),
            "Service::Input must auto-bind only after real native frame presentation"
        );

        // Request renegotiation -> host removes window 44 & resizes window 45 to 640x480!
        runtime.request_video_renegotiation();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && runtime.windows().surface_count() != 1 {
            let _ = runtime.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(runtime.windows().surface_count(), 1);
        assert!(runtime.windows().descriptor(surface_44).is_none());
        assert!(runtime.windows().descriptor(surface_45_v1).is_none());
        let desc_45 = runtime
            .windows()
            .descriptor(surface_45_v2)
            .expect("window 45 incarnation 2 must exist after renegotiation");
        assert_eq!((desc_45.bounds.width, desc_45.bounds.height), (640, 480));

        // Empty surface inventory MUST clear all previous surfaces and cached frames!
        runtime
            .reconcile_snapshot(
                SurfaceSnapshot {
                    stamp: runtime.stamp(),
                    revision: 99,
                    focused: None,
                    surfaces: Vec::new(),
                },
                &mut sink,
            )
            .unwrap();
        assert_eq!(
            runtime.windows().surface_count(),
            0,
            "empty inventory must clear all previous surfaces"
        );
        assert_eq!(runtime.media_video().presented_surface_count(), 0);

        let _ = done_tx.send(());
        server_thread.join().unwrap();
    }

    #[test]
    fn reattach_discards_detached_session_on_host_cert_generation_or_role_mismatch() {
        use crate::workstation::files::{StreamingSha256, sha256_to_hex};
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::time::Duration;

        let server_id_a = test_identity();
        let server_id_b = test_identity();
        let client_id = test_identity();
        let srv_a = LoopbackWorkServer::bind(
            &server_id_a,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let srv_b = LoopbackWorkServer::bind(
            &server_id_b,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port_a = srv_a.port();
        let port_b = srv_b.port();

        let payload = b"secret-host-a-file".to_vec();
        let mut h = StreamingSha256::new();
        h.update(&payload);
        let sha = h.finalize();
        let dl_file = work_files::File {
            direction: FileDirection::Download,
            share: 1,
            source: 2,
            version: 1,
            destination: 2,
            size: payload.len() as u64,
            sha256: sha,
        };
        let t_a = std::thread::spawn(move || {
            let mut tr = srv_a
                .accept_transport("tok_a", 11, Duration::from_secs(5))
                .unwrap();
            let _ = server_accept_video_bind(
                &mut tr,
                "tok_a",
                11,
                [0x81; 16],
                &[sample_video_track(10, 1280, 720)],
            );
            loop {
                let raw = tr.receive().unwrap();
                if raw.starts_with(b"RWBN") && raw.get(5) == Some(&11) {
                    tr.respond(|s, r, send| -> Result<(), WireError> {
                        let v = s.receive("tok_a", 11, r)?;
                        let (_, _, reply) = v.direct_file([0x82; 16], dl_file, 1)?;
                        if !send(&reply) {
                            return Err(WireError::Unavailable);
                        }
                        Ok(())
                    })
                    .unwrap();
                    break;
                } else if raw.starts_with(b"RWBN") {
                    tr.respond(|s, r, send| -> Result<(), WireError> {
                        let v = s.receive("tok_a", 11, r)?;
                        let (_, reply) = v.input([0x83; 16])?;
                        if !send(&reply) {
                            return Err(WireError::Unavailable);
                        }
                        Ok(())
                    })
                    .unwrap();
                }
            }
            let _ = tr.receive();
            tr.close();
        });
        let t_b = std::thread::spawn(move || {
            let mut tr = srv_b
                .accept_transport("tok_b", 11, Duration::from_secs(5))
                .unwrap();
            let _ = server_accept_video_bind(
                &mut tr,
                "tok_b",
                11,
                [0x84; 16],
                &[sample_video_track(10, 1280, 720)],
            );
            let _ = tr.receive();
            tr.close();
        });

        let rec_a = test_record(server_id_a.certificate_pem());
        let mut ticket_a = test_ticket();
        ticket_a.attachment_token = "tok_a".into();
        ticket_a.work_port = port_a;
        let mut rt_a = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket_a,
            &rec_a,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut rt_a, &mut sink);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !rt_a.has_input_route() {
            let _ = rt_a.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        rt_a.set_capabilities(WorkstationCapabilities {
            files_download: true,
            ..Default::default()
        });
        let stat = FileEntrySummary {
            entry_id: 2,
            name: "host-a-only.bin".into(),
            is_dir: false,
            size: payload.len() as u64,
            version: 1,
            modified_unix_ms: 0,
            sha256: Some(sha256_to_hex(&sha)),
        };
        let _ = rt_a.start_direct_download(1, &stat, 1, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && rt_a.pending_file.is_some() {
            let _ = rt_a.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = rt_a.handle_disconnect(&mut sink);
        let detached = rt_a.into_detached_session().expect("detached host A");
        assert_eq!(detached.transfers.len(), 1);

        // Attempt reattach against a host with a DIFFERENT pinned certificate -> MUST discard detached transfers!
        let rec_b = test_record(server_id_b.certificate_pem());
        let mut ticket_b = test_ticket();
        ticket_b.attachment_token = "tok_b".into();
        ticket_b.work_port = port_b;
        let mut rt_b = WorkSessionRuntime::reattach_from_ticket(
            detached,
            ticket_b,
            &rec_b,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        drain_video_bind(&mut rt_b, &mut sink);
        assert!(
            rt_b.file_transfer_snapshots().is_empty(),
            "mismatched host cert must discard Host A's detached transfers"
        );
        let _ = rt_b.handle_disconnect(&mut sink);
        t_a.join().unwrap();
        t_b.join().unwrap();
    }

    #[test]
    fn soft_teardown_clears_input_route_and_clipboard_revocation_renegotiates() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::time::Duration;

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();

        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;

        let server_thread = std::thread::spawn(move || {
            let mut tr = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .unwrap();
            let _ = server_accept_video_bind(
                &mut tr,
                &token,
                generation,
                [0x90; 16],
                &[sample_video_track(10, 1280, 720)],
            );
            let mut input_binds = 0u32;
            let mut clip_binds = 0u32;
            while input_binds < 2 || clip_binds < 2 {
                let raw = tr.receive().expect("frame");
                if raw.starts_with(b"RWST") {
                    continue;
                }
                let kind = raw.get(5).copied();
                tr.respond(|srv, req_raw, send| -> Result<(), WireError> {
                    let verified = srv.receive(&token, generation, req_raw)?;
                    match kind {
                        Some(3 | 9) => {
                            clip_binds += 1;
                            let access = if clip_binds == 1 {
                                ClipboardAccess {
                                    read: true,
                                    write: true,
                                    files_read: false,
                                    files_write: false,
                                }
                            } else {
                                ClipboardAccess {
                                    read: true,
                                    write: false,
                                    files_read: false,
                                    files_write: false,
                                }
                            };
                            let (_ch, reply) =
                                verified.clipboard([0x90 + clip_binds as u8; 16], access)?;
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                        }
                        Some(5 | 6) => {
                            let (_streams, reply) = verified.video(
                                [0xB1; 16],
                                &[sample_video_track(10, 1280, 720)],
                                &[],
                                None,
                            )?;
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                        }
                        _ => {
                            input_binds += 1;
                            let (_ch, reply) = verified.input([0xA0 + input_binds as u8; 16])?;
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                        }
                    }
                    Ok(())
                })
                .expect("respond");
            }
            tr.close();
        });

        let mut rt = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut rt, &mut sink);
        let app = sample_surface(10, SurfaceKind::Application, None);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !rt.has_input_route() {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt.has_input_route());

        // Bind read+write clipboard first.
        rt.sync_clipboard_grant(ClipboardAccess {
            read: true,
            write: true,
            files_read: false,
            files_write: false,
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && rt.routes.clipboard.is_none() {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt.routes.clipboard.is_some());

        // H5: Revoking ONLY write (read stays true) MUST immediately retire old route & renegotiate read-only!
        rt.sync_clipboard_grant(ClipboardAccess {
            read: true,
            write: false,
            files_read: false,
            files_write: false,
        });
        assert!(
            rt.routes.clipboard.is_none(),
            "directional revocation must immediately retire old clipboard route"
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && rt.routes.clipboard.is_none() {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt.routes.clipboard.is_some());

        // H2: Soft teardown clears routes.input so refocusing the SAME surface cleanly rebinds!
        let _ = rt.handle_focus_loss(&mut sink);
        assert!(
            !rt.has_input_route(),
            "soft teardown must clear retired input route"
        );
        rt.handle_window_focus(app.key);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !rt.has_input_route() {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            rt.has_input_route(),
            "refocusing the same window after soft teardown must rebind Service::Input"
        );

        server_thread.join().unwrap();
    }

    #[test]
    fn wheel_and_pen_drop_on_surface_mismatch_and_windowless_proximity_out_lifts() {
        let id = test_identity();
        let record = test_record(id.certificate_pem());
        let ticket = test_ticket();
        let mut rt = WorkSessionRuntime::open_from_ticket(
            1,
            ticket,
            &record,
            &id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();
        let app_a = sample_surface(10, SurfaceKind::Application, None);
        let app_b = sample_surface(20, SurfaceKind::Application, None);
        rt.switch_presentation(PresentationMode::AppWindows);
        rt.reconcile_snapshot(
            SurfaceSnapshot {
                stamp: rt.stamp(),
                revision: 1,
                surfaces: vec![app_a, app_b],
                focused: Some(app_a.key),
            },
            &mut sink,
        )
        .unwrap();
        rt.set_capabilities(WorkstationCapabilities {
            wheel_input: true,
            pen_input: true,
            ..Default::default()
        });
        rt.sync_peripheral_grants(false, false, true);

        // H3: Wheel targeting unfocused surface B must be dropped; focused surface A succeeds.
        assert_eq!(
            rt.handle_sdl_wheel(app_b.key, 640.0, 360.0, 0.0, -1.0, false),
            0
        );
        assert_eq!(
            rt.handle_sdl_wheel(app_a.key, 640.0, 360.0, 0.0, -1.0, false),
            1
        );

        // H3: Pen targeting unfocused surface B is dropped; focused surface A succeeds.
        // SAFETY: `SDL_Event` is a C union; zero-initializing and setting `ptouch` fields is sound.
        let mut pen_down: SDL_Event = unsafe { std::mem::zeroed() };
        pen_down.ptouch.r#type = SDL_EVENT_PEN_DOWN;
        pen_down.ptouch.windowID = SDL_WindowID(1);
        pen_down.ptouch.which = SDL_PenID(7);
        pen_down.ptouch.pen_state = SDL_PEN_INPUT_DOWN;
        pen_down.ptouch.x = 300.0;
        pen_down.ptouch.y = 200.0;
        pen_down.ptouch.down = true;
        assert!(!rt.handle_sdl_pen(app_b.key, &pen_down));
        assert!(rt.handle_sdl_pen(app_a.key, &pen_down));
        assert!(rt.media_input().has_active_pen());

        // H3: Windowless PEN_PROXIMITY_OUT (`windowID == 0`) lifts cleanly using last valid coordinates!
        // SAFETY: `SDL_Event` is a C union; zero-initializing and setting `pproximity` fields is sound.
        let mut prox_out: SDL_Event = unsafe { std::mem::zeroed() };
        prox_out.pproximity.r#type = SDL_EVENT_PEN_PROXIMITY_OUT;
        prox_out.pproximity.windowID = SDL_WindowID(0);
        prox_out.pproximity.which = SDL_PenID(7);
        assert!(rt.handle_sdl_pen_proximity_out(&prox_out));
        assert!(!rt.media_input().has_active_pen());

        // H8: Resize/minimize update local state only and never fail or queue wire actions.
        rt.handle_window_resize(app_a.key, 1920, 1080);
        rt.handle_window_minimize(app_a.key);
        assert!(rt.windows().descriptor(app_a.key).unwrap().minimized);
        assert_eq!(rt.handle_window_close(app_a.key), None);
    }

    #[test]
    fn h1_transport_loss_and_video_topology_removal_release_gui_textures_strictly_before_destroy_renderer()
     {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::sync::Mutex;
        use std::time::Duration;

        struct OrderedLogBackend {
            inner: FakeWindowBackend,
            events: Arc<Mutex<Vec<String>>>,
        }
        impl NativeWindowBackend for OrderedLogBackend {
            fn create_window(
                &mut self,
                desc: &crate::workstation::windows::SurfaceWindowDescriptor,
                parent: Option<NativeWindowId>,
            ) -> Result<NativeWindowId, String> {
                self.inner.create_window(desc, parent)
            }
            fn update_window(
                &mut self,
                handle: NativeWindowId,
                desc: &crate::workstation::windows::SurfaceWindowDescriptor,
            ) {
                self.inner.update_window(handle, desc);
            }
            fn set_parent(&mut self, handle: NativeWindowId, parent: Option<NativeWindowId>) {
                self.inner.set_parent(handle, parent);
            }
            fn destroy_window(&mut self, handle: NativeWindowId) {
                self.events
                    .lock()
                    .unwrap()
                    .push(format!("destroy_renderer:{}", handle.0));
                self.inner.destroy_window(handle);
            }
            fn set_visible(&mut self, handle: NativeWindowId, visible: bool) {
                self.inner.set_visible(handle, visible);
            }
            fn set_title(&mut self, handle: NativeWindowId, title: &str) {
                self.inner.set_title(handle, title);
            }
            fn focus_window(&mut self, handle: NativeWindowId) {
                self.inner.focus_window(handle);
            }
            fn clear_window_frame(&mut self, handle: NativeWindowId) {
                self.events
                    .lock()
                    .unwrap()
                    .push(format!("clear_frame:{}", handle.0));
                self.inner.clear_window_frame(handle);
            }
        }

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let mut ticket = test_ticket();
        ticket.work_port = port;
        ticket.scope = "desktop".into();
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;
        let (close_tx, close_rx) = std::sync::mpsc::channel::<()>();

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("accept");
            // 1. Initial 2-surface video layout: windows 10 and 20.
            let _ = server_accept_video_bind(
                &mut transport,
                &token,
                generation,
                [0x61; 16],
                &[
                    sample_video_track(10, 1280, 720),
                    sample_video_track(20, 1280, 720),
                ],
            );
            // 2. Renegotiation removes window 20 (skip any RWST/RWBN input traffic before kind 5/6).
            loop {
                let raw = transport.receive().expect("renegotiate video");
                if raw.starts_with(b"RWST") {
                    continue;
                }
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(5 | 6)) {
                    transport
                        .respond(|srv, req_raw, send| -> Result<(), WireError> {
                            let verified = srv.receive(&token, generation, req_raw)?;
                            let mut track10_v2 = sample_video_track(10, 1280, 720);
                            track10_v2.incarnation = 2;
                            let (_v, reply) =
                                verified.video([0x62; 16], &[track10_v2], &[], None)?;
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                            Ok(())
                        })
                        .expect("video topology removal reply");
                    break;
                } else if raw.starts_with(b"RWBN") {
                    let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                        let _ = srv.receive(&token, generation, req_raw)?;
                        Err(WireError::Denied)
                    });
                }
            }
            // 3. Wait for signal, then abruptly close TLS transport (transport loss!).
            let _ = close_rx.recv();
            transport.close();
        });

        let log = Arc::new(Mutex::new(Vec::<String>::new()));
        let backend = OrderedLogBackend {
            inner: FakeWindowBackend::default(),
            events: Arc::clone(&log),
        };
        let mut rt =
            WorkSessionRuntime::connect_from_ticket(1, ticket, &record, &client_id, backend)
                .unwrap();
        let mut sink = NoopVideoSink::default();

        // Wait for initial 2-surface layout (windows 10 and 20).
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && rt.windows().surface_count() < 2 {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(rt.windows().surface_count(), 2);

        let key_20 = rt
            .windows()
            .surface_keys()
            .into_iter()
            .find(|k| k.window.raw() == 20)
            .expect("window 20 present");
        let key_10 = rt
            .windows()
            .surface_keys()
            .into_iter()
            .find(|k| k.window.raw() == 10)
            .expect("window 10 present");
        let handle_20 = rt.windows().handle_for(key_20).unwrap();
        let handle_10 = rt.windows().handle_for(key_10).unwrap();

        // Part A: Video topology removal destroys toolbar window 20 — GUI textures MUST be
        // released STRICTLY BEFORE `destroy_renderer:<handle_20>`!
        let mut toolbar_window = Some(handle_20);
        rt.request_video_renegotiation();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && rt.windows().surface_count() != 1 {
            let log_ref = Arc::clone(&log);
            let _ = rt.poll_channels_or_teardown_with_hook(&mut sink, |destroying| {
                if let Some(tb) = toolbar_window
                    && destroying.contains(&tb)
                {
                    log_ref
                        .lock()
                        .unwrap()
                        .push(format!("gui_release_renderer:{}", tb.0));
                    toolbar_window = None;
                }
            });
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(rt.windows().surface_count(), 1);
        assert!(toolbar_window.is_none());
        {
            let events = log.lock().unwrap();
            let gui_idx = events
                .iter()
                .position(|e| e == &format!("gui_release_renderer:{}", handle_20.0))
                .expect("gui textures released before topology removal");
            let destroy_idx = events
                .iter()
                .position(|e| e == &format!("destroy_renderer:{}", handle_20.0))
                .expect("window 20 destroyed");
            assert!(
                gui_idx < destroy_idx,
                "H1 violation on topology removal: GUI release ({gui_idx}) must happen BEFORE destroy ({destroy_idx}): {events:?}"
            );
        }

        // Part B: Transport loss destroys remaining toolbar window 10 (incarnation 2) — GUI
        // textures MUST be released STRICTLY BEFORE `destroy_renderer:<handle_10_v2>`!
        log.lock().unwrap().clear();
        let key_10_v2 = rt
            .windows()
            .surface_keys()
            .into_iter()
            .find(|k| k.window.raw() == 10)
            .expect("remaining window 10 present");
        let handle_10_v2 = rt.windows().handle_for(key_10_v2).unwrap();
        let _ = (key_10, handle_10);
        toolbar_window = Some(handle_10_v2);
        let _ = close_tx.send(());
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut torn_down = None;
        while Instant::now() < deadline && torn_down.is_none() {
            let log_ref = Arc::clone(&log);
            match rt.poll_channels_or_teardown_with_hook(&mut sink, |destroying| {
                if let Some(tb) = toolbar_window
                    && destroying.contains(&tb)
                {
                    log_ref
                        .lock()
                        .unwrap()
                        .push(format!("gui_release_renderer:{}", tb.0));
                    toolbar_window = None;
                }
            }) {
                Err(report) => torn_down = Some(report),
                Ok(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        let report = torn_down.expect("transport loss teardown");
        assert_eq!(report.reason, TeardownReason::ConnectionLost);
        assert!(report.windows_destroyed);
        assert!(toolbar_window.is_none());
        {
            let events = log.lock().unwrap();
            let gui_idx = events
                .iter()
                .position(|e| e == &format!("gui_release_renderer:{}", handle_10_v2.0))
                .expect("gui textures released before transport loss destroy");
            let destroy_idx = events
                .iter()
                .position(|e| e == &format!("destroy_renderer:{}", handle_10_v2.0))
                .expect("window 10 destroyed on transport loss");
            assert!(
                gui_idx < destroy_idx,
                "H1 violation on transport loss: GUI release ({gui_idx}) must happen BEFORE destroy ({destroy_idx}): {events:?}"
            );
        }

        server_thread.join().unwrap();
    }

    #[test]
    fn h2_soft_teardown_blocks_channel_reopening_across_polls_and_rejects_late_input_bind() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;

        let reopens_during_suspend = Arc::new(AtomicUsize::new(0));
        let reopens_srv = Arc::clone(&reopens_during_suspend);
        let saw_late_input_stop = Arc::new(AtomicBool::new(false));
        let saw_late_stop_srv = Arc::clone(&saw_late_input_stop);
        let (phase_tx, phase_rx) = std::sync::mpsc::channel::<&'static str>();

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("accept");
            let _ = server_accept_video_bind(
                &mut transport,
                &token,
                generation,
                [0x70; 16],
                &[sample_video_track(10, 1280, 720)],
            );

            // 1. Bind initial playback, mic, clipboard, and input routes.
            let mut bound_count = 0usize;
            while bound_count < 4 {
                let raw = transport.receive().expect("initial bind");
                if !raw.starts_with(b"RWBN") {
                    continue;
                }
                let kind = raw.get(5).copied();
                transport
                    .respond(|srv, req_raw, send| -> Result<(), WireError> {
                        let verified = srv.receive(&token, generation, req_raw)?;
                        let reply = match kind {
                            Some(1 | 2) => verified.audio([0x71; 16])?.1,
                            Some(3 | 9) => {
                                verified
                                    .clipboard(
                                        [0x72; 16],
                                        ClipboardAccess {
                                            read: true,
                                            write: true,
                                            files_read: false,
                                            files_write: false,
                                        },
                                    )?
                                    .1
                            }
                            _ => verified.input([0x73; 16])?.1,
                        };
                        if !send(&reply) {
                            return Err(WireError::Unavailable);
                        }
                        Ok(())
                    })
                    .expect("accept initial bind");
                bound_count += 1;
            }

            // 2. Client enters soft teardown (focus loss), polls 10 times (MUST send ZERO RWBN!),
            //    then refocuses (`begin_input`) and immediately blurs before we reply!
            //    Track whether any RWBN arrives before the client signals `"refocus-now"`.
            let refocus_ready = Arc::new(AtomicBool::new(false));
            let _ = refocus_ready;
            let _ = phase_rx.recv(); // "check-suspended"

            // 3. Receive stops from soft_teardown; once `"refocus-started"` has not arrived yet,
            //    any RWBN counts as an illegal reopen during soft suspend!
            let mut refocused = false;
            loop {
                let raw = transport.receive().expect("stop or refocus input bind");
                if raw.starts_with(b"RWST") {
                    continue;
                }
                if raw.starts_with(b"RWBN") {
                    // Check if the client has already entered the refocus step; if not, it reopened early!
                    if !refocused {
                        if phase_rx.try_recv().is_ok() {
                            refocused = true;
                        } else {
                            reopens_srv.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                    if raw.get(5) == Some(&4) {
                        let _ = phase_rx.recv(); // "send-late-accept"
                        transport
                            .respond(|srv, req_raw, send| -> Result<(), WireError> {
                                let verified = srv.receive(&token, generation, req_raw)?;
                                let (_ch, reply) = verified.input([0x74; 16])?;
                                if !send(&reply) {
                                    return Err(WireError::Unavailable);
                                }
                                Ok(())
                            })
                            .expect("send late input accept");
                        break;
                    } else if matches!(raw.get(5), Some(5 | 6)) {
                        let track = sample_video_track(10, 1280, 720);
                        let _ = transport.respond(|srv, req_raw, send| -> Result<(), WireError> {
                            let verified = srv.receive(&token, generation, req_raw)?;
                            let (_streams, reply) =
                                verified.video([0x75; 16], &[track], &[], None)?;
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                            Ok(())
                        });
                    } else {
                        let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                            let _ = srv.receive(&token, generation, req_raw)?;
                            Err(WireError::Denied)
                        });
                    }
                }
            }

            // 4. Client MUST immediately send RWST to retire the late input route!
            while let Ok(raw) = transport.receive() {
                if raw.starts_with(b"RWST") {
                    saw_late_stop_srv.store(true, Ordering::SeqCst);
                    break;
                }
            }
            transport.close();
        });

        let mut rt = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();
        rt.set_capabilities(WorkstationCapabilities {
            microphone: true,
            ..Default::default()
        });
        rt.sync_peripheral_grants(true, true, false);
        rt.sync_clipboard_grant(ClipboardAccess {
            read: true,
            write: true,
            files_read: false,
            files_write: false,
        });

        // Wait until all 4 routes (input, playback, mic, clipboard) are bound.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && (rt.routes.input.is_none()
                || rt.routes.playback.is_none()
                || rt.routes.microphone.is_none()
                || rt.routes.clipboard.is_none())
        {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt.routes.input.is_some());
        assert!(rt.routes.playback.is_some());
        assert!(rt.routes.microphone.is_some());
        assert!(rt.routes.clipboard.is_some());
        let focused_key = rt.controller().focused().unwrap();

        // Trigger soft teardown (focus loss) and run 10 consecutive polls + reconcile ticks!
        let _ = rt.handle_focus_loss(&mut sink);
        assert!(rt.is_soft_suspended());
        let _ = phase_tx.send("check-suspended");
        for _ in 0..10 {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            rt.reconcile_channels();
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(
            reopens_during_suspend.load(Ordering::SeqCst),
            0,
            "H2: zero channels may reopen across repeated polls after soft teardown before refocus"
        );
        assert!(rt.routes.playback.is_none());
        assert!(rt.routes.microphone.is_none());
        assert!(rt.routes.clipboard.is_none());
        assert!(rt.routes.input.is_none());

        // Refocus triggers video keyframe refresh first, then Service::Input bind; wait for
        // video refresh to settle so Service::Input bind is in flight, then immediately blur!
        let _ = phase_tx.send("refocus-started");
        rt.handle_window_focus(focused_key);
        assert!(!rt.is_soft_suspended());
        let input_wait = Instant::now() + Duration::from_secs(3);
        while Instant::now() < input_wait && rt.pending_service_bind != Some(Service::Input) {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(rt.pending_service_bind, Some(Service::Input));
        let _ = rt.handle_focus_loss(&mut sink);
        assert!(rt.desired.input.is_none());
        let _ = phase_tx.send("send-late-accept");

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !saw_late_input_stop.load(Ordering::SeqCst) {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            !rt.has_input_route(),
            "H2: late input bind acceptance while desired.input is None must NEVER bind input route"
        );
        assert!(
            saw_late_input_stop.load(Ordering::SeqCst),
            "H2: runtime must immediately retire late input bind via RWST"
        );
        server_thread.join().unwrap();
    }

    #[test]
    fn h5_clipboard_pending_bind_grant_change_renegotiates_and_receive_only_local_copy_wins() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_desktop_media::workstation::clipboard::WorkClipboardBackend;
        use std::sync::Mutex;
        use std::sync::atomic::Ordering;
        use std::time::Duration;

        #[derive(Default)]
        struct SeqClipState {
            os_text: Option<String>,
            seq: u64,
            owned: bool,
        }
        struct SeqClip(Arc<Mutex<SeqClipState>>);
        impl WorkClipboardBackend for SeqClip {
            fn get_text(&self) -> Result<Option<String>, String> {
                Ok(self.0.lock().unwrap().os_text.clone())
            }
            fn set_text(&mut self, text: &str) -> Result<(), String> {
                let mut g = self.0.lock().unwrap();
                g.os_text = Some(text.to_owned());
                g.owned = true;
                Ok(())
            }
            fn note_external_clipboard_update(&mut self) {
                let mut g = self.0.lock().unwrap();
                g.owned = false;
                g.seq = g.seq.saturating_add(1);
            }
            fn local_change_seq(&self) -> u64 {
                self.0.lock().unwrap().seq
            }
            fn owns_current_os_clipboard(&self) -> bool {
                self.0.lock().unwrap().owned
            }
            fn clear_session_state(&mut self) {
                let mut g = self.0.lock().unwrap();
                g.owned = false;
            }
        }

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;

        let (reply_tx, reply_rx) = std::sync::mpsc::channel::<()>();
        let saw_first_retire = Arc::new(AtomicBool::new(false));
        let saw_retire_srv = Arc::clone(&saw_first_retire);

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("accept");
            let _ = server_accept_video_bind(
                &mut transport,
                &token,
                generation,
                [0x80; 16],
                &[sample_video_track(10, 1280, 720)],
            );

            // 1. Wait for first clipboard bind (R+W); hold reply until client changes grant to R-only!
            loop {
                let raw = transport.receive().expect("first clip bind");
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(3 | 9)) {
                    let _ = reply_rx.recv();
                    transport
                        .respond(|srv, req_raw, send| -> Result<(), WireError> {
                            let verified = srv.receive(&token, generation, req_raw)?;
                            let (_ch, reply) = verified.clipboard(
                                [0x81; 16],
                                ClipboardAccess {
                                    read: true,
                                    write: true,
                                    files_read: false,
                                    files_write: false,
                                },
                            )?;
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                            Ok(())
                        })
                        .expect("reply old RW clipboard bind");
                    break;
                } else if raw.starts_with(b"RWBN") {
                    let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                        let _ = srv.receive(&token, generation, req_raw)?;
                        Err(WireError::Denied)
                    });
                }
            }

            // 2. Client MUST retire the stale R+W route via RWST and send a fresh R-only RWBN!
            loop {
                let raw = transport.receive().expect("retire + renegotiate");
                if raw.starts_with(b"RWST") {
                    saw_retire_srv.store(true, Ordering::SeqCst);
                    continue;
                }
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(3 | 9)) {
                    transport
                        .respond(|srv, req_raw, send| -> Result<(), WireError> {
                            let verified = srv.receive(&token, generation, req_raw)?;
                            let (_ch, reply) = verified.clipboard(
                                [0x82; 16],
                                ClipboardAccess {
                                    read: true,
                                    write: false,
                                    files_read: false,
                                    files_write: false,
                                },
                            )?;
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                            Ok(())
                        })
                        .expect("reply fresh R-only clipboard bind");
                    break;
                }
            }
            transport.close();
        });

        let mut rt = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut rt, &mut sink);

        // Request R+W clipboard bind; wait until RWBN is in flight (`pending_clipboard_bind` set).
        let rw = ClipboardAccess {
            read: true,
            write: true,
            files_read: false,
            files_write: false,
        };
        let r_only = ClipboardAccess {
            read: true,
            write: false,
            files_read: false,
            files_write: false,
        };
        rt.sync_clipboard_grant(rw);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && rt.pending_clipboard_bind.is_none() {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(rt.pending_clipboard_bind, Some((rw, false)));

        // Revoke write grant BEFORE host replies to R+W bind, then release server reply!
        rt.sync_clipboard_grant(r_only);
        let _ = reply_tx.send(());

        // Runtime MUST retire the stale R+W route and renegotiate R-only!
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && rt.confirmed_clipboard_access() != Some(r_only) {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            saw_first_retire.load(Ordering::SeqCst),
            "H5: stale pending clipboard bind whose grants changed in flight must be retired via RWST"
        );
        assert_eq!(rt.confirmed_clipboard_access(), Some(r_only));

        // Part B: Receive-only mode (`access.write == false`) local copy supersedes older remote item!
        let clip_state = Arc::new(Mutex::new(SeqClipState {
            os_text: Some("initial".into()),
            seq: 1,
            owned: false,
        }));
        let mut backend = SeqClip(Arc::clone(&clip_state));
        let rev = rt.media_clipboard().current_revision();
        rt.media_clipboard_mut()
            .accept_remote_item(
                rev,
                nightjar_core::work_clipboard::Item::Text("stale-inbound".into()),
            )
            .unwrap();
        // User copies newer text locally while in receive-only mode!
        clip_state.lock().unwrap().os_text = Some("newer-local-user-copy".into());
        backend.note_external_clipboard_update();
        rt.note_external_local_clipboard_change(&backend);
        rt.sync_clipboard_with_os(&mut backend, false);
        assert_eq!(
            clip_state.lock().unwrap().os_text.as_deref(),
            Some("newer-local-user-copy"),
            "H5: stale inbound clipboard update must NEVER overwrite newer local copy in receive-only mode"
        );

        server_thread.join().unwrap();
    }

    #[test]
    fn h6_mute_poll_unmute_resumes_microphone_capture_cleanly() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use nightjar_desktop_media::workstation::audio::{
            NoopWorkMicSource, WORK_MIC_BLOCK_SAMPLES,
        };
        use std::time::Duration;

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("accept");
            let _ = server_accept_video_bind(
                &mut transport,
                &token,
                generation,
                [0x90; 16],
                &[sample_video_track(10, 1280, 720)],
            );

            let mut mic_ch = None;
            while mic_ch.is_none() {
                let raw = transport.receive().expect("mic bind");
                let kind = raw.get(5).copied();
                transport
                    .respond(|srv, req_raw, send| -> Result<(), WireError> {
                        let verified = srv.receive(&token, generation, req_raw)?;
                        if matches!(kind, Some(1 | 2)) {
                            let (ch, reply) = verified.audio([0x91; 16])?;
                            mic_ch = Some(ch);
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                        } else {
                            return Err(WireError::Denied);
                        }
                        Ok(())
                    })
                    .unwrap_or(());
            }
            let mut mic_ch = mic_ch.unwrap();

            // Receive block #1 (pre-mute) and block #2 (post-unmute after multiple muted polls).
            let raw1 = transport.receive().expect("pre-mute mic block");
            let blk1 = mic_ch.open(&raw1).expect("open block 1");
            assert_eq!(blk1.samples()[0], 111);

            let raw2 = transport.receive().expect("post-unmute mic block");
            let blk2 = mic_ch.open(&raw2).expect("open block 2");
            assert_eq!(blk2.samples()[0], 222);

            transport.close();
        });

        let mut rt = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut rt, &mut sink);
        rt.set_capabilities(WorkstationCapabilities {
            microphone: true,
            ..Default::default()
        });
        rt.sync_peripheral_grants(false, true, false);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !rt.has_microphone_route() {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt.has_microphone_route());

        let mut mic = NoopWorkMicSource::default();
        // 1. Live capture sends block #1.
        mic.push_scripted_samples(&[111i16; WORK_MIC_BLOCK_SAMPLES]);
        assert_eq!(rt.pump_microphone_from_source(&mut mic), 1);

        // 2. Mute, then poll 5 times while muted (must wipe & send 0 blocks without losing mic_enabled!).
        assert!(rt.set_microphone_muted(&mut mic, true, true).unwrap());
        for _ in 0..5 {
            mic.push_scripted_samples(&[999i16; WORK_MIC_BLOCK_SAMPLES]);
            assert_eq!(rt.pump_microphone_from_source(&mut mic), 0);
        }

        // 3. Unmute and pump -> MUST immediately resume live microphone capture and send block #2!
        assert!(!rt.set_microphone_muted(&mut mic, false, true).unwrap());
        assert!(rt.media_audio().mic_enabled());
        mic.push_scripted_samples(&[222i16; WORK_MIC_BLOCK_SAMPLES]);
        assert_eq!(
            rt.pump_microphone_from_source(&mut mic),
            1,
            "H6: mute -> poll -> unmute must resume live microphone capture"
        );

        server_thread.join().unwrap();
    }

    #[test]
    fn h2_soft_suspended_blocks_video_negotiation_drops_frames_and_requests_keyframe_on_resume() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::Duration;

        const HEVC_IDR: &[u8] =
            include_bytes!("../../../desktop-media/tests/fixtures/hevc-420-8.bin");

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;

        let resumed_flag = Arc::new(AtomicBool::new(false));
        let resumed_srv = Arc::clone(&resumed_flag);
        let premature_video_binds = Arc::new(AtomicUsize::new(0));
        let premature_srv = Arc::clone(&premature_video_binds);
        let resume_video_binds = Arc::new(AtomicUsize::new(0));
        let resume_srv = Arc::clone(&resume_video_binds);
        let (send_suspended_frame_tx, send_suspended_frame_rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("accept");
            let keys = server_accept_video_bind(
                &mut transport,
                &token,
                generation,
                [0xA1; 16],
                &[sample_video_track(10, 1280, 720)],
            );

            // Accept the initial Service::Input bind that runs right after frame 1 presents,
            // so the connection is idle before focus loss.
            let raw_in = transport.receive().expect("initial input bind");
            assert!(raw_in.starts_with(b"RWBN") && raw_in.get(5) == Some(&4));
            transport
                .respond(|srv, req_raw, send| -> Result<(), WireError> {
                    let verified = srv.receive(&token, generation, req_raw)?;
                    let (_ch, reply) = verified.input([0xA9; 16])?;
                    if !send(&reply) {
                        return Err(WireError::Unavailable);
                    }
                    Ok(())
                })
                .expect("accept initial input bind");

            // Wait until client enters soft suspend, then push a real encrypted RWVD IDR frame
            // while the client is soft-suspended!
            let _ = send_suspended_frame_rx.recv();
            for rec in
                test_aes_gcm::build_rwvd_idr_records(generation, 10, 1, &keys[0], 2, HEVC_IDR)
            {
                transport.send(&rec).expect("send suspended RWVD frame");
            }

            // Wait for any subsequent control packets: NO video RWBN may arrive before refocus,
            // and once refocused, the client MUST request a fresh video keyframe negotiation!
            let mut resumed_track = sample_video_track(10, 1280, 720);
            resumed_track.incarnation = 2;
            while let Ok(raw) = transport.receive() {
                if raw.starts_with(b"RWST") {
                    continue;
                }
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(5 | 6)) {
                    if !resumed_srv.load(Ordering::SeqCst) {
                        premature_srv.fetch_add(1, Ordering::SeqCst);
                    } else {
                        resume_srv.fetch_add(1, Ordering::SeqCst);
                    }
                    let next_keys = transport
                        .respond(|srv, req_raw, send| -> Result<Vec<[u8; 16]>, WireError> {
                            let verified = srv.receive(&token, generation, req_raw)?;
                            let (streams, reply) =
                                verified.video([0xA2; 16], &[resumed_track], &[], None)?;
                            let ks: Vec<[u8; 16]> = streams.into_iter().map(|s| *s.key).collect();
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                            Ok(ks)
                        })
                        .expect("accept resume video negotiation");
                    for rec in test_aes_gcm::build_rwvd_idr_records(
                        generation,
                        10,
                        2,
                        &next_keys[0],
                        3,
                        HEVC_IDR,
                    ) {
                        let _ = transport.send(&rec);
                    }
                    break;
                } else if raw.starts_with(b"RWBN") {
                    let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                        let _ = srv.receive(&token, generation, req_raw)?;
                        Err(WireError::Denied)
                    });
                }
            }
            let _ = done_rx.recv();
            transport.close();
        });

        let mut rt = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut rt, &mut sink);
        let init_input_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < init_input_deadline && !rt.has_input_route() {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt.has_input_route());
        let surface = rt.windows().surface_keys()[0];
        let presented_before_suspend = sink.presented_count;
        assert!(presented_before_suspend >= 1);
        assert!(
            !rt.windows().descriptor(surface).unwrap().frame_cleared,
            "frame must be visible before focus loss"
        );

        // 1. Focus loss -> soft suspend clears windows AND gates video negotiation + incoming frames!
        let _ = rt.handle_focus_loss(&mut sink);
        assert!(rt.is_soft_suspended());
        assert!(rt.windows().descriptor(surface).unwrap().frame_cleared);

        // Even if a display/app update requests video renegotiation while soft-suspended,
        // `reconcile_channels` MUST NOT start video negotiation!
        rt.request_video_renegotiation();
        assert!(
            !rt.pending_video_negotiation(),
            "H2: video negotiation must NOT start while soft_suspended"
        );
        rt.desired.video = false;

        // 2. Host sends a real encrypted RWVD IDR frame while client is soft-suspended ->
        //    client MUST drop/ignore it without repainting cleared windows!
        let _ = send_suspended_frame_tx.send(());
        let deadline = Instant::now() + Duration::from_millis(400);
        while Instant::now() < deadline && !rt.video_keyframe_needed_on_resume {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            rt.reconcile_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            rt.video_keyframe_needed_on_resume,
            "H2: incoming RWVD frame while soft-suspended must mark keyframe needed on resume"
        );
        assert_eq!(
            sink.presented_count, presented_before_suspend,
            "H2: incoming decoded video frames must NEVER repaint cleared windows while soft_suspended"
        );
        assert!(
            rt.windows().descriptor(surface).unwrap().frame_cleared,
            "H2: window must remain cleared while soft_suspended"
        );
        assert!(rt.media_video().needs_idr(surface));
        assert_eq!(
            premature_video_binds.load(Ordering::SeqCst),
            0,
            "H2: zero video negotiations may be sent on the wire while soft_suspended"
        );

        // 3. Explicit refocus -> MUST clear soft_suspended AND automatically request fresh
        //    keyframe / video renegotiation!
        resumed_flag.store(true, Ordering::SeqCst);
        rt.handle_window_focus(surface);
        assert!(!rt.is_soft_suspended());
        assert!(
            rt.pending_video_negotiation(),
            "H2: refocus after dropped suspended frames must request fresh video keyframe negotiation"
        );

        let resume_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < resume_deadline
            && (rt.pending_video_negotiation() || sink.presented_count <= presented_before_suspend)
        {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            resume_video_binds.load(Ordering::SeqCst),
            1,
            "H2: refocus must complete exactly one fresh video keyframe negotiation"
        );
        assert!(
            sink.presented_count > presented_before_suspend,
            "H2: fresh IDR frame after refocus must present cleanly"
        );

        let _ = done_tx.send(());
        server_thread.join().unwrap();
    }

    #[test]
    fn h2_immediate_refocus_without_intervening_packets_still_requests_keyframe() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        const HEVC_IDR: &[u8] =
            include_bytes!("../../../desktop-media/tests/fixtures/hevc-420-8.bin");

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;
        let resume_video_binds = Arc::new(AtomicUsize::new(0));
        let resume_srv = Arc::clone(&resume_video_binds);
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("accept");
            let _keys = server_accept_video_bind(
                &mut transport,
                &token,
                generation,
                [0xB1; 16],
                &[sample_video_track(10, 1280, 720)],
            );
            // Accept initial Service::Input bind so connection is idle before focus loss.
            let raw_in = transport.receive().expect("initial input bind");
            assert!(raw_in.starts_with(b"RWBN") && raw_in.get(5) == Some(&4));
            transport
                .respond(|srv, req_raw, send| -> Result<(), WireError> {
                    let verified = srv.receive(&token, generation, req_raw)?;
                    let (_ch, reply) = verified.input([0xB9; 16])?;
                    if !send(&reply) {
                        return Err(WireError::Unavailable);
                    }
                    Ok(())
                })
                .expect("accept initial input bind");
            // Send zero packets during focus loss; expect immediate keyframe renegotiation on refocus!
            let mut resumed_track = sample_video_track(10, 1280, 720);
            resumed_track.incarnation = 2;
            while let Ok(raw) = transport.receive() {
                if raw.starts_with(b"RWST") {
                    continue;
                }
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(5 | 6)) {
                    resume_srv.fetch_add(1, Ordering::SeqCst);
                    let next_keys = transport
                        .respond(|srv, req_raw, send| -> Result<Vec<[u8; 16]>, WireError> {
                            let verified = srv.receive(&token, generation, req_raw)?;
                            let (streams, reply) =
                                verified.video([0xB2; 16], &[resumed_track], &[], None)?;
                            let ks: Vec<[u8; 16]> = streams.into_iter().map(|s| *s.key).collect();
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                            Ok(ks)
                        })
                        .expect("accept immediate refocus video negotiation");
                    for rec in test_aes_gcm::build_rwvd_idr_records(
                        generation,
                        10,
                        2,
                        &next_keys[0],
                        2,
                        HEVC_IDR,
                    ) {
                        let _ = transport.send(&rec);
                    }
                    break;
                } else if raw.starts_with(b"RWBN") {
                    let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                        let _ = srv.receive(&token, generation, req_raw)?;
                        Err(WireError::Denied)
                    });
                }
            }
            let _ = done_rx.recv();
            transport.close();
        });

        let mut rt = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .expect("connect");
        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut rt, &mut sink);
        let init_input_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < init_input_deadline && !rt.has_input_route() {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt.has_input_route());
        assert!(rt.has_host_video_tracks());
        let surface = rt.windows().surface_keys()[0];
        let presented_before = sink.presented_count;

        // Immediate focus loss -> immediate refocus with ZERO intervening packets!
        let _ = rt.handle_focus_loss(&mut sink);
        assert!(rt.is_soft_suspended());
        rt.handle_window_focus(surface);
        assert!(
            rt.pending_video_negotiation(),
            "H2: immediate refocus without intervening packets must still request fresh keyframe negotiation"
        );
        let resume_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < resume_deadline
            && (rt.pending_video_negotiation() || sink.presented_count <= presented_before)
        {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            resume_video_binds.load(Ordering::SeqCst),
            1,
            "H2: immediate refocus must complete fresh video keyframe negotiation"
        );
        assert!(sink.presented_count > presented_before);
        let _ = done_tx.send(());
        server_thread.join().unwrap();
    }

    #[test]
    fn h5_obsolete_clipboard_bind_refusal_after_narrowing_renegotiates_read_only() {
        use nightjar_core::work_connection::{ALPN, loopback::LoopbackWorkServer};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        let server_id = test_identity();
        let client_id = test_identity();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let mut ticket = test_ticket();
        ticket.work_port = port;
        let record = test_record(server_id.certificate_pem());
        let token = ticket.attachment_token.clone();
        let generation = ticket.generation;

        let (refuse_tx, refuse_rx) = std::sync::mpsc::channel::<()>();
        let clip_binds = Arc::new(AtomicUsize::new(0));
        let clip_binds_srv = Arc::clone(&clip_binds);

        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&token, generation, Duration::from_secs(5))
                .expect("accept");
            let _ = server_accept_video_bind(
                &mut transport,
                &token,
                generation,
                [0xB0; 16],
                &[sample_video_track(10, 1280, 720)],
            );

            // 1. Hold first clipboard bind (R+W) until client narrows grant to R-only, then REFUSE it!
            loop {
                let raw = transport.receive().expect("first clip bind");
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(3 | 9)) {
                    clip_binds_srv.fetch_add(1, Ordering::SeqCst);
                    let _ = refuse_rx.recv();
                    let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                        let _ = srv.receive(&token, generation, req_raw)?;
                        Err(WireError::Denied)
                    });
                    break;
                } else if raw.starts_with(b"RWBN") {
                    let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                        let _ = srv.receive(&token, generation, req_raw)?;
                        Err(WireError::Denied)
                    });
                }
            }

            // 2. Client MUST NOT clear desired read-only grant; it MUST automatically renegotiate R-only!
            loop {
                let raw = transport.receive().expect("renegotiated R-only clip bind");
                if raw.starts_with(b"RWBN") && matches!(raw.get(5), Some(3 | 9)) {
                    clip_binds_srv.fetch_add(1, Ordering::SeqCst);
                    transport
                        .respond(|srv, req_raw, send| -> Result<(), WireError> {
                            let verified = srv.receive(&token, generation, req_raw)?;
                            let (_ch, reply) = verified.clipboard(
                                [0xB1; 16],
                                ClipboardAccess {
                                    read: true,
                                    write: false,
                                    files_read: false,
                                    files_write: false,
                                },
                            )?;
                            if !send(&reply) {
                                return Err(WireError::Unavailable);
                            }
                            Ok(())
                        })
                        .expect("accept renegotiated R-only clipboard bind");
                    break;
                } else if raw.starts_with(b"RWBN") {
                    let _ = transport.respond(|srv, req_raw, _send| -> Result<(), WireError> {
                        let _ = srv.receive(&token, generation, req_raw)?;
                        Err(WireError::Denied)
                    });
                }
            }
            transport.close();
        });

        let mut rt = WorkSessionRuntime::connect_from_ticket(
            1,
            ticket,
            &record,
            &client_id,
            FakeWindowBackend::default(),
        )
        .unwrap();
        let mut sink = NoopVideoSink::default();
        drain_video_bind(&mut rt, &mut sink);

        let rw = ClipboardAccess {
            read: true,
            write: true,
            files_read: false,
            files_write: false,
        };
        let r_only = ClipboardAccess {
            read: true,
            write: false,
            files_read: false,
            files_write: false,
        };

        // 1. Start R+W clipboard bind and wait until it is in flight.
        rt.sync_clipboard_grant(rw);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && rt.pending_clipboard_bind.is_none() {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(rt.pending_clipboard_bind, Some((rw, false)));

        // 2. Narrow live grant to read-only BEFORE host refuses the obsolete R+W request!
        rt.sync_clipboard_grant(r_only);
        assert_eq!(rt.desired.clipboard, Some((r_only, false)));
        let _ = refuse_tx.send(());

        // 3. Runtime MUST ignore the obsolete refusal's wipe and automatically bind read-only!
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && rt.confirmed_clipboard_access() != Some(r_only) {
            let _ = rt.poll_channels_or_teardown(&mut sink);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            clip_binds.load(Ordering::SeqCst),
            2,
            "H5: obsolete R+W refusal must trigger automatic R-only renegotiation"
        );
        assert_eq!(rt.desired.clipboard, Some((r_only, false)));
        assert_eq!(rt.confirmed_clipboard_access(), Some(r_only));
        assert!(rt.routes.clipboard.is_some());

        server_thread.join().unwrap();
    }
}
