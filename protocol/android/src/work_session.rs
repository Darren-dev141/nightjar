//! Android Work session bridge over a live mutual-TLS 1.3 ALPN
//! `rubylight-work/1` connection (`nightjar_core::work_connection::connect`),
//! `WindowController`, `work_video`, `work_audio`, `work_input`,
//! `work_clipboard`, and `work_files`.
//!
//! Mirrors the handle-slab pattern in [`crate::workspaces`]: every session is
//! referenced from Java by an opaque monotonically assigned `i64` handle, never
//! a raw pointer or attachment token. Attaching as controller automatically
//! registers a live [`crate::workspaces::WorkspaceRegistration`] so
//! `WorkspacePanel` works without separate plumbing, and tearing down,
//! detaching, revoking, or closing immediately drops that registration along
//! with all held inputs, frames, audio, clipboard, and file transfers.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use jni::JNIEnv;
use jni::objects::{JByteArray, JClass, JShortArray, JString};
use jni::sys::{JNI_FALSE, jboolean, jfloat, jint, jlong, jstring};
use nightjar_core::http::native_api::workstation::WorkstationCapabilities;
use nightjar_core::http::{
    ClientIdentity, Evidence, HostCapabilities, HostClient, pem_decode_certificate,
};
use nightjar_core::video::{BufferType, Frame as EncodedFrame, FrameType};
use nightjar_core::work_audio::{Block as AudioBlock, Direction as AudioDirection};
use nightjar_core::work_clipboard::{
    Access as ClipboardAccess, Error as ClipboardError, FileEntry as ClipboardFileEntry,
    Format as ClipboardFormat, Item as ClipboardItem, Revision as ClipboardRevision,
};
use nightjar_core::work_connection::{
    Channels, Event as ChannelEvent, PendingDirectFile, Route, Service, WorkTlsConfig,
    connect as connect_work_channels,
};
use nightjar_core::work_files::{
    Direction as FileDirection, Error as FileError, File as WorkFile,
    Negotiation as FileNegotiation, Pending as FilePending, Transfer as FileTransfer,
    VerifiedUpload,
};
use nightjar_core::work_input::{
    PEN_BUTTON_MASK, PEN_FLAG_MASK, PEN_MAX_PRESSURE, PEN_MAX_TILT, PenSample,
};
use nightjar_core::work_video::{
    Negotiation as VideoNegotiation, Pending as VideoPending, Video as WorkVideo,
};
use nightjar_core::work_webauthn::{
    CancelReason as WebAuthnCancelReason, MAX_WEBAUTHN_PAYLOAD, Record as WebAuthnRecord,
};
use nightjar_core::workspaces::WorkspaceConnection;
use nightjar_policy::workstation::{
    AttachmentResponse, AttachmentResult, AudioDirection as PolicyAudioDirection, FrameStamp,
    InputId, LossReason, Phase, PresentationId, Role, Scope, WorkOffer,
    windows::{
        Incarnation, PointerAction, Rect, Surface, SurfaceFrame, SurfaceKey, SurfaceKind,
        SurfaceSnapshot, ViewSize, WindowAction, WindowController, WindowId,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::hosts::base64_encode;
use crate::native_api;
use crate::slab::{MutexSlab, lock};
use crate::workspaces::WorkspaceRegistration;

static SESSIONS: MutexSlab<WorkSessionState> = MutexSlab::new();

/// Bounded media drain caps so Java can only ever observe fresh workstation
/// media and the native slab never grows without limit.
const MAX_VIDEO_QUEUE_FRAMES: usize = 6;
const MAX_VIDEO_QUEUE_BYTES: usize = 24 * 1024 * 1024;
const MAX_SINGLE_VIDEO_FRAME_BYTES: usize = 8 * 1024 * 1024;
const MAX_AUDIO_QUEUE_BLOCKS: usize = 8;
const MAX_CLIPBOARD_IMAGE_SIDE: u32 = 16_384;
const MAX_CLIPBOARD_IMAGE_RGBA_BYTES: usize = 32 * 1024 * 1024;
const MAX_CLIPBOARD_FILE_OFFERS: usize = 16;
const CLIPBOARD_UPLOAD_DESTINATION_ID: u64 = 1;
const MAX_WEBAUTHN_RECORDS_PER_POLL: usize = 8;
const WEBAUTHN_VERSION_V1: u32 = 1;

fn wipe_bytes(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // Volatile so the compiler never elides clearing private media bytes.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
}

fn wipe_audio(samples: &mut [i16]) {
    for sample in samples.iter_mut() {
        unsafe { std::ptr::write_volatile(sample, 0) };
    }
}

/// One encoded video access unit queued for Android's `MediaCodec` drain.
struct QueuedVideoFrame {
    surface: SurfaceKeyDto,
    codec: u8,
    width: u32,
    height: u32,
    timestamp_us: u64,
    idr: bool,
    revision: u64,
    frame_number: u32,
    bytes: Vec<u8>,
}

impl Drop for QueuedVideoFrame {
    fn drop(&mut self) {
        wipe_bytes(&mut self.bytes);
    }
}

/// One 5 ms stereo playback block queued for Android's `AudioTrack` drain.
struct QueuedAudioBlock(Vec<i16>);

impl Drop for QueuedAudioBlock {
    fn drop(&mut self) {
        wipe_audio(&mut self.0);
    }
}

/// One incoming authenticated RGBA clipboard image queued for Java's clipboard bridge.
struct QueuedClipboardImage {
    revision: u64,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Drop for QueuedClipboardImage {
    fn drop(&mut self) {
        wipe_bytes(&mut self.rgba);
    }
}

/// Non-secret echo fingerprint of an image this device copied to the host.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ClipboardImageEcho {
    width: u32,
    height: u32,
    hash: u64,
}

fn image_echo_hash(width: u32, height: u32, rgba: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in width
        .to_le_bytes()
        .into_iter()
        .chain(height.to_le_bytes())
        .chain(rgba.iter().copied())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Metadata for one queued incoming clipboard image; bytes are drained separately.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardImageMetaDto {
    pub revision: u64,
    pub width: u32,
    pub height: u32,
    pub length: usize,
}

/// One display-only clipboard file entry offered over `RWCB` for explicit `RWBN` kind `7` consent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardFileEntryDto {
    pub share: u64,
    pub source: u64,
    pub version: u64,
    pub size: u64,
    pub sha256: String,
    pub name: String,
}

/// One incoming clipboard file offer queued until Android explicitly accepts or ignores it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardFileOfferDto {
    pub revision: u64,
    pub entries: Vec<ClipboardFileEntryDto>,
}

/// One file-transfer progress or state event sent to Java. Contents paths never travel to
/// Java through this queue except the staging path Java supplied itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEventDto {
    pub id: u64,
    pub name: String,
    pub direction: String,
    pub state: String,
    pub bytes_done: u64,
    pub total_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// What a transfer is waiting for on the live Work connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ManagedFilePhase {
    Negotiating,
    Downloading,
    Uploading,
    AwaitingAck,
    Finishing,
    AwaitingCommit,
    Resumable,
    Done,
    Failed,
    Cancelled,
}

impl ManagedFilePhase {
    fn is_active(self) -> bool {
        matches!(
            self,
            Self::Negotiating
                | Self::Downloading
                | Self::Uploading
                | Self::AwaitingAck
                | Self::Finishing
                | Self::AwaitingCommit
        )
    }
}

struct ManagedFile {
    id: u64,
    name: String,
    direction: FileDirection,
    file: WorkFile,
    transfer: Option<FileTransfer>,
    committed_file: Option<std::fs::File>,
    phase: ManagedFilePhase,
    bytes_done: u64,
}

impl ManagedFile {
    fn direction_str(&self) -> &'static str {
        match self.direction {
            FileDirection::Download => "download",
            FileDirection::Upload => "upload",
        }
    }

    fn event(&self, state: &str, message: Option<String>) -> FileEventDto {
        FileEventDto {
            id: self.id,
            name: self.name.clone(),
            direction: self.direction_str().to_owned(),
            state: state.to_owned(),
            bytes_done: self.bytes_done,
            total_bytes: self.file.size,
            message,
        }
    }
}

enum PendingFileKind {
    Direct(PendingDirectFile),
    Resume(PendingDirectFile),
    Clipboard(FileNegotiation),
}

struct PendingFileReply {
    id: u64,
    kind: PendingFileKind,
}

struct PendingVideoReply {
    negotiation: VideoNegotiation,
    workspace: bool,
    expected_kind: u8,
    fallback_to_standard: bool,
}

/// Connection parameters retained in memory only to reconnect the same Work session after a
/// transient network loss without dropping paused resumable file bindings.
#[derive(Clone)]
struct ReconnectBase {
    address: String,
    http_port: u16,
    https_port: u16,
    pinned_host_cert_der: Vec<u8>,
    identity: ClientIdentity,
    workspaces_offered: bool,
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

/// One pending host WebAuthn ceremony (sanitized CTAP2 bytes only).
/// CBOR bytes are wiped on drop and never appear in Debug/error output.
struct PendingWebAuthn {
    ceremony_id: [u8; 16],
    rp_id: String,
    timeout_ms: u32,
    cbor: Vec<u8>,
}

impl Drop for PendingWebAuthn {
    fn drop(&mut self) {
        wipe_bytes(&mut self.cbor);
    }
}

impl std::fmt::Debug for PendingWebAuthn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingWebAuthn")
            .field("ceremony_id", &self.ceremony_id)
            .field("rp_id", &self.rp_id)
            .field("timeout_ms", &self.timeout_ms)
            .field("cbor_len", &self.cbor.len())
            .finish()
    }
}

#[derive(Clone, Copy)]
struct WebAuthnCancelNotice {
    ceremony_id: [u8; 16],
    reason: WebAuthnCancelReason,
}

fn webauthn_cancel_reason_str(reason: WebAuthnCancelReason) -> &'static str {
    match reason {
        WebAuthnCancelReason::UserCancelled => "user_cancelled",
        WebAuthnCancelReason::GrantRevoked => "grant_revoked",
        WebAuthnCancelReason::Disconnected => "disconnected",
        WebAuthnCancelReason::Timeout => "timeout",
        WebAuthnCancelReason::Busy => "busy",
        WebAuthnCancelReason::IsolationLost => "isolation_lost",
    }
}

fn webauthn_close_reason(reason: CloseReason) -> WebAuthnCancelReason {
    match reason {
        CloseReason::Revoked => WebAuthnCancelReason::GrantRevoked,
        CloseReason::IsolationLost => WebAuthnCancelReason::IsolationLost,
        CloseReason::Disconnect
        | CloseReason::Handoff
        | CloseReason::HostEnded
        | CloseReason::ConnectionLost => WebAuthnCancelReason::Disconnected,
    }
}

/// JSON projection for one pending WebAuthn request or host cancellation.
/// CBOR and ceremony IDs are base64; payload bytes are never logged.
#[derive(Clone, Serialize)]
pub struct WebAuthnPollDto {
    pub event: String,
    pub ceremony_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rp_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cbor_b64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl std::fmt::Debug for WebAuthnPollDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebAuthnPollDto")
            .field("event", &self.event)
            .field("ceremony_id", &self.ceremony_id)
            .field("rp_id", &self.rp_id)
            .field("timeout_ms", &self.timeout_ms)
            .finish_non_exhaustive()
    }
}

fn parse_web_authn_ceremony_id(bytes: &[u8]) -> Result<[u8; 16], String> {
    let id: [u8; 16] = bytes
        .try_into()
        .map_err(|_| "invalid WebAuthn ceremony id".to_owned())?;
    if id == [0; 16] {
        return Err("invalid WebAuthn ceremony id".to_owned());
    }
    Ok(id)
}

struct WorkSessionState {
    controller: Arc<Mutex<WindowController>>,
    stamp: FrameStamp,
    role: Role,
    clock_origin: std::time::Instant,
    channels: Option<Channels>,
    routes: ActiveRoutes,
    video: Option<WorkVideo>,
    video_revision: u64,
    video_workspace: bool,
    pending_video_reply: Option<PendingVideoReply>,
    last_decoded_revision: BTreeMap<SurfaceKey, u64>,
    presented_surfaces: BTreeMap<SurfaceKey, u64>,
    audio_playback_enabled: bool,
    audio_mic_enabled: bool,
    clipboard_access: ClipboardAccess,
    clipboard_revision: u64,
    clipboard_copy_pending: bool,
    last_clipboard_text: Option<String>,
    last_clipboard_image: Option<ClipboardImageEcho>,
    incoming_clipboard: Option<ClipboardTextDto>,
    incoming_clipboard_image: Option<QueuedClipboardImage>,
    incoming_clipboard_files: VecDeque<ClipboardFileOfferDto>,
    video_frames: VecDeque<QueuedVideoFrame>,
    video_bytes: usize,
    audio_blocks: VecDeque<QueuedAudioBlock>,
    keyframe_requested: bool,
    file_transfers: BTreeMap<u64, ManagedFile>,
    file_events: VecDeque<FileEventDto>,
    pending_file_reply: Option<PendingFileReply>,
    capabilities: WorkstationCapabilities,
    tablet_granted: bool,
    reconnect_base: Option<ReconnectBase>,
    workspace_registration: Option<WorkspaceRegistration>,
    web_authn_pending: Option<PendingWebAuthn>,
    web_authn_cancel: Option<WebAuthnCancelNotice>,
}

impl WorkSessionState {
    fn workspace_handle(&self) -> i64 {
        self.workspace_registration
            .as_ref()
            .map_or(0, WorkspaceRegistration::handle)
    }

    fn clear_media_queues(&mut self) {
        self.video_frames.clear();
        self.video_bytes = 0;
        self.audio_blocks.clear();
        self.incoming_clipboard = None;
        self.incoming_clipboard_image = None;
        self.incoming_clipboard_files.clear();
        self.clipboard_copy_pending = false;
        self.keyframe_requested = false;
    }

    fn clear_video_queue(&mut self) {
        self.video_frames.clear();
        self.video_bytes = 0;
    }

    fn clear_video_presentation(&mut self) {
        self.last_decoded_revision.clear();
        self.presented_surfaces.clear();
    }

    fn clear_audio_queue(&mut self) {
        self.audio_blocks.clear();
    }

    fn enqueue_audio_block(&mut self, samples: Vec<i16>) {
        if samples.is_empty() {
            return;
        }
        while self.audio_blocks.len() >= MAX_AUDIO_QUEUE_BLOCKS {
            if self.audio_blocks.pop_front().is_none() {
                break;
            }
        }
        self.audio_blocks.push_back(QueuedAudioBlock(samples));
    }

    fn clear_media_and_workspace(&mut self) {
        self.workspace_registration = None;
        self.audio_playback_enabled = false;
        self.audio_mic_enabled = false;
        self.clipboard_access = ClipboardAccess::default();
        self.last_clipboard_text = None;
        self.last_clipboard_image = None;
        self.clear_media_queues();
        self.clear_video_presentation();
        self.file_transfers.clear();
        self.file_events.clear();
        self.pending_file_reply = None;
        self.pending_video_reply = None;
        self.web_authn_pending = None;
        self.web_authn_cancel = None;
        self.video = None;
        self.routes.clear();
    }

    /// Drops the pending WebAuthn ceremony locally and stages a cancel notice
    /// for Java so any visible RP ID banner is dismissed immediately.
    fn abort_web_authn_local(&mut self, reason: WebAuthnCancelReason) {
        if let Some(pending) = self.web_authn_pending.take() {
            self.web_authn_cancel = Some(WebAuthnCancelNotice {
                ceremony_id: pending.ceremony_id,
                reason,
            });
        }
    }

    /// Best-effort `RWWA::Cancel` for the pending ceremony plus immediate local clear.
    fn cancel_web_authn(&mut self, reason: WebAuthnCancelReason, notify_java: bool) {
        let Some(pending) = self.web_authn_pending.take() else {
            return;
        };
        let route = self.routes.webauthn.clone();
        if let (Some(channels), Some(route)) = (self.channels.as_mut(), route) {
            let mut controller = lock(&self.controller);
            let _ =
                channels.send_webauthn_cancel(&mut controller, &route, pending.ceremony_id, reason);
        }
        if notify_java {
            self.web_authn_cancel = Some(WebAuthnCancelNotice {
                ceremony_id: pending.ceremony_id,
                reason,
            });
        }
    }

    fn teardown(&mut self, reason: CloseReason) -> CloseReport {
        // Drop the workspace registration BEFORE locking controller so `PANELS`
        // immediately stops serving Java callbacks.
        self.workspace_registration = None;
        let web_authn_cancel_reason = webauthn_close_reason(reason);
        let pending_web_authn = self.web_authn_pending.take();
        self.web_authn_cancel = None;
        let (released_count, phase) = {
            let mut controller = lock(&self.controller);
            let release = controller.emergency_release();
            controller.stop_audio(PolicyAudioDirection::Playback);
            controller.stop_audio(PolicyAudioDirection::Microphone);
            controller.stop_clipboard();
            controller.stop_files();
            self.video = None;
            if let Some(mut channels) = self.channels.take() {
                if let (Some(pending), Some(route)) =
                    (pending_web_authn.as_ref(), self.routes.webauthn.as_ref())
                {
                    let _ = channels.send_webauthn_cancel(
                        &mut controller,
                        route,
                        pending.ceremony_id,
                        web_authn_cancel_reason,
                    );
                }
                channels.close(&mut controller);
            }
            controller.stop_webauthn();
            match reason {
                CloseReason::Disconnect => {
                    let _ = controller.disconnect();
                }
                CloseReason::Handoff => {
                    let _ =
                        controller.handoff(self.stamp.generation, self.stamp.selection_revision);
                }
                CloseReason::HostEnded => {
                    let _ = controller.host_ended();
                }
                CloseReason::ConnectionLost => {
                    let _ = controller.connection_lost();
                }
                CloseReason::Revoked => {
                    let _ = controller.lose(LossReason::Revoked);
                }
                CloseReason::IsolationLost => {
                    let _ = controller.lose(LossReason::IsolationLost);
                }
            }
            (
                release.released.len(),
                phase_str(controller.session().phase()).to_owned(),
            )
        };
        self.audio_playback_enabled = false;
        self.audio_mic_enabled = false;
        self.clipboard_access = ClipboardAccess::default();
        self.last_clipboard_text = None;
        self.last_clipboard_image = None;
        self.clear_media_queues();
        self.clear_video_presentation();
        self.file_transfers.clear();
        self.file_events.clear();
        self.pending_file_reply = None;
        self.pending_video_reply = None;
        self.web_authn_cancel = None;
        self.routes.clear();
        CloseReport {
            closed: true,
            released_count,
            phase,
        }
    }

    fn monotonic_us(&self) -> u64 {
        self.clock_origin
            .elapsed()
            .as_micros()
            .min(u128::from(u64::MAX)) as u64
    }

    /// Feeds one authenticated Work video payload into the attached receiver
    /// and queues any completed picture into the bounded Java drain queue.
    fn feed_video(
        &mut self,
        key: SurfaceKey,
        packet: &[u8],
        now_us: u64,
    ) -> Result<VideoFeedProjection, String> {
        let Some(video) = self.video.as_mut() else {
            return Err("Work video is not attached".to_owned());
        };
        let received = {
            let controller = lock(&self.controller);
            video
                .receive(&controller, key, packet, now_us)
                .map_err(|err| format!("work video receive failed: {err:?}"))?
        };
        let mut request_keyframe = received.request_keyframe;
        let mut queued = false;
        if let Some(picture) = received.picture {
            let revision = picture.revision();
            let surface_key = picture.surface();
            let surface = SurfaceKeyDto::from(surface_key);
            let present = {
                let mut controller = lock(&self.controller);
                let frames = &mut self.video_frames;
                let total_bytes = &mut self.video_bytes;
                video.present(&mut controller, picture, |track, frame| {
                    let Some(codec) = codec_id(track.format) else {
                        return false;
                    };
                    let bytes = encode_access_unit(track.format, frame);
                    if bytes.is_empty() || bytes.len() > MAX_SINGLE_VIDEO_FRAME_BYTES {
                        return false;
                    }
                    let queued_frame = QueuedVideoFrame {
                        surface,
                        codec,
                        width: track.video_width,
                        height: track.video_height,
                        timestamp_us: frame.presentation_time_us,
                        idr: frame.frame_type == FrameType::Idr,
                        revision,
                        frame_number: frame.number,
                        bytes,
                    };
                    push_video_frame(frames, total_bytes, queued_frame);
                    true
                })
            };
            match present {
                Ok(()) => {
                    queued = true;
                    self.last_decoded_revision.insert(surface_key, revision);
                }
                Err(_) => {
                    request_keyframe = true;
                    queued = false;
                }
            }
        }
        if request_keyframe {
            self.clear_video_queue();
            self.keyframe_requested = true;
        }
        Ok(VideoFeedProjection {
            queued,
            request_keyframe,
        })
    }

    fn dispatch_input_id(&mut self, id: InputId) -> Result<(), String> {
        let mut controller = lock(&self.controller);
        if let (Some(channels), Some(route)) = (self.channels.as_mut(), self.routes.input.as_ref())
        {
            channels
                .dispatch(&mut controller, route, id)
                .map_err(|err| format!("input dispatch failed: {err:?}"))
        } else {
            controller
                .dispatch(id)
                .map(|_| ())
                .map_err(|err| format!("local input dispatch failed: {err:?}"))
        }
    }

    fn project_snapshot(&self) -> SessionSnapshotDto {
        let controller = lock(&self.controller);
        let focused = controller.focused().map(SurfaceKeyDto::from);
        let (revision, surfaces) = match controller.snapshot() {
            Some(snap) => (
                snap.revision,
                snap.surfaces
                    .iter()
                    .map(|s| SurfaceDto {
                        window: s.key.window.raw(),
                        incarnation: s.key.incarnation.raw(),
                        kind: surface_kind_str(s.kind).to_owned(),
                        parent: s.parent.map(SurfaceKeyDto::from),
                        modal: s.modal,
                        x: s.bounds.x,
                        y: s.bounds.y,
                        width: s.bounds.width,
                        height: s.bounds.height,
                        scale_pct: s.scale_pct,
                        focused: Some(s.key) == controller.focused(),
                        presented: self.presented_surfaces.contains_key(&s.key),
                    })
                    .collect(),
            ),
            None => (0, Vec::new()),
        };
        SessionSnapshotDto {
            phase: phase_str(controller.session().phase()).to_owned(),
            role: role_str(self.role).to_owned(),
            generation: self.stamp.generation,
            revision,
            workspace_handle: self.workspace_handle(),
            focused,
            held_input_count: controller.held_inputs().len(),
            channels_live: self.channels.is_some(),
            video_live: self.video.is_some(),
            video_workspace: self.video.is_some() && self.video_workspace,
            input_live: self.routes.input.is_some(),
            clipboard_live: self.routes.clipboard.is_some(),
            clipboard_files_read: self.routes.clipboard.is_some()
                && self.clipboard_access.files_read,
            clipboard_files_write: self.routes.clipboard.is_some()
                && self.clipboard_access.files_write,
            pending_video: self.pending_video_reply.is_some(),
            pending_file: self.pending_file_reply.is_some(),
            active_transfers: self.file_transfers.len(),
            surfaces,
        }
    }
}

impl Drop for WorkSessionState {
    fn drop(&mut self) {
        self.clear_media_and_workspace();
        if let Some(mut channels) = self.channels.take() {
            let mut controller = lock(&self.controller);
            channels.close(&mut controller);
        }
    }
}

/// Parameters required to open a live Android Work session handle.
pub struct OpenParams {
    pub address: String,
    pub http_port: u16,
    pub https_port: u16,
    pub work_port: u16,
    pub server_certificate_pem: String,
    pub unique_id: String,
    pub client_certificate_der: Vec<u8>,
    pub client_private_key_pkcs8: Vec<u8>,
    pub attachment_token: String,
    pub generation: u64,
    pub role: Role,
    pub scope: String,
    pub workspaces_offered: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenReply {
    pub handle: i64,
    pub workspace_handle: i64,
    pub generation: u64,
    pub role: String,
    pub phase: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    Disconnect,
    Handoff,
    HostEnded,
    ConnectionLost,
    Revoked,
    IsolationLost,
}

impl CloseReason {
    pub fn parse(raw: &str) -> Self {
        match raw.trim() {
            "handoff" => Self::Handoff,
            "host_ended" => Self::HostEnded,
            "connection_lost" => Self::ConnectionLost,
            "revoked" => Self::Revoked,
            "isolation_lost" => Self::IsolationLost,
            _ => Self::Disconnect,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseReport {
    pub closed: bool,
    pub released_count: usize,
    pub phase: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceKeyDto {
    pub window: u64,
    pub incarnation: u64,
}

impl From<SurfaceKey> for SurfaceKeyDto {
    fn from(key: SurfaceKey) -> Self {
        Self {
            window: key.window.raw(),
            incarnation: key.incarnation.raw(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceDto {
    pub window: u64,
    pub incarnation: u64,
    pub kind: String,
    pub parent: Option<SurfaceKeyDto>,
    pub modal: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_pct: u16,
    pub focused: bool,
    #[serde(default)]
    pub presented: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSnapshotDto {
    pub phase: String,
    pub role: String,
    pub generation: u64,
    pub revision: u64,
    pub workspace_handle: i64,
    pub focused: Option<SurfaceKeyDto>,
    pub held_input_count: usize,
    pub channels_live: bool,
    #[serde(default)]
    pub video_live: bool,
    #[serde(default)]
    pub video_workspace: bool,
    #[serde(default)]
    pub input_live: bool,
    #[serde(default)]
    pub clipboard_live: bool,
    #[serde(default)]
    pub clipboard_files_read: bool,
    #[serde(default)]
    pub clipboard_files_write: bool,
    #[serde(default)]
    pub pending_video: bool,
    #[serde(default)]
    pub pending_file: bool,
    pub active_transfers: usize,
    pub surfaces: Vec<SurfaceDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseProjection {
    pub released_count: usize,
    pub held_input_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollProjection {
    pub event: String,
    pub service: Option<String>,
    pub phase: String,
    pub workspace_handle: i64,
    #[serde(default)]
    pub request_keyframe: bool,
    #[serde(default)]
    pub video_workspace: bool,
    #[serde(default)]
    pub negotiation_pending: bool,
}

/// Metadata for one encoded access unit drained into an Android decoder buffer.
/// Bytes are copied into the caller's array and never serialized into JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoFrameMetaDto {
    pub window: u64,
    pub incarnation: u64,
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub timestamp_us: u64,
    pub idr: bool,
    pub revision: u64,
    pub frame_number: u32,
    pub length: usize,
}

/// One incoming clipboard text item granted by the host; never logged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardTextDto {
    pub revision: u64,
    pub text: String,
}

/// Result of feeding one authenticated Work video packet into the receiver.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoFeedProjection {
    pub queued: bool,
    pub request_keyframe: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct PointerInput {
    pub window_id: u64,
    pub incarnation: u64,
    pub view_width: u32,
    pub view_height: u32,
    pub x: f32,
    pub y: f32,
    pub action: PointerAction,
}

#[derive(Deserialize)]
struct SnapshotInput {
    revision: u64,
    #[serde(default)]
    focused: Option<SurfaceKeyDto>,
    #[serde(default)]
    present_frame_revision: Option<u64>,
    surfaces: Vec<SurfaceInput>,
}

#[derive(Deserialize)]
struct SurfaceInput {
    window: u64,
    incarnation: u64,
    kind: String,
    #[serde(default)]
    parent: Option<SurfaceKeyDto>,
    #[serde(default)]
    modal: bool,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    #[serde(default = "default_scale_pct")]
    scale_pct: u16,
}

fn default_scale_pct() -> u16 {
    100
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum ChannelOp {
    BeginAudio {
        direction: String,
    },
    StopAudio {
        direction: String,
    },
    BeginClipboard {
        read: bool,
        write: bool,
        #[serde(default)]
        files_read: bool,
        #[serde(default)]
        files_write: bool,
        #[serde(default)]
        interleaved: bool,
    },
    StopClipboard,
    CopyText {
        text: String,
    },
    BeginInput {
        window: u64,
        incarnation: u64,
    },
    WindowAction {
        window: u64,
        incarnation: u64,
        action: String,
        #[serde(default)]
        width: u32,
        #[serde(default)]
        height: u32,
    },
    CancelTransfer {
        transfer_id: u64,
    },
    BeginVideo {
        #[serde(default)]
        workspace: bool,
    },
    ConfirmVideoPresented {
        window: u64,
        incarnation: u64,
        revision: u64,
    },
    VideoSurfaceBlanked {
        #[serde(default)]
        window: u64,
        #[serde(default)]
        incarnation: u64,
    },
    StopVideo,
    RequestKeyframe,
    #[serde(rename = "begin_webauthn")]
    BeginWebAuthn,
    #[serde(rename = "stop_webauthn")]
    StopWebAuthn,
}

fn phase_str(phase: Phase) -> &'static str {
    match phase {
        Phase::Dormant => "dormant",
        Phase::Negotiated => "negotiated",
        Phase::Attaching => "attaching",
        Phase::Attached => "attached",
        Phase::Detached => "detached",
        Phase::Blocked => "blocked",
        Phase::Ended => "ended",
    }
}

fn role_str(role: Role) -> &'static str {
    match role {
        Role::Control => "control",
        Role::Viewer => "viewer",
    }
}

fn parse_role(raw: &str) -> Result<Role, String> {
    match raw.trim() {
        "control" => Ok(Role::Control),
        "viewer" => Ok(Role::Viewer),
        _ => Err("unsupported Work role".to_owned()),
    }
}

fn surface_kind_str(kind: SurfaceKind) -> &'static str {
    match kind {
        SurfaceKind::Monitor => "monitor",
        SurfaceKind::Application => "application",
        SurfaceKind::Dialog => "dialog",
    }
}

fn parse_surface_kind(raw: &str) -> Result<SurfaceKind, String> {
    match raw.trim() {
        "monitor" => Ok(SurfaceKind::Monitor),
        "application" => Ok(SurfaceKind::Application),
        "dialog" => Ok(SurfaceKind::Dialog),
        _ => Err("unsupported surface kind".to_owned()),
    }
}

fn service_str(service: Service) -> &'static str {
    match service {
        Service::Playback => "playback",
        Service::Microphone => "microphone",
        Service::Clipboard => "clipboard",
        Service::Input => "input",
        Service::WebAuthn => "webauthn",
    }
}

fn parse_presentation_id(scope: &str) -> u64 {
    if let Ok(parsed) = scope.trim().parse::<u64>()
        && parsed != 0
    {
        return parsed;
    }
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in scope.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash.max(1)
}

fn build_workspace_capabilities(workspaces_offered: bool) -> HostCapabilities {
    let evidence = Evidence {
        paired: true,
        native_api_version: 1,
        native_capabilities: true,
        view_permission: true,
        workstation_control_offered: true,
        workstation_workspaces_offered: workspaces_offered,
        ..Evidence::default()
    };
    HostCapabilities::from_evidence(evidence)
}

fn try_register_workspace(
    controller: &Arc<Mutex<WindowController>>,
    stamp: FrameStamp,
    params: &OpenParams,
    identity: Arc<ClientIdentity>,
    pinned_host_cert_der: &[u8],
) -> Option<WorkspaceRegistration> {
    if params.role != Role::Control || !params.workspaces_offered {
        return None;
    }
    let client = HostClient::new(&params.address, params.http_port.max(1), identity)
        .ok()?
        .with_https_port(params.https_port);
    client.pin_server_certificate_der(Some(pinned_host_cert_der.to_vec()));
    let caps = build_workspace_capabilities(true);
    let connection = WorkspaceConnection::bind(
        controller,
        stamp,
        &caps,
        &params.attachment_token,
        client,
        || {},
    )
    .ok()?;
    Some(WorkspaceRegistration::new(Arc::new(connection)))
}

/// Opens a live Android Work session backed by mutual-TLS 1.3 ALPN
/// `rubylight-work/1`, pins it into [`SESSIONS`], and automatically registers
/// a [`WorkspaceRegistration`] when attached as controller with workspace support.
pub fn open_session(params: OpenParams) -> Result<OpenReply, String> {
    if params.work_port == 0 {
        return Err("Work TLS port must be nonzero".to_owned());
    }
    if params.generation == 0 {
        return Err("Work generation must be nonzero".to_owned());
    }
    let pinned_host_cert_der = pem_decode_certificate(&params.server_certificate_pem)
        .map_err(|err| format!("invalid pinned host certificate: {err}"))?;
    if pinned_host_cert_der.is_empty() {
        return Err("pinned host certificate is empty".to_owned());
    }
    let identity = ClientIdentity::from_der(
        params.unique_id.clone(),
        params.client_certificate_der.clone(),
        params.client_private_key_pkcs8.clone(),
    )
    .map_err(|err| format!("invalid client identity: {err}"))?;

    let scope = Scope {
        presentation: PresentationId::new(parse_presentation_id(&params.scope)),
        role: params.role,
    };
    let mut controller = WindowController::new();
    controller.negotiate(WorkOffer::Compatible);
    let begin = controller
        .begin_attach(scope)
        .map_err(|err| format!("work attach refused locally: {err:?}"))?;
    let accepted = controller
        .receive_attachment(AttachmentResponse {
            request: begin.request.request,
            selection_revision: begin.request.selection_revision,
            result: AttachmentResult::Affirmative {
                generation: params.generation,
                isolation_verified: true,
                scope,
            },
        })
        .map_err(|err| format!("work attachment rejected locally: {err:?}"))?;
    let stamp = FrameStamp {
        generation: accepted.generation,
        selection_revision: accepted.selection_revision,
        presentation: accepted.scope.presentation,
    };

    let tls_config = WorkTlsConfig::new(
        params.address.clone(),
        params.work_port,
        pinned_host_cert_der.clone(),
        identity.clone(),
        params.attachment_token.clone(),
        params.generation,
        params.role,
    );
    let channels = connect_work_channels(&tls_config, &controller, stamp)
        .map_err(|err| format!("Work TLS 1.3 connection failed: {err}"))?;

    let controller = Arc::new(Mutex::new(controller));
    let workspace_registration = try_register_workspace(
        &controller,
        stamp,
        &params,
        Arc::new(identity),
        &pinned_host_cert_der,
    );
    let workspace_handle = workspace_registration
        .as_ref()
        .map_or(0, WorkspaceRegistration::handle);
    let phase = phase_str(lock(&controller).session().phase()).to_owned();

    let state = WorkSessionState {
        controller,
        stamp,
        role: params.role,
        clock_origin: std::time::Instant::now(),
        channels: Some(channels),
        routes: ActiveRoutes::default(),
        video: None,
        video_revision: 0,
        video_workspace: false,
        pending_video_reply: None,
        last_decoded_revision: BTreeMap::new(),
        presented_surfaces: BTreeMap::new(),
        audio_playback_enabled: false,
        audio_mic_enabled: false,
        clipboard_access: ClipboardAccess::default(),
        clipboard_revision: 1,
        clipboard_copy_pending: false,
        last_clipboard_text: None,
        last_clipboard_image: None,
        incoming_clipboard: None,
        incoming_clipboard_image: None,
        incoming_clipboard_files: VecDeque::new(),
        video_frames: VecDeque::new(),
        video_bytes: 0,
        audio_blocks: VecDeque::new(),
        keyframe_requested: false,
        file_transfers: BTreeMap::new(),
        file_events: VecDeque::new(),
        pending_file_reply: None,
        capabilities: WorkstationCapabilities::default(),
        tablet_granted: false,
        reconnect_base: Some(ReconnectBase {
            address: params.address.clone(),
            http_port: params.http_port,
            https_port: params.https_port,
            pinned_host_cert_der,
            identity: ClientIdentity::from_der(
                params.unique_id.clone(),
                params.client_certificate_der.clone(),
                params.client_private_key_pkcs8.clone(),
            )
            .map_err(|err| format!("invalid client identity: {err}"))?,
            workspaces_offered: params.workspaces_offered,
        }),
        workspace_registration,
        web_authn_pending: None,
        web_authn_cancel: None,
    };
    let handle = SESSIONS.insert(state);

    Ok(OpenReply {
        handle,
        workspace_handle,
        generation: stamp.generation,
        role: role_str(params.role).to_owned(),
        phase,
    })
}

/// Closes and removes a session handle from [`SESSIONS`], immediately releasing
/// all held inputs, clearing video/audio/clipboard/files, closing the TLS
/// transport, and dropping its [`WorkspaceRegistration`].
pub fn close_session(handle: i64, reason: CloseReason) -> Result<CloseReport, String> {
    let report = SESSIONS
        .with(handle, |state| state.teardown(reason))
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?;
    SESSIONS.remove(handle);
    Ok(report)
}

/// Projects the session's live [`SurfaceSnapshot`] for Android's
/// `WorkWindowSwitcher`, freeform activities, and external display `Presentation`.
pub fn surface_snapshot(handle: i64) -> Result<SessionSnapshotDto, String> {
    SESSIONS
        .with(handle, |state| state.project_snapshot())
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())
}

/// Applies a host [`SurfaceSnapshot`] JSON update (and optional presented frame
/// revision) to `WindowController` and returns the updated projection.
pub fn apply_snapshot_json(handle: i64, snapshot_json: &str) -> Result<SessionSnapshotDto, String> {
    if snapshot_json.len() > 64 * 1024 {
        return Err("surface snapshot exceeds size limit".to_owned());
    }
    let parsed: SnapshotInput = serde_json::from_str(snapshot_json)
        .map_err(|_| "invalid surface snapshot JSON".to_owned())?;
    let mut surfaces = Vec::with_capacity(parsed.surfaces.len());
    for item in parsed.surfaces {
        let kind = parse_surface_kind(&item.kind)?;
        surfaces.push(Surface {
            key: SurfaceKey::new(
                WindowId::new(item.window),
                Incarnation::new(item.incarnation),
            ),
            kind,
            parent: item
                .parent
                .map(|p| SurfaceKey::new(WindowId::new(p.window), Incarnation::new(p.incarnation))),
            modal: item.modal,
            bounds: Rect {
                x: item.x,
                y: item.y,
                width: item.width,
                height: item.height,
            },
            scale_pct: item.scale_pct.clamp(50, 500),
        });
    }
    let focused = parsed
        .focused
        .map(|f| SurfaceKey::new(WindowId::new(f.window), Incarnation::new(f.incarnation)));

    SESSIONS
        .with(handle, |state| {
            let mut controller = lock(&state.controller);
            let snapshot = SurfaceSnapshot {
                stamp: state.stamp,
                revision: parsed.revision,
                surfaces: surfaces.clone(),
                focused,
            };
            controller
                .apply_snapshot(snapshot)
                .map_err(|err| format!("surface snapshot rejected: {err:?}"))?;
            if let Some(frame_rev) = parsed.present_frame_revision {
                let target = focused.or_else(|| surfaces.first().map(|s| s.key));
                if let Some(surface) = target {
                    controller
                        .accept_surface_frame(SurfaceFrame {
                            stamp: state.stamp,
                            snapshot_revision: parsed.revision,
                            surface,
                            revision: frame_rev,
                        })
                        .map_err(|err| format!("surface frame rejected: {err:?}"))?;
                }
            }
            drop(controller);
            state
                .presented_surfaces
                .retain(|key, _| surfaces.iter().any(|s| s.key == *key));
            let sync_failed = if let Some(channels) = state.channels.as_mut() {
                let mut controller = lock(&state.controller);
                if channels.sync(&mut controller).is_err() {
                    channels.close(&mut controller);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if sync_failed {
                state.channels = None;
                state.abort_web_authn_local(WebAuthnCancelReason::Disconnected);
                state.routes.clear();
                state.workspace_registration = None;
            }
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Routes surface focus through `WindowController::focus_surface`.
pub fn focus_surface(
    handle: i64,
    window_id: u64,
    incarnation: u64,
) -> Result<SessionSnapshotDto, String> {
    let key = SurfaceKey::new(WindowId::new(window_id), Incarnation::new(incarnation));
    SESSIONS
        .with(handle, |state| {
            {
                let mut controller = lock(&state.controller);
                controller
                    .focus_surface(key)
                    .map_err(|err| format!("focus surface refused: {err:?}"))?;
            }
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Queues and dispatches a HID keyboard event through `WindowController` and
/// the live `work_input` TLS route when bound.
pub fn send_key(handle: i64, code: u32, down: bool) -> Result<bool, String> {
    SESSIONS
        .with(handle, |state| {
            let id = {
                let mut controller = lock(&state.controller);
                if state.video.is_some()
                    && !controller
                        .focused()
                        .is_some_and(|key| state.presented_surfaces.contains_key(&key))
                {
                    return Err("focused surface has not confirmed a rendered frame".to_owned());
                }
                controller
                    .queue_key(code, down)
                    .map_err(|err| format!("key input refused: {err:?}"))?
            };
            state.dispatch_input_id(id)?;
            Ok(true)
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Queues and dispatches a pointer, touch, or stylus event targeting a surface
/// through `WindowController` and the live `work_input` TLS route when bound.
pub fn send_pointer(handle: i64, input: PointerInput) -> Result<bool, String> {
    let surface = SurfaceKey::new(
        WindowId::new(input.window_id),
        Incarnation::new(input.incarnation),
    );
    let view = ViewSize {
        width: input.view_width,
        height: input.view_height,
    };
    SESSIONS
        .with(handle, |state| {
            if state.video.is_some() && !state.presented_surfaces.contains_key(&surface) {
                return Err("target surface has not confirmed a rendered frame".to_owned());
            }
            let id = {
                let mut controller = lock(&state.controller);
                controller
                    .queue_pointer(surface, view, input.x, input.y, input.action)
                    .map_err(|err| format!("pointer input refused: {err:?}"))?
            };
            state.dispatch_input_id(id)?;
            Ok(true)
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Triggers local `ReleaseInput` immediately: releases all held keys and
/// pointer buttons through `WindowController::emergency_release()`, stops
/// active audio and clipboard consents, and syncs live TLS routes while keeping
/// the Work session attached.
pub fn release_input(handle: i64) -> Result<ReleaseProjection, String> {
    SESSIONS
        .with(handle, |state| {
            let (released_count, held_input_count) = {
                let mut controller = lock(&state.controller);
                let release = controller.emergency_release();
                controller.stop_audio(PolicyAudioDirection::Playback);
                controller.stop_audio(PolicyAudioDirection::Microphone);
                controller.stop_clipboard();
                (release.released.len(), controller.held_inputs().len())
            };
            state.audio_playback_enabled = false;
            state.audio_mic_enabled = false;
            state.clipboard_access = ClipboardAccess::default();
            state.last_clipboard_text = None;
            state.last_clipboard_image = None;
            state.clear_audio_queue();
            state.clear_video_queue();
            state.presented_surfaces.clear();
            state.incoming_clipboard = None;
            state.incoming_clipboard_image = None;
            state.incoming_clipboard_files.clear();
            state.clipboard_copy_pending = false;
            state.cancel_web_authn(WebAuthnCancelReason::UserCancelled, true);
            if let Some(input_route) = state.routes.input.take()
                && let Some(channels) = state.channels.as_mut()
            {
                let mut controller = lock(&state.controller);
                let _ = channels.stop(&mut controller, &input_route);
            }
            let sync_failed = if let Some(channels) = state.channels.as_mut() {
                let mut controller = lock(&state.controller);
                if channels.sync(&mut controller).is_err() {
                    channels.close(&mut controller);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if sync_failed {
                state.channels = None;
                state.abort_web_authn_local(WebAuthnCancelReason::Disconnected);
                state.routes.clear();
                state.workspace_registration = None;
            }
            ReleaseProjection {
                released_count,
                held_input_count,
            }
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())
}

/// Drains up to [`MAX_WEBAUTHN_RECORDS_PER_POLL`] authenticated host `RWWA`
/// records for the active WebAuthn route into the single bounded pending slot.
fn drain_web_authn_records(state: &mut WorkSessionState, route: &Route) {
    let mut accepted: Option<PendingWebAuthn> = None;
    let mut rejected_busy: Vec<[u8; 16]> = Vec::new();
    let mut host_cancel: Option<WebAuthnCancelNotice> = None;
    {
        let Some(channels) = state.channels.as_mut() else {
            return;
        };
        let mut controller = lock(&state.controller);
        for _ in 0..MAX_WEBAUTHN_RECORDS_PER_POLL {
            let record = match channels.take_webauthn(&controller, route) {
                Ok(Some(record)) => record,
                Ok(None) | Err(_) => break,
            };
            match record {
                WebAuthnRecord::Request {
                    ceremony_id,
                    rp_id,
                    timeout_ms,
                    cbor,
                } => {
                    if state.web_authn_pending.is_some() || accepted.is_some() {
                        rejected_busy.push(ceremony_id);
                    } else {
                        accepted = Some(PendingWebAuthn {
                            ceremony_id,
                            rp_id,
                            timeout_ms,
                            cbor: cbor.to_vec(),
                        });
                    }
                }
                WebAuthnRecord::Cancel {
                    ceremony_id,
                    reason,
                } => {
                    if state
                        .web_authn_pending
                        .as_ref()
                        .is_some_and(|pending| pending.ceremony_id == ceremony_id)
                    {
                        if let Some(pending) = state.web_authn_pending.take() {
                            host_cancel = Some(WebAuthnCancelNotice {
                                ceremony_id: pending.ceremony_id,
                                reason,
                            });
                        }
                    } else if accepted
                        .as_ref()
                        .is_some_and(|pending| pending.ceremony_id == ceremony_id)
                    {
                        accepted = None;
                        host_cancel = Some(WebAuthnCancelNotice {
                            ceremony_id,
                            reason,
                        });
                    }
                }
                WebAuthnRecord::Response { .. } | WebAuthnRecord::Version { .. } => {}
            }
        }
        for ceremony_id in rejected_busy {
            let _ = channels.send_webauthn_cancel(
                &mut controller,
                route,
                ceremony_id,
                WebAuthnCancelReason::Busy,
            );
        }
    }
    if let Some(cancel) = host_cancel {
        if accepted
            .as_ref()
            .is_some_and(|pending| pending.ceremony_id == cancel.ceremony_id)
        {
            accepted = None;
        }
        state.web_authn_cancel = Some(cancel);
    }
    if let Some(pending) = accepted {
        state.web_authn_pending = Some(pending);
    }
}

/// Polls the single pending WebAuthn ceremony (or a host cancellation notice)
/// without blocking. Returns `None` when idle. CBOR is base64 and never logged.
pub fn poll_web_authn(handle: i64) -> Result<Option<WebAuthnPollDto>, String> {
    SESSIONS
        .with(handle, |state| {
            if let Some(cancel) = state.web_authn_cancel.take() {
                return Ok(Some(WebAuthnPollDto {
                    event: "cancel".to_owned(),
                    ceremony_id: base64_encode(&cancel.ceremony_id),
                    rp_id: None,
                    timeout_ms: None,
                    cbor_b64: None,
                    reason: Some(webauthn_cancel_reason_str(cancel.reason).to_owned()),
                }));
            }
            let Some(pending) = state.web_authn_pending.as_ref() else {
                return Ok(None);
            };
            Ok(Some(WebAuthnPollDto {
                event: "request".to_owned(),
                ceremony_id: base64_encode(&pending.ceremony_id),
                rp_id: Some(pending.rp_id.clone()),
                timeout_ms: Some(pending.timeout_ms),
                cbor_b64: Some(base64_encode(&pending.cbor)),
                reason: None,
            }))
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Sends the signed sanitized CTAP2 response for the single pending WebAuthn
/// ceremony, immediately consuming the slot even when sending fails.
pub fn respond_web_authn(
    handle: i64,
    ceremony_id: &[u8],
    cbor_response: &[u8],
) -> Result<bool, String> {
    let ceremony_id = parse_web_authn_ceremony_id(ceremony_id)?;
    if cbor_response.is_empty() || cbor_response.len() > MAX_WEBAUTHN_PAYLOAD {
        return Err("invalid WebAuthn response payload".to_owned());
    }
    SESSIONS
        .with(handle, |state| {
            let Some(pending) = state.web_authn_pending.as_ref() else {
                return Err("no WebAuthn ceremony is pending".to_owned());
            };
            if pending.ceremony_id != ceremony_id {
                return Err("WebAuthn ceremony id mismatch".to_owned());
            }
            let route = state.routes.webauthn.clone();
            state.web_authn_pending = None;
            if state
                .web_authn_cancel
                .is_some_and(|cancel| cancel.ceremony_id == ceremony_id)
            {
                state.web_authn_cancel = None;
            }
            let Some(route) = route else {
                return Err("Work WebAuthn route is not active".to_owned());
            };
            let result = {
                let Some(channels) = state.channels.as_mut() else {
                    return Err("Work TLS channels are not connected".to_owned());
                };
                let mut controller = lock(&state.controller);
                channels.send_webauthn_response(
                    &mut controller,
                    &route,
                    ceremony_id,
                    0,
                    cbor_response,
                )
            };
            result
                .map(|()| true)
                .map_err(|err| format!("WebAuthn response failed: {err:?}"))
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Sends an explicit `RWWA::Cancel` for the single pending WebAuthn ceremony
/// and immediately clears the slot.
pub fn cancel_web_authn(handle: i64, ceremony_id: &[u8]) -> Result<bool, String> {
    let ceremony_id = parse_web_authn_ceremony_id(ceremony_id)?;
    SESSIONS
        .with(handle, |state| {
            let Some(pending) = state.web_authn_pending.as_ref() else {
                return Ok(false);
            };
            if pending.ceremony_id != ceremony_id {
                return Err("WebAuthn ceremony id mismatch".to_owned());
            }
            let route = state.routes.webauthn.clone();
            state.web_authn_pending = None;
            if state
                .web_authn_cancel
                .is_some_and(|cancel| cancel.ceremony_id == ceremony_id)
            {
                state.web_authn_cancel = None;
            }
            if let (Some(channels), Some(route)) = (state.channels.as_mut(), route) {
                let mut controller = lock(&state.controller);
                let _ = channels.send_webauthn_cancel(
                    &mut controller,
                    &route,
                    ceremony_id,
                    WebAuthnCancelReason::UserCancelled,
                );
            }
            Ok(true)
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Emits one bounded file-transfer event for Java's Files view.
fn emit_file_event(state: &mut WorkSessionState, event: FileEventDto) {
    const MAX_FILE_EVENTS: usize = 512;
    while state.file_events.len() >= MAX_FILE_EVENTS {
        state.file_events.pop_front();
    }
    state.file_events.push_back(event);
}

fn file_error_message(error: FileError) -> String {
    match error {
        FileError::Invalid => "file transfer request is invalid".to_owned(),
        FileError::Denied => "file transfer was denied".to_owned(),
        FileError::Stale => "file transfer is stale".to_owned(),
        FileError::Unavailable => "file transfer storage is unavailable".to_owned(),
        FileError::Conflict => "file transfer is already in progress".to_owned(),
        FileError::Integrity => "file transfer integrity check failed".to_owned(),
    }
}

fn parse_sha256_hex(raw: &str) -> Result<[u8; 32], String> {
    let text = raw.trim();
    if text.len() != 64 {
        return Err("file sha256 must be 64 hexadecimal characters".to_owned());
    }
    let mut out = [0u8; 32];
    let bytes = text.as_bytes();
    for i in 0..32 {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err("file sha256 must be hexadecimal".to_owned()),
    }
}

fn format_sha256_hex(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn negotiation_busy(state: &mut WorkSessionState) -> bool {
    if state.pending_video_reply.is_some() || state.pending_file_reply.is_some() {
        return true;
    }
    let Some(channels) = state.channels.as_mut() else {
        return false;
    };
    let transport = channels.transport();
    transport.awaiting_reply() || transport.clipboard_write_pending()
}

fn channel_negotiation_pending(state: &mut WorkSessionState) -> bool {
    if state.pending_video_reply.is_some() {
        return true;
    }
    state
        .channels
        .as_mut()
        .is_some_and(|channels| channels.transport().awaiting_reply())
}

fn begin_video_locked(state: &mut WorkSessionState, workspace: bool) -> Result<(), String> {
    if state.channels.is_none() {
        return Err("Work TLS channels are not connected".to_owned());
    }
    if negotiation_busy(state) {
        return Err("Work channel negotiation is already in progress".to_owned());
    }
    // Host listener refuses RWBN kind 5/6 while Service::Input is bound.
    if let Some(input_route) = state.routes.input.take()
        && let Some(channels) = state.channels.as_mut()
    {
        let mut controller = lock(&state.controller);
        let _ = controller.emergency_release();
        let _ = channels.stop(&mut controller, &input_route);
    }
    state.video_revision = state.video_revision.saturating_add(1).max(1);
    let revision = state.video_revision;
    let try_workspace =
        workspace && state.role == Role::Control && state.workspace_registration.is_some();

    let channels = state
        .channels
        .as_mut()
        .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
    let mut controller = lock(&state.controller);
    let (negotiation, bytes, used_workspace) = if try_workspace {
        let pending = VideoPending::new(&mut controller, state.stamp, revision)
            .map_err(|err| format!("work video reservation failed: {err:?}"))?;
        let tls = channels
            .transport()
            .binding()
            .map_err(|err| format!("Work TLS binding unavailable: {err:?}"))?;
        match pending.negotiate(&controller, tls, true) {
            Ok((neg, bytes)) => (neg, bytes, true),
            Err(_) => {
                let fallback = VideoPending::new(&mut controller, state.stamp, revision)
                    .map_err(|err| format!("work video reservation failed: {err:?}"))?;
                let tls = channels
                    .transport()
                    .binding()
                    .map_err(|err| format!("Work TLS binding unavailable: {err:?}"))?;
                let (neg, bytes) = fallback
                    .negotiate(&controller, tls, false)
                    .map_err(|err| format!("work video negotiation failed: {err:?}"))?;
                (neg, bytes, false)
            }
        }
    } else {
        let pending = VideoPending::new(&mut controller, state.stamp, revision)
            .map_err(|err| format!("work video reservation failed: {err:?}"))?;
        let tls = channels
            .transport()
            .binding()
            .map_err(|err| format!("Work TLS binding unavailable: {err:?}"))?;
        let (neg, bytes) = pending
            .negotiate(&controller, tls, false)
            .map_err(|err| format!("work video negotiation failed: {err:?}"))?;
        (neg, bytes, false)
    };
    channels
        .transport()
        .send(&bytes)
        .map_err(|err| format!("work video send failed: {err:?}"))?;
    drop(controller);
    state.keyframe_requested = false;
    if !used_workspace {
        state.video_workspace = false;
    }
    state.pending_video_reply = Some(PendingVideoReply {
        negotiation,
        workspace: used_workspace,
        expected_kind: if used_workspace { 6 } else { 5 },
        fallback_to_standard: used_workspace,
    });
    Ok(())
}

fn sync_local_routes_with_channels(state: &mut WorkSessionState) {
    let Some(channels) = state.channels.as_mut() else {
        state.routes.clear();
        return;
    };
    let transport = channels.transport();
    if transport.route(Service::Playback).is_none() {
        state.routes.playback = None;
        state.audio_playback_enabled = false;
    }
    if transport.route(Service::Microphone).is_none() {
        state.routes.microphone = None;
        state.audio_mic_enabled = false;
    }
    if transport.route(Service::Clipboard).is_none() {
        state.routes.clipboard = None;
        state.clipboard_access = ClipboardAccess::default();
        state.clipboard_copy_pending = false;
        state.incoming_clipboard = None;
        state.incoming_clipboard_image = None;
        state.incoming_clipboard_files.clear();
    }
    if transport.route(Service::Input).is_none() {
        state.routes.input = None;
    }
    if transport.route(Service::WebAuthn).is_none() {
        state.routes.webauthn = None;
    }
}

fn finish_pending_video_reply(
    state: &mut WorkSessionState,
    reply: &[u8],
) -> (&'static str, Option<String>) {
    let Some(expected_kind) = state
        .pending_video_reply
        .as_ref()
        .map(|pending| pending.expected_kind)
    else {
        return ("other", None);
    };
    if reply.get(5) != Some(&expected_kind) {
        return ("other", None);
    }
    let Some(pending) = state.pending_video_reply.take() else {
        return ("other", None);
    };
    let accepted = {
        let Some(channels) = state.channels.as_mut() else {
            return ("refused", Some("video".to_owned()));
        };
        let mut controller = lock(&state.controller);
        let Ok(tls) = channels.transport().binding() else {
            return ("refused", Some("video".to_owned()));
        };
        pending.negotiation.accept(&mut controller, tls, reply)
    };
    match accepted {
        Ok((video, _release)) => {
            state.video = Some(video);
            // Only a verified workspace video reply (RWBN kind 6) may set `video_workspace`;
            // a standard video bind or fallback (RWBN kind 5) never reports workspace/desktop.
            state.video_workspace = pending.workspace;
            state.clear_video_queue();
            state.clear_video_presentation();
            if let Some(channels) = state.channels.as_mut() {
                let mut controller = lock(&state.controller);
                let _ = channels.sync(&mut controller);
            }
            sync_local_routes_with_channels(state);
            ("video_bound", Some("video".to_owned()))
        }
        Err(_) => {
            state.video_workspace = false;
            if pending.fallback_to_standard && begin_video_locked(state, false).is_ok() {
                return ("video_retrying", Some("video".to_owned()));
            }
            ("refused", Some("video".to_owned()))
        }
    }
}

fn maybe_send_keyframe_request(state: &mut WorkSessionState) -> bool {
    if !state.keyframe_requested || state.channels.is_none() || state.video.is_none() {
        return false;
    }
    if negotiation_busy(state) {
        return false;
    }
    begin_video_locked(state, state.video_workspace).is_ok()
}

fn fail_file(state: &mut WorkSessionState, id: u64, message: String) {
    if let Some(entry) = state.file_transfers.get_mut(&id) {
        entry.transfer = None;
        entry.committed_file = None;
        entry.phase = ManagedFilePhase::Failed;
        let event = entry.event("failed", Some(message));
        emit_file_event(state, event);
    }
}

/// Result of advancing an active file transfer inside poll_session.
enum FileStep {
    Event(FileEventDto),
    Done(FileEventDto),
}

fn pump_upload_next(state: &mut WorkSessionState, id: u64) -> Result<(), String> {
    {
        let channels = state
            .channels
            .as_mut()
            .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
        let controller = lock(&state.controller);
        let session = controller.session();
        let entry = state
            .file_transfers
            .get_mut(&id)
            .ok_or_else(|| "unknown file transfer".to_owned())?;
        if entry.direction != FileDirection::Upload {
            return Err("file transfer is not an upload".to_owned());
        }
        let transfer = entry
            .transfer
            .as_mut()
            .ok_or_else(|| "file transfer is not negotiated".to_owned())?;
        let finishing = entry.bytes_done >= entry.file.size;
        let record = if finishing {
            entry.phase = ManagedFilePhase::Finishing;
            transfer.finish(session).map_err(file_error_message)?
        } else {
            entry.phase = ManagedFilePhase::AwaitingAck;
            transfer.upload(session).map_err(file_error_message)?
        };
        channels
            .transport()
            .send(&record)
            .map_err(|error| format!("file send failed: {error:?}"))?;
        if finishing {
            entry.phase = ManagedFilePhase::AwaitingCommit;
        }
    }
    Ok(())
}

fn finish_pending_file_reply(state: &mut WorkSessionState, reply: &[u8]) -> bool {
    let Some(pending) = state.pending_file_reply.as_ref() else {
        return false;
    };
    let expected_kind = match pending.kind {
        PendingFileKind::Clipboard(_) => 7,
        PendingFileKind::Resume(_) => 8,
        PendingFileKind::Direct(_) => 11,
    };
    if reply.get(5) != Some(&expected_kind) {
        return false;
    }
    let Some(pending) = state.pending_file_reply.take() else {
        return false;
    };
    let id = pending.id;
    let accepted = {
        let Some(channels) = state.channels.as_mut() else {
            fail_file(state, id, "Work TLS channels are not connected".to_owned());
            return true;
        };
        let mut controller = lock(&state.controller);
        match pending.kind {
            PendingFileKind::Direct(direct) => {
                channels.finish_direct_file(&mut controller, direct, reply)
            }
            PendingFileKind::Resume(resumed) => {
                channels.finish_resume_file(&mut controller, resumed, reply)
            }
            PendingFileKind::Clipboard(negotiation) => channels
                .transport()
                .binding()
                .map_err(|_| FileError::Unavailable)
                .and_then(|tls| negotiation.accept(controller.session(), tls, reply)),
        }
    };
    match accepted {
        Ok(transfer) => {
            let offset = transfer.offset();
            let (is_upload, already_at_eof) = state
                .file_transfers
                .get(&id)
                .map(|entry| {
                    (
                        entry.direction == FileDirection::Upload,
                        offset >= entry.file.size,
                    )
                })
                .unwrap_or((false, false));
            if let Some(entry) = state.file_transfers.get_mut(&id) {
                entry.transfer = Some(transfer);
                entry.bytes_done = offset;
                entry.phase = match entry.direction {
                    FileDirection::Download => ManagedFilePhase::Downloading,
                    FileDirection::Upload => ManagedFilePhase::Uploading,
                };
                let event = entry.event("active", None);
                emit_file_event(state, event);
            }
            if is_upload {
                if let Err(message) = pump_upload_next(state, id) {
                    fail_file(state, id, message);
                }
            } else if already_at_eof {
                // Empty downloads and resumed downloads already at EOF must immediately send
                // Finish because the host awaits the client's Finish rather than sending chunks.
                let finish_res: Result<(), String> = (|| {
                    let channels = state
                        .channels
                        .as_mut()
                        .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
                    let controller = lock(&state.controller);
                    let entry = state
                        .file_transfers
                        .get_mut(&id)
                        .ok_or_else(|| "unknown file transfer".to_owned())?;
                    let transfer = entry
                        .transfer
                        .as_mut()
                        .ok_or_else(|| "file transfer is not negotiated".to_owned())?;
                    let finish = transfer
                        .finish(controller.session())
                        .map_err(file_error_message)?;
                    channels
                        .transport()
                        .send(&finish)
                        .map_err(|error| format!("file finish send failed: {error:?}"))?;
                    entry.phase = ManagedFilePhase::AwaitingCommit;
                    Ok(())
                })();
                if let Err(message) = finish_res {
                    fail_file(state, id, message);
                }
            }
        }
        Err(error) => fail_file(state, id, file_error_message(error)),
    }
    true
}

fn step_active_file(
    state: &mut WorkSessionState,
    id: u64,
    bytes: &[u8],
) -> Result<FileStep, String> {
    let controller = lock(&state.controller);
    let session = controller.session();
    let channels = state
        .channels
        .as_mut()
        .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
    let entry = state
        .file_transfers
        .get_mut(&id)
        .ok_or_else(|| "unknown file transfer".to_owned())?;
    let phase = entry.phase;
    match phase {
        ManagedFilePhase::Downloading => {
            let transfer = entry
                .transfer
                .as_mut()
                .ok_or_else(|| "file transfer is not negotiated".to_owned())?;
            let ack = transfer
                .download(session, bytes)
                .map_err(file_error_message)?;
            channels
                .transport()
                .send(&ack)
                .map_err(|error| format!("file ack send failed: {error:?}"))?;
            entry.bytes_done = transfer.offset();
            let done = entry.bytes_done >= entry.file.size;
            if done {
                let finish = transfer.finish(session).map_err(file_error_message)?;
                channels
                    .transport()
                    .send(&finish)
                    .map_err(|error| format!("file finish send failed: {error:?}"))?;
                entry.phase = ManagedFilePhase::AwaitingCommit;
            }
            Ok(FileStep::Event(entry.event("active", None)))
        }
        ManagedFilePhase::AwaitingAck => {
            let transfer = entry
                .transfer
                .as_mut()
                .ok_or_else(|| "file transfer is not negotiated".to_owned())?;
            transfer
                .acknowledge(session, bytes)
                .map_err(file_error_message)?;
            entry.bytes_done = transfer.offset();
            entry.phase = ManagedFilePhase::Uploading;
            Ok(FileStep::Event(entry.event("active", None)))
        }
        ManagedFilePhase::Finishing | ManagedFilePhase::AwaitingCommit => {
            let transfer = entry
                .transfer
                .take()
                .ok_or_else(|| "file transfer is not negotiated".to_owned())?;
            let saved = transfer
                .commit(session, bytes)
                .map_err(file_error_message)?;
            if entry.direction == FileDirection::Download {
                let mut handle =
                    saved.ok_or_else(|| "committed download handle was unavailable".to_owned())?;
                handle
                    .sync_all()
                    .map_err(|_| "failed to flush downloaded file".to_owned())?;
                std::io::Seek::seek(&mut handle, std::io::SeekFrom::Start(0))
                    .map_err(|_| "failed to rewind downloaded file handle".to_owned())?;
                entry.committed_file = Some(handle);
            } else {
                drop(saved);
            }
            entry.phase = ManagedFilePhase::Done;
            entry.bytes_done = entry.file.size;
            Ok(FileStep::Done(entry.event("done", None)))
        }
        _ => Err("file transfer is not awaiting data".to_owned()),
    }
}

fn handle_file_data_record(state: &mut WorkSessionState, bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"RWFT") {
        return false;
    }
    let next_id = state
        .file_transfers
        .iter()
        .find(|(_, entry)| {
            matches!(
                entry.phase,
                ManagedFilePhase::Downloading
                    | ManagedFilePhase::AwaitingAck
                    | ManagedFilePhase::Finishing
                    | ManagedFilePhase::AwaitingCommit
            )
        })
        .map(|(id, _)| *id);
    let Some(id) = next_id else {
        return false;
    };
    match step_active_file(state, id, bytes) {
        Ok(FileStep::Event(event)) => {
            let pump = state
                .file_transfers
                .get(&id)
                .is_some_and(|entry| entry.phase == ManagedFilePhase::Uploading);
            emit_file_event(state, event);
            if pump && let Err(message) = pump_upload_next(state, id) {
                fail_file(state, id, message);
            }
        }
        Ok(FileStep::Done(event)) => emit_file_event(state, event),
        Err(message) => fail_file(state, id, message),
    }
    true
}

/// Closes the live TLS channels after a transient disconnect while keeping the session handle
/// and paused file bindings available for an explicit reconnect and resume.
fn handle_connection_lost(state: &mut WorkSessionState) -> PollProjection {
    // Drop the dead transport without attempting to send a pen-lift or stop record on it.
    drop(state.channels.take());
    {
        let mut controller = lock(&state.controller);
        let _ = controller.connection_lost();
    }
    state.workspace_registration = None;
    state.video = None;
    state.video_workspace = false;
    state.pending_video_reply = None;
    state.clear_video_presentation();
    state.audio_playback_enabled = false;
    state.audio_mic_enabled = false;
    state.clipboard_access = ClipboardAccess::default();
    state.last_clipboard_text = None;
    state.last_clipboard_image = None;
    state.clear_media_queues();
    state.pending_file_reply = None;
    state.web_authn_pending = None;
    state.web_authn_cancel = None;
    state.routes.clear();
    let mut resumable = Vec::new();
    for entry in state.file_transfers.values_mut() {
        match entry.phase {
            ManagedFilePhase::Negotiating => {
                entry.transfer = None;
                entry.phase = ManagedFilePhase::Failed;
                resumable.push(entry.event(
                    "failed",
                    Some("Connection lost before the transfer started".to_owned()),
                ));
            }
            ManagedFilePhase::Resumable
            | ManagedFilePhase::Done
            | ManagedFilePhase::Failed
            | ManagedFilePhase::Cancelled => {}
            _ => {
                entry.phase = ManagedFilePhase::Resumable;
                if let Some(transfer) = entry.transfer.as_ref() {
                    entry.bytes_done = transfer.offset();
                }
                resumable.push(entry.event("resumable", None));
            }
        }
    }
    for event in resumable {
        emit_file_event(state, event);
    }
    let phase = phase_str(lock(&state.controller).session().phase()).to_owned();
    PollProjection {
        event: "connection_lost".to_owned(),
        service: None,
        phase,
        workspace_handle: 0,
        request_keyframe: false,
        video_workspace: false,
        negotiation_pending: false,
    }
}

/// Non-blockingly polls the live TLS 1.3 `Channels`. Playback blocks are
/// drained into a bounded local queue for Android's `AudioTrack`, incoming
/// clipboard text and RGBA images are staged for the granted clipboard bridge,
/// file transfer replies and chunks are pumped, and if the host closed the
/// socket the session retains paused file bindings for an explicit reconnect.
#[allow(clippy::too_many_lines)]
pub fn poll_session(handle: i64) -> Result<PollProjection, String> {
    SESSIONS
        .with(handle, |state| {
            if state.channels.is_none() {
                let phase = phase_str(lock(&state.controller).session().phase()).to_owned();
                return Ok(PollProjection {
                    event: "none".to_owned(),
                    service: None,
                    phase,
                    workspace_handle: state.workspace_handle(),
                    request_keyframe: std::mem::take(&mut state.keyframe_requested),
                    video_workspace: state.video.is_some() && state.video_workspace,
                    negotiation_pending: channel_negotiation_pending(state),
                });
            }
            if state.clipboard_copy_pending {
                let clip_route = state.routes.clipboard.clone();
                if let (Some(channels), Some(route)) =
                    (state.channels.as_mut(), clip_route.as_ref())
                {
                    let mut controller = lock(&state.controller);
                    match channels.flush_clipboard(&mut controller, route) {
                        Ok(true) => state.clipboard_copy_pending = false,
                        Ok(false) => {}
                        Err(_) => {
                            state.clipboard_copy_pending = false;
                        }
                    }
                } else {
                    state.clipboard_copy_pending = false;
                }
            }
            let _ = maybe_send_keyframe_request(state);
            let expected = (state.clipboard_access.read || state.clipboard_access.files_read)
                .then(|| ClipboardRevision::new(state.clipboard_revision))
                .flatten();
            let mut pasted: Option<ClipboardItem> = None;
            let recv_result = {
                let channels = state
                    .channels
                    .as_mut()
                    .ok_or_else(|| "unknown or closed Work session handle".to_owned())?;
                let mut controller = lock(&state.controller);
                channels.receive(
                    &mut controller,
                    expected,
                    |rev, item| {
                        pasted = Some(item);
                        ClipboardRevision::new(rev.get().saturating_add(1))
                            .ok_or(ClipboardError::Stale)
                    },
                    false,
                )
            };
            match recv_result {
                Ok(None) => {
                    let phase = phase_str(lock(&state.controller).session().phase()).to_owned();
                    Ok(PollProjection {
                        event: "none".to_owned(),
                        service: None,
                        phase,
                        workspace_handle: state.workspace_handle(),
                        request_keyframe: std::mem::take(&mut state.keyframe_requested),
                        video_workspace: state.video.is_some() && state.video_workspace,
                        negotiation_pending: channel_negotiation_pending(state),
                    })
                }
                Ok(Some(ev)) => {
                    if let Some(mut item) = pasted {
                        state.clipboard_revision = state.clipboard_revision.saturating_add(1);
                        match item {
                            ClipboardItem::Text(ref text) => {
                                let echo =
                                    state.last_clipboard_text.as_deref() == Some(text.as_str());
                                if !echo && !text.is_empty() {
                                    state.incoming_clipboard = Some(ClipboardTextDto {
                                        revision: state.clipboard_revision,
                                        text: text.clone(),
                                    });
                                }
                                state.last_clipboard_text = Some(text.clone());
                            }
                            ClipboardItem::Image {
                                width,
                                height,
                                ref mut rgba,
                            } => {
                                let mut bytes = std::mem::take(rgba);
                                if state.capabilities.clipboard_image {
                                    let hash = image_echo_hash(width, height, &bytes);
                                    let echo = state.last_clipboard_image
                                        == Some(ClipboardImageEcho {
                                            width,
                                            height,
                                            hash,
                                        });
                                    if !echo {
                                        state.incoming_clipboard_image =
                                            Some(QueuedClipboardImage {
                                                revision: state.clipboard_revision,
                                                width,
                                                height,
                                                rgba: bytes,
                                            });
                                    } else {
                                        wipe_bytes(&mut bytes);
                                    }
                                    state.last_clipboard_image = Some(ClipboardImageEcho {
                                        width,
                                        height,
                                        hash,
                                    });
                                } else {
                                    wipe_bytes(&mut bytes);
                                }
                            }
                            ClipboardItem::Files(ref entries) => {
                                if state.clipboard_access.files_read && !entries.is_empty() {
                                    let mapped: Vec<ClipboardFileEntryDto> = entries
                                        .iter()
                                        .map(|entry| ClipboardFileEntryDto {
                                            share: entry.share,
                                            source: entry.source,
                                            version: entry.version,
                                            size: entry.size,
                                            sha256: format_sha256_hex(&entry.sha256),
                                            name: entry.name.clone(),
                                        })
                                        .collect();
                                    while state.incoming_clipboard_files.len()
                                        >= MAX_CLIPBOARD_FILE_OFFERS
                                    {
                                        state.incoming_clipboard_files.pop_front();
                                    }
                                    state.incoming_clipboard_files.push_back(
                                        ClipboardFileOfferDto {
                                            revision: state.clipboard_revision,
                                            entries: mapped,
                                        },
                                    );
                                }
                            }
                        }
                    }
                    let (event, service) = match ev {
                        ChannelEvent::Bound(route) => {
                            let svc = route.service();
                            state.routes.set(route);
                            match svc {
                                Service::Playback => state.audio_playback_enabled = true,
                                Service::Microphone => state.audio_mic_enabled = true,
                                Service::Clipboard | Service::Input => {}
                                Service::WebAuthn => {
                                    let route = state.routes.webauthn.clone();
                                    if let (Some(channels), Some(route)) =
                                        (state.channels.as_mut(), route)
                                    {
                                        let mut controller = lock(&state.controller);
                                        let _ = channels.send_webauthn_version(
                                            &mut controller,
                                            &route,
                                            WEBAUTHN_VERSION_V1,
                                        );
                                    }
                                }
                            }
                            ("bound", Some(service_str(svc).to_owned()))
                        }
                        ChannelEvent::Stopped(route) => {
                            let svc = route.service();
                            state.routes.clear_matching(&route);
                            match svc {
                                Service::Playback => {
                                    state.audio_playback_enabled = false;
                                    state.clear_audio_queue();
                                }
                                Service::Microphone => state.audio_mic_enabled = false,
                                Service::Clipboard => {
                                    state.clipboard_access = ClipboardAccess::default();
                                    state.clipboard_copy_pending = false;
                                    state.last_clipboard_text = None;
                                    state.last_clipboard_image = None;
                                    state.incoming_clipboard = None;
                                    state.incoming_clipboard_image = None;
                                    state.incoming_clipboard_files.clear();
                                }
                                Service::Input => {
                                    let _ = lock(&state.controller).emergency_release();
                                }
                                Service::WebAuthn => {
                                    state.abort_web_authn_local(WebAuthnCancelReason::Disconnected);
                                }
                            }
                            ("stopped", Some(service_str(svc).to_owned()))
                        }
                        ChannelEvent::Refused(svc) => {
                            match svc {
                                Service::Playback => {
                                    state.audio_playback_enabled = false;
                                    state.clear_audio_queue();
                                }
                                Service::Microphone => state.audio_mic_enabled = false,
                                Service::Clipboard => {
                                    state.clipboard_access = ClipboardAccess::default();
                                    state.clipboard_copy_pending = false;
                                    state.last_clipboard_text = None;
                                    state.last_clipboard_image = None;
                                    state.incoming_clipboard = None;
                                    state.incoming_clipboard_image = None;
                                    state.incoming_clipboard_files.clear();
                                }
                                Service::Input => {}
                                Service::WebAuthn => {
                                    state.abort_web_authn_local(WebAuthnCancelReason::Disconnected);
                                }
                            }
                            ("refused", Some(service_str(svc).to_owned()))
                        }
                        ChannelEvent::Received(route) => {
                            let svc = route.service();
                            let mut playback: Option<Vec<i16>> = None;
                            if svc == Service::Playback
                                && state.audio_playback_enabled
                                && let Some(channels) = state.channels.as_mut()
                            {
                                let controller = lock(&state.controller);
                                let _ = channels.play(&controller, &route, |pcm| {
                                    playback = Some(pcm.to_vec());
                                    Ok(())
                                });
                            }
                            if let Some(pcm) = playback {
                                state.enqueue_audio_block(pcm);
                            }
                            if svc == Service::WebAuthn {
                                drain_web_authn_records(state, &route);
                            }
                            ("received", Some(service_str(svc).to_owned()))
                        }
                        ChannelEvent::Superseded => ("superseded", None),
                        ChannelEvent::Other(bytes) => match (bytes.get(..4), bytes.get(5)) {
                            (Some(b"RWVD"), _) => {
                                if let Some((window, incarnation, payload)) =
                                    parse_rwvd(&bytes, state.stamp.generation)
                                {
                                    let key = SurfaceKey::new(
                                        WindowId::new(window),
                                        Incarnation::new(incarnation),
                                    );
                                    let now_us = state.monotonic_us();
                                    match state.feed_video(key, payload, now_us) {
                                        Ok(proj) => {
                                            if proj.request_keyframe {
                                                let _ = maybe_send_keyframe_request(state);
                                            }
                                            ("video", None)
                                        }
                                        Err(_) => ("other", None),
                                    }
                                } else {
                                    ("other", None)
                                }
                            }
                            (Some(b"RWBN"), Some(5 | 6)) => {
                                finish_pending_video_reply(state, &bytes)
                            }
                            (Some(b"RWBN"), Some(7 | 8 | 11)) => {
                                if finish_pending_file_reply(state, &bytes) {
                                    ("file", None)
                                } else {
                                    ("other", None)
                                }
                            }
                            (Some(b"RWFT"), _) => {
                                if handle_file_data_record(state, &bytes) {
                                    ("file", None)
                                } else {
                                    ("other", None)
                                }
                            }
                            _ => ("other", None),
                        },
                    };
                    let phase = phase_str(lock(&state.controller).session().phase()).to_owned();
                    Ok(PollProjection {
                        event: event.to_owned(),
                        service,
                        phase,
                        workspace_handle: state.workspace_handle(),
                        request_keyframe: std::mem::take(&mut state.keyframe_requested),
                        video_workspace: state.video.is_some() && state.video_workspace,
                        negotiation_pending: channel_negotiation_pending(state),
                    })
                }
                Err(_) => Ok(handle_connection_lost(state)),
            }
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Dispatches a typed channel lifecycle control command (`work_audio`,
/// `work_clipboard`, `work_input`, `work_video`, `work_files`, or window action)
/// over the live Work session handle.
pub fn control_channel(handle: i64, op_json: &str) -> Result<SessionSnapshotDto, String> {
    if op_json.len() > 32 * 1024 {
        return Err("channel command exceeds size limit".to_owned());
    }
    let op: ChannelOp =
        serde_json::from_str(op_json).map_err(|_| "invalid Work channel command".to_owned())?;
    SESSIONS
        .with(handle, |state| {
            match op {
                ChannelOp::BeginAudio { direction } => {
                    let dir = parse_audio_direction(&direction)?;
                    if dir == AudioDirection::Microphone && !state.capabilities.microphone {
                        return Err(
                            "host does not advertise isolated microphone support".to_owned()
                        );
                    }
                    let channels = state
                        .channels
                        .as_mut()
                        .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
                    let mut controller = lock(&state.controller);
                    channels
                        .begin_audio(&mut controller, dir)
                        .map_err(|err| format!("begin audio failed: {err:?}"))?;
                    match dir {
                        AudioDirection::Playback => state.audio_playback_enabled = true,
                        AudioDirection::Microphone => state.audio_mic_enabled = true,
                    }
                }
                ChannelOp::StopAudio { direction } => {
                    let dir = parse_audio_direction(&direction)?;
                    {
                        let mut controller = lock(&state.controller);
                        controller.stop_audio(match dir {
                            AudioDirection::Playback => PolicyAudioDirection::Playback,
                            AudioDirection::Microphone => PolicyAudioDirection::Microphone,
                        });
                    }
                    match dir {
                        AudioDirection::Playback => {
                            state.audio_playback_enabled = false;
                            state.clear_audio_queue();
                        }
                        AudioDirection::Microphone => state.audio_mic_enabled = false,
                    }
                    if let Some(channels) = state.channels.as_mut() {
                        let mut controller = lock(&state.controller);
                        let _ = channels.sync(&mut controller);
                    }
                }
                ChannelOp::BeginClipboard {
                    read,
                    write,
                    files_read,
                    files_write,
                    interleaved,
                } => {
                    let channels = state
                        .channels
                        .as_mut()
                        .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
                    let access = ClipboardAccess {
                        read,
                        write,
                        files_read,
                        files_write,
                    };
                    let baseline = ClipboardRevision::new(state.clipboard_revision.max(1))
                        .ok_or_else(|| "invalid clipboard revision".to_owned())?;
                    let mut controller = lock(&state.controller);
                    let res = if interleaved {
                        channels.begin_interleaved_clipboard(&mut controller, access, baseline)
                    } else {
                        channels.begin_clipboard(&mut controller, access, baseline)
                    };
                    res.map_err(|err| format!("begin clipboard failed: {err:?}"))?;
                    state.clipboard_access = access;
                }
                ChannelOp::StopClipboard => {
                    let mut controller = lock(&state.controller);
                    controller.stop_clipboard();
                    state.clipboard_access = ClipboardAccess::default();
                    state.clipboard_copy_pending = false;
                    state.last_clipboard_text = None;
                    state.last_clipboard_image = None;
                    state.incoming_clipboard = None;
                    state.incoming_clipboard_image = None;
                    state.incoming_clipboard_files.clear();
                    if let Some(channels) = state.channels.as_mut() {
                        let _ = channels.sync(&mut controller);
                    }
                }
                ChannelOp::CopyText { text } => {
                    copy_clipboard_text_locked(state, text)?;
                }
                ChannelOp::BeginInput {
                    window,
                    incarnation,
                } => {
                    if negotiation_busy(state) {
                        return Err("Work channel negotiation is already in progress".to_owned());
                    }
                    let key = SurfaceKey::new(WindowId::new(window), Incarnation::new(incarnation));
                    if state.video.is_some() && !state.presented_surfaces.contains_key(&key) {
                        return Err("surface has not confirmed a rendered video frame".to_owned());
                    }
                    let channels = state
                        .channels
                        .as_mut()
                        .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
                    let mut controller = lock(&state.controller);
                    channels
                        .begin_input(&mut controller, key)
                        .map_err(|err| format!("begin input failed: {err:?}"))?;
                }
                ChannelOp::WindowAction {
                    window,
                    incarnation,
                    action,
                    width,
                    height,
                } => {
                    let key = SurfaceKey::new(WindowId::new(window), Incarnation::new(incarnation));
                    let win_action = match action.as_str() {
                        "resize" => WindowAction::Resize { width, height },
                        "minimize" => WindowAction::Minimize,
                        "close" => WindowAction::Close,
                        _ => return Err("unsupported window action".to_owned()),
                    };
                    let id = {
                        let mut controller = lock(&state.controller);
                        controller
                            .queue_action(key, win_action)
                            .map_err(|err| format!("window action refused: {err:?}"))?
                    };
                    let mut controller = lock(&state.controller);
                    controller
                        .dispatch(id)
                        .map_err(|err| format!("window action dispatch failed: {err:?}"))?;
                }
                ChannelOp::CancelTransfer { transfer_id } => {
                    cancel_file_locked(state, transfer_id);
                }
                ChannelOp::BeginVideo { workspace } => {
                    begin_video_locked(state, workspace)?;
                }
                ChannelOp::ConfirmVideoPresented {
                    window,
                    incarnation,
                    revision,
                } => {
                    if window == 0 || incarnation == 0 || revision == 0 {
                        return Err("invalid video presentation confirmation".to_owned());
                    }
                    if state.video.is_none() {
                        return Err("Work video is not attached".to_owned());
                    }
                    let key = SurfaceKey::new(WindowId::new(window), Incarnation::new(incarnation));
                    let valid_rev = state
                        .last_decoded_revision
                        .get(&key)
                        .is_some_and(|&decoded| revision <= decoded);
                    if !valid_rev {
                        return Err("video presentation revision has not been decoded".to_owned());
                    }
                    let in_snapshot = lock(&state.controller)
                        .snapshot()
                        .is_some_and(|snap| snap.surfaces.iter().any(|s| s.key == key));
                    if !in_snapshot {
                        return Err("presented surface is not in the current snapshot".to_owned());
                    }
                    state.presented_surfaces.insert(key, revision);
                }
                ChannelOp::VideoSurfaceBlanked {
                    window,
                    incarnation,
                } => {
                    if window == 0 || incarnation == 0 {
                        state.presented_surfaces.clear();
                    } else {
                        let key =
                            SurfaceKey::new(WindowId::new(window), Incarnation::new(incarnation));
                        state.presented_surfaces.remove(&key);
                    }
                    let stop_input = if window == 0 || incarnation == 0 {
                        true
                    } else {
                        let key =
                            SurfaceKey::new(WindowId::new(window), Incarnation::new(incarnation));
                        lock(&state.controller).focused() == Some(key)
                    };
                    if stop_input
                        && let Some(input_route) = state.routes.input.take()
                        && let Some(channels) = state.channels.as_mut()
                    {
                        let mut controller = lock(&state.controller);
                        let _ = controller.emergency_release();
                        let _ = channels.stop(&mut controller, &input_route);
                    }
                }
                ChannelOp::StopVideo => {
                    state.video = None;
                    state.pending_video_reply = None;
                    state.clear_video_queue();
                    state.clear_video_presentation();
                    state.keyframe_requested = false;
                    let mut controller = lock(&state.controller);
                    let _ = controller.stop_video();
                    if let Some(channels) = state.channels.as_mut() {
                        let _ = channels.sync(&mut controller);
                    }
                }
                ChannelOp::RequestKeyframe => {
                    state.clear_video_queue();
                    state.keyframe_requested = true;
                    let _ = maybe_send_keyframe_request(state);
                }
                ChannelOp::BeginWebAuthn => {
                    let channels = state
                        .channels
                        .as_mut()
                        .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
                    let mut controller = lock(&state.controller);
                    channels
                        .begin_webauthn(&mut controller)
                        .map_err(|err| format!("begin WebAuthn failed: {err:?}"))?;
                    drop(controller);
                    state.web_authn_cancel = None;
                }
                ChannelOp::StopWebAuthn => {
                    let route = state.routes.webauthn.take();
                    let pending = state.web_authn_pending.take();
                    if let Some(pending) = pending.as_ref() {
                        state.web_authn_cancel = Some(WebAuthnCancelNotice {
                            ceremony_id: pending.ceremony_id,
                            reason: WebAuthnCancelReason::UserCancelled,
                        });
                    }
                    let mut controller = lock(&state.controller);
                    if let Some(channels) = state.channels.as_mut() {
                        if let (Some(pending), Some(route)) = (pending.as_ref(), route.as_ref()) {
                            let _ = channels.send_webauthn_cancel(
                                &mut controller,
                                route,
                                pending.ceremony_id,
                                WebAuthnCancelReason::UserCancelled,
                            );
                        }
                        controller.stop_webauthn();
                        let _ = channels.sync(&mut controller);
                    } else {
                        controller.stop_webauthn();
                    }
                }
            }
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

fn push_video_frame(
    frames: &mut VecDeque<QueuedVideoFrame>,
    total_bytes: &mut usize,
    frame: QueuedVideoFrame,
) {
    if frame.bytes.is_empty() || frame.bytes.len() > MAX_SINGLE_VIDEO_FRAME_BYTES {
        return;
    }
    while frames.len() >= MAX_VIDEO_QUEUE_FRAMES
        || total_bytes.saturating_add(frame.bytes.len()) > MAX_VIDEO_QUEUE_BYTES
    {
        let Some(dropped) = frames.pop_front() else {
            break;
        };
        *total_bytes = total_bytes.saturating_sub(dropped.bytes.len());
        // `dropped` is wiped by `QueuedVideoFrame::drop`.
    }
    *total_bytes = total_bytes.saturating_add(frame.bytes.len());
    frames.push_back(frame);
}

fn codec_id(format: u32) -> Option<u8> {
    const VIDEO_FORMAT_MASK_H264: u32 = 0x000F;
    const VIDEO_FORMAT_MASK_H265: u32 = 0x0F00;
    const VIDEO_FORMAT_MASK_AV1: u32 = 0xF000;
    if format & VIDEO_FORMAT_MASK_H264 != 0 {
        Some(1)
    } else if format & VIDEO_FORMAT_MASK_H265 != 0 {
        Some(2)
    } else if format & VIDEO_FORMAT_MASK_AV1 != 0 {
        Some(3)
    } else {
        None
    }
}

fn codec_str(codec: u8) -> &'static str {
    match codec {
        1 => "h264",
        2 => "hevc",
        3 => "av1",
        _ => "unknown",
    }
}

/// Parses the 32-byte host-to-client `RWVD` record header on the live Work TLS
/// socket and returns `(window, incarnation, payload)`. Reserved bytes,
/// version, generation and zero identifiers are all rejected.
fn parse_rwvd(bytes: &[u8], generation: u64) -> Option<(u64, u64, &[u8])> {
    const HEADER: usize = 32;
    if bytes.len() <= HEADER
        || !bytes.starts_with(b"RWVD")
        || bytes[4] != 1
        || bytes[5] != 0
        || bytes[6] != 0
        || bytes[7] != 0
    {
        return None;
    }
    let record_generation = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let window = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
    let incarnation = u64::from_le_bytes(bytes[24..32].try_into().ok()?);
    if generation == 0 || record_generation != generation || window == 0 || incarnation == 0 {
        return None;
    }
    let payload = &bytes[HEADER..];
    if payload.is_empty() {
        return None;
    }
    Some((window, incarnation, payload))
}

/// Turns one authenticated Work video frame into a self-contained access unit:
/// Annex-B parameter sets (VPS, SPS, PPS) followed by the picture data for
/// H.264/HEVC, or the raw OBU stream for AV1.
fn encode_access_unit(format: u32, frame: &EncodedFrame) -> Vec<u8> {
    const START_CODE: [u8; 4] = [0, 0, 0, 1];
    let av1 = codec_id(format) == Some(3);
    let mut out = Vec::new();
    if !av1 {
        for kind in [BufferType::Vps, BufferType::Sps, BufferType::Pps] {
            for (buffer_kind, data) in frame.buffer_slices() {
                if buffer_kind == kind && !data.is_empty() {
                    out.extend_from_slice(&START_CODE);
                    out.extend_from_slice(data);
                }
            }
        }
    }
    for (buffer_kind, data) in frame.buffer_slices() {
        if buffer_kind != BufferType::PicData || data.is_empty() {
            continue;
        }
        if av1 || data.starts_with(&START_CODE) || data.starts_with(&[0, 0, 1]) {
            out.extend_from_slice(data);
        } else {
            out.extend_from_slice(&START_CODE);
            out.extend_from_slice(data);
        }
    }
    out
}

/// Initiates authenticated `RWBN` kind `5` / `6` Work video negotiation on the live transport.
pub fn begin_video(handle: i64, workspace: bool) -> Result<SessionSnapshotDto, String> {
    SESSIONS
        .with(handle, |state| {
            begin_video_locked(state, workspace)?;
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Binds a negotiated [`WorkVideo`] receiver directly in unit tests.
#[cfg(test)]
pub fn attach_video(handle: i64, video: WorkVideo) -> Result<(), String> {
    SESSIONS
        .with(handle, |state| {
            state.video = Some(video);
            state.clear_video_queue();
            state.clear_video_presentation();
            Ok(())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Feeds one authenticated Work video packet into the attached receiver and
/// queues the resulting encoded access unit for Java's `MediaCodec` drain.
/// Queued deltas are dropped immediately when an independent picture is needed.
pub fn feed_video_packet(
    handle: i64,
    window_id: u64,
    incarnation: u64,
    packet: &[u8],
    now_us: u64,
) -> Result<VideoFeedProjection, String> {
    let key = SurfaceKey::new(WindowId::new(window_id), Incarnation::new(incarnation));
    SESSIONS
        .with(handle, |state| state.feed_video(key, packet, now_us))
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

fn frame_meta(frame: &QueuedVideoFrame) -> VideoFrameMetaDto {
    VideoFrameMetaDto {
        window: frame.surface.window,
        incarnation: frame.surface.incarnation,
        codec: codec_str(frame.codec).to_owned(),
        width: frame.width,
        height: frame.height,
        timestamp_us: frame.timestamp_us,
        idr: frame.idr,
        revision: frame.revision,
        frame_number: frame.frame_number,
        length: frame.bytes.len(),
    }
}

/// Returns the metadata of the oldest queued encoded video access unit without
/// draining it, so Java can size its reusable drain buffer exactly.
pub fn peek_video_frame(handle: i64) -> Result<Option<VideoFrameMetaDto>, String> {
    SESSIONS
        .with(handle, |state| {
            Ok(state.video_frames.front().map(frame_meta))
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Copies the oldest queued encoded video access unit into `out` and returns
/// its metadata, or `None` when no frame is queued. The queued native bytes are
/// wiped as soon as they are copied.
pub fn drain_video_frame(handle: i64, out: &mut [u8]) -> Result<Option<VideoFrameMetaDto>, String> {
    SESSIONS
        .with(handle, |state| {
            let Some(front) = state.video_frames.front() else {
                return Ok(None);
            };
            if out.len() < front.bytes.len() {
                return Err("video drain buffer too small".to_owned());
            }
            let frame = state
                .video_frames
                .pop_front()
                .ok_or_else(|| "no queued video frame".to_owned())?;
            state.video_bytes = state.video_bytes.saturating_sub(frame.bytes.len());
            out[..frame.bytes.len()].copy_from_slice(&frame.bytes);
            let meta = frame_meta(&frame);
            // `frame` is dropped here, wiping its private native bytes.
            Ok(Some(meta))
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Copies the oldest queued 5 ms stereo playback block into `out` and returns
/// its sample count, or 0 when no block is queued.
pub fn drain_audio_block(handle: i64, out: &mut [i16]) -> Result<usize, String> {
    let result = SESSIONS
        .with(handle, |state| {
            let Some(front) = state.audio_blocks.front() else {
                return Ok(0);
            };
            if out.len() < front.0.len() {
                return Err("audio drain buffer too small".to_owned());
            }
            let block = state
                .audio_blocks
                .pop_front()
                .ok_or_else(|| "no queued audio block".to_owned())?;
            let count = block.0.len();
            out[..count].copy_from_slice(&block.0);
            Ok(count)
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?;
    let Ok(count) = result else {
        return result;
    };
    if count == 0 {
        wipe_audio(out);
    }
    result
}

/// Takes the most recent granted incoming clipboard text item, if any.
pub fn poll_clipboard(handle: i64) -> Result<Option<ClipboardTextDto>, String> {
    SESSIONS
        .with(handle, |state| {
            if !state.clipboard_access.read {
                state.incoming_clipboard = None;
                return Ok(None);
            }
            Ok(state.incoming_clipboard.take())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

fn copy_clipboard_text_locked(state: &mut WorkSessionState, text: String) -> Result<(), String> {
    ClipboardItem::Text(text.clone())
        .validate()
        .map_err(|_| "clipboard text is invalid or exceeds the 1 MiB limit".to_owned())?;
    if !state.clipboard_access.write {
        return Err("Work clipboard write access is not granted".to_owned());
    }
    let (Some(channels), Some(route)) = (state.channels.as_mut(), state.routes.clipboard.as_ref())
    else {
        return Err("Work clipboard route is not active".to_owned());
    };
    let next_rev = state.clipboard_revision.saturating_add(1);
    let rev =
        ClipboardRevision::new(next_rev).ok_or_else(|| "invalid clipboard revision".to_owned())?;
    let mut payload = Some(ClipboardItem::Text(text.clone()));
    let mut controller = lock(&state.controller);
    let interleaved = route.interleaved();
    let res = if interleaved {
        channels.queue_copy(
            &mut controller,
            route,
            rev,
            ClipboardFormat::Text,
            |_, _| {
                payload
                    .take()
                    .ok_or(nightjar_core::work_clipboard::Error::Unavailable)
            },
        )
    } else {
        channels.copy(
            &mut controller,
            route,
            rev,
            ClipboardFormat::Text,
            |_, _| {
                payload
                    .take()
                    .ok_or(nightjar_core::work_clipboard::Error::Unavailable)
            },
        )
    };
    res.map_err(|err| format!("clipboard copy failed: {err:?}"))?;
    if interleaved {
        match channels.flush_clipboard(&mut controller, route) {
            Ok(true) => state.clipboard_copy_pending = false,
            Ok(false) => state.clipboard_copy_pending = true,
            Err(_) => state.clipboard_copy_pending = false,
        }
    }
    state.clipboard_revision = next_rev;
    // Remember what we sent so an echoed paste is never written back locally.
    state.last_clipboard_text = Some(text);
    Ok(())
}

/// Drains the next granted incoming clipboard file offer for explicit user consent (`RWBN` kind `7`).
pub fn poll_clipboard_file_offer(handle: i64) -> Result<Option<ClipboardFileOfferDto>, String> {
    SESSIONS
        .with(handle, |state| {
            if !state.clipboard_access.files_read {
                state.incoming_clipboard_files.clear();
                return Ok(None);
            }
            Ok(state.incoming_clipboard_files.pop_front())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Announces one or more client-selected files over the active granted clipboard route (`RWCB`
/// `Files`) before negotiating `RWBN` kind `7` clipboard upload transfers.
pub fn copy_clipboard_files(
    handle: i64,
    entries_dto: Vec<ClipboardFileEntryDto>,
) -> Result<SessionSnapshotDto, String> {
    if entries_dto.is_empty() {
        return Err("clipboard file offer must contain at least one entry".to_owned());
    }
    let mut entries = Vec::with_capacity(entries_dto.len());
    for dto in entries_dto {
        entries.push(ClipboardFileEntry {
            share: dto.share,
            source: dto.source,
            version: dto.version,
            size: dto.size,
            sha256: parse_sha256_hex(&dto.sha256)?,
            name: dto.name,
        });
    }
    let item = ClipboardItem::Files(entries);
    item.validate()
        .map_err(|_| "clipboard file offer entries are invalid".to_owned())?;
    SESSIONS
        .with(handle, |state| {
            if !state.clipboard_access.files_write {
                return Err("Work clipboard file write access is not granted".to_owned());
            }
            let (Some(channels), Some(route)) =
                (state.channels.as_mut(), state.routes.clipboard.as_ref())
            else {
                return Err("Work clipboard route is not active".to_owned());
            };
            let next_rev = state.clipboard_revision.saturating_add(1);
            let rev = ClipboardRevision::new(next_rev)
                .ok_or_else(|| "invalid clipboard revision".to_owned())?;
            let mut payload = Some(item);
            let mut controller = lock(&state.controller);
            let interleaved = route.interleaved();
            let res = if interleaved {
                channels.queue_copy(
                    &mut controller,
                    route,
                    rev,
                    ClipboardFormat::Files,
                    |_, _| {
                        payload
                            .take()
                            .ok_or(nightjar_core::work_clipboard::Error::Unavailable)
                    },
                )
            } else {
                channels.copy(
                    &mut controller,
                    route,
                    rev,
                    ClipboardFormat::Files,
                    |_, _| {
                        payload
                            .take()
                            .ok_or(nightjar_core::work_clipboard::Error::Unavailable)
                    },
                )
            };
            res.map_err(|err| format!("clipboard file offer copy failed: {err:?}"))?;
            if interleaved {
                match channels.flush_clipboard(&mut controller, route) {
                    Ok(true) => state.clipboard_copy_pending = false,
                    Ok(false) => state.clipboard_copy_pending = true,
                    Err(_) => state.clipboard_copy_pending = false,
                }
            }
            state.clipboard_revision = next_rev;
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Copies local clipboard text to the host through the active granted
/// clipboard route, suppressing its later echo.
pub fn copy_clipboard_text(handle: i64, text: &str) -> Result<SessionSnapshotDto, String> {
    SESSIONS
        .with(handle, |state| {
            copy_clipboard_text_locked(state, text.to_owned())?;
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

fn cancel_file_locked(state: &mut WorkSessionState, transfer_id: u64) {
    let pending_matches = state
        .pending_file_reply
        .as_ref()
        .is_some_and(|pending| pending.id == transfer_id);
    let was_host_active = pending_matches
        || state
            .file_transfers
            .get(&transfer_id)
            .is_some_and(|entry| entry.phase.is_active());
    if let Some(entry) = state.file_transfers.get_mut(&transfer_id) {
        entry.transfer = None;
        entry.committed_file = None;
        entry.phase = ManagedFilePhase::Cancelled;
        let event = entry.event("cancelled", None);
        emit_file_event(state, event);
    }
    if pending_matches {
        state.pending_file_reply = None;
    }
    if was_host_active && state.channels.is_some() {
        // The host holds one active transfer per controller transport until commit or disconnect.
        // Closing the transport retires the host-side transfer cleanly so subsequent transfers can
        // proceed after reattaching with the live ticket.
        let _ = handle_connection_lost(state);
        return;
    }
    let keep_files = state.file_transfers.values().any(|entry| {
        entry.transfer.is_some()
            || entry.phase == ManagedFilePhase::Resumable
            || entry.phase == ManagedFilePhase::Negotiating
    });
    if !keep_files {
        lock(&state.controller).stop_files();
    }
}

/// Applies the host-advertised workstation capabilities and this device's live Tablet grant to
/// the session. Wheel, pen, clipboard image, download, microphone and desktop gates are enforced
/// in Rust as well as in Java.
pub fn set_capabilities(
    handle: i64,
    capabilities: WorkstationCapabilities,
    tablet_granted: bool,
) -> Result<SessionSnapshotDto, String> {
    SESSIONS
        .with(handle, |state| {
            state.capabilities = capabilities;
            state.tablet_granted = tablet_granted;
            if !capabilities.clipboard_image {
                state.incoming_clipboard_image = None;
            }
            if !capabilities.microphone {
                state.audio_mic_enabled = false;
                lock(&state.controller).stop_audio(PolicyAudioDirection::Microphone);
            }
            let route = state.routes.input.clone();
            let mic_route = if !capabilities.microphone {
                state.routes.microphone.take()
            } else {
                None
            };
            if let Some(channels) = state.channels.as_mut() {
                channels.set_capabilities(capabilities);
                let mut controller = lock(&state.controller);
                if (!capabilities.pen_input || !tablet_granted)
                    && let Some(route) = route
                {
                    let _ = channels.release_pen(&mut controller, &route);
                }
                if let Some(mic_route) = mic_route {
                    let _ = channels.stop(&mut controller, &mic_route);
                }
                let _ = channels.sync(&mut controller);
            }
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Sends one native scroll wheel event (`RWIP` kind `7`) over the active input route,
/// verifying that the explicit 64-bit `(window_id, incarnation)` matches the focused
/// (and, while video is active, confirmed-presented) surface.
pub fn send_wheel(
    handle: i64,
    window_id: u64,
    incarnation: u64,
    x: i32,
    y: i32,
    dx: i32,
    dy: i32,
) -> Result<bool, String> {
    if window_id == 0 || incarnation == 0 {
        return Err("wheel target surface id and incarnation must be nonzero".to_owned());
    }
    let target = SurfaceKey::new(WindowId::new(window_id), Incarnation::new(incarnation));
    let x = u32::try_from(x).map_err(|_| "wheel x coordinate is out of range".to_owned())?;
    let y = u32::try_from(y).map_err(|_| "wheel y coordinate is out of range".to_owned())?;
    let dx = i16::try_from(dx).map_err(|_| "wheel horizontal delta is out of range".to_owned())?;
    let dy = i16::try_from(dy).map_err(|_| "wheel vertical delta is out of range".to_owned())?;
    if dx == 0 && dy == 0 {
        return Ok(true);
    }
    SESSIONS
        .with(handle, |state| {
            if !state.capabilities.wheel_input {
                return Err("host does not advertise wheel input support".to_owned());
            }
            {
                let controller = lock(&state.controller);
                if controller.focused() != Some(target) {
                    return Err("wheel target surface does not match focused surface".to_owned());
                }
            }
            if state.video.is_some() && !state.presented_surfaces.contains_key(&target) {
                return Err("focused surface has not confirmed a rendered frame".to_owned());
            }
            let route = state
                .routes
                .input
                .clone()
                .ok_or_else(|| "Work input route is not active".to_owned())?;
            let channels = state
                .channels
                .as_mut()
                .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
            let mut controller = lock(&state.controller);
            channels
                .send_wheel(&mut controller, &route, x, y, dx, dy)
                .map_err(|err| format!("wheel input failed: {err:?}"))?;
            Ok(true)
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Sends one native stylus/pen sample (`RWIP` kind `8`) over the active input route. Requires
/// both the host `pen_input` capability, the live Tablet peripheral grant, and an explicit 64-bit
/// `(window_id, incarnation)` matching the focused (and confirmed-presented) surface.
pub fn send_pen(
    handle: i64,
    window_id: u64,
    incarnation: u64,
    sample: PenSample,
) -> Result<bool, String> {
    if window_id == 0 || incarnation == 0 {
        return Err("pen target surface id and incarnation must be nonzero".to_owned());
    }
    let target = SurfaceKey::new(WindowId::new(window_id), Incarnation::new(incarnation));
    if sample.pressure > PEN_MAX_PRESSURE {
        return Err("pen pressure is out of range".to_owned());
    }
    if !(-PEN_MAX_TILT..=PEN_MAX_TILT).contains(&sample.tilt_x)
        || !(-PEN_MAX_TILT..=PEN_MAX_TILT).contains(&sample.tilt_y)
    {
        return Err("pen tilt is out of range".to_owned());
    }
    if sample.buttons & !PEN_BUTTON_MASK != 0 || sample.flags & !PEN_FLAG_MASK != 0 {
        return Err("pen button or flag mask is invalid".to_owned());
    }
    SESSIONS
        .with(handle, |state| {
            if !state.capabilities.pen_input {
                return Err("host does not advertise pen input support".to_owned());
            }
            if !state.tablet_granted {
                return Err("Tablet peripheral grant is required for pen input".to_owned());
            }
            {
                let controller = lock(&state.controller);
                if controller.focused() != Some(target) {
                    return Err("pen target surface does not match focused surface".to_owned());
                }
            }
            if state.video.is_some() && !state.presented_surfaces.contains_key(&target) {
                return Err("focused surface has not confirmed a rendered frame".to_owned());
            }
            let route = state
                .routes
                .input
                .clone()
                .ok_or_else(|| "Work input route is not active".to_owned())?;
            let channels = state
                .channels
                .as_mut()
                .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
            let mut controller = lock(&state.controller);
            channels
                .send_pen(&mut controller, &route, sample)
                .map_err(|err| format!("pen input failed: {err:?}"))?;
            Ok(true)
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Releases a locally held stylus/pen contact with a clean zero-pressure lift record.
pub fn release_pen(handle: i64) -> Result<bool, String> {
    SESSIONS
        .with(handle, |state| {
            let Some(route) = state.routes.input.clone() else {
                return Ok(false);
            };
            let Some(channels) = state.channels.as_mut() else {
                return Ok(false);
            };
            let mut controller = lock(&state.controller);
            channels
                .release_pen(&mut controller, &route)
                .map_err(|err| format!("pen release failed: {err:?}"))
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Returns metadata for the pending incoming RGBA clipboard image, if the host advertised
/// `clipboard_image` and read access is granted.
pub fn peek_clipboard_image(handle: i64) -> Result<Option<ClipboardImageMetaDto>, String> {
    SESSIONS
        .with(handle, |state| {
            if !state.clipboard_access.read || !state.capabilities.clipboard_image {
                state.incoming_clipboard_image = None;
                return Ok(None);
            }
            Ok(state
                .incoming_clipboard_image
                .as_ref()
                .map(|image| ClipboardImageMetaDto {
                    revision: image.revision,
                    width: image.width,
                    height: image.height,
                    length: image.rgba.len(),
                }))
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Copies the pending incoming RGBA clipboard image into `out` and clears it from native memory.
pub fn drain_clipboard_image(
    handle: i64,
    out: &mut [u8],
) -> Result<Option<ClipboardImageMetaDto>, String> {
    SESSIONS
        .with(handle, |state| {
            if !state.clipboard_access.read || !state.capabilities.clipboard_image {
                state.incoming_clipboard_image = None;
                return Ok(None);
            }
            let Some(front) = state.incoming_clipboard_image.as_ref() else {
                return Ok(None);
            };
            if out.len() < front.rgba.len() {
                return Err("clipboard image drain buffer too small".to_owned());
            }
            let image = state
                .incoming_clipboard_image
                .take()
                .ok_or_else(|| "no queued clipboard image".to_owned())?;
            out[..image.rgba.len()].copy_from_slice(&image.rgba);
            Ok(Some(ClipboardImageMetaDto {
                revision: image.revision,
                width: image.width,
                height: image.height,
                length: image.rgba.len(),
            }))
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Copies one locally selected RGBA image to the host through the granted clipboard route.
pub fn copy_clipboard_image(
    handle: i64,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<SessionSnapshotDto, String> {
    copy_clipboard_image_owned(handle, width, height, rgba.to_vec())
}

fn expected_clipboard_image_len(width: u32, height: u32) -> Result<usize, String> {
    if width == 0
        || height == 0
        || width > MAX_CLIPBOARD_IMAGE_SIDE
        || height > MAX_CLIPBOARD_IMAGE_SIDE
    {
        return Err("clipboard image dimensions are out of range".to_owned());
    }
    let bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "clipboard image dimensions overflow".to_owned())?;
    let len = usize::try_from(bytes)
        .map_err(|_| "clipboard image exceeds platform size limit".to_owned())?;
    if len == 0 || len > MAX_CLIPBOARD_IMAGE_RGBA_BYTES {
        return Err("clipboard image exceeds the 32 MiB limit".to_owned());
    }
    Ok(len)
}

fn copy_clipboard_image_owned(
    handle: i64,
    width: u32,
    height: u32,
    mut rgba: Vec<u8>,
) -> Result<SessionSnapshotDto, String> {
    let expected_len = match expected_clipboard_image_len(width, height) {
        Ok(len) => len,
        Err(err) => {
            wipe_bytes(&mut rgba);
            return Err(err);
        }
    };
    if rgba.len() != expected_len {
        wipe_bytes(&mut rgba);
        return Err("clipboard image pixel length does not match dimensions".to_owned());
    }
    let echo = ClipboardImageEcho {
        width,
        height,
        hash: image_echo_hash(width, height, &rgba),
    };
    let item = ClipboardItem::Image {
        width,
        height,
        rgba,
    };
    if item.validate().is_err() {
        return Err("clipboard image dimensions or pixel length are invalid".to_owned());
    }
    SESSIONS
        .with(handle, |state| {
            if !state.capabilities.clipboard_image {
                return Err("host does not advertise clipboard image support".to_owned());
            }
            if !state.clipboard_access.write {
                return Err("Work clipboard write access is not granted".to_owned());
            }
            let (Some(channels), Some(route)) =
                (state.channels.as_mut(), state.routes.clipboard.as_ref())
            else {
                return Err("Work clipboard route is not active".to_owned());
            };
            let next_rev = state.clipboard_revision.saturating_add(1);
            let rev = ClipboardRevision::new(next_rev)
                .ok_or_else(|| "invalid clipboard revision".to_owned())?;
            let mut payload = Some(item);
            let read = |_: ClipboardRevision, _: ClipboardFormat| {
                payload
                    .take()
                    .ok_or(nightjar_core::work_clipboard::Error::Unavailable)
            };
            let mut controller = lock(&state.controller);
            let interleaved = route.interleaved();
            let result = if interleaved {
                channels.queue_copy(&mut controller, route, rev, ClipboardFormat::Image, read)
            } else {
                channels.copy(&mut controller, route, rev, ClipboardFormat::Image, read)
            };
            result.map_err(|err| format!("clipboard image copy failed: {err:?}"))?;
            if interleaved {
                match channels.flush_clipboard(&mut controller, route) {
                    Ok(true) => state.clipboard_copy_pending = false,
                    Ok(false) => state.clipboard_copy_pending = true,
                    Err(_) => state.clipboard_copy_pending = false,
                }
            }
            state.clipboard_revision = next_rev;
            state.last_clipboard_image = Some(echo);
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

struct BeginFileSpec<'a> {
    id: u64,
    direction: &'a str,
    share: u64,
    source: u64,
    version: u64,
    destination: u64,
    size: u64,
    sha256_hex: &'a str,
    policy_revision: u64,
    staging_path: &'a str,
    name: &'a str,
}

/// Begins one direct shared-folder transfer (`RWBN` kind `11`) using the host's typed selection
/// identifiers and a Java-owned staging file path.
#[allow(clippy::too_many_arguments)]
pub fn begin_direct_file(
    handle: i64,
    id: u64,
    direction: &str,
    share: u64,
    source: u64,
    version: u64,
    destination: u64,
    size: u64,
    sha256_hex: &str,
    policy_revision: u64,
    staging_path: &str,
    name: &str,
) -> Result<SessionSnapshotDto, String> {
    begin_direct_file_spec(
        handle,
        BeginFileSpec {
            id,
            direction,
            share,
            source,
            version,
            destination,
            size,
            sha256_hex,
            policy_revision,
            staging_path,
            name,
        },
    )
}

enum PreparedStagingFile {
    Download(std::fs::File),
    Upload(VerifiedUpload),
}

#[cfg(test)]
thread_local! {
    static TEST_UPLOAD_HASH_HOOK: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        std::cell::RefCell::new(None);
}

fn prepare_staging_file(
    direction: FileDirection,
    file: WorkFile,
    staging_path: &str,
) -> Result<PreparedStagingFile, String> {
    let std_file = std::fs::OpenOptions::new()
        .read(true)
        .write(direction == FileDirection::Download)
        .open(staging_path)
        .map_err(|_| "could not open the file staging path".to_owned())?;
    match direction {
        FileDirection::Download => Ok(PreparedStagingFile::Download(std_file)),
        FileDirection::Upload => {
            #[cfg(test)]
            TEST_UPLOAD_HASH_HOOK.with(|slot| {
                if let Some(hook) = slot.borrow_mut().as_mut() {
                    hook();
                }
            });
            let verified = VerifiedUpload::prepare(file, std_file).map_err(file_error_message)?;
            Ok(PreparedStagingFile::Upload(verified))
        }
    }
}

fn begin_direct_file_spec(
    handle: i64,
    spec: BeginFileSpec<'_>,
) -> Result<SessionSnapshotDto, String> {
    if spec.id == 0 || spec.policy_revision == 0 || spec.staging_path.is_empty() {
        return Err("file transfer id, policy revision or staging path is missing".to_owned());
    }
    let direction = match spec.direction.trim() {
        "download" => FileDirection::Download,
        "upload" => FileDirection::Upload,
        _ => return Err("unsupported file transfer direction".to_owned()),
    };
    let sha256 = parse_sha256_hex(spec.sha256_hex)?;
    let display = if spec.name.trim().is_empty() {
        "file".to_owned()
    } else {
        spec.name.to_owned()
    };
    let file = WorkFile {
        direction,
        share: spec.share,
        source: spec.source,
        version: spec.version,
        destination: spec.destination,
        size: spec.size,
        sha256,
    };
    file.validate().map_err(file_error_message)?;
    // Fast O(1) session pre-check under the lock before opening or hashing any upload file.
    SESSIONS
        .with(handle, |state| {
            if state.file_transfers.contains_key(&spec.id) {
                return Err("a file transfer with this id already exists".to_owned());
            }
            if negotiation_busy(state)
                || state
                    .file_transfers
                    .values()
                    .any(|entry| entry.phase.is_active())
            {
                return Err("finish or cancel the active file transfer first".to_owned());
            }
            if direction == FileDirection::Download && !state.capabilities.files_download {
                return Err("host does not advertise file download support".to_owned());
            }
            if state.channels.is_none() {
                return Err("Work TLS channels are not connected".to_owned());
            }
            Ok(())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())??;
    // Open and compute/verify full-file SHA-256 OUTSIDE SESSIONS.with so concurrent JNI calls
    // (video, input, clipboard, cancel, poll) are never blocked during large-file hashing.
    let prepared = prepare_staging_file(direction, file, spec.staging_path)?;
    SESSIONS
        .with(handle, |state| {
            if state.file_transfers.contains_key(&spec.id) {
                return Err("a file transfer with this id already exists".to_owned());
            }
            if negotiation_busy(state)
                || state
                    .file_transfers
                    .values()
                    .any(|entry| entry.phase.is_active())
            {
                return Err("finish or cancel the active file transfer first".to_owned());
            }
            if direction == FileDirection::Download && !state.capabilities.files_download {
                return Err("host does not advertise file download support".to_owned());
            }
            let pending = {
                let channels = state
                    .channels
                    .as_mut()
                    .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
                let mut controller = lock(&state.controller);
                let pending = match prepared {
                    PreparedStagingFile::Download(std_file) => {
                        FilePending::new(controller.session(), state.stamp, file, std_file)
                    }
                    PreparedStagingFile::Upload(verified) => FilePending::new_verified_upload(
                        controller.session(),
                        state.stamp,
                        verified,
                    ),
                }
                .map_err(file_error_message)?;
                channels
                    .begin_direct_file(&mut controller, pending, spec.policy_revision)
                    .map_err(file_error_message)?
            };
            let entry = ManagedFile {
                id: spec.id,
                name: display,
                direction,
                file,
                transfer: None,
                committed_file: None,
                phase: ManagedFilePhase::Negotiating,
                bytes_done: 0,
            };
            let event = entry.event("negotiating", None);
            state.file_transfers.insert(spec.id, entry);
            emit_file_event(state, event);
            state.pending_file_reply = Some(PendingFileReply {
                id: spec.id,
                kind: PendingFileKind::Direct(pending),
            });
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Begins one clipboard-offered file transfer (`RWBN` kind `7`) with explicit local consent.
/// Enforces `destination_id == source` for clipboard downloads and `destination_id == 1` for
/// clipboard uploads.
#[allow(clippy::too_many_arguments)]
pub fn begin_clipboard_file(
    handle: i64,
    id: u64,
    direction: &str,
    share: u64,
    source: u64,
    version: u64,
    destination: u64,
    size: u64,
    sha256_hex: &str,
    staging_path: &str,
    name: &str,
) -> Result<SessionSnapshotDto, String> {
    if id == 0 || staging_path.is_empty() {
        return Err("clipboard file transfer id or staging path is missing".to_owned());
    }
    let direction = match direction.trim() {
        "download" => FileDirection::Download,
        "upload" => FileDirection::Upload,
        _ => return Err("unsupported file transfer direction".to_owned()),
    };
    match direction {
        FileDirection::Download if destination != source => {
            return Err("clipboard download destination must equal source id".to_owned());
        }
        FileDirection::Upload if destination != CLIPBOARD_UPLOAD_DESTINATION_ID => {
            return Err("clipboard upload destination must be 1".to_owned());
        }
        _ => {}
    }
    let sha256 = parse_sha256_hex(sha256_hex)?;
    let display = if name.trim().is_empty() {
        "file".to_owned()
    } else {
        name.to_owned()
    };
    let file = WorkFile {
        direction,
        share,
        source,
        version,
        destination,
        size,
        sha256,
    };
    file.validate().map_err(file_error_message)?;
    // Fast O(1) session pre-check under the lock before opening or hashing any upload file.
    SESSIONS
        .with(handle, |state| {
            if state.file_transfers.contains_key(&id) {
                return Err("a file transfer with this id already exists".to_owned());
            }
            if negotiation_busy(state)
                || state
                    .file_transfers
                    .values()
                    .any(|entry| entry.phase.is_active())
            {
                return Err("finish or cancel the active file transfer first".to_owned());
            }
            if state.routes.clipboard.is_none() {
                return Err("Work clipboard route is not active".to_owned());
            }
            match direction {
                FileDirection::Download if !state.clipboard_access.files_read => {
                    return Err("Work clipboard file read access is not granted".to_owned());
                }
                FileDirection::Upload if !state.clipboard_access.files_write => {
                    return Err("Work clipboard file write access is not granted".to_owned());
                }
                _ => {}
            }
            if state.channels.is_none() {
                return Err("Work TLS channels are not connected".to_owned());
            }
            Ok(())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())??;
    // Open and compute/verify full-file SHA-256 OUTSIDE SESSIONS.with so concurrent JNI calls
    // are never blocked during large-file hashing.
    let prepared = prepare_staging_file(direction, file, staging_path)?;
    SESSIONS
        .with(handle, |state| {
            if state.file_transfers.contains_key(&id) {
                return Err("a file transfer with this id already exists".to_owned());
            }
            if negotiation_busy(state)
                || state
                    .file_transfers
                    .values()
                    .any(|entry| entry.phase.is_active())
            {
                return Err("finish or cancel the active file transfer first".to_owned());
            }
            if state.routes.clipboard.is_none() {
                return Err("Work clipboard route is not active".to_owned());
            }
            match direction {
                FileDirection::Download if !state.clipboard_access.files_read => {
                    return Err("Work clipboard file read access is not granted".to_owned());
                }
                FileDirection::Upload if !state.clipboard_access.files_write => {
                    return Err("Work clipboard file write access is not granted".to_owned());
                }
                _ => {}
            }
            let negotiation = {
                let channels = state
                    .channels
                    .as_mut()
                    .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
                let controller = lock(&state.controller);
                let pending = match prepared {
                    PreparedStagingFile::Download(std_file) => {
                        FilePending::new(controller.session(), state.stamp, file, std_file)
                    }
                    PreparedStagingFile::Upload(verified) => FilePending::new_verified_upload(
                        controller.session(),
                        state.stamp,
                        verified,
                    ),
                }
                .map_err(file_error_message)?;
                let tls = channels
                    .transport()
                    .binding()
                    .map_err(|_| "Work TLS binding unavailable".to_owned())?;
                let (negotiation, bytes) = pending
                    .negotiate(controller.session(), tls)
                    .map_err(file_error_message)?;
                channels
                    .transport()
                    .send(&bytes)
                    .map_err(|err| format!("clipboard file negotiation send failed: {err:?}"))?;
                negotiation
            };
            let entry = ManagedFile {
                id,
                name: display,
                direction,
                file,
                transfer: None,
                committed_file: None,
                phase: ManagedFilePhase::Negotiating,
                bytes_done: 0,
            };
            let event = entry.event("negotiating", None);
            state.file_transfers.insert(id, entry);
            emit_file_event(state, event);
            state.pending_file_reply = Some(PendingFileReply {
                id,
                kind: PendingFileKind::Clipboard(negotiation),
            });
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Completes a pending direct-file negotiation with the authenticated host reply bytes.
pub fn finish_direct_file(
    handle: i64,
    transfer_id: u64,
    reply: &[u8],
) -> Result<SessionSnapshotDto, String> {
    SESSIONS
        .with(handle, |state| {
            let matches = state.pending_file_reply.as_ref().is_some_and(|pending| {
                pending.id == transfer_id && matches!(pending.kind, PendingFileKind::Direct(_))
            });
            if !matches {
                return Err("no matching direct file negotiation is pending".to_owned());
            }
            if !finish_pending_file_reply(state, reply) {
                return Err("no matching direct file negotiation is pending".to_owned());
            }
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Starts resuming a paused transfer (`RWBN` kind `8`) after a reconnect.
/// For uploads, full-file SHA-256 verification and prefix-hash reconstruction run
/// outside the session mutex so concurrent JNI calls are never blocked.
pub fn begin_resume_file(handle: i64, transfer_id: u64) -> Result<SessionSnapshotDto, String> {
    // Phase 1 (O(1) under lock): validate resumable state and clone upload handle if needed.
    let probe = SESSIONS
        .with(handle, |state| {
            if state.channels.is_none() {
                return Err("Work TLS channels are not connected".to_owned());
            }
            if negotiation_busy(state)
                || state
                    .file_transfers
                    .values()
                    .any(|entry| entry.phase.is_active())
            {
                return Err("finish or cancel the active file transfer first".to_owned());
            }
            let entry = state
                .file_transfers
                .get(&transfer_id)
                .ok_or_else(|| "unknown file transfer".to_owned())?;
            if entry.phase != ManagedFilePhase::Resumable {
                return Err("file transfer is not resumable".to_owned());
            }
            let transfer = entry
                .transfer
                .as_ref()
                .ok_or_else(|| "file transfer binding is no longer available".to_owned())?;
            transfer.prepare_resume_upload().map_err(file_error_message)
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())??;

    // Phase 2 (off-lock): hash and verify the full upload file without holding the session mutex.
    let verified_upload = match probe {
        Some(probe) => Some(probe.verify_off_lock().map_err(file_error_message)?),
        None => None,
    };

    // Phase 3 (O(1) under lock): re-verify session state and initiate RWBN kind 8 negotiation.
    SESSIONS
        .with(handle, |state| {
            if negotiation_busy(state)
                || state
                    .file_transfers
                    .values()
                    .any(|entry| entry.phase.is_active())
            {
                return Err("finish or cancel the active file transfer first".to_owned());
            }
            let phase = state
                .file_transfers
                .get(&transfer_id)
                .map(|entry| entry.phase)
                .ok_or_else(|| "unknown file transfer".to_owned())?;
            if phase != ManagedFilePhase::Resumable {
                return Err("file transfer is not resumable".to_owned());
            }
            let outcome: Result<PendingDirectFile, String> = (|| {
                let channels = state
                    .channels
                    .as_mut()
                    .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
                let entry = state
                    .file_transfers
                    .get_mut(&transfer_id)
                    .ok_or_else(|| "unknown file transfer".to_owned())?;
                let Some(transfer) = entry.transfer.take() else {
                    return Err("file transfer binding is no longer available".to_owned());
                };
                let mut controller = lock(&state.controller);
                let pending = transfer
                    .resume_verified(controller.session(), state.stamp, verified_upload)
                    .map_err(file_error_message)?;
                channels
                    .begin_resume_file(&mut controller, pending)
                    .map_err(file_error_message)
            })();
            let pending = match outcome {
                Ok(pending) => pending,
                Err(message) => {
                    if let Some(entry) = state.file_transfers.get_mut(&transfer_id)
                        && entry.transfer.is_none()
                    {
                        entry.phase = ManagedFilePhase::Failed;
                        let event = entry.event("failed", Some(message.clone()));
                        emit_file_event(state, event);
                    }
                    return Err(message);
                }
            };
            if let Some(entry) = state.file_transfers.get_mut(&transfer_id) {
                entry.phase = ManagedFilePhase::Negotiating;
                let event = entry.event("negotiating", None);
                emit_file_event(state, event);
            }
            state.pending_file_reply = Some(PendingFileReply {
                id: transfer_id,
                kind: PendingFileKind::Resume(pending),
            });
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Completes a pending resumed-file negotiation with the authenticated host reply bytes.
pub fn finish_resume_file(
    handle: i64,
    transfer_id: u64,
    reply: &[u8],
) -> Result<SessionSnapshotDto, String> {
    SESSIONS
        .with(handle, |state| {
            let matches = state.pending_file_reply.as_ref().is_some_and(|pending| {
                pending.id == transfer_id && matches!(pending.kind, PendingFileKind::Resume(_))
            });
            if !matches {
                return Err("no matching resumed file negotiation is pending".to_owned());
            }
            if !finish_pending_file_reply(state, reply) {
                return Err("no matching resumed file negotiation is pending".to_owned());
            }
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Cancels one active, resumable or negotiating file transfer and releases its binding.
pub fn cancel_file(handle: i64, transfer_id: u64) -> Result<SessionSnapshotDto, String> {
    SESSIONS
        .with(handle, |state| {
            cancel_file_locked(state, transfer_id);
            Ok(state.project_snapshot())
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Advances one upload chunk pump tick and returns whether a record was sent.
pub fn pump_file(handle: i64) -> Result<bool, String> {
    SESSIONS
        .with(handle, |state| {
            let id = state
                .file_transfers
                .iter()
                .find(|(_, entry)| entry.phase == ManagedFilePhase::Uploading)
                .map(|(id, _)| *id);
            let Some(id) = id else {
                return Ok(false);
            };
            if let Err(message) = pump_upload_next(state, id) {
                fail_file(state, id, message);
                return Err("file upload pump failed".to_owned());
            }
            Ok(true)
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Drains the next file-transfer progress or state event for Java.
pub fn poll_file_event(handle: i64) -> Result<Option<FileEventDto>, String> {
    SESSIONS
        .with(handle, |state| Ok(state.file_events.pop_front()))
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Transfers ownership of a duplicated OS file descriptor (`FD_CLOEXEC`) for a committed,
/// SHA-256-verified download so Java adopts the exact verified handle via
/// `ParcelFileDescriptor.adoptFd(fd)` without reopening any filesystem path.
// Android/Unix POSIX file descriptor handoff via F_DUPFD_CLOEXEC.
#[cfg(unix)]
pub fn take_committed_download_fd(handle: i64, transfer_id: u64) -> Result<i32, String> {
    use std::os::fd::AsRawFd;
    if transfer_id == 0 {
        return Err("file transfer id must be nonzero".to_owned());
    }
    SESSIONS
        .with(handle, |state| {
            let entry = state
                .file_transfers
                .get_mut(&transfer_id)
                .ok_or_else(|| "unknown file transfer".to_owned())?;
            if entry.direction != FileDirection::Download || entry.phase != ManagedFilePhase::Done {
                return Err("file transfer is not a committed download".to_owned());
            }
            let file = entry
                .committed_file
                .take()
                .ok_or_else(|| "committed download handle is unavailable".to_owned())?;
            // SAFETY: `file` is a valid owned `std::fs::File` whose descriptor stays open until
            // `drop(file)` below. `F_DUPFD_CLOEXEC` creates a fresh independent descriptor owned
            // exclusively by the caller (`ParcelFileDescriptor.adoptFd`).
            let dup_fd = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
            drop(file);
            if dup_fd < 0 {
                return Err("failed to duplicate committed download file descriptor".to_owned());
            }
            Ok(dup_fd)
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

// Non-Unix host builds do not provide POSIX file descriptor adoption.
#[cfg(not(unix))]
pub fn take_committed_download_fd(_handle: i64, _transfer_id: u64) -> Result<i32, String> {
    Err("committed download fd handoff requires a Unix/Android target".to_owned())
}

/// Reattaches a previously opened session handle to a fresh host attachment ticket after a
/// transient network loss, preserving only explicitly resumable file bindings and requiring fresh
/// video presentation before input or services resume.
#[allow(clippy::too_many_arguments)]
pub fn reconnect_session(
    handle: i64,
    work_port: u16,
    attachment_token: &str,
    generation: u64,
    role_raw: &str,
    scope_raw: &str,
) -> Result<OpenReply, String> {
    if work_port == 0 || generation == 0 || attachment_token.is_empty() {
        return Err("invalid Work reconnect ticket".to_owned());
    }
    let role = parse_role(role_raw)?;
    SESSIONS
        .with(handle, |state| {
            if state.channels.is_some() {
                return Err("Work session is already connected".to_owned());
            }
            let base = state
                .reconnect_base
                .clone()
                .ok_or_else(|| "Work reconnect parameters are unavailable".to_owned())?;
            let scope = Scope {
                presentation: PresentationId::new(parse_presentation_id(scope_raw)),
                role,
            };
            let (stamp, channels) = {
                let mut controller = lock(&state.controller);
                let begin = controller
                    .begin_attach(scope)
                    .map_err(|err| format!("work reattach refused locally: {err:?}"))?;
                let accepted = controller
                    .receive_attachment(AttachmentResponse {
                        request: begin.request.request,
                        selection_revision: begin.request.selection_revision,
                        result: AttachmentResult::Affirmative {
                            generation,
                            isolation_verified: true,
                            scope,
                        },
                    })
                    .map_err(|err| format!("work reattachment rejected locally: {err:?}"))?;
                let stamp = FrameStamp {
                    generation: accepted.generation,
                    selection_revision: accepted.selection_revision,
                    presentation: scope.presentation,
                };
                drop(controller);
                let config = WorkTlsConfig::new(
                    base.address.clone(),
                    work_port,
                    base.pinned_host_cert_der.clone(),
                    base.identity.clone(),
                    attachment_token,
                    generation,
                    role,
                );
                let controller = lock(&state.controller);
                let mut channels = connect_work_channels(&config, &controller, stamp)
                    .map_err(|err| format!("Work TLS 1.3 reconnect failed: {err}"))?;
                channels.set_capabilities(state.capabilities);
                (stamp, channels)
            };
            let open_params = OpenParams {
                address: base.address.clone(),
                http_port: base.http_port,
                https_port: base.https_port,
                work_port,
                server_certificate_pem: String::new(),
                unique_id: base.identity.unique_id().to_owned(),
                client_certificate_der: Vec::new(),
                client_private_key_pkcs8: Vec::new(),
                attachment_token: attachment_token.to_owned(),
                generation,
                role,
                scope: scope_raw.to_owned(),
                workspaces_offered: base.workspaces_offered,
            };
            let workspace_registration = try_register_workspace(
                &state.controller,
                stamp,
                &open_params,
                Arc::new(base.identity),
                &base.pinned_host_cert_der,
            );
            let same_generation = stamp.generation == state.stamp.generation;
            state.stamp = stamp;
            state.role = role;
            state.channels = Some(channels);
            state.workspace_registration = workspace_registration;
            state.video = None;
            state.video_workspace = false;
            state.video_revision = 0;
            state.pending_video_reply = None;
            state.clear_video_presentation();
            state.routes.clear();
            state.clipboard_access = ClipboardAccess::default();
            state.last_clipboard_text = None;
            state.last_clipboard_image = None;
            state.clear_media_queues();
            state.pending_file_reply = None;
            if same_generation {
                state.file_transfers.retain(|_, entry| {
                    entry.phase == ManagedFilePhase::Resumable && entry.transfer.is_some()
                });
            } else {
                state.file_transfers.clear();
            }
            state.web_authn_pending = None;
            state.web_authn_cancel = None;
            let phase = phase_str(lock(&state.controller).session().phase()).to_owned();
            Ok(OpenReply {
                handle,
                workspace_handle: state.workspace_handle(),
                generation: stamp.generation,
                role: role_str(role).to_owned(),
                phase,
            })
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

/// Sends one captured 5 ms microphone PCM block over the active `work_audio`
/// microphone route.
pub fn send_microphone_pcm(handle: i64, pcm: &[i16]) -> Result<(), String> {
    let block = AudioBlock::new(AudioDirection::Microphone, pcm)
        .map_err(|err| format!("invalid microphone block: {err:?}"))?;
    SESSIONS
        .with(handle, |state| {
            if !state.capabilities.microphone || !state.audio_mic_enabled {
                return Err("Work microphone capture is not enabled".to_owned());
            }
            let (Some(channels), Some(route)) =
                (state.channels.as_mut(), state.routes.microphone.as_ref())
            else {
                return Err("Work microphone route is not active".to_owned());
            };
            let mut controller = lock(&state.controller);
            channels
                .microphone(&mut controller, route, || Ok(block))
                .map_err(|err| format!("microphone send failed: {err:?}"))
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

fn parse_audio_direction(raw: &str) -> Result<AudioDirection, String> {
    match raw.trim() {
        "playback" => Ok(AudioDirection::Playback),
        "microphone" => Ok(AudioDirection::Microphone),
        _ => Err("unsupported audio direction".to_owned()),
    }
}

fn jlong_id_u64(raw: jlong, label: &str) -> Result<u64, String> {
    let value = raw as u64;
    if value == 0 {
        Err(format!("{label} must be nonzero"))
    } else {
        Ok(value)
    }
}

fn drain_clipboard_image_envelope(
    handle: i64,
    capacity: Option<usize>,
    write: impl FnOnce(&[u8]) -> bool,
) -> String {
    let Some(capacity) = capacity else {
        return ok_json::<Option<ClipboardImageMetaDto>>(Err(
            "missing clipboard image drain buffer".to_owned(),
        ));
    };
    let result = SESSIONS
        .with(handle, |state| {
            if !state.clipboard_access.read || !state.capabilities.clipboard_image {
                state.incoming_clipboard_image = None;
                return Ok(None);
            }
            let Some(front) = state.incoming_clipboard_image.as_ref() else {
                return Ok(None);
            };
            if capacity < front.rgba.len() {
                return Err("clipboard image drain buffer too small".to_owned());
            }
            if !write(&front.rgba) {
                return Err("could not copy clipboard image into buffer".to_owned());
            }
            let image = state
                .incoming_clipboard_image
                .take()
                .ok_or_else(|| "no queued clipboard image".to_owned())?;
            Ok(Some(ClipboardImageMetaDto {
                revision: image.revision,
                width: image.width,
                height: image.height,
                length: image.rgba.len(),
            }))
        })
        .unwrap_or_else(|| Err("unknown or closed Work session handle".to_owned()));
    ok_json(result)
}

fn ok_json<T: Serialize>(result: Result<T, String>) -> String {
    match result {
        Ok(value) => json!({ "ok": value }).to_string(),
        Err(message) => json!({ "error": message }).to_string(),
    }
}

fn return_jstring(env: &JNIEnv, text: &str) -> jstring {
    match env.new_string(text) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

// ---------------------------------------------------------------------------
// JNI entrypoints (`com.limelight.nvstream.jni.NightjarJni`)
// ---------------------------------------------------------------------------

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionOpen(
    mut env: JNIEnv,
    _: JClass,
    address: JString,
    http_port: jint,
    https_port: jint,
    work_port: jint,
    server_certificate_pem: JString,
    unique_id: JString,
    client_certificate_der: JByteArray,
    client_private_key_pkcs8: JByteArray,
    attachment_token: JString,
    generation: jlong,
    role: JString,
    scope: JString,
    workspaces_offered: jboolean,
) -> jstring {
    let result = (|| {
        let role_raw =
            native_api::string(&mut env, &role).ok_or_else(|| "missing Work role".to_owned())?;
        let params = OpenParams {
            address: native_api::string(&mut env, &address)
                .ok_or_else(|| "missing host address".to_owned())?,
            http_port: u16::try_from(http_port).unwrap_or(0),
            https_port: u16::try_from(https_port).unwrap_or(0),
            work_port: u16::try_from(work_port).map_err(|_| "invalid Work TLS port".to_owned())?,
            server_certificate_pem: native_api::string(&mut env, &server_certificate_pem)
                .ok_or_else(|| "missing pinned host certificate".to_owned())?,
            unique_id: native_api::string(&mut env, &unique_id)
                .ok_or_else(|| "missing client unique ID".to_owned())?,
            client_certificate_der: native_api::bytes(&mut env, &client_certificate_der)
                .ok_or_else(|| "missing client certificate DER".to_owned())?,
            client_private_key_pkcs8: native_api::bytes(&mut env, &client_private_key_pkcs8)
                .ok_or_else(|| "missing client private key".to_owned())?,
            attachment_token: native_api::string(&mut env, &attachment_token)
                .ok_or_else(|| "missing attachment token".to_owned())?,
            generation: jlong_id_u64(generation, "generation")?,
            role: parse_role(&role_raw)?,
            scope: native_api::string(&mut env, &scope).unwrap_or_else(|| "1".to_owned()),
            workspaces_offered: workspaces_offered != JNI_FALSE,
        };
        open_session(params)
    })();
    return_jstring(&env, &ok_json(result))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionClose(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    reason: JString,
) -> jstring {
    let reason_str = native_api::string(&mut env, &reason).unwrap_or_default();
    let reply = ok_json(close_session(handle, CloseReason::parse(&reason_str)));
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionSurfaces(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    return_jstring(&env, &ok_json(surface_snapshot(handle)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionApplySnapshot(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    snapshot_json: JString,
) -> jstring {
    let reply = match native_api::string(&mut env, &snapshot_json) {
        Some(text) => ok_json(apply_snapshot_json(handle, &text)),
        None => ok_json::<SessionSnapshotDto>(Err("missing surface snapshot JSON".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionFocusSurface(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    window_id: jlong,
    incarnation: jlong,
) -> jstring {
    let reply = match (
        jlong_id_u64(window_id, "window id"),
        jlong_id_u64(incarnation, "incarnation"),
    ) {
        (Ok(w), Ok(inc)) => ok_json(focus_surface(handle, w, inc)),
        _ => ok_json::<SessionSnapshotDto>(Err("invalid surface key".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionSendKey(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    hid_code: jint,
    down: jboolean,
) -> jstring {
    let reply = match u32::try_from(hid_code) {
        Ok(code) => ok_json(send_key(handle, code, down != JNI_FALSE)),
        Err(_) => ok_json::<bool>(Err("invalid HID key code".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionSendPointer(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    window_id: jlong,
    incarnation: jlong,
    view_width: jint,
    view_height: jint,
    x: jfloat,
    y: jfloat,
    action_code: jint,
    button: jint,
) -> jstring {
    let result = (|| {
        let window_id = jlong_id_u64(window_id, "window id")?;
        let incarnation = jlong_id_u64(incarnation, "incarnation")?;
        let view_width = u32::try_from(view_width).map_err(|_| "invalid view width".to_owned())?;
        let view_height =
            u32::try_from(view_height).map_err(|_| "invalid view height".to_owned())?;
        let btn = u16::try_from(button).unwrap_or(1);
        let action = match action_code {
            0 => PointerAction::Move,
            1 => PointerAction::Down(btn),
            2 => PointerAction::Up(btn),
            _ => return Err("unsupported pointer action".to_owned()),
        };
        send_pointer(
            handle,
            PointerInput {
                window_id,
                incarnation,
                view_width,
                view_height,
                x,
                y,
                action,
            },
        )
    })();
    return_jstring(&env, &ok_json(result))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionReleaseInput(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    return_jstring(&env, &ok_json(release_input(handle)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionPoll(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    return_jstring(&env, &ok_json(poll_session(handle)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionControlChannel(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    op_json: JString,
) -> jstring {
    let reply = match native_api::string(&mut env, &op_json) {
        Some(text) => ok_json(control_channel(handle, &text)),
        None => ok_json::<SessionSnapshotDto>(Err("missing channel command JSON".to_owned())),
    };
    return_jstring(&env, &reply)
}

fn drain_video_frame_to_java(
    env: &JNIEnv,
    handle: i64,
    out: &JByteArray,
) -> Result<Option<VideoFrameMetaDto>, String> {
    let capacity = crate::bridge::array_len(env, out)
        .ok_or_else(|| "missing video drain buffer".to_owned())?;
    SESSIONS
        .with(handle, |state| {
            let Some(front) = state.video_frames.front() else {
                return Ok(None);
            };
            if capacity < front.bytes.len() {
                return Err("video drain buffer too small".to_owned());
            }
            if !crate::bridge::write_bytes(env, out, &front.bytes) {
                return Err("could not copy video frame into buffer".to_owned());
            }
            let frame = state
                .video_frames
                .pop_front()
                .ok_or_else(|| "no queued video frame".to_owned())?;
            state.video_bytes = state.video_bytes.saturating_sub(frame.bytes.len());
            let meta = frame_meta(&frame);
            // `frame` is dropped here, wiping its private native bytes.
            Ok(Some(meta))
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

fn drain_audio_block_to_java(
    env: &JNIEnv,
    handle: i64,
    out: &JShortArray,
) -> Result<usize, String> {
    let capacity = crate::bridge::array_len(env, out)
        .ok_or_else(|| "missing audio drain buffer".to_owned())?;
    SESSIONS
        .with(handle, |state| {
            let Some(front) = state.audio_blocks.front() else {
                return Ok(0);
            };
            if capacity < front.0.len() {
                return Err("audio drain buffer too small".to_owned());
            }
            if !crate::bridge::write_shorts(env, out, &front.0) {
                return Err("could not copy audio block into buffer".to_owned());
            }
            let block = state
                .audio_blocks
                .pop_front()
                .ok_or_else(|| "no queued audio block".to_owned())?;
            let count = block.0.len();
            // `block` is dropped here, wiping its private native samples.
            Ok(count)
        })
        .ok_or_else(|| "unknown or closed Work session handle".to_owned())?
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionPeekVideoFrame(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    return_jstring(&env, &ok_json(peek_video_frame(handle)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionDrainVideoFrame(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    out: JByteArray,
) -> jstring {
    let reply = ok_json(drain_video_frame_to_java(&env, handle, &out));
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionDrainAudioBlock(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    out: JShortArray,
) -> jstring {
    let reply = ok_json(drain_audio_block_to_java(&env, handle, &out));
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionPollClipboard(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    return_jstring(&env, &ok_json(poll_clipboard(handle)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionCopyClipboardText(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    text: JString,
) -> jstring {
    let reply = match native_api::string(&mut env, &text) {
        Some(text) => ok_json(copy_clipboard_text(handle, &text)),
        None => ok_json::<SessionSnapshotDto>(Err("missing clipboard text".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionPollWebAuthn(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    return_jstring(&env, &ok_json(poll_web_authn(handle)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionRespondWebAuthn(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    ceremony_id: JByteArray,
    cbor_response: JByteArray,
) -> jstring {
    let reply = match (
        native_api::bytes(&mut env, &ceremony_id),
        native_api::bytes(&mut env, &cbor_response),
    ) {
        (Some(ceremony_id), Some(mut cbor_response)) => {
            let result = respond_web_authn(handle, &ceremony_id, &cbor_response);
            wipe_bytes(&mut cbor_response);
            ok_json(result)
        }
        (None, _) => ok_json::<bool>(Err("missing WebAuthn ceremony id".to_owned())),
        (_, None) => ok_json::<bool>(Err("missing WebAuthn response".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionCancelWebAuthn(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    ceremony_id: JByteArray,
) -> jstring {
    let reply = match native_api::bytes(&mut env, &ceremony_id) {
        Some(ceremony_id) => ok_json(cancel_web_authn(handle, &ceremony_id)),
        None => ok_json::<bool>(Err("missing WebAuthn ceremony id".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionSetCapabilities(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    security_key: jboolean,
    wheel_input: jboolean,
    pen_input: jboolean,
    clipboard_image: jboolean,
    files_download: jboolean,
    multi_app: jboolean,
    microphone: jboolean,
    desktop_presentation: jboolean,
    tablet_granted: jboolean,
) -> jstring {
    let capabilities = WorkstationCapabilities {
        security_key: security_key != JNI_FALSE,
        wheel_input: wheel_input != JNI_FALSE,
        pen_input: pen_input != JNI_FALSE,
        clipboard_image: clipboard_image != JNI_FALSE,
        files_download: files_download != JNI_FALSE,
        multi_app: multi_app != JNI_FALSE,
        microphone: microphone != JNI_FALSE,
        desktop_presentation: desktop_presentation != JNI_FALSE,
    };
    let reply = ok_json(set_capabilities(
        handle,
        capabilities,
        tablet_granted != JNI_FALSE,
    ));
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionSendWheel(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    window_id: jlong,
    incarnation: jlong,
    x: jint,
    y: jint,
    dx: jint,
    dy: jint,
) -> jstring {
    let reply = match (
        jlong_id_u64(window_id, "window id"),
        jlong_id_u64(incarnation, "incarnation"),
    ) {
        (Ok(window_id), Ok(incarnation)) => {
            ok_json(send_wheel(handle, window_id, incarnation, x, y, dx, dy))
        }
        _ => ok_json::<bool>(Err("invalid wheel target surface".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionSendPen(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    window_id: jlong,
    incarnation: jlong,
    x: jint,
    y: jint,
    pressure: jint,
    tilt_x: jint,
    tilt_y: jint,
    buttons: jint,
    flags: jint,
) -> jstring {
    let reply = match (
        jlong_id_u64(window_id, "window id"),
        jlong_id_u64(incarnation, "incarnation"),
        u32::try_from(x),
        u32::try_from(y),
        u16::try_from(pressure),
        i8::try_from(tilt_x),
        i8::try_from(tilt_y),
        u8::try_from(buttons),
        u8::try_from(flags),
    ) {
        (
            Ok(window_id),
            Ok(incarnation),
            Ok(x),
            Ok(y),
            Ok(pressure),
            Ok(tilt_x),
            Ok(tilt_y),
            Ok(buttons),
            Ok(flags),
        ) => ok_json(send_pen(
            handle,
            window_id,
            incarnation,
            PenSample {
                x,
                y,
                pressure,
                tilt_x,
                tilt_y,
                buttons,
                flags,
            },
        )),
        _ => ok_json::<bool>(Err("invalid pen sample".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionReleasePen(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    return_jstring(&env, &ok_json(release_pen(handle)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionCopyClipboardImage(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    width: jint,
    height: jint,
    rgba: JByteArray,
) -> jstring {
    let result = (|| {
        let width = u32::try_from(width).map_err(|_| "invalid clipboard image width".to_owned())?;
        let height =
            u32::try_from(height).map_err(|_| "invalid clipboard image height".to_owned())?;
        let expected_len = expected_clipboard_image_len(width, height)?;
        let actual_len = crate::bridge::array_len(&env, &rgba)
            .ok_or_else(|| "missing clipboard image buffer".to_owned())?;
        if actual_len != expected_len {
            return Err("clipboard image buffer length does not match dimensions".to_owned());
        }
        let rgba = native_api::bytes(&mut env, &rgba)
            .ok_or_else(|| "missing clipboard image buffer".to_owned())?;
        copy_clipboard_image_owned(handle, width, height, rgba)
    })();
    return_jstring(&env, &ok_json(result))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionPollClipboardImage(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    return_jstring(&env, &ok_json(peek_clipboard_image(handle)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionDrainClipboardImage(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    out: JByteArray,
) -> jstring {
    let capacity = crate::bridge::array_len(&env, &out);
    let reply = drain_clipboard_image_envelope(handle, capacity, |bytes| {
        crate::bridge::write_bytes(&env, &out, bytes)
    });
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionPollClipboardFileOffer(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    return_jstring(&env, &ok_json(poll_clipboard_file_offer(handle)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionCopyClipboardFiles(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    entries_json: JString,
) -> jstring {
    let result = (|| {
        let raw = native_api::string(&mut env, &entries_json)
            .ok_or_else(|| "missing clipboard file offer JSON".to_owned())?;
        if raw.len() > 64 * 1024 {
            return Err("clipboard file offer exceeds size limit".to_owned());
        }
        let entries: Vec<ClipboardFileEntryDto> = serde_json::from_str(&raw)
            .map_err(|_| "invalid clipboard file offer JSON".to_owned())?;
        copy_clipboard_files(handle, entries)
    })();
    return_jstring(&env, &ok_json(result))
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionBeginClipboardFile(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    transfer_id: jlong,
    direction: JString,
    share: jlong,
    source: jlong,
    version: jlong,
    destination: jlong,
    size: jlong,
    sha256: JString,
    staging_path: JString,
    name: JString,
) -> jstring {
    let reply = match (
        jlong_id_u64(transfer_id, "transfer id"),
        native_api::string(&mut env, &direction),
        jlong_id_u64(share, "share id"),
        jlong_id_u64(source, "source id"),
        jlong_id_u64(version, "version"),
        jlong_id_u64(destination, "destination id"),
        u64::try_from(size),
        native_api::string(&mut env, &sha256),
        native_api::string(&mut env, &staging_path),
        native_api::string(&mut env, &name),
    ) {
        (
            Ok(transfer_id),
            Some(direction),
            Ok(share),
            Ok(source),
            Ok(version),
            Ok(destination),
            Ok(size),
            Some(sha256),
            Some(staging_path),
            Some(name),
        ) => ok_json(begin_clipboard_file(
            handle,
            transfer_id,
            &direction,
            share,
            source,
            version,
            destination,
            size,
            &sha256,
            &staging_path,
            &name,
        )),
        _ => ok_json::<SessionSnapshotDto>(Err("invalid clipboard file request".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionSendMicrophonePcm(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    pcm: JShortArray,
    samples: jint,
) -> jstring {
    let reply = match usize::try_from(samples) {
        Ok(samples) if samples > 0 && samples <= 2048 => {
            let mut buffer = vec![0i16; samples];
            if !crate::bridge::read_shorts(&env, &pcm, &mut buffer) {
                ok_json::<()>(Err("missing microphone PCM buffer".to_owned()))
            } else {
                let result = send_microphone_pcm(handle, &buffer);
                wipe_audio(&mut buffer);
                ok_json(result)
            }
        }
        _ => ok_json::<()>(Err("invalid microphone sample count".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionBeginDirectFile(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    transfer_id: jlong,
    direction: JString,
    share: jlong,
    source: jlong,
    version: jlong,
    destination: jlong,
    size: jlong,
    sha256: JString,
    policy_revision: jlong,
    staging_path: JString,
    name: JString,
) -> jstring {
    let reply = match (
        jlong_id_u64(transfer_id, "transfer id"),
        native_api::string(&mut env, &direction),
        jlong_id_u64(share, "share id"),
        jlong_id_u64(source, "source id"),
        jlong_id_u64(version, "version"),
        jlong_id_u64(destination, "destination id"),
        u64::try_from(size),
        native_api::string(&mut env, &sha256),
        jlong_id_u64(policy_revision, "policy revision"),
        native_api::string(&mut env, &staging_path),
        native_api::string(&mut env, &name),
    ) {
        (
            Ok(transfer_id),
            Some(direction),
            Ok(share),
            Ok(source),
            Ok(version),
            Ok(destination),
            Ok(size),
            Some(sha256),
            Ok(policy_revision),
            Some(staging_path),
            Some(name),
        ) => ok_json(begin_direct_file(
            handle,
            transfer_id,
            &direction,
            share,
            source,
            version,
            destination,
            size,
            &sha256,
            policy_revision,
            &staging_path,
            &name,
        )),
        _ => ok_json::<SessionSnapshotDto>(Err("invalid direct file request".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionFinishDirectFile(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    transfer_id: jlong,
    reply_bytes: JByteArray,
) -> jstring {
    let reply = match (
        jlong_id_u64(transfer_id, "transfer id"),
        native_api::bytes(&mut env, &reply_bytes),
    ) {
        (Ok(transfer_id), Some(bytes)) => ok_json(finish_direct_file(handle, transfer_id, &bytes)),
        _ => ok_json::<SessionSnapshotDto>(Err("invalid direct file reply".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionBeginResumeFile(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    transfer_id: jlong,
) -> jstring {
    let reply = match jlong_id_u64(transfer_id, "transfer id") {
        Ok(transfer_id) => ok_json(begin_resume_file(handle, transfer_id)),
        Err(_) => ok_json::<SessionSnapshotDto>(Err("invalid file transfer id".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionFinishResumeFile(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    transfer_id: jlong,
    reply_bytes: JByteArray,
) -> jstring {
    let reply = match (
        jlong_id_u64(transfer_id, "transfer id"),
        native_api::bytes(&mut env, &reply_bytes),
    ) {
        (Ok(transfer_id), Some(bytes)) => ok_json(finish_resume_file(handle, transfer_id, &bytes)),
        _ => ok_json::<SessionSnapshotDto>(Err("invalid resumed file reply".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionCancelFile(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    transfer_id: jlong,
) -> jstring {
    let reply = match jlong_id_u64(transfer_id, "transfer id") {
        Ok(transfer_id) => ok_json(cancel_file(handle, transfer_id)),
        Err(_) => ok_json::<SessionSnapshotDto>(Err("invalid file transfer id".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionPumpFile(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    return_jstring(&env, &ok_json(pump_file(handle)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionPollFileEvent(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    return_jstring(&env, &ok_json(poll_file_event(handle)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionTakeDownloadFd(
    _env: JNIEnv,
    _: JClass,
    handle: jlong,
    transfer_id: jlong,
) -> jint {
    match jlong_id_u64(transfer_id, "transfer id") {
        Ok(id) => take_committed_download_fd(handle, id).unwrap_or(-1),
        Err(_) => -1,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeWorkSessionReconnect(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    work_port: jint,
    attachment_token: JString,
    generation: jlong,
    role: JString,
    scope: JString,
) -> jstring {
    let reply = match (
        u16::try_from(work_port),
        native_api::string(&mut env, &attachment_token),
        jlong_id_u64(generation, "generation"),
        native_api::string(&mut env, &role),
        native_api::string(&mut env, &scope),
    ) {
        (Ok(work_port), Some(token), Ok(generation), Some(role), Some(scope)) => ok_json(
            reconnect_session(handle, work_port, &token, generation, &role, &scope),
        ),
        _ => ok_json::<OpenReply>(Err("invalid Work reconnect ticket".to_owned())),
    };
    return_jstring(&env, &reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hosts::base64_decode;
    use crate::workspaces;
    use nightjar_core::work_connection::{
        ALPN, Error as WorkChannelError, loopback::LoopbackWorkServer,
    };
    use nightjar_core::work_webauthn::Record as WireWebAuthnRecord;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    struct LoopbackFixture {
        server_id: ClientIdentity,
        client_id: ClientIdentity,
        port: u16,
        close_tx: mpsc::Sender<()>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl LoopbackFixture {
        fn start(token: &str, generation: u64) -> Self {
            let server_id = ClientIdentity::generate().unwrap();
            let client_id = ClientIdentity::generate().unwrap();
            let server = LoopbackWorkServer::bind(
                &server_id,
                client_id.certificate_der().to_vec(),
                vec![ALPN.to_vec()],
            )
            .unwrap();
            let port = server.port();
            let (close_tx, close_rx) = mpsc::channel::<()>();
            let tok = token.to_owned();
            let thread = std::thread::spawn(move || {
                let mut transport = server
                    .accept_transport(&tok, generation, Duration::from_secs(5))
                    .expect("loopback TLS 1.3 ServerTransport");
                let _ = close_rx.recv();
                transport.close();
            });
            Self {
                server_id,
                client_id,
                port,
                close_tx,
                thread: Some(thread),
            }
        }

        fn open_params(
            &self,
            token: &str,
            generation: u64,
            role: Role,
            workspaces_offered: bool,
        ) -> OpenParams {
            OpenParams {
                address: "127.0.0.1".into(),
                http_port: 47989,
                https_port: 47984,
                work_port: self.port,
                server_certificate_pem: self.server_id.certificate_pem().to_owned(),
                unique_id: self.client_id.unique_id().to_owned(),
                client_certificate_der: self.client_id.certificate_der().to_vec(),
                client_private_key_pkcs8: self.client_id.private_key_pkcs8().to_vec(),
                attachment_token: token.to_owned(),
                generation,
                role,
                scope: "1".into(),
                workspaces_offered,
            }
        }

        fn stop(mut self) {
            let _ = self.close_tx.send(());
            if let Some(handle) = self.thread.take() {
                handle.join().unwrap();
            }
        }
    }

    #[test]
    fn rwvd_header_validation_is_strict() {
        let mut valid = Vec::new();
        valid.extend_from_slice(b"RWVD");
        valid.push(1);
        valid.extend_from_slice(&[0, 0, 0]);
        valid.extend_from_slice(&41u64.to_le_bytes());
        valid.extend_from_slice(&100u64.to_le_bytes());
        valid.extend_from_slice(&7u64.to_le_bytes());
        valid.extend_from_slice(b"payload");
        assert_eq!(parse_rwvd(&valid, 41), Some((100, 7, &b"payload"[..])));
        assert!(parse_rwvd(&valid, 42).is_none());
        assert!(parse_rwvd(&valid, 0).is_none());

        let mut bad_version = valid.clone();
        bad_version[4] = 2;
        assert!(parse_rwvd(&bad_version, 41).is_none());

        let mut reserved = valid.clone();
        reserved[7] = 1;
        assert!(parse_rwvd(&reserved, 41).is_none());

        let mut zero_window = valid.clone();
        zero_window[16..24].copy_from_slice(&0u64.to_le_bytes());
        assert!(parse_rwvd(&zero_window, 41).is_none());

        let mut zero_incarnation = valid.clone();
        zero_incarnation[24..32].copy_from_slice(&0u64.to_le_bytes());
        assert!(parse_rwvd(&zero_incarnation, 41).is_none());

        assert!(parse_rwvd(&valid[..32], 41).is_none());
        assert!(parse_rwvd(b"RWFT000000000000000000000000000000", 41).is_none());
    }

    #[test]
    fn media_queues_are_bounded_drained_and_cleared_on_release_and_close() {
        let token = "android_work_media_tok";
        let fixture = LoopbackFixture::start(token, 31);
        let opened = open_session(fixture.open_params(token, 31, Role::Control, true)).unwrap();

        SESSIONS
            .with(opened.handle, |state| {
                state.clipboard_access = ClipboardAccess {
                    read: true,
                    write: false,
                    files_read: false,
                    files_write: false,
                };
                state.incoming_clipboard = Some(ClipboardTextDto {
                    revision: 9,
                    text: "granted remote text".to_owned(),
                });
                state.enqueue_audio_block(vec![1, 2, 3, 4]);
                for i in 0..(MAX_VIDEO_QUEUE_FRAMES + 2) {
                    push_video_frame(
                        &mut state.video_frames,
                        &mut state.video_bytes,
                        QueuedVideoFrame {
                            surface: SurfaceKeyDto {
                                window: 100 + i as u64,
                                incarnation: 1,
                            },
                            codec: 1,
                            width: 1280,
                            height: 720,
                            timestamp_us: 33_000 + i as u64 * 16_666,
                            idr: i == 0,
                            revision: 10 + i as u64,
                            frame_number: i as u32 + 1,
                            bytes: vec![0xA0 + i as u8; 8],
                        },
                    );
                }
            })
            .unwrap();

        let count = SESSIONS
            .with(opened.handle, |state| {
                assert_eq!(state.video_frames.len(), MAX_VIDEO_QUEUE_FRAMES);
                assert!(state.video_bytes <= MAX_VIDEO_QUEUE_BYTES);
                state.video_frames.len()
            })
            .unwrap();
        assert_eq!(count, MAX_VIDEO_QUEUE_FRAMES);

        // Oldest two frames were dropped; the first drain is frame index 2.
        let meta = peek_video_frame(opened.handle).unwrap().unwrap();
        assert_eq!(meta.window, 102);
        assert_eq!(meta.codec, "h264");
        assert_eq!(meta.length, 8);
        let mut out = [0u8; 8];
        let drained = drain_video_frame(opened.handle, &mut out).unwrap().unwrap();
        assert_eq!(drained.frame_number, 3);
        assert_eq!(out, [0xA2u8; 8]);
        assert!(peek_video_frame(opened.handle).unwrap().is_some());

        let mut pcm = [0i16; 4];
        assert_eq!(drain_audio_block(opened.handle, &mut pcm).unwrap(), 4);
        assert_eq!(pcm, [1, 2, 3, 4]);
        assert_eq!(drain_audio_block(opened.handle, &mut pcm).unwrap(), 0);

        let clipboard = poll_clipboard(opened.handle).unwrap().unwrap();
        assert_eq!(clipboard.revision, 9);
        assert_eq!(clipboard.text, "granted remote text");
        assert!(poll_clipboard(opened.handle).unwrap().is_none());

        // Read grant withdrawn: pending clipboard is cleared and refused.
        SESSIONS
            .with(opened.handle, |state| {
                state.incoming_clipboard = Some(ClipboardTextDto {
                    revision: 10,
                    text: "must not leak".to_owned(),
                });
                state.clipboard_access.read = false;
            })
            .unwrap();
        assert!(poll_clipboard(opened.handle).unwrap().is_none());

        // ReleaseInput clears all queued media immediately while keeping the handle alive.
        SESSIONS
            .with(opened.handle, |state| {
                state.enqueue_audio_block(vec![5, 6, 7, 8]);
            })
            .unwrap();
        let released = release_input(opened.handle).unwrap();
        assert_eq!(released.released_count, 0);
        assert!(peek_video_frame(opened.handle).unwrap().is_none());
        assert_eq!(drain_audio_block(opened.handle, &mut pcm).unwrap(), 0);
        assert!(poll_clipboard(opened.handle).unwrap().is_none());

        close_session(opened.handle, CloseReason::Disconnect).unwrap();
        assert!(peek_video_frame(opened.handle).is_err());
        assert!(drain_audio_block(opened.handle, &mut pcm).is_err());
        fixture.stop();
    }

    #[test]
    fn slab_lifecycle_and_workspace_registration_bind_and_unbind_automatically() {
        let token = "android_work_ctrl_tok_1";
        let fixture = LoopbackFixture::start(token, 12);

        let opened = open_session(fixture.open_params(token, 12, Role::Control, true))
            .expect("open controller Work session");
        assert!(opened.handle > 0);
        assert!(
            opened.workspace_handle > 0,
            "controller with workspaces_offered must auto-register WorkspaceRegistration"
        );
        assert_eq!(opened.generation, 12);
        assert_eq!(opened.role, "control");
        assert_eq!(opened.phase, "attached");
        assert!(workspaces::is_registered(opened.workspace_handle));

        // Closing immediately removes session handle AND unregisters WorkspaceRegistration.
        let closed = close_session(opened.handle, CloseReason::Disconnect).unwrap();
        assert!(closed.closed);
        assert_eq!(closed.phase, "detached");
        assert!(!workspaces::is_registered(opened.workspace_handle));
        assert!(surface_snapshot(opened.handle).is_err());

        fixture.stop();
    }

    #[test]
    fn viewer_session_never_registers_workspace_panel_and_revocation_unbinds_controller() {
        let viewer_tok = "android_work_viewer_tok";
        let viewer_fx = LoopbackFixture::start(viewer_tok, 13);
        let viewer = open_session(viewer_fx.open_params(viewer_tok, 13, Role::Viewer, true))
            .expect("open viewer Work session");
        assert_eq!(
            viewer.workspace_handle, 0,
            "viewers must never get a WorkspaceRegistration"
        );
        close_session(viewer.handle, CloseReason::Disconnect).unwrap();
        viewer_fx.stop();

        // Server disconnect while polling must also unbind WorkspaceRegistration immediately.
        let ctrl_tok = "android_work_drop_tok";
        let ctrl_fx = LoopbackFixture::start(ctrl_tok, 14);
        let opened = open_session(ctrl_fx.open_params(ctrl_tok, 14, Role::Control, true)).unwrap();
        assert!(workspaces::is_registered(opened.workspace_handle));

        ctrl_fx.stop();

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut saw_loss = false;
        while Instant::now() < deadline {
            let poll = poll_session(opened.handle).unwrap();
            if poll.event == "connection_lost" {
                assert_eq!(poll.phase, "detached");
                assert_eq!(poll.workspace_handle, 0);
                saw_loss = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(saw_loss, "poll must detect server disconnect");
        assert!(
            !workspaces::is_registered(opened.workspace_handle),
            "server disconnect must immediately drop WorkspaceRegistration"
        );
        close_session(opened.handle, CloseReason::Revoked).unwrap();
    }

    #[test]
    fn surface_snapshot_projection_focus_input_and_release_input() {
        let token = "android_work_surface_tok";
        let fixture = LoopbackFixture::start(token, 21);
        let opened = open_session(fixture.open_params(token, 21, Role::Control, true)).unwrap();

        let snap_json = serde_json::json!({
            "revision": 3,
            "focused": { "window": 100, "incarnation": 1 },
            "present_frame_revision": 1,
            "surfaces": [
                {
                    "window": 1,
                    "incarnation": 1,
                    "kind": "monitor",
                    "x": 0,
                    "y": 0,
                    "width": 2560,
                    "height": 1440,
                    "scale_pct": 150
                },
                {
                    "window": 100,
                    "incarnation": 1,
                    "kind": "application",
                    "x": 100,
                    "y": 120,
                    "width": 1280,
                    "height": 720,
                    "scale_pct": 100
                },
                {
                    "window": 101,
                    "incarnation": 1,
                    "kind": "dialog",
                    "parent": { "window": 100, "incarnation": 1 },
                    "modal": true,
                    "x": 200,
                    "y": 220,
                    "width": 640,
                    "height": 480,
                    "scale_pct": 100
                }
            ]
        })
        .to_string();

        let projected = apply_snapshot_json(opened.handle, &snap_json).unwrap();
        assert_eq!(projected.revision, 3);
        assert_eq!(projected.surfaces.len(), 3);
        // Modal dialog owns focus per WindowController focus rules.
        assert_eq!(
            projected.focused,
            Some(SurfaceKeyDto {
                window: 101,
                incarnation: 1
            })
        );
        assert_eq!(projected.surfaces[0].kind, "monitor");
        assert_eq!(projected.surfaces[1].kind, "application");
        assert_eq!(projected.surfaces[2].kind, "dialog");
        assert!(projected.surfaces[2].modal);
        assert!(projected.surfaces[2].focused);

        // Apply a non-modal snapshot and verify focus switching + pointer/stylus + key + ReleaseInput.
        let app_snap = serde_json::json!({
            "revision": 4,
            "focused": { "window": 100, "incarnation": 1 },
            "present_frame_revision": 2,
            "surfaces": [
                {
                    "window": 1,
                    "incarnation": 1,
                    "kind": "monitor",
                    "x": 0,
                    "y": 0,
                    "width": 1920,
                    "height": 1080,
                    "scale_pct": 100
                },
                {
                    "window": 100,
                    "incarnation": 1,
                    "kind": "application",
                    "x": 0,
                    "y": 0,
                    "width": 1280,
                    "height": 720,
                    "scale_pct": 100
                }
            ]
        })
        .to_string();
        let projected = apply_snapshot_json(opened.handle, &app_snap).unwrap();
        assert_eq!(
            projected.focused,
            Some(SurfaceKeyDto {
                window: 100,
                incarnation: 1
            })
        );

        // Forward key down and touch/stylus pointer down on the focused application surface.
        assert!(send_key(opened.handle, 0x04, true).unwrap());
        assert!(
            send_pointer(
                opened.handle,
                PointerInput {
                    window_id: 100,
                    incarnation: 1,
                    view_width: 1280,
                    view_height: 720,
                    x: 320.0,
                    y: 240.0,
                    action: PointerAction::Down(1),
                },
            )
            .unwrap()
        );
        let before_release = surface_snapshot(opened.handle).unwrap();
        assert_eq!(before_release.held_input_count, 2);

        // Local ReleaseInput immediately clears all held inputs while keeping the session alive.
        let released = release_input(opened.handle).unwrap();
        assert_eq!(released.released_count, 2);
        assert_eq!(released.held_input_count, 0);
        let after_release = surface_snapshot(opened.handle).unwrap();
        assert_eq!(after_release.phase, "attached");
        assert_eq!(after_release.held_input_count, 0);
        assert!(workspaces::is_registered(opened.workspace_handle));

        // Focus switch to monitor updates projection.
        let switched = focus_surface(opened.handle, 1, 1).unwrap();
        assert_eq!(
            switched.focused,
            Some(SurfaceKeyDto {
                window: 1,
                incarnation: 1
            })
        );

        close_session(opened.handle, CloseReason::Handoff).unwrap();
        assert!(!workspaces::is_registered(opened.workspace_handle));
        fixture.stop();
    }

    fn open_webauthn_fixture(token: &str, generation: u64) -> (i64, LoopbackFixture) {
        let fixture = LoopbackFixture::start(token, generation);
        let opened = open_session(fixture.open_params(token, generation, Role::Control, false))
            .expect("open Work session");
        let snapshot = serde_json::json!({
            "revision": 1,
            "focused": { "window": 100, "incarnation": 1 },
            "present_frame_revision": 1,
            "surfaces": [{
                "window": 100,
                "incarnation": 1,
                "kind": "application",
                "x": 0,
                "y": 0,
                "width": 1280,
                "height": 720,
                "scale_pct": 100
            }]
        })
        .to_string();
        apply_snapshot_json(opened.handle, &snapshot).expect("present surface frame");
        (opened.handle, fixture)
    }

    #[test]
    fn webauthn_channel_binds_reports_sanitized_requests_and_clears_on_cancel_and_revocation() {
        let token = "android_work_webauthn_tok_1";
        let generation = 27;
        let ceremony_a = [0x6b; 16];
        let ceremony_b = [0x7c; 16];
        let ceremony_c = [0x8d; 16];
        let request_cbor = vec![0x02, 0xa2, 0x01, 0x61, 0x78, 0x02, 0x43, 0x01, 0x02, 0x03];
        let response_cbor = vec![0x00, 0xa1, 0x02, 0x41, 0x09];
        let server_id = ClientIdentity::generate().unwrap();
        let client_id = ClientIdentity::generate().unwrap();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let server_id_pem = server_id.certificate_pem().to_owned();
        let server_token = token.to_owned();
        let server_request_cbor = request_cbor.clone();
        let server_response_cbor = response_cbor.clone();
        let server_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&server_token, generation, Duration::from_secs(5))
                .expect("accept Work TLS");
            let binding = transport.receive().expect("binding request");
            assert!(binding.starts_with(b"RWBN"));
            let mut host_channel = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&server_token, generation, raw)?;
                    let (channel, reply) = verified.webauthn([0x4d; 16])?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(channel)
                })
                .expect("respond WebAuthn binding");

            // The client asserts RWWA v1 as soon as the binding is active.
            let version_raw = transport.receive().expect("client version record");
            assert_eq!(
                host_channel.open(&version_raw).unwrap(),
                WireWebAuthnRecord::version(1).unwrap()
            );

            // Two concurrent host requests: the client accepts A and rejects B Busy.
            let req_a =
                WireWebAuthnRecord::request(ceremony_a, "github.com", 30_000, &server_request_cbor)
                    .unwrap();
            let req_b =
                WireWebAuthnRecord::request(ceremony_b, "gitlab.com", 20_000, &[0x02, 0xa0])
                    .unwrap();
            transport.send(&host_channel.seal(&req_a).unwrap()).unwrap();
            transport.send(&host_channel.seal(&req_b).unwrap()).unwrap();
            let busy_raw = transport.receive().expect("Busy cancel for second request");
            assert_eq!(
                host_channel.open(&busy_raw).unwrap(),
                WireWebAuthnRecord::cancel(ceremony_b, WebAuthnCancelReason::Busy).unwrap()
            );

            // Client response A arrives authenticated and exact.
            let response_raw = transport.receive().expect("client response");
            assert_eq!(
                host_channel.open(&response_raw).unwrap(),
                WireWebAuthnRecord::response(ceremony_a, 0, &server_response_cbor).unwrap()
            );

            // A fresh request is cancelled explicitly by the user.
            let req_c =
                WireWebAuthnRecord::request(ceremony_c, "example.org", 15_000, &[0x02, 0xa0])
                    .unwrap();
            transport.send(&host_channel.seal(&req_c).unwrap()).unwrap();
            let cancel_raw = transport.receive().expect("user cancel");
            assert_eq!(
                host_channel.open(&cancel_raw).unwrap(),
                WireWebAuthnRecord::cancel(ceremony_c, WebAuthnCancelReason::UserCancelled)
                    .unwrap()
            );

            // A request pending during grant revocation is cancelled with GrantRevoked.
            let req_d =
                WireWebAuthnRecord::request([0x9e; 16], "example.net", 12_000, &[0x02, 0xa0])
                    .unwrap();
            transport.send(&host_channel.seal(&req_d).unwrap()).unwrap();
            let revoked_raw = transport.receive().expect("revocation cancel");
            assert_eq!(
                host_channel.open(&revoked_raw).unwrap(),
                WireWebAuthnRecord::cancel([0x9e; 16], WebAuthnCancelReason::GrantRevoked).unwrap()
            );
        });

        let opened = open_session(OpenParams {
            address: "127.0.0.1".into(),
            http_port: 47989,
            https_port: 47984,
            work_port: port,
            server_certificate_pem: server_id_pem,
            unique_id: client_id.unique_id().to_owned(),
            client_certificate_der: client_id.certificate_der().to_vec(),
            client_private_key_pkcs8: client_id.private_key_pkcs8().to_vec(),
            attachment_token: token.to_owned(),
            generation,
            role: Role::Control,
            scope: "1".into(),
            workspaces_offered: false,
        })
        .unwrap();
        let snapshot = serde_json::json!({
            "revision": 1,
            "focused": { "window": 100, "incarnation": 1 },
            "present_frame_revision": 1,
            "surfaces": [{
                "window": 100,
                "incarnation": 1,
                "kind": "application",
                "x": 0,
                "y": 0,
                "width": 1280,
                "height": 720,
                "scale_pct": 100
            }]
        })
        .to_string();
        apply_snapshot_json(opened.handle, &snapshot).expect("present surface frame");
        control_channel(opened.handle, r#"{"op":"begin_webauthn"}"#)
            .expect("begin WebAuthn channel");

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_bound = false;
        while Instant::now() < deadline {
            let poll = poll_session(opened.handle).unwrap();
            if poll.event == "bound" && poll.service.as_deref() == Some("webauthn") {
                saw_bound = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(saw_bound, "client must report the bound WebAuthn route");

        // Receive both concurrent requests and drain the Busy refusal to the host.
        let mut received = 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && received < 2 {
            let poll = poll_session(opened.handle).unwrap();
            if poll.event == "received" && poll.service.as_deref() == Some("webauthn") {
                received += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(received, 2, "both host requests must arrive");

        let pending = poll_web_authn(opened.handle)
            .unwrap()
            .expect("pending request");
        assert_eq!(pending.event, "request");
        assert_eq!(pending.rp_id.as_deref(), Some("github.com"));
        assert_eq!(pending.timeout_ms, Some(30_000));
        assert_eq!(
            base64_decode(&pending.ceremony_id).unwrap(),
            ceremony_a.to_vec()
        );
        assert_eq!(
            base64_decode(pending.cbor_b64.as_deref().unwrap()).unwrap(),
            request_cbor
        );
        let debug = format!("{pending:?}");
        assert!(!debug.contains(pending.cbor_b64.as_deref().unwrap()));

        assert!(respond_web_authn(opened.handle, &ceremony_a, &response_cbor).unwrap());
        assert!(poll_web_authn(opened.handle).unwrap().is_none());
        assert!(respond_web_authn(opened.handle, &ceremony_a, &response_cbor).is_err());

        // Receive request C and cancel it explicitly (idempotent follow-up).
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_c = false;
        while Instant::now() < deadline {
            let poll = poll_session(opened.handle).unwrap();
            if poll.event == "received" && poll.service.as_deref() == Some("webauthn") {
                saw_c = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(saw_c, "request C must arrive");
        let pending_c = poll_web_authn(opened.handle).unwrap().expect("pending C");
        assert_eq!(
            base64_decode(&pending_c.ceremony_id).unwrap(),
            ceremony_c.to_vec()
        );
        assert!(cancel_web_authn(opened.handle, &ceremony_c).unwrap());
        assert!(poll_web_authn(opened.handle).unwrap().is_none());
        assert!(!cancel_web_authn(opened.handle, &ceremony_c).unwrap());

        // Receive request D, then revoke the grant via session teardown.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_d = false;
        while Instant::now() < deadline {
            let poll = poll_session(opened.handle).unwrap();
            if poll.event == "received" && poll.service.as_deref() == Some("webauthn") {
                saw_d = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(saw_d, "request D must arrive");
        let pending_d = poll_web_authn(opened.handle).unwrap().expect("pending D");
        assert_eq!(
            base64_decode(&pending_d.ceremony_id).unwrap(),
            vec![0x9e; 16]
        );
        let report = close_session(opened.handle, CloseReason::Revoked).unwrap();
        assert!(report.closed);
        assert!(poll_web_authn(opened.handle).is_err());
        server_thread.join().expect("server thread");
    }

    #[test]
    fn webauthn_validation_rejects_bad_inputs_and_never_logs_payloads() {
        let token = "android_work_webauthn_tok_2";
        let (handle, fixture) = open_webauthn_fixture(token, 28);
        assert!(respond_web_authn(handle, &[0; 16], &[0x00]).is_err());
        assert!(respond_web_authn(handle, &[1; 15], &[0x00]).is_err());
        assert!(respond_web_authn(handle, &[1; 16], &[0x00]).is_err());
        assert!(cancel_web_authn(handle, &[0; 16]).is_err());
        assert!(poll_web_authn(handle).unwrap().is_none());

        // Inject a pending request to exercise oversized/empty responses and zeroization.
        let secret_cbor = vec![0x02, 0xde, 0xad, 0xbe, 0xef];
        SESSIONS
            .with(handle, |state| {
                state.web_authn_pending = Some(PendingWebAuthn {
                    ceremony_id: [0x55; 16],
                    rp_id: "github.com".into(),
                    timeout_ms: 30_000,
                    cbor: secret_cbor.clone(),
                });
                assert!(!format!("{:?}", state.web_authn_pending).contains("deadbeef"));
            })
            .unwrap();
        assert!(respond_web_authn(handle, &[0x55; 16], &[]).is_err());
        let oversized = vec![0u8; MAX_WEBAUTHN_PAYLOAD + 1];
        assert!(respond_web_authn(handle, &[0x55; 16], &oversized).is_err());
        let pending = poll_web_authn(handle).unwrap().unwrap();
        assert_eq!(
            base64_decode(pending.cbor_b64.as_deref().unwrap()).unwrap(),
            secret_cbor
        );
        // Explicit cancel clears the staged slot.
        assert!(cancel_web_authn(handle, &[0x55; 16]).unwrap());
        SESSIONS
            .with(handle, |state| {
                assert!(state.web_authn_pending.is_none());
                assert!(state.web_authn_cancel.is_none());
            })
            .unwrap();
        close_session(handle, CloseReason::Disconnect).unwrap();
        fixture.stop();
    }

    #[test]
    fn capabilities_gate_wheel_pen_tablet_clipboard_image_and_text_limits() {
        let token = "android_work_caps_tok";
        let fixture = LoopbackFixture::start(token, 30);
        let opened = open_session(fixture.open_params(token, 30, Role::Control, false)).unwrap();
        let mut caps = WorkstationCapabilities::default();
        let sample = PenSample {
            x: 10,
            y: 10,
            pressure: 512,
            tilt_x: 0,
            tilt_y: 0,
            buttons: 0x04,
            flags: 0x01,
        };

        // Without host capabilities or the Tablet grant, additive input paths fail closed.
        assert!(send_wheel(opened.handle, 1, 1, 10, 10, 0, 1).is_err());
        assert!(send_pen(opened.handle, 1, 1, sample).is_err());
        assert!(!release_pen(opened.handle).unwrap());

        caps.wheel_input = true;
        caps.pen_input = true;
        caps.clipboard_image = true;
        set_capabilities(opened.handle, caps, false).unwrap();
        let err = send_pen(opened.handle, 1, 1, sample).unwrap_err();
        assert!(err.contains("Tablet"));
        set_capabilities(opened.handle, caps, true).unwrap();
        // Capability + grant pass local gating; without a matching focused surface and bound input
        // route it still refuses cleanly.
        assert!(send_pen(opened.handle, 1, 1, sample).is_err());
        assert!(
            send_pen(
                opened.handle,
                1,
                1,
                PenSample {
                    pressure: 1025,
                    ..sample
                }
            )
            .is_err()
        );
        assert!(send_wheel(opened.handle, 1, 1, 10, 10, 0, 1).is_err());

        // Incoming RGBA images are gated by capability + read grant, drained once and wiped.
        SESSIONS
            .with(opened.handle, |state| {
                state.clipboard_access.read = true;
                state.incoming_clipboard_image = Some(QueuedClipboardImage {
                    revision: 4,
                    width: 2,
                    height: 1,
                    rgba: vec![0xAB; 8],
                });
            })
            .unwrap();
        let meta = peek_clipboard_image(opened.handle).unwrap().unwrap();
        assert_eq!(meta.width, 2);
        assert_eq!(meta.height, 1);
        assert_eq!(meta.length, 8);
        let mut too_small = [0u8; 4];
        assert!(drain_clipboard_image(opened.handle, &mut too_small).is_err());
        let mut out = [0u8; 8];
        let drained = drain_clipboard_image(opened.handle, &mut out)
            .unwrap()
            .unwrap();
        assert_eq!(drained.revision, 4);
        assert_eq!(out, [0xAB; 8]);
        assert!(peek_clipboard_image(opened.handle).unwrap().is_none());

        // Unsupported capability never returns a queued image and clears it.
        caps.clipboard_image = false;
        set_capabilities(opened.handle, caps, true).unwrap();
        SESSIONS
            .with(opened.handle, |state| {
                state.incoming_clipboard_image = Some(QueuedClipboardImage {
                    revision: 5,
                    width: 1,
                    height: 1,
                    rgba: vec![1, 2, 3, 4],
                });
            })
            .unwrap();
        assert!(peek_clipboard_image(opened.handle).unwrap().is_none());
        SESSIONS
            .with(opened.handle, |state| {
                assert!(state.incoming_clipboard_image.is_none());
            })
            .unwrap();

        // Full clipboard text up to 1 MiB validates; over the protocol limit fails first and a
        // large (over the old 8 KiB cap) valid text reaches the missing route check instead.
        SESSIONS
            .with(opened.handle, |state| {
                state.clipboard_access.write = true;
                let over = copy_clipboard_text_locked(state, "a".repeat(1024 * 1024)).unwrap_err();
                assert!(over.contains("size limit") || over.contains("1 MiB"));
                let large = copy_clipboard_text_locked(state, "w".repeat(200_000)).unwrap_err();
                assert!(large.contains("route is not active"));
            })
            .unwrap();

        // Direct file requests require a live staging path and matching direction before any send.
        let tmp = std::env::temp_dir().join(format!(
            "nightjar-android-work-file-gate-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let staging = tmp.join("stage.part");
        std::fs::File::create(&staging).unwrap();
        let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let err = begin_direct_file(
            opened.handle,
            1,
            "download",
            3,
            11,
            2,
            11,
            0,
            sha,
            7,
            staging.to_str().unwrap(),
            "file.txt",
        )
        .unwrap_err();
        assert!(err.contains("download"));
        let err = begin_direct_file(
            opened.handle,
            1,
            "sideways",
            3,
            11,
            2,
            11,
            0,
            sha,
            7,
            staging.to_str().unwrap(),
            "file.txt",
        )
        .unwrap_err();
        assert!(err.contains("direction"));
        assert!(begin_resume_file(opened.handle, 99).is_err());
        assert!(poll_file_event(opened.handle).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&tmp);

        close_session(opened.handle, CloseReason::Disconnect).unwrap();
        fixture.stop();
    }

    #[test]
    fn jlong_id_u64_preserves_high_bit_unsigned_ids_and_rejects_zero() {
        assert!(jlong_id_u64(0, "id").is_err());
        for expected in [1u64, 42, (1u64 << 63), (1u64 << 63) + 1, u64::MAX] {
            let as_jlong = expected as jlong;
            assert_eq!(jlong_id_u64(as_jlong, "id").unwrap(), expected);
        }
        // Negative Java long values must NEVER fail opaque ID conversion when bit 63 is set.
        assert_eq!(jlong_id_u64(i64::MIN, "share").unwrap(), 1u64 << 63);
        assert_eq!(jlong_id_u64(-1, "source").unwrap(), u64::MAX);
    }

    #[test]
    fn drain_clipboard_image_json_envelope_is_flat_and_handles_errors() {
        let token = "android_work_clip_img_env";
        let fixture = LoopbackFixture::start(token, 41);
        let opened = open_session(fixture.open_params(token, 41, Role::Control, false)).unwrap();
        let caps = WorkstationCapabilities {
            clipboard_image: true,
            ..Default::default()
        };
        set_capabilities(opened.handle, caps, false).unwrap();

        SESSIONS
            .with(opened.handle, |state| {
                state.clipboard_access.read = true;
                state.incoming_clipboard_image = Some(QueuedClipboardImage {
                    revision: 12,
                    width: 2,
                    height: 2,
                    rgba: vec![0x5A; 16],
                });
            })
            .unwrap();

        // Missing buffer returns an error envelope (never null).
        let missing = drain_clipboard_image_envelope(opened.handle, None, |_| true);
        let missing_json: serde_json::Value = serde_json::from_str(&missing).unwrap();
        assert!(missing_json.get("error").is_some());
        assert!(missing_json.get("ok").is_none());

        // Undersized buffer returns an error envelope and preserves the queued image.
        let small = drain_clipboard_image_envelope(opened.handle, Some(8), |_| true);
        let small_json: serde_json::Value = serde_json::from_str(&small).unwrap();
        assert!(small_json.get("error").is_some());

        // Valid buffer returns a flat {"ok":{"revision":12,"width":2,"height":2,"length":16}}.
        let mut copied = Vec::new();
        let drained = drain_clipboard_image_envelope(opened.handle, Some(16), |bytes| {
            copied.extend_from_slice(bytes);
            true
        });
        let parsed: serde_json::Value = serde_json::from_str(&drained).unwrap();
        assert_eq!(copied, vec![0x5A; 16]);
        let ok = parsed
            .get("ok")
            .and_then(|v| v.as_object())
            .expect("flat ok object");
        assert!(
            ok.get("Ok").is_none(),
            "envelope must never nest Result::Ok"
        );
        assert_eq!(ok.get("revision").and_then(|v| v.as_u64()), Some(12));
        assert_eq!(ok.get("width").and_then(|v| v.as_u64()), Some(2));
        assert_eq!(ok.get("height").and_then(|v| v.as_u64()), Some(2));
        assert_eq!(ok.get("length").and_then(|v| v.as_u64()), Some(16));

        // Second drain returns {"ok":null}.
        let empty = drain_clipboard_image_envelope(opened.handle, Some(16), |_| true);
        let empty_json: serde_json::Value = serde_json::from_str(&empty).unwrap();
        assert_eq!(empty_json.get("ok"), Some(&serde_json::Value::Null));

        close_session(opened.handle, CloseReason::Disconnect).unwrap();
        fixture.stop();
    }

    #[test]
    fn cjk_clipboard_text_above_1mib_utf8_within_utf16_limit_validates() {
        let token = "android_work_cjk_clip";
        let fixture = LoopbackFixture::start(token, 42);
        let opened = open_session(fixture.open_params(token, 42, Role::Control, false)).unwrap();

        // 400_000 CJK chars = 1_200_000 UTF-8 bytes (> 1 MiB) but 800_002 UTF-16 bytes (<= 1 MiB).
        let cjk = "漢".repeat(400_000);
        assert!(cjk.len() > 1024 * 1024);
        SESSIONS
            .with(opened.handle, |state| {
                state.clipboard_access.write = true;
                let err = copy_clipboard_text_locked(state, cjk).unwrap_err();
                assert!(
                    err.contains("route is not active"),
                    "valid UTF-16 CJK text should pass validation, got: {err}"
                );
            })
            .unwrap();

        // 524_288 ASCII chars = 1_048_578 UTF-16 bytes including NUL (> 1 MiB) must fail validation.
        let over_utf16 = "a".repeat(524_288);
        SESSIONS
            .with(opened.handle, |state| {
                state.clipboard_access.write = true;
                let err = copy_clipboard_text_locked(state, over_utf16).unwrap_err();
                assert!(err.contains("1 MiB") || err.contains("invalid"));
            })
            .unwrap();

        close_session(opened.handle, CloseReason::Disconnect).unwrap();
        fixture.stop();
    }

    #[test]
    fn microphone_capability_withdrawal_stops_capture_and_rejects_pcm() {
        let token = "android_work_mic_cap";
        let fixture = LoopbackFixture::start(token, 43);
        let opened = open_session(fixture.open_params(token, 43, Role::Control, false)).unwrap();
        let pcm = vec![0i16; AudioDirection::Microphone.samples()];

        assert!(send_microphone_pcm(opened.handle, &pcm).is_err());

        let mut caps = WorkstationCapabilities {
            microphone: true,
            ..Default::default()
        };
        set_capabilities(opened.handle, caps, false).unwrap();
        SESSIONS
            .with(opened.handle, |state| {
                state.audio_mic_enabled = true;
            })
            .unwrap();
        // Capability + enabled pass local gate and reach missing route error.
        let err = send_microphone_pcm(opened.handle, &pcm).unwrap_err();
        assert!(err.contains("route is not active"));

        // Withdrawing capability clears audio_mic_enabled immediately and refuses PCM.
        caps.microphone = false;
        set_capabilities(opened.handle, caps, false).unwrap();
        let err = send_microphone_pcm(opened.handle, &pcm).unwrap_err();
        assert!(err.contains("not enabled"));
        SESSIONS
            .with(opened.handle, |state| {
                assert!(!state.audio_mic_enabled);
            })
            .unwrap();

        close_session(opened.handle, CloseReason::Disconnect).unwrap();
        fixture.stop();
    }

    #[test]
    fn clipboard_file_destination_and_image_bounds_are_enforced() {
        let token = "android_work_clip_file_rules";
        let fixture = LoopbackFixture::start(token, 44);
        let opened = open_session(fixture.open_params(token, 44, Role::Control, false)).unwrap();
        let empty_sha = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

        // Download requires destination == source; upload requires destination == 1.
        let err = begin_clipboard_file(
            opened.handle,
            1,
            "download",
            10,
            20,
            1,
            21,
            0,
            empty_sha,
            "/nonexistent",
            "a.txt",
        )
        .unwrap_err();
        assert!(err.contains("destination"));

        let err = begin_clipboard_file(
            opened.handle,
            2,
            "upload",
            10,
            20,
            1,
            2,
            0,
            empty_sha,
            "/nonexistent",
            "a.txt",
        )
        .unwrap_err();
        assert!(err.contains("destination"));

        // Image bounds reject > 32 MiB and > 16384 dimensions before copying.
        assert!(expected_clipboard_image_len(0, 1).is_err());
        assert!(expected_clipboard_image_len(16_385, 1).is_err());
        assert!(expected_clipboard_image_len(4096, 4096).is_err());
        assert_eq!(
            expected_clipboard_image_len(2048, 2048).unwrap(),
            16 * 1024 * 1024
        );

        close_session(opened.handle, CloseReason::Disconnect).unwrap();
        fixture.stop();
    }

    fn build_encrypted_rwvd_idr(
        generation: u64,
        window: u64,
        incarnation: u64,
        key: &[u8; 16],
        frame_num: u32,
        seq_start: u16,
    ) -> Vec<u8> {
        const PACKET_SIZE: usize = 1392;
        const SLICE: usize = PACKET_SIZE - 16;
        let payload: [u8; 25] = [
            0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1f, 0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80, 0, 0, 0, 1,
            0x65, 0x88, 0x84, 0x21, 0xa0,
        ];
        let mut data = vec![1, 0, 0, 2]; // FrameType::Idr = 2
        let total = payload.len() + 8;
        let last = if total.is_multiple_of(SLICE) {
            SLICE
        } else {
            total % SLICE
        };
        data.extend_from_slice(&(last as u16).to_le_bytes());
        data.extend_from_slice(&[0, 0]);
        data.extend_from_slice(&payload);

        let mut pkt = vec![0u8; PACKET_SIZE + 16];
        pkt[0] = 0x90;
        pkt[2..4].copy_from_slice(&seq_start.to_be_bytes());
        pkt[4..8].copy_from_slice(&(frame_num * 1500).to_be_bytes());
        pkt[16..20].copy_from_slice(&(0u32).to_le_bytes());
        pkt[20..24].copy_from_slice(&frame_num.to_le_bytes());
        pkt[24] = 1 | 4 | 2; // single packet frame (start + end)
        pkt[26] = 0x10;
        let info: u32 = 1 << 22; // shard 0 of 1, 0% FEC
        pkt[28..32].copy_from_slice(&info.to_le_bytes());
        pkt[32..32 + data.len()].copy_from_slice(&data);

        let mut iv = [0u8; 12];
        iv[..8].copy_from_slice(&u64::from(seq_start).to_le_bytes());
        let gcm = nightjar_core::crypto::Gcm::new(key);
        let tag = gcm.seal_in_place(&iv, &mut pkt).unwrap();
        let mut datagram = Vec::with_capacity(32 + 12 + 4 + 16 + pkt.len());
        datagram.extend_from_slice(b"RWVD");
        datagram.extend_from_slice(&[1, 0, 0, 0]);
        datagram.extend_from_slice(&generation.to_le_bytes());
        datagram.extend_from_slice(&window.to_le_bytes());
        datagram.extend_from_slice(&incarnation.to_le_bytes());
        datagram.extend_from_slice(&iv);
        datagram.extend_from_slice(&1u32.to_le_bytes());
        datagram.extend_from_slice(&tag);
        datagram.extend_from_slice(&pkt);
        datagram
    }

    #[test]
    fn loopback_tls_video_input_multiplexed_reconnect_and_revocation() {
        let token = "android_work_full_loopback";
        let generation = 55u64;
        let window_id = (1u64 << 63) + 77;
        let incarnation = (1u64 << 63) + 3;
        let share_id = (1u64 << 63) + 9;
        let source_id = (1u64 << 63) + 19;
        let version_id = (1u64 << 63) + 5;
        let policy_rev = (1u64 << 63) + 11;
        let empty_sha_hex = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let empty_sha = parse_sha256_hex(empty_sha_hex).unwrap();
        let upload_bytes = b"workstation-payload-bytes";
        let upload_sha_hex = "a579fd887a6a5dfd778224515a5051bd47d912c450954bf32feee71f49b1f010";
        let upload_sha = parse_sha256_hex(upload_sha_hex).unwrap();

        let server_id = ClientIdentity::generate().unwrap();
        let client_id = ClientIdentity::generate().unwrap();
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
        let port1 = server1.port();
        let port2 = server2.port();
        let server_pem = server_id.certificate_pem().to_owned();
        let tok1 = token.to_owned();
        let tok2 = "android_work_full_loopback_2".to_owned();

        let track = nightjar_core::work_video::Track {
            window: window_id,
            incarnation,
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
            video_width: 1280,
            video_height: 720,
            scale_pct: 100,
            format: 0x0001, // H.264
            colorspace: 0,
            hdr: false,
            packing: 0,
            full_range: false,
            base: 100,
        };
        let empty_file = WorkFile {
            direction: FileDirection::Download,
            share: share_id,
            source: source_id,
            version: version_id,
            destination: source_id,
            size: 0,
            sha256: empty_sha,
        };
        let upload_file = WorkFile {
            direction: FileDirection::Upload,
            share: share_id,
            source: source_id + 1,
            version: version_id,
            destination: source_id + 2,
            size: upload_bytes.len() as u64,
            sha256: upload_sha,
        };

        let srv1_thread = std::thread::spawn(move || {
            let mut transport = server1
                .accept_transport(&tok1, generation, Duration::from_secs(5))
                .expect("accept conn 1");

            // 1. RWBN kind 5 video negotiation.
            let raw = transport.receive().expect("rwbn video 1");
            assert_eq!(&raw[..4], b"RWBN");
            assert_eq!(raw[5], 5);
            let streams = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&tok1, generation, raw)?;
                    let (streams, reply) = verified.video([0x11; 16], &[track], &[], None)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(streams)
                })
                .expect("video bind 1");
            let key1: [u8; 16] = *streams[0].key;

            // Send first encrypted IDR RWVD packet.
            let rwvd1 = build_encrypted_rwvd_idr(generation, window_id, incarnation, &key1, 1, 1);
            transport.send(&rwvd1).unwrap();

            // 2. Client negotiates BeginInput after renderer confirms presentation.
            let raw = transport.receive().expect("rwbn input");
            assert_eq!(&raw[..4], b"RWBN");
            let mut input_ch = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&tok1, generation, raw)?;
                    let (ch, reply) = verified.input([0x22; 16])?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(ch)
                })
                .expect("input bind");

            // Receive one authenticated key event over RWIP.
            let key_raw = transport.receive().expect("rwip key");
            assert_eq!(&key_raw[..4], b"RWIP");
            assert!(input_ch.open(&key_raw).is_ok());

            // 3. Client negotiates Playback audio and Clipboard (with files_read/write).
            let _raw = transport.receive().expect("rwbn playback");
            let mut audio_ch = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&tok1, generation, raw)?;
                    let (ch, reply) = verified.audio([0x33; 16])?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(ch)
                })
                .expect("audio bind");

            let _raw = transport.receive().expect("rwbn clipboard");
            let mut clip_ch = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&tok1, generation, raw)?;
                    let access = ClipboardAccess {
                        read: true,
                        write: true,
                        files_read: true,
                        files_write: true,
                    };
                    let (ch, reply) = verified.clipboard([0x44; 16], access)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(ch)
                })
                .expect("clipboard bind");

            // Multiplex audio block + clipboard file offer + RWVD frame!
            let block = AudioBlock::new(AudioDirection::Playback, &vec![42i16; 480]).unwrap();
            transport.send(&audio_ch.seal(&block).unwrap()).unwrap();
            let offer = ClipboardItem::Files(vec![ClipboardFileEntry {
                share: share_id,
                source: source_id,
                version: version_id,
                size: 0,
                sha256: empty_sha,
                name: "empty.txt".to_owned(),
            }]);
            transport.send(&clip_ch.seal(&offer).unwrap()).unwrap();

            // 4. Client initiates RWBN kind 7 empty clipboard download while RWVD arrives
            // concurrently (proves H2 demux never aborts pending file replies!).
            let raw = transport.receive().expect("rwbn kind 7");
            assert_eq!(&raw[..4], b"RWBN");
            assert_eq!(raw[5], 7);
            let rwvd_mid =
                build_encrypted_rwvd_idr(generation, window_id, incarnation, &key1, 2, 2);
            transport.send(&rwvd_mid).unwrap();
            let mut empty_dl_ch = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&tok1, generation, raw)?;
                    let (_, ch, reply) = verified.file([0x66; 16], empty_file, false)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(ch)
                })
                .expect("kind 7 empty download bind");
            // H4: client immediately sends RWFT Finish for 0-byte download!
            let finish_raw = transport.receive().expect("empty download finish");
            assert_eq!(&finish_raw[..4], b"RWFT");
            assert!(empty_dl_ch.open(&finish_raw).is_ok());

            // 5. Client triggers RequestKeyframe -> stops Input (RWST) + sends RWBN kind 5 rev 2!
            let stop_raw = transport.receive().expect("rwst input");
            assert_eq!(&stop_raw[..4], b"RWST");
            let raw = transport.receive().expect("rwbn video keyframe");
            assert_eq!(&raw[..4], b"RWBN");
            assert_eq!(raw[5], 5);
            let mut track2 = track;
            track2.incarnation = incarnation + 1;
            let streams2 = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&tok1, generation, raw)?;
                    let (streams, reply) = verified.video([0x55; 16], &[track2], &[], None)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(streams)
                })
                .expect("video keyframe rebind");
            let key2: [u8; 16] = *streams2[0].key;
            let rwvd2 =
                build_encrypted_rwvd_idr(generation, window_id, incarnation + 1, &key2, 1, 3);
            transport.send(&rwvd2).unwrap();

            // Installing the new video lease retires Playback and Clipboard routes cleanly (2 RWSTs).
            let rwst_a = transport.receive().expect("rwst retired route 1");
            assert_eq!(&rwst_a[..4], b"RWST");
            let rwst_b = transport.receive().expect("rwst retired route 2");
            assert_eq!(&rwst_b[..4], b"RWST");

            // 6. Client starts RWBN kind 11 upload; server accepts and receives first RWFT chunk,
            // then drops connection so transfer becomes Resumable.
            let raw = transport.receive().expect("rwbn kind 11 upload");
            assert_eq!(&raw[..4], b"RWBN");
            assert_eq!(raw[5], 11);
            let mut ul_ch = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&tok1, generation, raw)?;
                    let (_, ch, reply) =
                        verified.direct_file([0x77; 16], upload_file, policy_rev)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(ch)
                })
                .expect("kind 11 upload bind");
            let data_raw = transport.receive().expect("upload chunk 1");
            assert_eq!(&data_raw[..4], b"RWFT");
            assert!(ul_ch.open(&data_raw).is_ok());
            // Drop socket abruptly to trigger connection loss.
            transport.close();
        });

        let srv2_tok = tok2.clone();
        let srv2_thread = std::thread::spawn(move || {
            let mut transport = server2
                .accept_transport(&srv2_tok, generation, Duration::from_secs(5))
                .expect("accept conn 2");
            // Client must renegotiate video AND can resume transfer with RWBN kind 8.
            let raw = transport.receive().expect("rwbn video after reconnect");
            assert_eq!(&raw[..4], b"RWBN");
            assert_eq!(raw[5], 5);
            let streams = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&srv2_tok, generation, raw)?;
                    let (streams, reply) = verified.video([0x88; 16], &[track], &[], None)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(streams)
                })
                .expect("video bind after reconnect");
            let key3: [u8; 16] = *streams[0].key;
            let rwvd = build_encrypted_rwvd_idr(generation, window_id, incarnation, &key3, 1, 1);
            transport.send(&rwvd).unwrap();

            // Client resumes the upload transfer via RWBN kind 8.
            let raw = transport.receive().expect("rwbn kind 8 resume");
            assert_eq!(&raw[..4], b"RWBN");
            assert_eq!(raw[5], 8);
            let _ = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&srv2_tok, generation, raw)?;
                    let (_, ch, reply) = verified.file([0x99; 16], upload_file, true)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(ch)
                })
                .expect("kind 8 resume bind");
            // Receive resumed chunk, then wait for client revocation close.
            let _ = transport.receive();
            let _ = transport.receive();
        });

        let opened = open_session(OpenParams {
            address: "127.0.0.1".into(),
            http_port: 47989,
            https_port: 47984,
            work_port: port1,
            server_certificate_pem: server_pem,
            unique_id: client_id.unique_id().to_owned(),
            client_certificate_der: client_id.certificate_der().to_vec(),
            client_private_key_pkcs8: client_id.private_key_pkcs8().to_vec(),
            attachment_token: token.to_owned(),
            generation,
            role: Role::Control,
            scope: "1".into(),
            workspaces_offered: false,
        })
        .unwrap();

        let caps = WorkstationCapabilities {
            files_download: true,
            wheel_input: true,
            ..Default::default()
        };
        set_capabilities(opened.handle, caps, false).unwrap();

        // 1. Negotiate RWBN kind 5 video.
        begin_video(opened.handle, false).expect("begin video");
        let poll_until = |handle: i64, want_event: &str| {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut seen = Vec::new();
            while Instant::now() < deadline {
                let p = poll_session(handle).unwrap();
                if p.event == want_event {
                    return p;
                }
                if p.event != "none" {
                    seen.push(format!("{}:{:?}", p.event, p.service));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("timed out waiting for poll event {want_event}; seen={seen:?}");
        };
        let bound = poll_until(opened.handle, "video_bound");
        assert_eq!(bound.service.as_deref(), Some("video"));

        // Receive first RWVD IDR frame.
        poll_until(opened.handle, "video");
        let meta = peek_video_frame(opened.handle)
            .unwrap()
            .expect("queued idr");
        assert_eq!(meta.window, window_id);
        assert_eq!(meta.incarnation, incarnation);
        assert!(meta.idr);
        let mut frame_buf = vec![0u8; meta.length];
        let drained = drain_video_frame(opened.handle, &mut frame_buf)
            .unwrap()
            .expect("drained idr");
        assert_eq!(drained.revision, meta.revision);

        // B1: BeginInput and send_key MUST be refused until renderer confirms frame presentation!
        let begin_input_cmd = serde_json::json!({
            "op": "begin_input",
            "window": window_id,
            "incarnation": incarnation
        })
        .to_string();
        assert!(control_channel(opened.handle, &begin_input_cmd).is_err());
        assert!(send_key(opened.handle, 0x04, true).is_err());

        // Confirm rendered presentation receipt -> BeginInput and send_key succeed!
        let confirm_cmd = serde_json::json!({
            "op": "confirm_video_presented",
            "window": window_id,
            "incarnation": incarnation,
            "revision": drained.revision
        })
        .to_string();
        let snap = control_channel(opened.handle, &confirm_cmd).expect("confirm presentation");
        assert!(snap.video_live);
        assert!(snap.surfaces[0].presented);

        control_channel(opened.handle, &begin_input_cmd).expect("begin input after render");
        let bound_in = poll_until(opened.handle, "bound");
        assert_eq!(bound_in.service.as_deref(), Some("input"));
        assert!(send_key(opened.handle, 0x04, true).unwrap());

        // 3. Negotiate playback audio + clipboard with file read/write.
        control_channel(
            opened.handle,
            r#"{"op":"begin_audio","direction":"playback"}"#,
        )
        .unwrap();
        assert_eq!(
            poll_until(opened.handle, "bound").service.as_deref(),
            Some("playback")
        );

        control_channel(
            opened.handle,
            r#"{"op":"begin_clipboard","read":true,"write":true,"files_read":true,"files_write":true}"#,
        )
        .unwrap();
        assert_eq!(
            poll_until(opened.handle, "bound").service.as_deref(),
            Some("clipboard")
        );

        // Drain multiplexed playback audio + clipboard file offer.
        let mut got_audio = false;
        let mut got_offer = None;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && (!got_audio || got_offer.is_none()) {
            let _ = poll_session(opened.handle).unwrap();
            let mut pcm = [0i16; 480];
            if drain_audio_block(opened.handle, &mut pcm).unwrap() == 480 {
                assert_eq!(pcm[0], 42);
                got_audio = true;
            }
            if got_offer.is_none() {
                got_offer = poll_clipboard_file_offer(opened.handle).unwrap();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(got_audio, "playback audio block must arrive");
        let offer = got_offer.expect("clipboard file offer must be preserved (H3)");
        assert_eq!(offer.entries.len(), 1);
        assert_eq!(offer.entries[0].share, share_id);
        assert_eq!(offer.entries[0].source, source_id);
        assert_eq!(offer.entries[0].name, "empty.txt");

        // 4. Start RWBN kind 7 empty clipboard download while RWVD arrives concurrently (H2 + H3 + H4)!
        let tmp =
            std::env::temp_dir().join(format!("nightjar-android-loopback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let empty_stage = tmp.join("empty.part");
        std::fs::File::create(&empty_stage).unwrap();
        let ul_stage = tmp.join("upload.bin");
        std::fs::write(&ul_stage, upload_bytes).unwrap();

        let dl_id = (1u64 << 63) + 1;
        begin_clipboard_file(
            opened.handle,
            dl_id,
            "download",
            share_id,
            source_id,
            version_id,
            source_id,
            0,
            empty_sha_hex,
            empty_stage.to_str().unwrap(),
            "empty.txt",
        )
        .expect("begin kind 7 empty download");

        // Interleaved RWVD arrives BEFORE RWBN kind 7 reply: must NOT abort pending file!
        let mut saw_video = false;
        let mut saw_file_active = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && (!saw_video || !saw_file_active) {
            let p = poll_session(opened.handle).unwrap();
            if p.event == "video" {
                saw_video = true;
            }
            while let Some(ev) = poll_file_event(opened.handle).unwrap() {
                assert_ne!(
                    ev.state, "failed",
                    "RWVD must never abort pending file transfer"
                );
                if ev.id == dl_id && ev.state == "active" {
                    saw_file_active = true;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(saw_video, "interleaved RWVD must still be delivered");
        assert!(
            saw_file_active,
            "kind 7 empty download must accept and send Finish"
        );

        // Mark empty download done locally so we can exercise RequestKeyframe + direct upload.
        SESSIONS
            .with(opened.handle, |state| {
                if let Some(entry) = state.file_transfers.get_mut(&dl_id) {
                    assert_eq!(entry.phase, ManagedFilePhase::AwaitingCommit);
                    entry.phase = ManagedFilePhase::Done;
                    entry.transfer = None;
                }
            })
            .unwrap();

        // 5. Real RequestKeyframe stops input and sends RWBN kind 5 rev 2 over wire!
        control_channel(opened.handle, r#"{"op":"request_keyframe"}"#).unwrap();
        poll_until(opened.handle, "video_bound");
        poll_until(opened.handle, "video");
        let kf_meta = peek_video_frame(opened.handle)
            .unwrap()
            .expect("keyframe idr");
        assert_eq!(kf_meta.incarnation, incarnation + 1);
        let mut kf_buf = vec![0u8; kf_meta.length];
        drain_video_frame(opened.handle, &mut kf_buf).unwrap();

        // 6. Direct RWBN kind 11 upload -> server disconnects -> transfer becomes Resumable.
        let ul_id = (1u64 << 63) + 2;
        begin_direct_file(
            opened.handle,
            ul_id,
            "upload",
            share_id,
            source_id + 1,
            version_id,
            source_id + 2,
            upload_bytes.len() as u64,
            upload_sha_hex,
            policy_rev,
            ul_stage.to_str().unwrap(),
            "upload.bin",
        )
        .expect("begin direct upload");

        // Wait for connection_lost after upload chunk 1.
        poll_until(opened.handle, "connection_lost");
        let mut saw_resumable = false;
        while let Some(ev) = poll_file_event(opened.handle).unwrap() {
            if ev.id == ul_id && ev.state == "resumable" {
                saw_resumable = true;
            }
        }
        assert!(
            saw_resumable,
            "upload must transition to resumable on disconnect"
        );

        // 7. Reconnect on conn 2: B4 guarantees ZERO stale surfaces or presented frames!
        reconnect_session(opened.handle, port2, &tok2, generation, "control", "1")
            .expect("reconnect session");
        let after_reconnect = surface_snapshot(opened.handle).unwrap();
        assert!(!after_reconnect.video_live);
        assert!(
            after_reconnect.surfaces.is_empty(),
            "reconnect must never replay stale snapshot or presentation"
        );
        assert_eq!(
            after_reconnect.active_transfers, 1,
            "only the eligible resumable transfer should survive reconnect"
        );

        // Renegotiate video cleanly after reconnect.
        begin_video(opened.handle, false).expect("begin video after reconnect");
        poll_until(opened.handle, "video_bound");
        poll_until(opened.handle, "video");

        // Resume upload via RWBN kind 8; must stay negotiating until host replies.
        begin_resume_file(opened.handle, ul_id).expect("begin resume");
        let mut saw_negotiating = false;
        let mut saw_resumed_active = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !saw_resumed_active {
            let _ = poll_session(opened.handle).unwrap();
            while let Some(ev) = poll_file_event(opened.handle).unwrap() {
                if ev.id == ul_id && ev.state == "negotiating" {
                    saw_negotiating = true;
                }
                if ev.id == ul_id && ev.state == "active" {
                    saw_resumed_active = true;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(saw_negotiating);
        assert!(saw_resumed_active);

        // 8. Revocation tears down everything cleanly.
        let report = close_session(opened.handle, CloseReason::Revoked).unwrap();
        assert!(report.closed);
        assert!(surface_snapshot(opened.handle).is_err());

        srv1_thread.join().expect("server 1");
        srv2_thread.join().expect("server 2");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn cancel_active_transfer_retires_host_transport_while_resumable_stays_connected() {
        let token = "android_work_cancel_active";
        let fixture = LoopbackFixture::start(token, 46);
        let opened = open_session(fixture.open_params(token, 46, Role::Control, false)).unwrap();
        let file = WorkFile {
            direction: FileDirection::Download,
            share: 10,
            source: 20,
            version: 1,
            destination: 20,
            size: 100,
            sha256: [0x11; 32],
        };

        // Cancelling a non-active (Resumable) transfer keeps live channels intact.
        SESSIONS
            .with(opened.handle, |state| {
                state.file_transfers.insert(
                    1,
                    ManagedFile {
                        id: 1,
                        name: "paused.bin".to_owned(),
                        direction: FileDirection::Download,
                        file,
                        transfer: None,
                        committed_file: None,
                        phase: ManagedFilePhase::Resumable,
                        bytes_done: 50,
                    },
                );
            })
            .unwrap();
        let snap = cancel_file(opened.handle, 1).unwrap();
        assert!(snap.channels_live);
        let ev = poll_file_event(opened.handle).unwrap().unwrap();
        assert_eq!(ev.id, 1);
        assert_eq!(ev.state, "cancelled");

        // Cancelling an active host transfer retires the TLS transport so host frees its slot.
        SESSIONS
            .with(opened.handle, |state| {
                state.file_transfers.insert(
                    2,
                    ManagedFile {
                        id: 2,
                        name: "inflight.bin".to_owned(),
                        direction: FileDirection::Download,
                        file,
                        transfer: None,
                        committed_file: None,
                        phase: ManagedFilePhase::Downloading,
                        bytes_done: 50,
                    },
                );
            })
            .unwrap();
        let snap = cancel_file(opened.handle, 2).unwrap();
        assert!(
            !snap.channels_live,
            "cancelling an active host transfer must retire the live transport"
        );
        let ev = poll_file_event(opened.handle).unwrap().unwrap();
        assert_eq!(ev.id, 2);
        assert_eq!(ev.state, "cancelled");

        close_session(opened.handle, CloseReason::Disconnect).unwrap();
        fixture.stop();
    }

    #[test]
    fn mismatched_video_reply_kind_does_not_consume_pending_negotiation() {
        let token = "android_work_video_kind_guard";
        let fixture = LoopbackFixture::start(token, 51);
        let opened = open_session(fixture.open_params(token, 51, Role::Control, true)).unwrap();

        // Workspace negotiation expects RWBN kind 6: a kind 5 reply MUST NOT consume it.
        begin_video(opened.handle, true).expect("begin workspace video");
        let kind_5_reply = [b'R', b'W', b'B', b'N', 1, 5, 0, 0];
        let (event, service, still_pending) = SESSIONS
            .with(opened.handle, |state| {
                assert_eq!(
                    state.pending_video_reply.as_ref().map(|p| p.expected_kind),
                    Some(6)
                );
                let (ev, svc) = finish_pending_video_reply(state, &kind_5_reply);
                (ev, svc, state.pending_video_reply.is_some())
            })
            .unwrap();
        assert_eq!(event, "other");
        assert!(service.is_none());
        assert!(
            still_pending,
            "mismatched kind-5 reply must not consume pending kind-6 video negotiation"
        );

        // Verify the reverse on a fresh session: kind 6 must not consume pending kind 5.
        close_session(opened.handle, CloseReason::Disconnect).unwrap();
        fixture.stop();

        let token2 = "android_work_video_kind_guard_2";
        let fixture2 = LoopbackFixture::start(token2, 51);
        let opened2 = open_session(fixture2.open_params(token2, 51, Role::Control, true)).unwrap();
        begin_video(opened2.handle, false).expect("begin standard video");
        let kind_6_reply = [b'R', b'W', b'B', b'N', 1, 6, 0, 0];
        let (event, service, still_pending) = SESSIONS
            .with(opened2.handle, |state| {
                assert_eq!(
                    state.pending_video_reply.as_ref().map(|p| p.expected_kind),
                    Some(5)
                );
                let (ev, svc) = finish_pending_video_reply(state, &kind_6_reply);
                (ev, svc, state.pending_video_reply.is_some())
            })
            .unwrap();
        assert_eq!(event, "other");
        assert!(service.is_none());
        assert!(
            still_pending,
            "mismatched kind-6 reply must not consume pending kind-5 video negotiation"
        );

        close_session(opened2.handle, CloseReason::Disconnect).unwrap();
        fixture2.stop();
    }

    #[test]
    fn standard_video_fallback_never_reports_workspace_or_full_desktop() {
        let token = "android_work_video_fallback";
        let generation = 52u64;
        let window_id = (1u64 << 63) + 12;
        let incarnation = (1u64 << 63) + 2;
        let server_id = ClientIdentity::generate().unwrap();
        let client_id = ClientIdentity::generate().unwrap();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let server_pem = server_id.certificate_pem().to_owned();
        let tok = token.to_owned();
        let track = nightjar_core::work_video::Track {
            window: window_id,
            incarnation,
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
            video_width: 1280,
            video_height: 720,
            scale_pct: 100,
            format: 0x0001,
            colorspace: 0,
            hdr: false,
            packing: 0,
            full_range: false,
            base: 100,
        };

        let srv_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&tok, generation, Duration::from_secs(5))
                .expect("accept fallback conn");
            // 1. Client asks for RWBN kind 6 workspace video; server refuses canonically via respond.
            let raw_ws = transport.receive().expect("rwbn kind 6");
            assert_eq!(&raw_ws[..4], b"RWBN");
            assert_eq!(raw_ws[5], 6);
            let refused = transport.respond(|srv, raw, _send| -> Result<(), WorkChannelError> {
                let _verified = srv.receive(&tok, generation, raw)?;
                Err(WorkChannelError::Denied)
            });
            assert!(refused.is_err());

            // 2. Client retries with RWBN kind 5 standard video; server accepts kind 5.
            let raw_std = transport.receive().expect("rwbn kind 5 fallback");
            assert_eq!(&raw_std[..4], b"RWBN");
            assert_eq!(raw_std[5], 5);
            let _ = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&tok, generation, raw)?;
                    let (streams, reply) = verified.video([0x41; 16], &[track], &[], None)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(streams)
                })
                .expect("accept standard kind 5 fallback");
            let _ = transport.receive();
        });

        let opened = open_session(OpenParams {
            address: "127.0.0.1".into(),
            http_port: 47989,
            https_port: 47984,
            work_port: port,
            server_certificate_pem: server_pem,
            unique_id: client_id.unique_id().to_owned(),
            client_certificate_der: client_id.certificate_der().to_vec(),
            client_private_key_pkcs8: client_id.private_key_pkcs8().to_vec(),
            attachment_token: token.to_owned(),
            generation,
            role: Role::Control,
            scope: "1".into(),
            workspaces_offered: true,
        })
        .unwrap();

        begin_video(opened.handle, true).expect("begin workspace video");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_retry = false;
        let mut bound = None;
        while Instant::now() < deadline && bound.is_none() {
            let p = poll_session(opened.handle).unwrap();
            if p.event == "video_retrying" {
                saw_retry = true;
                assert!(!p.video_workspace);
            } else if p.event == "video_bound" {
                bound = Some(p);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            saw_retry,
            "expected kind-6 refusal to retry kind-5 standard video"
        );
        let bound = bound.expect("expected kind-5 fallback to bind");
        assert_eq!(bound.service.as_deref(), Some("video"));
        assert!(
            !bound.video_workspace,
            "standard video fallback must never report workspace/Full Desktop"
        );
        let snap = surface_snapshot(opened.handle).unwrap();
        assert!(snap.video_live);
        assert!(!snap.video_workspace);

        close_session(opened.handle, CloseReason::Disconnect).unwrap();
        srv_thread.join().expect("fallback server");
    }

    #[test]
    fn send_wheel_and_pen_require_explicit_focused_surface_identity() {
        let token = "android_work_wheel_pen_surface";
        let generation = 53u64;
        let window_id = (1u64 << 63) + 21;
        let incarnation = (1u64 << 63) + 9;
        let server_id = ClientIdentity::generate().unwrap();
        let client_id = ClientIdentity::generate().unwrap();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let server_pem = server_id.certificate_pem().to_owned();
        let tok = token.to_owned();
        let track = nightjar_core::work_video::Track {
            window: window_id,
            incarnation,
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
            video_width: 1280,
            video_height: 720,
            scale_pct: 100,
            format: 0x0001,
            colorspace: 0,
            hdr: false,
            packing: 0,
            full_range: false,
            base: 100,
        };

        let srv_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&tok, generation, Duration::from_secs(5))
                .expect("accept wheel/pen conn");
            let raw = transport.receive().expect("rwbn video");
            assert_eq!(raw[5], 5);
            let streams = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&tok, generation, raw)?;
                    let (streams, reply) = verified.video([0x31; 16], &[track], &[], None)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(streams)
                })
                .expect("bind video");
            let key: [u8; 16] = *streams[0].key;
            let rwvd = build_encrypted_rwvd_idr(generation, window_id, incarnation, &key, 1, 1);
            transport.send(&rwvd).unwrap();

            let _raw = transport.receive().expect("rwbn input");
            let mut input_ch = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&tok, generation, raw)?;
                    let (ch, reply) = verified.input([0x32; 16])?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(ch)
                })
                .expect("bind input");
            let wheel_raw = transport.receive().expect("rwip wheel");
            assert!(input_ch.open(&wheel_raw).is_ok());
            let pen_raw = transport.receive().expect("rwip pen");
            assert!(input_ch.open(&pen_raw).is_ok());
            let _ = transport.receive();
        });

        let opened = open_session(OpenParams {
            address: "127.0.0.1".into(),
            http_port: 47989,
            https_port: 47984,
            work_port: port,
            server_certificate_pem: server_pem,
            unique_id: client_id.unique_id().to_owned(),
            client_certificate_der: client_id.certificate_der().to_vec(),
            client_private_key_pkcs8: client_id.private_key_pkcs8().to_vec(),
            attachment_token: token.to_owned(),
            generation,
            role: Role::Control,
            scope: "1".into(),
            workspaces_offered: false,
        })
        .unwrap();
        set_capabilities(
            opened.handle,
            WorkstationCapabilities {
                wheel_input: true,
                pen_input: true,
                ..Default::default()
            },
            true,
        )
        .unwrap();

        begin_video(opened.handle, false).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if poll_session(opened.handle).unwrap().event == "video" {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let meta = peek_video_frame(opened.handle).unwrap().expect("idr");
        let mut buf = vec![0u8; meta.length];
        let drained = drain_video_frame(opened.handle, &mut buf).unwrap().unwrap();
        control_channel(
            opened.handle,
            &serde_json::json!({
                "op": "confirm_video_presented",
                "window": window_id,
                "incarnation": incarnation,
                "revision": drained.revision
            })
            .to_string(),
        )
        .unwrap();
        control_channel(
            opened.handle,
            &serde_json::json!({
                "op": "begin_input",
                "window": window_id,
                "incarnation": incarnation
            })
            .to_string(),
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if poll_session(opened.handle).unwrap().event == "bound" {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        // Mismatched or zero surface identities must be rejected for both wheel and pen.
        let sample = PenSample {
            x: 100,
            y: 200,
            pressure: 512,
            tilt_x: 10,
            tilt_y: -10,
            buttons: 1,
            flags: 1,
        };
        assert!(send_wheel(opened.handle, 0, incarnation, 10, 20, 0, -120).is_err());
        assert!(send_wheel(opened.handle, window_id + 1, incarnation, 10, 20, 0, -120).is_err());
        assert!(send_wheel(opened.handle, window_id, incarnation + 1, 10, 20, 0, -120).is_err());
        assert!(send_pen(opened.handle, 0, incarnation, sample).is_err());
        assert!(send_pen(opened.handle, window_id + 1, incarnation, sample).is_err());
        assert!(send_pen(opened.handle, window_id, incarnation + 1, sample).is_err());

        // Exact focused 64-bit (window_id, incarnation) succeeds.
        assert!(send_wheel(opened.handle, window_id, incarnation, 10, 20, 0, -120).unwrap());
        assert!(send_pen(opened.handle, window_id, incarnation, sample).unwrap());

        close_session(opened.handle, CloseReason::Disconnect).unwrap();
        srv_thread.join().expect("wheel/pen server");
    }

    #[test]
    fn loopback_post_reconnect_resumable_download_commits_and_hands_off_verified_fd() {
        use nightjar_core::work_files::{MAX_CHUNK, Record as WireFileRecord};

        let generation = 56u64;
        let window_id = (1u64 << 63) + 15;
        let incarnation = (1u64 << 63) + 4;
        let share_id = (1u64 << 63) + 31;
        let source_id = (1u64 << 63) + 41;
        let version_id = (1u64 << 63) + 51;
        let policy_rev = (1u64 << 63) + 61;
        let dl_id = (1u64 << 63) + 71;
        let track = nightjar_core::work_video::Track {
            window: window_id,
            incarnation,
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
            video_width: 1280,
            video_height: 720,
            scale_pct: 100,
            format: 0x0001,
            colorspace: 0,
            hdr: false,
            packing: 0,
            full_range: false,
            base: 100,
        };

        let payload: Vec<u8> = (0..(MAX_CHUNK + 24))
            .map(|i| ((i * 13 + 7) % 251) as u8)
            .collect();
        let sha_hex = "ad7e874a288d1dbfdd530b3248aa0534861a98f1b787941b598bd2c2703dc0df";
        let sha = parse_sha256_hex(sha_hex).unwrap();
        let dl_file = WorkFile {
            direction: FileDirection::Download,
            share: share_id,
            source: source_id,
            version: version_id,
            destination: source_id,
            size: payload.len() as u64,
            sha256: sha,
        };

        let server_id = ClientIdentity::generate().unwrap();
        let client_id = ClientIdentity::generate().unwrap();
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
        let server_pem = server_id.certificate_pem().to_owned();
        let tok1 = "android_work_dl_resume_1".to_owned();
        let tok2 = "android_work_dl_resume_2".to_owned();
        let tok3 = "android_work_dl_resume_3".to_owned();

        let srv_payload = payload.clone();
        let srv1_tok = tok1.clone();
        let srv1_thread = std::thread::spawn(move || {
            let mut t1 = server1
                .accept_transport(&srv1_tok, generation, Duration::from_secs(5))
                .expect("accept dl conn 1");
            // Video bind + first IDR so WorkSession::begin_file passes presented-owner check.
            let raw_v1 = t1.receive().expect("rwbn video 1");
            assert_eq!(raw_v1[5], 5);
            let streams1 = t1
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&srv1_tok, generation, raw)?;
                    let (streams, reply) = verified.video([0x60; 16], &[track], &[], None)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(streams)
                })
                .expect("bind video 1");
            let key1: [u8; 16] = *streams1[0].key;
            t1.send(&build_encrypted_rwvd_idr(
                generation,
                window_id,
                incarnation,
                &key1,
                1,
                1,
            ))
            .unwrap();

            let raw = t1.receive().expect("rwbn kind 11 download");
            assert_eq!(&raw[..4], b"RWBN");
            assert_eq!(raw[5], 11);
            let mut ch1 = t1
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&srv1_tok, generation, raw)?;
                    let (_, ch, reply) = verified.direct_file([0x61; 16], dl_file, policy_rev)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(ch)
                })
                .expect("accept direct download");
            // Send first chunk (MAX_CHUNK bytes), verify Ack, then drop socket before chunk 2.
            let chunk1 = ch1
                .seal(&WireFileRecord::data(0, &srv_payload[..MAX_CHUNK]).unwrap())
                .unwrap();
            t1.send(&chunk1).unwrap();
            let ack1 = t1.receive().expect("ack 1");
            assert!(matches!(
                ch1.open(&ack1).unwrap(),
                WireFileRecord::Ack { offset } if offset == MAX_CHUNK as u64
            ));
            t1.close();
        });

        let srv2_payload = payload.clone();
        let srv2_tok = tok2.clone();
        let srv2_thread = std::thread::spawn(move || {
            let mut t2 = server2
                .accept_transport(&srv2_tok, generation, Duration::from_secs(5))
                .expect("accept dl conn 2");
            // Fresh video bind + first IDR after reconnect so resume passes presented-owner check.
            let raw_v2 = t2.receive().expect("rwbn video 2");
            assert_eq!(raw_v2[5], 5);
            let streams2 = t2
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&srv2_tok, generation, raw)?;
                    let (streams, reply) = verified.video([0x63; 16], &[track], &[], None)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(streams)
                })
                .expect("bind video 2");
            let key2: [u8; 16] = *streams2[0].key;
            t2.send(&build_encrypted_rwvd_idr(
                generation,
                window_id,
                incarnation,
                &key2,
                1,
                1,
            ))
            .unwrap();

            let raw = t2.receive().expect("rwbn kind 8 resume");
            assert_eq!(&raw[..4], b"RWBN");
            assert_eq!(raw[5], 8);
            let mut ch2 = t2
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&srv2_tok, generation, raw)?;
                    let (req, ch, reply) = verified.file([0x62; 16], dl_file, true)?;
                    assert_eq!(req.offset, MAX_CHUNK as u64);
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(ch)
                })
                .expect("accept resume download");
            // Send final chunk, verify Ack + Finish, and send Commit!
            let chunk2 = ch2
                .seal(&WireFileRecord::data(MAX_CHUNK as u64, &srv2_payload[MAX_CHUNK..]).unwrap())
                .unwrap();
            t2.send(&chunk2).unwrap();
            let ack2 = t2.receive().expect("ack 2");
            assert!(matches!(
                ch2.open(&ack2).unwrap(),
                WireFileRecord::Ack { offset } if offset == srv2_payload.len() as u64
            ));
            let finish = t2.receive().expect("finish");
            assert!(matches!(
                ch2.open(&finish).unwrap(),
                WireFileRecord::Finish { sha256 } if sha256 == sha
            ));
            let commit = ch2.seal(&WireFileRecord::Commit { sha256: sha }).unwrap();
            t2.send(&commit).unwrap();
            // Keep open briefly until client closes or drops on next disconnect test.
            let _ = t2.receive();
            t2.close();
        });

        let srv3_tok = tok3.clone();
        let srv3_thread = std::thread::spawn(move || {
            let mut t3 = server3
                .accept_transport(&srv3_tok, generation + 1, Duration::from_secs(5))
                .expect("accept conn 3 new gen");
            let _ = t3.receive();
            t3.close();
        });

        let tmp =
            std::env::temp_dir().join(format!("nightjar-android-dl-resume-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let dl_stage = tmp.join("download.part");
        std::fs::File::create(&dl_stage).unwrap();

        let opened = open_session(OpenParams {
            address: "127.0.0.1".into(),
            http_port: 47989,
            https_port: 47984,
            work_port: port1,
            server_certificate_pem: server_pem,
            unique_id: client_id.unique_id().to_owned(),
            client_certificate_der: client_id.certificate_der().to_vec(),
            client_private_key_pkcs8: client_id.private_key_pkcs8().to_vec(),
            attachment_token: tok1,
            generation,
            role: Role::Control,
            scope: "1".into(),
            workspaces_offered: false,
        })
        .unwrap();
        set_capabilities(
            opened.handle,
            WorkstationCapabilities {
                files_download: true,
                ..Default::default()
            },
            false,
        )
        .unwrap();

        let bind_and_confirm_video = |handle: i64| {
            begin_video(handle, false).expect("begin video");
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if poll_session(handle).unwrap().event == "video" {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let meta = peek_video_frame(handle).unwrap().expect("idr");
            let mut buf = vec![0u8; meta.length];
            let drained = drain_video_frame(handle, &mut buf).unwrap().unwrap();
            control_channel(
                handle,
                &serde_json::json!({
                    "op": "confirm_video_presented",
                    "window": window_id,
                    "incarnation": incarnation,
                    "revision": drained.revision
                })
                .to_string(),
            )
            .unwrap();
        };

        bind_and_confirm_video(opened.handle);

        begin_direct_file(
            opened.handle,
            dl_id,
            "download",
            share_id,
            source_id,
            version_id,
            source_id,
            payload.len() as u64,
            sha_hex,
            policy_rev,
            dl_stage.to_str().unwrap(),
            "report.bin",
        )
        .expect("begin direct download");

        // Wait for chunk 1 -> Ack -> disconnect -> resumable!
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_lost = false;
        let mut resumable_bytes = None;
        while Instant::now() < deadline && (!saw_lost || resumable_bytes.is_none()) {
            let p = poll_session(opened.handle).unwrap();
            if p.event == "connection_lost" {
                saw_lost = true;
            }
            while let Some(ev) = poll_file_event(opened.handle).unwrap() {
                if ev.id == dl_id && ev.state == "resumable" {
                    resumable_bytes = Some(ev.bytes_done);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(saw_lost);
        assert_eq!(resumable_bytes, Some(MAX_CHUNK as u64));

        // Reconnect on the SAME generation -> resumable download survives and completes!
        reconnect_session(opened.handle, port2, &tok2, generation, "control", "1")
            .expect("reconnect same gen");
        assert_eq!(surface_snapshot(opened.handle).unwrap().active_transfers, 1);
        bind_and_confirm_video(opened.handle);

        begin_resume_file(opened.handle, dl_id).expect("begin resume download");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut done_bytes = None;
        while Instant::now() < deadline && done_bytes.is_none() {
            let _ = poll_session(opened.handle).unwrap();
            while let Some(ev) = poll_file_event(opened.handle).unwrap() {
                assert_ne!(
                    ev.state, "failed",
                    "resumed download must not fail: {:?}",
                    ev.message
                );
                if ev.id == dl_id && ev.state == "done" {
                    done_bytes = Some(ev.bytes_done);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(done_bytes, Some(payload.len() as u64));

        // H10: Take ownership of the exact verified native file descriptor without path reopen!
        // Unix/Android POSIX fd ownership verification for committed downloads.
        #[cfg(unix)]
        {
            use std::io::Read;
            use std::os::fd::FromRawFd;
            let raw_fd = take_committed_download_fd(opened.handle, dl_id)
                .expect("take committed download fd");
            assert!(raw_fd >= 0);
            // Second take must fail (single-owner handoff).
            assert!(take_committed_download_fd(opened.handle, dl_id).is_err());
            // SAFETY: `take_committed_download_fd` returns a freshly dup'd CLOEXEC descriptor
            // exclusively owned by the caller.
            let mut adopted = unsafe { std::fs::File::from_raw_fd(raw_fd) };
            let mut read_back = Vec::new();
            adopted.read_to_end(&mut read_back).unwrap();
            assert_eq!(read_back, payload);
        }

        // Different-generation reconnect must drop any resumable transfers.
        SESSIONS
            .with(opened.handle, |state| {
                state.channels = None;
                state.file_transfers.insert(
                    dl_id + 1,
                    ManagedFile {
                        id: dl_id + 1,
                        name: "other.bin".to_owned(),
                        direction: FileDirection::Download,
                        file: dl_file,
                        transfer: None,
                        committed_file: None,
                        phase: ManagedFilePhase::Resumable,
                        bytes_done: 128,
                    },
                );
            })
            .unwrap();
        reconnect_session(opened.handle, port3, &tok3, generation + 1, "control", "1")
            .expect("reconnect new gen");
        assert_eq!(
            surface_snapshot(opened.handle).unwrap().active_transfers,
            0,
            "different-generation reconnect must clear resumable transfers"
        );

        close_session(opened.handle, CloseReason::Disconnect).unwrap();
        srv1_thread.join().expect("srv1");
        srv2_thread.join().expect("srv2");
        srv3_thread.join().expect("srv3");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn upload_sha256_hashing_runs_outside_session_mutex_for_direct_and_clipboard_uploads() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let token = "android_work_h9_off_lock_hash";
        let generation = 61u64;
        let server_id = ClientIdentity::generate().unwrap();
        let client_id = ClientIdentity::generate().unwrap();
        let server = LoopbackWorkServer::bind(
            &server_id,
            client_id.certificate_der().to_vec(),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        let port = server.port();
        let server_pem = server_id.certificate_pem().to_owned();
        let srv_tok = token.to_owned();

        let srv_thread = std::thread::spawn(move || {
            let mut transport = server
                .accept_transport(&srv_tok, generation, Duration::from_secs(5))
                .expect("accept h9 transport");
            // 1. Receive and bind interleaved clipboard with files_write=true.
            let _raw_clip = transport.receive().expect("rwbn clipboard");
            let _clip_ch = transport
                .respond(|srv, raw, send| -> Result<_, WorkChannelError> {
                    let verified = srv.receive(&srv_tok, generation, raw)?;
                    let access = ClipboardAccess {
                        read: false,
                        write: true,
                        files_read: false,
                        files_write: true,
                    };
                    let (ch, reply) = verified.clipboard([0x44; 16], access)?;
                    if !send(&reply) {
                        return Err(WorkChannelError::Unavailable);
                    }
                    Ok(ch)
                })
                .expect("bind clipboard");

            // 2. Receive RWBN kind 11 direct upload request and refuse canonically so the
            //    session clears its pending file negotiation before the clipboard upload check.
            let raw_direct = transport.receive().expect("rwbn kind 11 upload");
            assert_eq!(&raw_direct[..4], b"RWBN");
            assert_eq!(raw_direct[5], 11);
            let refused = transport.respond(|srv, raw, _send| -> Result<(), WorkChannelError> {
                let _verified = srv.receive(&srv_tok, generation, raw)?;
                Err(WorkChannelError::Denied)
            });
            assert!(refused.is_err());

            // 3. Receive RWBN kind 7 clipboard upload request.
            let raw_clip_file = transport.receive().expect("rwbn kind 7 upload");
            assert_eq!(&raw_clip_file[..4], b"RWBN");
            assert_eq!(raw_clip_file[5], 7);
            transport.close();
        });

        let opened = open_session(OpenParams {
            address: "127.0.0.1".into(),
            http_port: 47989,
            https_port: 47984,
            work_port: port,
            server_certificate_pem: server_pem,
            unique_id: client_id.unique_id().to_owned(),
            client_certificate_der: client_id.certificate_der().to_vec(),
            client_private_key_pkcs8: client_id.private_key_pkcs8().to_vec(),
            attachment_token: token.into(),
            generation,
            role: Role::Control,
            scope: "1".into(),
            workspaces_offered: false,
        })
        .expect("open h9 session");

        // Apply a focused surface snapshot with an accepted frame so WorkSession permits file transfers.
        apply_snapshot_json(
            opened.handle,
            r#"{"revision":1,"focused":{"window":1,"incarnation":1},"present_frame_revision":1,"surfaces":[{"window":1,"incarnation":1,"kind":"application","x":0,"y":0,"width":1280,"height":720}]}"#,
        )
        .expect("apply snapshot with accepted frame");

        let tmp = std::env::temp_dir().join(format!(
            "nightjar-android-h9-offlock-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let upload_path = tmp.join("large.bin");
        let payload = vec![0x5Au8; 256 * 1024];
        std::fs::write(&upload_path, &payload).unwrap();
        let sha_hex = "81d0141af58569f91edf2d036b67a6b82c062d1829fd93aec50ed96b4773d225";

        // Install a test hook that runs right during upload hashing and re-acquires SESSIONS.with
        // on the SAME thread via surface_snapshot(handle). If the session mutex were held during
        // full-file hashing, this call would immediately deadlock!
        let handle = opened.handle;
        let reentrant_calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&reentrant_calls);
        TEST_UPLOAD_HASH_HOOK.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(move || {
                let snap = surface_snapshot(handle)
                    .expect("SESSIONS.with must be unlocked while hashing upload");
                assert!(snap.channels_live);
                counter.fetch_add(1, Ordering::SeqCst);
            }));
        });

        // 1. Bind clipboard with write + files_write first while no file negotiation is active.
        control_channel(
            handle,
            r#"{"op":"begin_clipboard","read":false,"write":true,"files_read":false,"files_write":true,"interleaved":true}"#,
        )
        .expect("begin clipboard");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_clipboard_bound = false;
        while Instant::now() < deadline {
            let p = poll_session(handle).unwrap();
            if p.event == "bound" && p.service.as_deref() == Some("clipboard") {
                saw_clipboard_bound = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(saw_clipboard_bound, "clipboard bind must complete");

        // 2. Direct upload (RWBN kind 11) with mismatched digest fails off-lock without leaking state.
        let bad_sha = "00".repeat(32);
        let bad_err = begin_direct_file(
            handle,
            101,
            "upload",
            3,
            11,
            1,
            12,
            payload.len() as u64,
            &bad_sha,
            9,
            upload_path.to_str().unwrap(),
            "large.bin",
        )
        .unwrap_err();
        assert!(!bad_err.is_empty());
        assert_eq!(reentrant_calls.load(Ordering::SeqCst), 1);
        assert!(!surface_snapshot(handle).unwrap().pending_file);

        // 3. Direct upload with matching digest hashes off-lock and enters Negotiating cleanly.
        let snap = begin_direct_file(
            handle,
            102,
            "upload",
            3,
            11,
            1,
            12,
            payload.len() as u64,
            sha_hex,
            9,
            upload_path.to_str().unwrap(),
            "large.bin",
        )
        .expect("begin_direct_file upload succeeds off-lock");
        assert_eq!(reentrant_calls.load(Ordering::SeqCst), 2);
        assert!(snap.pending_file);
        assert_eq!(snap.active_transfers, 1);

        // Poll until server's canonical refusal emits a failed FileEvent and clears pending negotiation.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_direct_failed = false;
        while Instant::now() < deadline && !saw_direct_failed {
            let _ = poll_session(handle).unwrap();
            while let Some(ev) = poll_file_event(handle).unwrap() {
                if ev.id == 102 && ev.state == "failed" {
                    saw_direct_failed = true;
                }
            }
            if !saw_direct_failed {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(
            saw_direct_failed,
            "direct upload refusal must emit failed event and clear pending negotiation"
        );
        assert!(!surface_snapshot(handle).unwrap().pending_file);

        // 4. Verify begin_clipboard_file upload (RWBN kind 7) ALSO hashes off-lock.

        let snap2 = begin_clipboard_file(
            handle,
            103,
            "upload",
            1,
            103,
            1,
            1,
            payload.len() as u64,
            sha_hex,
            upload_path.to_str().unwrap(),
            "large.bin",
        )
        .expect("begin_clipboard_file upload succeeds off-lock");
        assert_eq!(reentrant_calls.load(Ordering::SeqCst), 3);
        assert!(snap2.pending_file);
        assert_eq!(snap2.active_transfers, 2);

        TEST_UPLOAD_HASH_HOOK.with(|slot| {
            *slot.borrow_mut() = None;
        });
        close_session(handle, CloseReason::Disconnect).unwrap();
        srv_thread.join().expect("h9 server");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
