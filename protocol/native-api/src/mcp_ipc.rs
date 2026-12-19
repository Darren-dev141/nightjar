//! Shared localhost MCP IPC wire protocol types.
//!
//! Defines the versioned, serde-serializable request/response envelope, display
//! geometry mapping, safety HUD snapshots, and Profile A (`computer-use`) /
//! Profile B (`dev`) operation enums shared across `rubylight-mcp`, Nightjar
//! Desktop, Nightjar Desktop UI, and Rubylight Host.
//!
//! This module depends only on `serde` (matching the rest of
//! `rubylight-native-api`); it never pulls in `rmcp` or transport crates.

pub mod guard;

use std::fmt;

use serde::{Deserialize, Serialize};

pub use guard::{
    AgentGuard, AgentGuardConfig, HUD_AUDIT_TAIL_LEN, HeldRelease, MAX_AUDIT_ENTRIES,
    MAX_MAX_ACTIONS_PER_SEC, MIN_MAX_ACTIONS_PER_SEC,
};

/// Current localhost MCP IPC wire protocol version.
pub const IPC_PROTOCOL_VERSION: u32 = 1;
/// Hard upper bound on a serialized IPC request frame (64 KiB).
pub const MAX_IPC_REQUEST_BYTES: usize = 64 * 1024;
/// Hard upper bound on a serialized IPC response frame (16 MiB).
pub const MAX_IPC_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
/// Default global panic kill-switch hotkey chord.
pub const DEFAULT_PANIC_HOTKEY: &str = "Ctrl+Alt+Esc";

/// Formats a redacted audit summary for clipboard operations so secret values
/// are never persisted in the audit ring buffer or HUD snapshots.
pub fn redact_clipboard_summary(byte_len: usize) -> String {
    format!("<redacted {byte_len} bytes>")
}

/// Which MCP server profile issued the IPC request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpProfile {
    /// Profile A: human-supervised computer use (screen capture, input, clipboard).
    ComputerUse,
    /// Profile B: developer diagnostics, telemetry, logs, config, and fault injection.
    Dev,
}

/// Which endpoint owns the active streaming session or diagnostic surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpTarget {
    Nightjar,
    Host,
}

/// Structured error codes returned across the MCP IPC boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpErrorCode {
    Disabled,
    AwaitingApproval,
    Preempted,
    KillSwitch,
    RateLimited,
    NoSession,
    Busy,
    Invalid,
    Unsupported,
    Internal,
}

/// Error payload inside [`McpIpcResponse`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpIpcError {
    pub code: McpErrorCode,
    pub message: String,
}

impl McpIpcError {
    pub fn new(code: McpErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for McpIpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for McpIpcError {}

/// Request envelope sent over localhost MCP IPC.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpIpcRequest {
    pub id: u64,
    pub version: u32,
    pub profile: McpProfile,
    pub op: McpOp,
}

/// Response envelope returned over localhost MCP IPC.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McpIpcResponse {
    pub id: u64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<McpResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<McpIpcError>,
}

impl McpIpcResponse {
    /// Constructs a successful response carrying `result`.
    pub fn ok(id: u64, result: McpResult) -> Self {
        Self {
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    /// Constructs a failed response carrying a structured error code and message.
    pub fn err(id: u64, code: McpErrorCode, message: impl Into<String>) -> Self {
        Self {
            id,
            ok: false,
            result: None,
            error: Some(McpIpcError::new(code, message)),
        }
    }
}

/// Logical-to-physical display geometry used to map agent pointer coordinates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DisplayGeometry {
    pub stream_width: u32,
    pub stream_height: u32,
    pub logical_width: u32,
    pub logical_height: u32,
    pub dpi_scale: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_id: Option<String>,
    pub spectator_isolated: bool,
}

impl DisplayGeometry {
    /// Maps logical coordinates `(0..logical_width, 0..logical_height)` into
    /// physical stream pixels `(0..stream_width, 0..stream_height)`.
    ///
    /// Rejects zero dimensions, NaN/infinity, negative coordinates, and
    /// coordinates outside the logical display bounds.
    pub fn logical_to_stream(&self, x: f64, y: f64) -> Result<(u32, u32), &'static str> {
        if self.stream_width == 0 || self.stream_height == 0 {
            return Err("stream dimensions must be nonzero");
        }
        if self.logical_width == 0 || self.logical_height == 0 {
            return Err("logical dimensions must be nonzero");
        }
        if !x.is_finite() || !y.is_finite() {
            return Err("coordinates must be finite");
        }
        if x < 0.0 || y < 0.0 {
            return Err("coordinates must be non-negative");
        }
        if x >= f64::from(self.logical_width) || y >= f64::from(self.logical_height) {
            return Err("coordinates out of logical display bounds");
        }

        let scale_x = f64::from(self.stream_width) / f64::from(self.logical_width);
        let scale_y = f64::from(self.stream_height) / f64::from(self.logical_height);
        let max_px_x = f64::from(self.stream_width - 1);
        let max_px_y = f64::from(self.stream_height - 1);

        let px_x = (x * scale_x).round();
        let px_y = (y * scale_y).round();
        if !px_x.is_finite() || !px_y.is_finite() {
            return Err("scaled coordinates overflowed");
        }

        let clamped_x = px_x.clamp(0.0, max_px_x) as u32;
        let clamped_y = px_y.clamp(0.0, max_px_y) as u32;
        Ok((clamped_x, clamped_y))
    }
}

/// Image encoding format for captured frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureFormat {
    Webp,
    Jpeg,
    Png,
}

/// Optional sub-rectangle crop in stream pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CaptureCrop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Pointer button identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

/// Mouse operation kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseActionKind {
    Move,
    Click,
    DoubleClick,
    RightClick,
    Down,
    Up,
    Drag,
    Scroll,
}

/// Mouse action request payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MouseActionReq {
    pub kind: MouseActionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<MouseButton>,
    #[serde(default)]
    pub scroll_x: i32,
    #[serde(default)]
    pub scroll_y: i32,
}

/// Control-lease and safety lifecycle commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentControlAction {
    RequestControl,
    ReleaseControl,
    SelectSpectatorDisplay,
    PauseForHuman,
    ApproveSession,
    DenySession,
    ResetKillSwitch,
    Status,
    AuditTail,
}

/// Current state of the agent safety state machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    Disabled,
    Idle,
    AwaitingApproval,
    Active,
    HumanPaused,
    Killed,
}

/// Recorded outcome of an agent action in the audit ring buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentActionOutcome {
    Allowed,
    Denied,
    Preempted,
    RateLimited,
    Error,
}

/// One redacted audit entry in the bounded ring buffer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentActionEntry {
    pub timestamp_ms: u64,
    pub tool: String,
    pub summary: String,
    pub outcome: AgentActionOutcome,
}

/// Lightweight status snapshot consumed by Nightjar `stream_hud`, `WorkToolbar`,
/// and the Web Console.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentHudSnapshot {
    pub enabled: bool,
    pub active: bool,
    pub paused: bool,
    pub state: AgentState,
    pub takeover_hotkey: String,
    pub cooldown_remaining_ms: u64,
    pub recent_actions: Vec<AgentActionEntry>,
}

/// Result payload for [`McpOp::SessionStatus`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionStatusResult {
    pub target: McpTarget,
    pub streaming: bool,
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_app: Option<String>,
    pub geometry: DisplayGeometry,
    pub agent_state: AgentState,
    pub human_override_active: bool,
    pub cooldown_remaining_ms: u64,
    pub takeover_hotkey: String,
    pub held_keys: usize,
    pub held_buttons: usize,
    pub audit_count: usize,
}

/// Result payload for [`McpOp::ScreenCapture`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameCaptureResult {
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rgba_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoded_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<CaptureFormat>,
    pub geometry: DisplayGeometry,
    pub seq: u64,
    pub frame_hash: u64,
}

/// Result payload for [`McpOp::DevTelemetry`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub frames: u64,
    pub packets: u64,
    pub bytes: u64,
    pub idr_requests: u64,
    pub frames_lost_on_send: u64,
    pub frames_replaced: u64,
    pub fps: f64,
    pub capture_ms: f64,
    pub encode_ms: f64,
    pub network_ms: f64,
    pub decode_ms: f64,
    pub present_ms: f64,
    pub pacing_variance_ms: f64,
    pub jitter_buffer_ms: f64,
    pub packet_loss_pct: f64,
    pub bitrate_kbps: u32,
    pub codec: String,
    pub chroma_444: bool,
    pub hdr: bool,
    pub mcp_idle_overhead_us: u64,
}

/// One log record returned by [`McpOp::DevLogs`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevLogEntry {
    pub timestamp_ms: u64,
    pub level: String,
    pub target: String,
    pub message: String,
}

/// Developer configuration operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DevConfigAction {
    Get,
    Diff,
    Patch,
    SwitchProfile,
    VerifyMigration,
}

/// Synthetic fault kind for [`McpOp::DevFaultInject`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DevFaultKind {
    IdrRequest,
    PacketLossPct,
    JitterMs,
    BandwidthCapKbps,
    DisconnectReconnect,
    ClearAll,
}

/// Health report returned by [`McpOp::DevWatchdogs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WatchdogReport {
    pub virtual_display_active: bool,
    pub virtual_display_orphaned: bool,
    pub audio_route_active: bool,
    pub audio_restored_cleanly: bool,
    pub held_keys_count: usize,
    pub held_buttons_count: usize,
    pub agent_watchdog_ok: bool,
}

/// Operation payload inside [`McpIpcRequest`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum McpOp {
    // Profile A: Computer use
    SessionStatus,
    ScreenCapture {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        crop: Option<CaptureCrop>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_width: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_height: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<CaptureFormat>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quality: Option<u8>,
        #[serde(default)]
        raw_rgba: bool,
    },
    MouseAction(MouseActionReq),
    KeyboardType {
        text: String,
    },
    KeyboardHotkey {
        keys: Vec<String>,
    },
    ClipboardGet,
    ClipboardSet {
        text: String,
    },
    AgentControl {
        action: AgentControlAction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
    },

    // Profile B: Dev diagnostics
    DevTelemetry,
    DevLogs {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
    },
    DevConfig {
        action: DevConfigAction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value_json: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
    DevFaultInject {
        kind: DevFaultKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
    },
    DevWatchdogs,
}

impl McpOp {
    /// Minimum profile authorized to invoke this operation.
    pub fn required_profile(&self) -> McpProfile {
        match self {
            Self::SessionStatus
            | Self::ScreenCapture { .. }
            | Self::MouseAction(_)
            | Self::KeyboardType { .. }
            | Self::KeyboardHotkey { .. }
            | Self::ClipboardGet
            | Self::ClipboardSet { .. }
            | Self::AgentControl { .. } => McpProfile::ComputerUse,
            Self::DevTelemetry
            | Self::DevLogs { .. }
            | Self::DevConfig { .. }
            | Self::DevFaultInject { .. }
            | Self::DevWatchdogs => McpProfile::Dev,
        }
    }

    /// Stable snake_case tool identifier for audit logging.
    pub fn tool_name(&self) -> &'static str {
        match self {
            Self::SessionStatus => "session_status",
            Self::ScreenCapture { .. } => "screen_capture",
            Self::MouseAction(_) => "mouse_action",
            Self::KeyboardType { .. } => "keyboard_type",
            Self::KeyboardHotkey { .. } => "keyboard_hotkey",
            Self::ClipboardGet => "clipboard_get",
            Self::ClipboardSet { .. } => "clipboard_set",
            Self::AgentControl { .. } => "agent_control",
            Self::DevTelemetry => "dev_telemetry",
            Self::DevLogs { .. } => "dev_logs",
            Self::DevConfig { .. } => "dev_config",
            Self::DevFaultInject { .. } => "dev_fault_inject",
            Self::DevWatchdogs => "dev_watchdogs",
        }
    }
}

/// Operation result payload inside [`McpIpcResponse`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpResult {
    SessionStatus(SessionStatusResult),
    ScreenCapture(FrameCaptureResult),
    Ack {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    Clipboard {
        text: String,
    },
    AgentControl {
        state: AgentState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hud: Option<AgentHudSnapshot>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        audit: Option<Vec<AgentActionEntry>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spectator_display_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    DevTelemetry(TelemetrySnapshot),
    DevLogs {
        entries: Vec<DevLogEntry>,
    },
    DevConfig {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        json: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        applied: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    DevFaultInject {
        applied: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    DevWatchdogs(WatchdogReport),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_geometry(
        stream_w: u32,
        stream_h: u32,
        logical_w: u32,
        logical_h: u32,
        dpi: f32,
    ) -> DisplayGeometry {
        DisplayGeometry {
            stream_width: stream_w,
            stream_height: stream_h,
            logical_width: logical_w,
            logical_height: logical_h,
            dpi_scale: dpi,
            display_id: Some("spectator-1".to_owned()),
            spectator_isolated: true,
        }
    }

    #[test]
    fn logical_to_stream_identity_and_hidpi() {
        let g1x = sample_geometry(1920, 1080, 1920, 1080, 1.0);
        assert_eq!(g1x.logical_to_stream(0.0, 0.0), Ok((0, 0)));
        assert_eq!(g1x.logical_to_stream(960.0, 540.0), Ok((960, 540)));
        assert_eq!(g1x.logical_to_stream(1919.0, 1079.0), Ok((1919, 1079)));

        // HiDPI 1.5x: 1280x720 logical -> 1920x1080 physical stream
        let g15x = sample_geometry(1920, 1080, 1280, 720, 1.5);
        assert_eq!(g15x.logical_to_stream(0.0, 0.0), Ok((0, 0)));
        assert_eq!(g15x.logical_to_stream(100.0, 200.0), Ok((150, 300)));
        assert_eq!(g15x.logical_to_stream(640.0, 360.0), Ok((960, 540)));
        assert_eq!(g15x.logical_to_stream(1279.0, 719.0), Ok((1919, 1079)));

        // HiDPI 2.0x: 1920x1080 logical -> 3840x2160 physical stream
        let g2x = sample_geometry(3840, 2160, 1920, 1080, 2.0);
        assert_eq!(g2x.logical_to_stream(960.0, 540.0), Ok((1920, 1080)));
        assert_eq!(g2x.logical_to_stream(1919.0, 1079.0), Ok((3838, 2158)));
        assert_eq!(g2x.logical_to_stream(1919.9, 1079.9), Ok((3839, 2159)));
    }

    #[test]
    fn logical_to_stream_rejects_invalid_and_oob_inputs() {
        let g = sample_geometry(1920, 1080, 1280, 720, 1.5);
        assert!(g.logical_to_stream(f64::NAN, 10.0).is_err());
        assert!(g.logical_to_stream(10.0, f64::NAN).is_err());
        assert!(g.logical_to_stream(f64::INFINITY, 10.0).is_err());
        assert!(g.logical_to_stream(10.0, f64::NEG_INFINITY).is_err());
        assert!(g.logical_to_stream(-0.1, 0.0).is_err());
        assert!(g.logical_to_stream(0.0, -1.0).is_err());
        assert!(g.logical_to_stream(1280.0, 0.0).is_err());
        assert!(g.logical_to_stream(0.0, 720.0).is_err());
        assert!(g.logical_to_stream(9999.0, 9999.0).is_err());

        let zero_stream = sample_geometry(0, 1080, 1280, 720, 1.5);
        assert!(zero_stream.logical_to_stream(0.0, 0.0).is_err());
        let zero_logical = sample_geometry(1920, 1080, 0, 720, 1.5);
        assert!(zero_logical.logical_to_stream(0.0, 0.0).is_err());
    }

    #[test]
    fn request_and_response_json_round_trip_all_ops() {
        let ops = vec![
            McpOp::SessionStatus,
            McpOp::ScreenCapture {
                crop: Some(CaptureCrop {
                    x: 10,
                    y: 20,
                    width: 640,
                    height: 360,
                }),
                max_width: Some(1280),
                max_height: Some(720),
                format: Some(CaptureFormat::Webp),
                quality: Some(85),
                raw_rgba: false,
            },
            McpOp::MouseAction(MouseActionReq {
                kind: MouseActionKind::Drag,
                x: Some(10.5),
                y: Some(20.5),
                to_x: Some(200.0),
                to_y: Some(300.0),
                button: Some(MouseButton::Left),
                scroll_x: 0,
                scroll_y: -3,
            }),
            McpOp::KeyboardType {
                text: "hello".to_owned(),
            },
            McpOp::KeyboardHotkey {
                keys: vec!["Ctrl".to_owned(), "Shift".to_owned(), "P".to_owned()],
            },
            McpOp::ClipboardGet,
            McpOp::ClipboardSet {
                text: "secret".to_owned(),
            },
            McpOp::AgentControl {
                action: AgentControlAction::RequestControl,
                reason: Some("inspect UI".to_owned()),
                limit: Some(5),
            },
            McpOp::DevTelemetry,
            McpOp::DevLogs {
                level: Some("warn".to_owned()),
                target: Some("butterpollo_session".to_owned()),
                limit: Some(50),
            },
            McpOp::DevConfig {
                action: DevConfigAction::Patch,
                key: Some("fps".to_owned()),
                value_json: Some("120".to_owned()),
                profile: None,
            },
            McpOp::DevFaultInject {
                kind: DevFaultKind::PacketLossPct,
                value: Some(2.5),
                duration_ms: Some(3_000),
            },
            McpOp::DevWatchdogs,
        ];

        for (idx, op) in ops.into_iter().enumerate() {
            let req = McpIpcRequest {
                id: idx as u64 + 1,
                version: IPC_PROTOCOL_VERSION,
                profile: op.required_profile(),
                op,
            };
            let json = serde_json::to_string(&req).expect("serialize request");
            let decoded: McpIpcRequest = serde_json::from_str(&json).expect("deserialize request");
            assert_eq!(decoded, req);
        }

        let geom = sample_geometry(1920, 1080, 1280, 720, 1.5);
        let ok_responses = vec![
            McpIpcResponse::ok(
                1,
                McpResult::SessionStatus(SessionStatusResult {
                    target: McpTarget::Nightjar,
                    streaming: true,
                    mode: "work".to_owned(),
                    active_app: Some("Desktop".to_owned()),
                    geometry: geom.clone(),
                    agent_state: AgentState::Idle,
                    human_override_active: false,
                    cooldown_remaining_ms: 0,
                    takeover_hotkey: DEFAULT_PANIC_HOTKEY.to_owned(),
                    held_keys: 0,
                    held_buttons: 0,
                    audit_count: 2,
                }),
            ),
            McpIpcResponse::ok(
                2,
                McpResult::ScreenCapture(FrameCaptureResult {
                    width: 1280,
                    height: 720,
                    rgba_base64: None,
                    encoded_base64: Some("AAAA".to_owned()),
                    format: Some(CaptureFormat::Png),
                    geometry: geom,
                    seq: 42,
                    frame_hash: 0xdead_beef,
                }),
            ),
            McpIpcResponse::ok(3, McpResult::Ack { detail: None }),
            McpIpcResponse::ok(
                4,
                McpResult::Clipboard {
                    text: "copied".to_owned(),
                },
            ),
            McpIpcResponse::ok(
                5,
                McpResult::AgentControl {
                    state: AgentState::Active,
                    hud: Some(AgentHudSnapshot {
                        enabled: true,
                        active: true,
                        paused: false,
                        state: AgentState::Active,
                        takeover_hotkey: DEFAULT_PANIC_HOTKEY.to_owned(),
                        cooldown_remaining_ms: 0,
                        recent_actions: vec![AgentActionEntry {
                            timestamp_ms: 1000,
                            tool: "clipboard_set".to_owned(),
                            summary: redact_clipboard_summary(6),
                            outcome: AgentActionOutcome::Allowed,
                        }],
                    }),
                    audit: None,
                    spectator_display_id: Some("spectator-1".to_owned()),
                    detail: None,
                },
            ),
            McpIpcResponse::ok(
                6,
                McpResult::DevTelemetry(TelemetrySnapshot {
                    frames: 1000,
                    packets: 5000,
                    bytes: 4_000_000,
                    idr_requests: 3,
                    frames_lost_on_send: 0,
                    frames_replaced: 1,
                    fps: 120.0,
                    capture_ms: 1.2,
                    encode_ms: 2.1,
                    network_ms: 0.8,
                    decode_ms: 1.5,
                    present_ms: 0.6,
                    pacing_variance_ms: 0.2,
                    jitter_buffer_ms: 2.0,
                    packet_loss_pct: 0.0,
                    bitrate_kbps: 45_000,
                    codec: "hevc".to_owned(),
                    chroma_444: true,
                    hdr: false,
                    mcp_idle_overhead_us: 12,
                }),
            ),
            McpIpcResponse::ok(
                7,
                McpResult::DevLogs {
                    entries: vec![DevLogEntry {
                        timestamp_ms: 500,
                        level: "INFO".to_owned(),
                        target: "nightjar".to_owned(),
                        message: "connected".to_owned(),
                    }],
                },
            ),
            McpIpcResponse::ok(
                8,
                McpResult::DevConfig {
                    json: Some("{\"fps\":120}".to_owned()),
                    applied: Some(true),
                    detail: None,
                },
            ),
            McpIpcResponse::ok(
                9,
                McpResult::DevFaultInject {
                    applied: true,
                    detail: Some("injected".to_owned()),
                },
            ),
            McpIpcResponse::ok(
                10,
                McpResult::DevWatchdogs(WatchdogReport {
                    virtual_display_active: true,
                    virtual_display_orphaned: false,
                    audio_route_active: true,
                    audio_restored_cleanly: true,
                    held_keys_count: 0,
                    held_buttons_count: 0,
                    agent_watchdog_ok: true,
                }),
            ),
            McpIpcResponse::err(11, McpErrorCode::Preempted, "human took over"),
        ];

        for resp in ok_responses {
            let json = serde_json::to_string(&resp).expect("serialize response");
            let decoded: McpIpcResponse =
                serde_json::from_str(&json).expect("deserialize response");
            assert_eq!(decoded, resp);
        }
    }

    #[test]
    fn request_rejects_unknown_top_level_fields() {
        let bad = r#"{"id":1,"version":1,"profile":"computer_use","op":{"op":"session_status"},"extra":true}"#;
        assert!(serde_json::from_str::<McpIpcRequest>(bad).is_err());
    }
}
