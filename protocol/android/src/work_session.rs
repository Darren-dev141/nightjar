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
use nightjar_core::http::{
    ClientIdentity, Evidence, HostCapabilities, HostClient, pem_decode_certificate,
};
use nightjar_core::work_audio::{Block as AudioBlock, Direction as AudioDirection};
use nightjar_core::work_clipboard::{
    Access as ClipboardAccess, Format as ClipboardFormat, Item as ClipboardItem,
    Revision as ClipboardRevision,
};
use nightjar_core::work_connection::{
    Channels, Event as ChannelEvent, Route, Service, WorkTlsConfig,
    connect as connect_work_channels,
};
use nightjar_core::work_webauthn::{
    CancelReason as WebAuthnCancelReason, MAX_WEBAUTHN_PAYLOAD, Record as WebAuthnRecord,
};
use nightjar_core::video::{BufferType, Frame as EncodedFrame, FrameType};
use nightjar_core::work_files::Transfer as FileTransfer;
use nightjar_core::work_video::Video as WorkVideo;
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
const MAX_CLIPBOARD_TEXT_BYTES: usize = 1024 * 1024;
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
    audio_playback_enabled: bool,
    audio_mic_enabled: bool,
    clipboard_access: ClipboardAccess,
    clipboard_revision: u64,
    last_clipboard_text: Option<String>,
    incoming_clipboard: Option<ClipboardTextDto>,
    video_frames: VecDeque<QueuedVideoFrame>,
    video_bytes: usize,
    audio_blocks: VecDeque<QueuedAudioBlock>,
    keyframe_requested: bool,
    file_transfers: BTreeMap<u64, FileTransfer>,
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
        self.keyframe_requested = false;
    }

    fn clear_video_queue(&mut self) {
        self.video_frames.clear();
        self.video_bytes = 0;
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
        self.clear_media_queues();
        self.file_transfers.clear();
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
            let _ = channels.send_webauthn_cancel(
                &mut controller,
                &route,
                pending.ceremony_id,
                reason,
            );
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
                    let _ = controller.handoff(self.stamp.generation, self.stamp.selection_revision);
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
        self.clear_media_queues();
        self.file_transfers.clear();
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
            let surface = SurfaceKeyDto::from(picture.surface());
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
                Ok(()) => queued = true,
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
        audio_playback_enabled: false,
        audio_mic_enabled: false,
        clipboard_access: ClipboardAccess::default(),
        clipboard_revision: 1,
        last_clipboard_text: None,
        incoming_clipboard: None,
        video_frames: VecDeque::new(),
        video_bytes: 0,
        audio_blocks: VecDeque::new(),
        keyframe_requested: false,
        file_transfers: BTreeMap::new(),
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
    let parsed: SnapshotInput =
        serde_json::from_str(snapshot_json).map_err(|_| "invalid surface snapshot JSON".to_owned())?;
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
            let sync_failed = if let Some(channels) = state.channels.as_mut() {
                if channels.sync(&mut controller).is_err() {
                    channels.close(&mut controller);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            drop(controller);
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
                (
                    release.released.len(),
                    controller.held_inputs().len(),
                )
            };
            state.audio_playback_enabled = false;
            state.audio_mic_enabled = false;
            state.clipboard_access = ClipboardAccess::default();
            state.last_clipboard_text = None;
            state.clear_audio_queue();
            state.clear_video_queue();
            state.incoming_clipboard = None;
            state.cancel_web_authn(WebAuthnCancelReason::UserCancelled, true);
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
                channels.send_webauthn_response(&mut controller, &route, ceremony_id, 0, cbor_response)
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

/// Non-blockingly polls the live TLS 1.3 `Channels`. Playback blocks are
/// drained into a bounded local queue for Android's `AudioTrack`, incoming
/// clipboard text is staged for the granted clipboard bridge, and if the host
/// closed the socket or the connection errored, held inputs, media, queued
/// frames, and the [`WorkspaceRegistration`] are torn down immediately.
#[allow(clippy::too_many_lines)]
pub fn poll_session(handle: i64) -> Result<PollProjection, String> {
    SESSIONS
        .with(handle, |state| {
            let Some(channels) = state.channels.as_mut() else {
                let phase = phase_str(lock(&state.controller).session().phase()).to_owned();
                return Ok(PollProjection {
                    event: "none".to_owned(),
                    service: None,
                    phase,
                    workspace_handle: state.workspace_handle(),
                    request_keyframe: std::mem::take(&mut state.keyframe_requested),
                });
            };
            let expected = state
                .clipboard_access
                .read
                .then(|| ClipboardRevision::new(state.clipboard_revision))
                .flatten();
            let mut pasted: Option<String> = None;
            let recv_result = {
                let mut controller = lock(&state.controller);
                channels.receive(
                    &mut controller,
                    expected,
                    |rev, item| {
                        if let ClipboardItem::Text(ref text) = item {
                            pasted = Some(text.clone());
                        }
                        ClipboardRevision::new(rev.get().saturating_add(1))
                            .ok_or(nightjar_core::work_clipboard::Error::Stale)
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
                    })
                }
                Ok(Some(ev)) => {
                    if let Some(text) = pasted {
                        state.clipboard_revision = state.clipboard_revision.saturating_add(1);
                        let echo = state.last_clipboard_text.as_deref() == Some(text.as_str());
                        if !echo && !text.is_empty() {
                            state.incoming_clipboard = Some(ClipboardTextDto {
                                revision: state.clipboard_revision,
                                text: text.clone(),
                            });
                        }
                        state.last_clipboard_text = Some(text);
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
                                    state.last_clipboard_text = None;
                                    state.incoming_clipboard = None;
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
                                    state.incoming_clipboard = None;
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
                        ChannelEvent::Other(bytes) => {
                            let mut projection = ("other", None);
                            if let Some((window, incarnation, payload)) =
                                parse_rwvd(&bytes, state.stamp.generation)
                            {
                                let key = SurfaceKey::new(
                                    WindowId::new(window),
                                    Incarnation::new(incarnation),
                                );
                                let now_us = state.monotonic_us();
                                if state.feed_video(key, payload, now_us).is_ok() {
                                    projection = ("video", None);
                                }
                            }
                            projection
                        }
                    };
                    let phase = phase_str(lock(&state.controller).session().phase()).to_owned();
                    Ok(PollProjection {
                        event: event.to_owned(),
                        service,
                        phase,
                        workspace_handle: state.workspace_handle(),
                        request_keyframe: std::mem::take(&mut state.keyframe_requested),
                    })
                }
                Err(_) => {
                    let report = state.teardown(CloseReason::ConnectionLost);
                    Ok(PollProjection {
                        event: "connection_lost".to_owned(),
                        service: None,
                        phase: report.phase,
                        workspace_handle: 0,
                        request_keyframe: false,
                    })
                }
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
                    state.last_clipboard_text = None;
                    state.incoming_clipboard = None;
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
                    let channels = state
                        .channels
                        .as_mut()
                        .ok_or_else(|| "Work TLS channels are not connected".to_owned())?;
                    let key = SurfaceKey::new(WindowId::new(window), Incarnation::new(incarnation));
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
                    state.file_transfers.remove(&transfer_id);
                    if state.file_transfers.is_empty() {
                        lock(&state.controller).stop_files();
                    }
                }
                ChannelOp::StopVideo => {
                    state.video = None;
                    state.clear_video_queue();
                    let _ = lock(&state.controller).stop_video();
                }
                ChannelOp::RequestKeyframe => {
                    state.clear_video_queue();
                    state.keyframe_requested = true;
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
    if generation == 0
        || record_generation != generation
        || window == 0
        || incarnation == 0
    {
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

/// Binds a negotiated [`WorkVideo`] receiver to a live session so
/// [`feed_video_packet`] queues encoded access units for Android's decoder.
pub fn attach_video(handle: i64, video: WorkVideo) -> Result<(), String> {
    SESSIONS
        .with(handle, |state| {
            state.video = Some(video);
            state.clear_video_queue();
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
pub fn drain_video_frame(
    handle: i64,
    out: &mut [u8],
) -> Result<Option<VideoFrameMetaDto>, String> {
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
    if text.len() > MAX_CLIPBOARD_TEXT_BYTES {
        return Err("clipboard text exceeds size limit".to_owned());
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
    let rev =
        ClipboardRevision::new(next_rev).ok_or_else(|| "invalid clipboard revision".to_owned())?;
    let mut payload = Some(ClipboardItem::Text(text.clone()));
    let mut controller = lock(&state.controller);
    let res = if route.interleaved() {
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
    state.clipboard_revision = next_rev;
    // Remember what we sent so an echoed paste is never written back locally.
    state.last_clipboard_text = Some(text);
    Ok(())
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

/// Sends one captured 5 ms microphone PCM block over the active `work_audio`
/// microphone route.
pub fn send_microphone_pcm(handle: i64, pcm: &[i16]) -> Result<(), String> {
    let block = AudioBlock::new(AudioDirection::Microphone, pcm)
        .map_err(|err| format!("invalid microphone block: {err:?}"))?;
    SESSIONS
        .with(handle, |state| {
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
        let role_raw = native_api::string(&mut env, &role)
            .ok_or_else(|| "missing Work role".to_owned())?;
        let params = OpenParams {
            address: native_api::string(&mut env, &address)
                .ok_or_else(|| "missing host address".to_owned())?,
            http_port: u16::try_from(http_port).unwrap_or(0),
            https_port: u16::try_from(https_port).unwrap_or(0),
            work_port: u16::try_from(work_port)
                .map_err(|_| "invalid Work TLS port".to_owned())?,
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
            generation: u64::try_from(generation)
                .map_err(|_| "invalid generation".to_owned())?,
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
    let reply = match (u64::try_from(window_id), u64::try_from(incarnation)) {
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
        let window_id = u64::try_from(window_id).map_err(|_| "invalid window id".to_owned())?;
        let incarnation =
            u64::try_from(incarnation).map_err(|_| "invalid incarnation".to_owned())?;
        let view_width =
            u32::try_from(view_width).map_err(|_| "invalid view width".to_owned())?;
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
        assert_eq!(
            parse_rwvd(&valid, 41),
            Some((100, 7, &b"payload"[..]))
        );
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

    fn open_webauthn_fixture(
        token: &str,
        generation: u64,
    ) -> (i64, LoopbackFixture) {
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
            let req_a = WireWebAuthnRecord::request(
                ceremony_a,
                "github.com",
                30_000,
                &server_request_cbor,
            )
            .unwrap();
            let req_b = WireWebAuthnRecord::request(
                ceremony_b,
                "gitlab.com",
                20_000,
                &[0x02, 0xa0],
            )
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
                WireWebAuthnRecord::cancel(
                    ceremony_c,
                    WebAuthnCancelReason::UserCancelled
                )
                .unwrap()
            );

            // A request pending during grant revocation is cancelled with GrantRevoked.
            let req_d = WireWebAuthnRecord::request(
                [0x9e; 16],
                "example.net",
                12_000,
                &[0x02, 0xa0],
            )
            .unwrap();
            transport.send(&host_channel.seal(&req_d).unwrap()).unwrap();
            let revoked_raw = transport.receive().expect("revocation cancel");
            assert_eq!(
                host_channel.open(&revoked_raw).unwrap(),
                WireWebAuthnRecord::cancel(
                    [0x9e; 16],
                    WebAuthnCancelReason::GrantRevoked
                )
                .unwrap()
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

        let pending = poll_web_authn(opened.handle).unwrap().expect("pending request");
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
        assert_eq!(base64_decode(&pending_d.ceremony_id).unwrap(), vec![0x9e; 16]);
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
}
