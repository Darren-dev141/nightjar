//! Live Work session runtime binding an `AttachmentTicket`, TLS 1.3 ALPN
//! `rubylight-work/1` endpoint specification, `WindowController`,
//! [`MultiWindowManager`], `nightjar_core::work_*` channels, and
//! `nightjar_desktop_media::workstation` adapters.
//!
//! Enforces immediate frame clear, held-key release, and audio/clipboard
//! teardown on focus loss, `ReleaseInput` (`Ctrl+Alt+Shift+R`), disconnect,
//! handoff, connection loss, host end, or revocation.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use nightjar_core::http::native_api::workstation::{
    AttachmentTicket, WORK_ALPN, WorkRole as WireRole,
};
use nightjar_core::http::{ClientIdentity, pem_decode_certificate};
use nightjar_core::work_audio::{Block, Direction as AudioDirection, Error as AudioError};
use nightjar_core::work_clipboard::{
    Access as ClipboardAccess, Error as ClipboardError, OfferId,
};
use nightjar_core::work_connection::{
    Channels, Error as WireError, Event as ChannelEvent, Route, Service, WorkTlsConfig,
    connect as connect_work_channels,
};
use nightjar_core::work_files::Transfer;
use nightjar_core::work_input::Error as InputError;
use nightjar_core::work_video::{Error as VideoError, Picture, Video};
use nightjar_core::work_webauthn::{
    CancelReason as WebAuthnCancelReason, Error as WebAuthnError,
};
use nightjar_desktop_media::workstation::{
    audio::{WorkAudioAdapter, WorkAudioSink},
    clipboard::{DesktopClipboardPayload, WorkClipboardAdapter, WorkClipboardBackend},
    input::{TranslatedKey, WorkInputTranslator},
    video::{NoopVideoSink, WorkVideoAdapter, WorkVideoSink},
};
use nightjar_desktop_ui::ui::work::PresentationMode;
use nightjar_policy::workstation::{
    AttachmentResponse, AttachmentResult, FrameStamp, InputId, LossReason, Phase, PresentationId,
    Role, Scope, WorkOffer,
    webauthn::CeremonyState,
    windows::{
        Error as WindowError, Incarnation, PointerAction, ReleaseReport, SurfaceFrame, SurfaceKey,
        SurfaceSnapshot, WindowController, WindowId,
    },
};
use sdl3_sys::everything::{SDL_Keymod, SDL_Scancode};

use crate::config::HostRecord;

use super::webauthn::{
    WebAuthnOutbound, WorkWebAuthnBackend, WorkWebAuthnBridge, platform_webauthn_backend,
};
use super::windows::{MultiWindowManager, NativeWindowBackend, ReconcileReport, SdlWindowBackend};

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
            return Err(format!(
                "unsupported Work ALPN {:?}; expected {WORK_ALPN:?}",
                ticket.work_alpn
            ));
        }
        if ticket.work_port == 0 {
            return Err("attachment ticket named port 0".to_owned());
        }
        if ticket.generation == 0 {
            return Err("attachment ticket named generation 0".to_owned());
        }
        if ticket.attachment_token.is_empty()
            || ticket.attachment_token.len() > 128
            || !ticket
                .attachment_token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err("attachment ticket carried an invalid attachment token".to_owned());
        }
        let role = match ticket.role {
            WireRole::Control => Role::Control,
            WireRole::Viewer => Role::Viewer,
            WireRole::Unknown => return Err("attachment ticket carried an unknown Work role".to_owned()),
        };
        let host_pem = record
            .server_certificate
            .as_deref()
            .ok_or_else(|| "this PC is not paired with a pinned host certificate".to_owned())?;
        let pinned_host_cert_der =
            pem_decode_certificate(host_pem).map_err(|e| format!("invalid host certificate: {e}"))?;
        if pinned_host_cert_der.is_empty() {
            return Err("pinned host certificate is empty".to_owned());
        }
        if record.address.trim().is_empty() {
            return Err("paired PC has no address for Work TLS transport".to_owned());
        }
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
            client_cert_der: identity.certificate_der().to_vec(),
            client_key_pkcs8: identity.private_key_pkcs8().to_vec(),
            attachment_token: ticket.attachment_token.clone(),
        })
    }

    pub fn pinned_host_cert_der(&self) -> &[u8] {
        &self.pinned_host_cert_der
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
    webauthn: Option<Route>,
}

impl ActiveRoutes {
    fn clear(&mut self) {
        self.playback = None;
        self.microphone = None;
        self.clipboard = None;
        self.input = None;
        self.webauthn = None;
    }

    fn set(&mut self, route: Route) {
        match route.service() {
            Service::Playback => self.playback = Some(route),
            Service::Microphone => self.microphone = Some(route),
            Service::Clipboard => self.clipboard = Some(route),
            Service::Input => self.input = Some(route),
            Service::WebAuthn => self.webauthn = Some(route),
        }
    }

    fn clear_matching(&mut self, route: &Route) {
        let slot = match route.service() {
            Service::Playback => &mut self.playback,
            Service::Microphone => &mut self.microphone,
            Service::Clipboard => &mut self.clipboard,
            Service::Input => &mut self.input,
            Service::WebAuthn => &mut self.webauthn,
        };
        if slot.as_ref() == Some(route) {
            *slot = None;
        }
    }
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
    ticket: AttachmentTicket,
    endpoint: WorkTlsEndpoint,
    controller: WindowController,
    windows: MultiWindowManager<B>,
    channels: Option<Channels>,
    routes: ActiveRoutes,
    video: Option<Video>,
    transfers: BTreeMap<u64, Transfer>,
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
        let begin = controller
            .begin_attach(scope)
            .map_err(|refusal| format!("work session attach refused locally: {refusal:?}"))?;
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
            .map_err(|refusal| format!("work attachment rejected locally: {refusal:?}"))?;
        let stamp = FrameStamp {
            generation: accepted.generation,
            selection_revision: accepted.selection_revision,
            presentation: accepted.scope.presentation,
        };

        Ok(Self {
            host_id,
            ticket,
            endpoint,
            controller,
            windows: MultiWindowManager::new(backend),
            channels: None,
            routes: ActiveRoutes::default(),
            video: None,
            transfers: BTreeMap::new(),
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
        })
    }

    /// Opens a Work session runtime from `ticket` and immediately dials the
    /// paired host's mutual-TLS 1.3 ALPN `rubylight-work/1` endpoint, attaching
    /// the live [`Channels`]. On dial failure, tears down locally and returns a
    /// truthful error without falling back to GameStream.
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

    /// Dials the validated mutual-TLS 1.3 ALPN `rubylight-work/1` endpoint and
    /// attaches the resulting [`Channels`] into this runtime.
    pub fn dial_and_attach(&mut self, identity: &ClientIdentity) -> Result<(), String> {
        let config = self.endpoint.to_tls_config(identity);
        let channels = connect_work_channels(&config, &self.controller, self.stamp)
            .map_err(|err| format!("Work TLS 1.3 connection failed: {err}"))?;
        self.attach_channels(channels);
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

    pub fn set_webauthn_backend(&mut self, backend: Arc<dyn WorkWebAuthnBackend>) {
        self.webauthn.set_backend(backend);
    }

    /// Binds an established `nightjar_core::work_connection::Channels` (opened over
    /// TLS 1.3 ALPN `rubylight-work/1`) into this session runtime.
    #[allow(dead_code)]
    pub fn attach_channels(&mut self, channels: Channels) {
        if let Some(mut old) = self.channels.replace(channels) {
            old.close(&mut self.controller);
        }
        self.routes.clear();
    }

    /// Binds a negotiated `nightjar_core::work_video::Video` receiver into this runtime.
    #[allow(dead_code)]
    pub fn attach_video(&mut self, video: Video) {
        self.video = Some(video);
    }

    /// Registers an active `nightjar_core::work_files::Transfer` by transfer id.
    #[allow(dead_code)]
    pub fn register_transfer(&mut self, transfer_id: u64, transfer: Transfer) {
        self.transfers.insert(transfer_id, transfer);
    }

    /// Reconciles a new host [`SurfaceSnapshot`] across `WindowController`,
    /// `MultiWindowManager`, and `WorkVideoAdapter`.
    pub fn reconcile_snapshot<S: WorkVideoSink>(
        &mut self,
        snapshot: SurfaceSnapshot,
        sink: &mut S,
    ) -> Result<ReconcileReport, WindowError> {
        let report = self
            .windows
            .reconcile_snapshot(&mut self.controller, snapshot)?;
        if let Some(applied) = self.controller.snapshot() {
            let live: Vec<SurfaceKey> = applied.surfaces.iter().map(|s| s.key).collect();
            self.media_video.retain_surfaces(&live, sink);
        } else {
            self.media_video.clear_all(sink);
        }
        self.sync_channels();
        Ok(report)
    }

    /// Accepts a presented frame for one surface and advances `WindowController`.
    pub fn accept_surface_frame(&mut self, frame: SurfaceFrame) -> Result<(), WindowError> {
        self.windows.accept_surface_frame(&mut self.controller, frame)?;
        self.maybe_begin_webauthn();
        Ok(())
    }

    /// Decodes and presents an authenticated `work_video::Picture` through `sink`.
    #[allow(dead_code)]
    pub fn present_video_picture<S: WorkVideoSink>(
        &mut self,
        picture: Picture,
        sink: &mut S,
    ) -> Result<(), VideoError> {
        let Some(video) = self.video.as_mut() else {
            return Err(VideoError::Unavailable);
        };
        let surface = picture.surface();
        let revision = picture.revision();
        self.media_video
            .present_picture(video, &mut self.controller, picture, sink)?;
        if let Some(managed_rev) = self
            .windows
            .descriptor(surface)
            .map(|d| d.presented_revision)
            && managed_rev != Some(revision)
        {
            let snapshot_revision = self
                .controller
                .snapshot()
                .map_or(1, |s| s.revision);
            let _ = self.windows.accept_surface_frame(
                &mut self.controller,
                SurfaceFrame {
                    stamp: self.stamp,
                    snapshot_revision,
                    surface,
                    revision,
                },
            );
        }
        Ok(())
    }

    /// Switches presentation mode seamlessly (`Desktop` <-> `AppWindows` <-> `SingleMonitor`)
    /// without ending the Work session.
    pub fn switch_presentation(&mut self, mode: PresentationMode) {
        self.windows.set_presentation_mode(mode);
    }

    /// Requests audio binding (Playback or Microphone) on the live TLS `Channels`.
    #[allow(dead_code)]
    pub fn begin_audio(&mut self, direction: AudioDirection) -> Result<(), AudioError> {
        let Some(channels) = self.channels.as_mut() else {
            return Err(AudioError::Unavailable);
        };
        channels.begin_audio(&mut self.controller, direction)?;
        match direction {
            AudioDirection::Playback => self.media_audio.set_playback_enabled(true),
            AudioDirection::Microphone => self.media_audio.set_mic_enabled(true),
        }
        Ok(())
    }

    /// Requests clipboard binding on the live TLS `Channels` with host-bounded `access`.
    #[allow(dead_code)]
    pub fn begin_clipboard(
        &mut self,
        access: ClipboardAccess,
        interleaved: bool,
    ) -> Result<(), ClipboardError> {
        let Some(channels) = self.channels.as_mut() else {
            return Err(ClipboardError::Unavailable);
        };
        let baseline = self.media_clipboard.current_revision();
        if interleaved {
            channels.begin_interleaved_clipboard(&mut self.controller, access, baseline)?;
        } else {
            channels.begin_clipboard(&mut self.controller, access, baseline)?;
        }
        self.media_clipboard.set_access(access);
        Ok(())
    }

    /// Requests focused-surface input binding on the live TLS `Channels`.
    #[allow(dead_code)]
    pub fn begin_input(&mut self, surface: SurfaceKey) -> Result<(), InputError> {
        let Some(channels) = self.channels.as_mut() else {
            return Err(InputError::Unavailable);
        };
        channels.begin_input(&mut self.controller, surface)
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
        let Some(channels) = self.channels.as_mut() else {
            return Err(WebAuthnError::Unavailable);
        };
        channels.begin_webauthn(&mut self.controller)
    }

    /// Synchronizes live `security_key` grant and host capability flags.
    /// Negotiates `Service::WebAuthn` when `Role::Control` + `granted` + `capability`
    /// are all active; revoking either immediately cancels any in-flight ceremony,
    /// clears the banner, and stops `Service::WebAuthn`.
    pub fn sync_webauthn_policy(&mut self, granted: bool, capability: bool) {
        self.webauthn_granted = granted;
        self.webauthn_capability = capability;
        let allowed = self.endpoint.role == Role::Control && granted && capability;
        if !allowed {
            if let Some(cancel_out) = self.webauthn.set_grant_live(false) {
                self.send_webauthn_outbound(cancel_out);
            }
            self.controller.stop_webauthn();
            self.sync_channels();
        } else {
            let _ = self.webauthn.set_grant_live(true);
            self.maybe_begin_webauthn();
        }
    }

    fn maybe_begin_webauthn(&mut self) {
        if self.endpoint.role == Role::Control
            && self.webauthn_granted
            && self.webauthn_capability
            && self.channels.is_some()
            && self.routes.webauthn.is_none()
        {
            let _ = self.begin_webauthn();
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
                let _ = channels.send_webauthn_cancel(
                    &mut self.controller,
                    route,
                    ceremony_id,
                    reason,
                );
            }
        }
    }

    /// Validates and ingests one `RWVD` video datagram record received on the
    /// authenticated `rubylight-work/1` TLS stream (`ChannelEvent::Other`), feeding
    /// the sealed AES-GCM `RWVS` payload into `self.video` and presenting any
    /// completed [`Picture`] through `sink`.
    pub fn ingest_rwvd_record<S: WorkVideoSink>(&mut self, bytes: &[u8], sink: &mut S) -> bool {
        let Some(record) = parse_rwvd_record(bytes, self.stamp.generation) else {
            return false;
        };
        let surface = SurfaceKey::new(
            WindowId::new(record.window),
            Incarnation::new(record.incarnation),
        );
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
    /// routes clipboard pastes, audio blocks, and route lifecycle transitions.
    pub fn poll_channels(&mut self) -> Result<Option<ChannelEvent>, WireError> {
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
            |rev, item| clipboard.accept_remote_item(rev, item).map(|(next, _)| next),
            false,
        )?;
        let mut webauthn_records = Vec::new();
        let mut retry_webauthn_bind = false;
        if let Some(ev) = &event {
            match ev {
                ChannelEvent::Bound(route) => {
                    self.routes.set(route.clone());
                    match route.service() {
                        Service::Playback => self.media_audio.set_playback_enabled(true),
                        Service::Microphone => self.media_audio.set_mic_enabled(true),
                        Service::Clipboard | Service::Input | Service::WebAuthn => {}
                    }
                    if route.service() != Service::WebAuthn {
                        retry_webauthn_bind = true;
                    }
                }
                ChannelEvent::Stopped(route) => {
                    self.routes.clear_matching(route);
                    match route.service() {
                        Service::Playback => self.media_audio.set_playback_enabled(false),
                        Service::Microphone => self.media_audio.set_mic_enabled(false),
                        Service::Clipboard => self.media_clipboard.teardown(),
                        Service::Input => {
                            let _ = self.media_input.release_all_held(&mut self.controller);
                        }
                        Service::WebAuthn => self.webauthn.on_channel_stopped(),
                    }
                }
                ChannelEvent::Refused(service) => {
                    match service {
                        Service::Playback => self.media_audio.set_playback_enabled(false),
                        Service::Microphone => self.media_audio.set_mic_enabled(false),
                        Service::Clipboard => self.media_clipboard.teardown(),
                        Service::Input => {}
                        Service::WebAuthn => self.webauthn.on_channel_stopped(),
                    }
                    if *service != Service::WebAuthn {
                        retry_webauthn_bind = true;
                    }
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
        for record in webauthn_records {
            let outbound = self.webauthn.handle_incoming(record, Instant::now());
            for item in outbound {
                self.send_webauthn_outbound(item);
            }
        }
        if retry_webauthn_bind {
            self.maybe_begin_webauthn();
        }
        Ok(event)
    }

    /// Polls the live TLS `Channels` non-blockingly, routing `RWVD` video datagrams
    /// through `self.video` into `sink`, and immediately triggers
    /// [`Self::handle_connection_lost`] (clearing frames, releasing held keys,
    /// and tearing down audio/clipboard/windows) if the peer closed the socket.
    pub fn poll_channels_or_teardown<S: WorkVideoSink>(
        &mut self,
        sink: &mut S,
    ) -> Result<Option<ChannelEvent>, TeardownReport> {
        match self.poll_channels() {
            Ok(event) => {
                if let Some(ChannelEvent::Other(ref bytes)) = event
                    && bytes.starts_with(RWVD_MAGIC)
                {
                    let _ = self.ingest_rwvd_record(bytes, sink);
                }
                Ok(event)
            }
            Err(_) => Err(self.handle_connection_lost(sink)),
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

    /// Synchronizes inbound remote clipboard pastes to the local OS clipboard (`access.read`),
    /// sends local OS clipboard changes when `local_changed` and `access.write` are active
    /// (with loop suppression), and advances any in-flight interleaved clipboard send.
    pub fn sync_clipboard_with_os<C: WorkClipboardBackend + ?Sized>(
        &mut self,
        backend: &mut C,
        local_changed: bool,
    ) {
        let _ = self.media_clipboard.publish_inbound_to_os(backend);
        if local_changed
            && self.media_clipboard.access().write
            && self.routes.clipboard.is_some()
            && let Ok(Some(DesktopClipboardPayload::Text(text))) =
                self.media_clipboard.read_outbound_from_os(backend)
            && self
                .send_clipboard_copy(DesktopClipboardPayload::Text(text.clone()))
                .is_ok()
        {
            self.media_clipboard.note_outbound_synced(&text);
        }
        self.flush_interleaved_clipboard();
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
    /// immediately stops the live TLS clipboard route to match.
    pub fn sync_clipboard_grant(&mut self, access: ClipboardAccess) {
        self.media_clipboard.set_access(access);
        if !access.read && !access.write {
            self.controller.stop_clipboard();
            self.sync_channels();
        } else if self.channels.is_some() && self.routes.clipboard.is_none() {
            let _ = self.begin_clipboard(access, false);
        }
    }

    /// Sends one captured 5 ms microphone [`Block`] over the live TLS audio route.
    #[allow(dead_code)]
    pub fn send_microphone_block(&mut self, block: Block) -> Result<(), AudioError> {
        let (Some(channels), Some(route)) = (self.channels.as_mut(), self.routes.microphone.as_ref())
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
        let (Some(channels), Some(route)) = (self.channels.as_mut(), self.routes.clipboard.as_ref())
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
        let (Some(channels), Some(route)) = (self.channels.as_mut(), self.routes.clipboard.as_ref())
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

    /// Handles a mouse wheel event targeting one managed surface window, dropping
    /// black-bar hits and forwarding bounded HID scroll taps while never leaving keys held.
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
        let Ok(move_id) =
            self.windows
                .queue_pointer(&mut self.controller, surface, mouse_x, mouse_y, PointerAction::Move)
        else {
            return 0;
        };
        let _ = self.dispatch_input(move_id);

        let keys = self.media_input.translate_wheel(dx, dy, flipped);
        let mut dispatched = 0;
        for code in keys {
            if let Ok(down_id) = self.controller.queue_key(u32::from(code), true) {
                let _ = self.dispatch_input(down_id);
                if let Ok(up_id) = self.controller.queue_key(u32::from(code), false) {
                    let _ = self.dispatch_input(up_id);
                }
                dispatched += 1;
            }
        }
        dispatched
    }

    /// Forwards a local native window resize through `MultiWindowManager` and `WindowController`.
    pub fn handle_window_resize(&mut self, surface: SurfaceKey, width: u32, height: u32) {
        if let Ok(id) = self
            .windows
            .handle_resize(&mut self.controller, surface, width, height)
        {
            let _ = self.dispatch_input(id);
        }
    }

    /// Forwards a local native window minimize through `MultiWindowManager` and `WindowController`.
    pub fn handle_window_minimize(&mut self, surface: SurfaceKey) {
        if let Ok(id) = self.windows.handle_minimize(&mut self.controller, surface) {
            let _ = self.dispatch_input(id);
        }
    }

    /// Forwards a local native window close request through `MultiWindowManager` and `WindowController`.
    pub fn handle_window_close(&mut self, surface: SurfaceKey) {
        if let Ok(id) = self.windows.handle_close(&mut self.controller, surface) {
            let _ = self.dispatch_input(id);
        }
    }

    /// Routes native window focus through `MultiWindowManager`, re-engages local input,
    /// and binds live TLS input for the focused surface when channels are active.
    pub fn handle_window_focus(&mut self, surface: SurfaceKey) {
        self.media_input.engage();
        let _ = self.webauthn.set_focused(true);
        let _ = self.windows.focus_surface(&mut self.controller, surface);
        self.sync_channels();
        if self.channels.is_some() && self.routes.input.is_none() {
            let _ = self.begin_input(surface);
        }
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
        self.abort_webauthn_before_teardown(WebAuthnCancelReason::Disconnected);
        let release = self.media_input.release_all_held(&mut self.controller);
        let _ = self.controller.disconnect();
        self.hard_teardown(TeardownReason::Disconnect, release, sink)
    }

    /// Handoff teardown (releases control so another granted device can take it):
    /// tears down frames, held inputs, audio, clipboard, TLS channels, and windows.
    pub fn handle_handoff<S: WorkVideoSink>(&mut self, sink: &mut S) -> TeardownReport {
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
        self.abort_webauthn_before_teardown(WebAuthnCancelReason::Disconnected);
        let release = self.media_input.release_all_held(&mut self.controller);
        let _ = self.controller.connection_lost();
        self.hard_teardown(TeardownReason::ConnectionLost, release, sink)
    }

    /// Immediate teardown when the host reports the workstation ended/signed out.
    pub fn handle_host_ended<S: WorkVideoSink>(&mut self, sink: &mut S) -> TeardownReport {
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
        let release = self.media_input.release_all_held(&mut self.controller);
        self.media_video.clear_all(sink);
        self.windows.clear_all_frames();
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
        self.active = false;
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
        self.controller.stop_files();
        self.controller.stop_webauthn();
        self.transfers.clear();
        self.video = None;
        if let Some(mut channels) = self.channels.take() {
            channels.close(&mut self.controller);
        }
        self.routes.clear();
        self.windows.destroy_all();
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
            channels.close(&mut self.controller);
            self.channels = None;
            self.routes.clear();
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
        assert_eq!(rev_report.reason, TeardownReason::Revoked(LossReason::Revoked));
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
                payload: vec![0xCC; 32],
            },
        );

        // Negotiate live input route over TLS 1.3 and hold a key.
        runtime.begin_input(app.key).unwrap();
        let mut bound = false;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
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
        assert_eq!(steps, 2);
        assert!(
            runtime.controller().held_inputs().is_empty(),
            "wheel taps must never leave keys held"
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

            // 1. Accept Service::WebAuthn bind (RWBN kind 10).
            let bind_bytes = transport.receive().expect("webauthn bind");
            assert!(bind_bytes.starts_with(b"RWBN") && bind_bytes.get(5) == Some(&10));
            let mut wa_channel = None;
            transport
                .respond(|srv, raw, send| -> Result<(), WireError> {
                    let verified = srv.receive(&token, generation, raw)?;
                    let (ch, reply) = verified.webauthn([0x55; 16])?;
                    wa_channel = Some(ch);
                    if !send(&reply) {
                        return Err(WireError::Unavailable);
                    }
                    Ok(())
                })
                .expect("respond webauthn");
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

        // Present first frame so owner consent is live.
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
        while Instant::now() < deadline && !matches!(runtime.webauthn_state(), CeremonyState::AwaitingApproval(_)) {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(
            runtime.webauthn_state(),
            CeremonyState::AwaitingApproval(p) if p.ceremony_id == cid1 && p.rp_id == "github.com"
        ));
        assert_eq!(invocations.load(Ordering::SeqCst), 0, "no silent background signing");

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
        while Instant::now() < deadline && !matches!(runtime.webauthn_state(), CeremonyState::AwaitingApproval(_)) {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runtime.handle_webauthn_cancel(cid2));
        assert_eq!(runtime.webauthn_state(), &CeremonyState::Idle);
        assert_eq!(invocations.load(Ordering::SeqCst), 1);

        // Request 3 -> approve -> revoke grant mid-ceremony -> immediate abort + late response dropped.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !matches!(runtime.webauthn_state(), CeremonyState::AwaitingApproval(_)) {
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
                (CborValue::Unsigned(1), CborValue::Text("sso.corp.test".into())),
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
            let _ = transport.receive().expect("webauthn bind");
            let mut ch = None;
            transport
                .respond(|srv, raw, send| -> Result<(), WireError> {
                    let verified = srv.receive(&token, generation, raw)?;
                    let (wa, reply) = verified.webauthn([0x66; 16])?;
                    ch = Some(wa);
                    if !send(&reply) {
                        return Err(WireError::Unavailable);
                    }
                    Ok(())
                })
                .unwrap();
            let mut ch = ch.unwrap();

            // Request 1 aborted by focus loss -> expects UserCancelled.
            let wire1 = ch
                .seal(&Record::request(cid1, "sso.corp.test", 30_000, &req_bytes).unwrap())
                .unwrap();
            transport.send(&wire1).unwrap();
            let cancel1_bytes = transport.receive().expect("focus-loss cancel");
            assert!(cancel1_bytes.starts_with(b"RWWA"));
            assert_eq!(
                ch.open(&cancel1_bytes).unwrap(),
                Record::cancel(cid1, CancelReason::UserCancelled).unwrap()
            );

            // Request 2 aborted by handoff -> expects Disconnected (skip any RWBN input bind from refocus).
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
        runtime.sync_webauthn_policy(true, true);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !runtime.has_webauthn_route() {
            let _ = runtime.poll_channels();
            std::thread::sleep(Duration::from_millis(5));
        }

        // Wait for Request 1, approve, then trigger focus loss.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !matches!(runtime.webauthn_state(), CeremonyState::AwaitingApproval(_)) {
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
        while Instant::now() < deadline && !matches!(runtime.webauthn_state(), CeremonyState::AwaitingApproval(_)) {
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
}
