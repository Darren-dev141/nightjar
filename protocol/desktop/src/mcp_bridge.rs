//! Hardened localhost MCP IPC bridge for Nightjar Desktop.
//!
//! Disabled by default: the socket/pipe is only bound when `--enable-mcp-bridge`
//! is explicitly passed on the command line, and `AgentGuard` defaults to
//! `enabled: false` unless `--mcp-allow-control` is also passed.
//!
//! Transport uses newline-delimited JSON (`McpIpcRequest` / `McpIpcResponse`)
//! from `rubylight_native_api::mcp_ipc` (zero `rmcp` dependency):
//! - Linux: `$XDG_RUNTIME_DIR/nightjar-mcp/mcp.sock` (`0700` dir, `0600` socket)
//!   with `SO_PEERCRED` peer-UID verification.
//! - macOS: `<temp_dir>/nightjar-mcp-<euid>/mcp.sock` (`0700` dir, `0600` socket)
//!   with `getpeereid` peer-UID verification.
//! - Windows: `\\.\pipe\nightjar-mcp-<SID>` with `PIPE_REJECT_REMOTE_CLIENTS`,
//!   `FILE_FLAG_FIRST_PIPE_INSTANCE`, restrictive owner-only SDDL, and owner SID check.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nightjar_core::http::native_api::mcp_ipc::{
    AgentControlAction, AgentGuard, AgentGuardConfig, AgentHudSnapshot, AgentState, CaptureCrop,
    CaptureFormat, DevLogEntry, DisplayGeometry, FrameCaptureResult, HeldRelease,
    IPC_PROTOCOL_VERSION, MAX_IPC_REQUEST_BYTES, MAX_IPC_RESPONSE_BYTES, McpErrorCode,
    McpIpcRequest, McpIpcResponse, McpOp, McpProfile, McpResult, McpTarget, MouseActionKind,
    MouseActionReq, MouseButton, SessionStatusResult, TelemetrySnapshot, WatchdogReport,
    redact_clipboard_summary,
};

use crate::cli::McpBridgeCli;
use crate::hosts::Waker;

/// Maximum bounded commands queued from IPC threads to the main event loop.
const CMD_QUEUE_CAPACITY: usize = 32;
/// Maximum timeout waiting for the main thread to fulfill a synchronous IPC command.
const MAIN_REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// Timeout waiting for a single-frame renderer readback capture.
const CAPTURE_REPLY_TIMEOUT: Duration = Duration::from_secs(3);
/// Maximum lines returned by `DevLogs` when no limit is provided.
const DEFAULT_LOG_LIMIT: usize = 100;
/// Hard cap on `DevLogs` lines returned in a single response.
const MAX_LOG_LIMIT: usize = 500;

/// Monotonic wall-clock epoch milliseconds for `AgentGuard` timestamps.
pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis().min(u64::MAX as u128) as u64)
}

/// Request queued onto the main loop to capture a single RGBA frame off the hot path.
pub(crate) struct PendingCapture {
    pub(crate) id: u64,
    pub(crate) crop: Option<CaptureCrop>,
    pub(crate) max_width: Option<u32>,
    pub(crate) max_height: Option<u32>,
    pub(crate) format: Option<CaptureFormat>,
    pub(crate) quality: Option<u8>,
    pub(crate) raw_rgba: bool,
    pub(crate) reply: SyncSender<McpIpcResponse>,
}

/// Command dispatched from the IPC background thread to the UI/stream main thread.
pub(crate) enum BridgeCommand {
    ReleaseHeld(HeldRelease),
    SessionStatus {
        id: u64,
        reply: SyncSender<McpIpcResponse>,
    },
    CaptureFrame(PendingCapture),
    MouseAction {
        id: u64,
        expected_epoch: u64,
        req: MouseActionReq,
        reply: SyncSender<McpIpcResponse>,
    },
    KeyboardType {
        id: u64,
        expected_epoch: u64,
        text: String,
        reply: SyncSender<McpIpcResponse>,
    },
    KeyboardHotkey {
        id: u64,
        expected_epoch: u64,
        keys: Vec<String>,
        reply: SyncSender<McpIpcResponse>,
    },
    ClipboardGet {
        id: u64,
        expected_epoch: u64,
        reply: SyncSender<McpIpcResponse>,
    },
    ClipboardSet {
        id: u64,
        expected_epoch: u64,
        text: String,
        reply: SyncSender<McpIpcResponse>,
    },
    DevTelemetry {
        id: u64,
        reply: SyncSender<McpIpcResponse>,
    },
    DevLogs {
        id: u64,
        level: Option<String>,
        target: Option<String>,
        limit: usize,
        reply: SyncSender<McpIpcResponse>,
    },
    DevWatchdogs {
        id: u64,
        reply: SyncSender<McpIpcResponse>,
    },
}

struct BridgeShared {
    guard: Mutex<AgentGuard>,
    shutdown: AtomicBool,
    capture_seq: AtomicU64,
    pending_capture: AtomicBool,
    last_human_epoch: AtomicU64,
    last_idle_overhead_us: AtomicU64,
    cmd_tx: SyncSender<BridgeCommand>,
    wake: Waker,
}

impl BridgeShared {
    fn lock_guard(&self) -> std::sync::MutexGuard<'_, AgentGuard> {
        self.guard.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send_cmd(&self, cmd: BridgeCommand) -> Result<(), McpErrorCode> {
        match self.cmd_tx.try_send(cmd) {
            Ok(()) => {
                (self.wake)();
                Ok(())
            }
            Err(_) => Err(McpErrorCode::Busy),
        }
    }

    fn enqueue_release(&self, held: HeldRelease) {
        if held.is_empty() {
            return;
        }
        let _ = self.cmd_tx.try_send(BridgeCommand::ReleaseHeld(held));
        (self.wake)();
    }

    fn handle_request(&self, req: McpIpcRequest) -> McpIpcResponse {
        if req.version != IPC_PROTOCOL_VERSION {
            return McpIpcResponse::err(
                req.id,
                McpErrorCode::Invalid,
                format!(
                    "unsupported protocol version {} (expected {IPC_PROTOCOL_VERSION})",
                    req.version
                ),
            );
        }
        if req.op.required_profile() == McpProfile::Dev && req.profile != McpProfile::Dev {
            return McpIpcResponse::err(
                req.id,
                McpErrorCode::Invalid,
                format!("operation {} requires dev profile", req.op.tool_name()),
            );
        }
        let now = now_ms();
        match req.op {
            McpOp::AgentControl {
                action,
                reason,
                limit,
            } => self.handle_agent_control(req.id, now, action, reason.as_deref(), limit),
            McpOp::SessionStatus => self.dispatch_and_wait(req.id, MAIN_REPLY_TIMEOUT, |reply| {
                BridgeCommand::SessionStatus { id: req.id, reply }
            }),
            McpOp::ScreenCapture {
                crop,
                max_width,
                max_height,
                format,
                quality,
                raw_rgba,
            } => {
                {
                    let mut guard = self.lock_guard();
                    if let Err(err) =
                        guard.authorize_action(now, "screen_capture", "single-frame capture")
                    {
                        return McpIpcResponse::err(req.id, err.code, err.message);
                    }
                }
                self.pending_capture.store(true, Ordering::Release);
                let resp = self.dispatch_and_wait(req.id, CAPTURE_REPLY_TIMEOUT, |reply| {
                    BridgeCommand::CaptureFrame(PendingCapture {
                        id: req.id,
                        crop,
                        max_width,
                        max_height,
                        format,
                        quality,
                        raw_rgba,
                        reply,
                    })
                });
                if !resp.ok {
                    self.pending_capture.store(false, Ordering::Release);
                }
                resp
            }
            McpOp::MouseAction(action) => {
                let summary = format!("{:?}", action.kind);
                let expected_epoch = {
                    let mut guard = self.lock_guard();
                    if let Err(err) = guard.authorize_action(now, "mouse_action", &summary) {
                        return McpIpcResponse::err(req.id, err.code, err.message);
                    }
                    let btn = action.button.unwrap_or(MouseButton::Left);
                    match action.kind {
                        MouseActionKind::Down => guard.note_button_down(btn, now),
                        MouseActionKind::Up => guard.note_button_up(btn, now),
                        _ => {}
                    }
                    guard.preempt_epoch()
                };
                self.dispatch_and_wait(req.id, MAIN_REPLY_TIMEOUT, |reply| {
                    BridgeCommand::MouseAction {
                        id: req.id,
                        expected_epoch,
                        req: action,
                        reply,
                    }
                })
            }
            McpOp::KeyboardType { text } => {
                let summary = format!("{} chars", text.chars().count());
                let expected_epoch = {
                    let mut guard = self.lock_guard();
                    if let Err(err) = guard.authorize_action(now, "keyboard_type", &summary) {
                        return McpIpcResponse::err(req.id, err.code, err.message);
                    }
                    guard.preempt_epoch()
                };
                self.dispatch_and_wait(req.id, MAIN_REPLY_TIMEOUT, |reply| {
                    BridgeCommand::KeyboardType {
                        id: req.id,
                        expected_epoch,
                        text,
                        reply,
                    }
                })
            }
            McpOp::KeyboardHotkey { keys } => {
                let summary = keys.join("+");
                let expected_epoch = {
                    let mut guard = self.lock_guard();
                    if let Err(err) = guard.authorize_action(now, "keyboard_hotkey", &summary) {
                        return McpIpcResponse::err(req.id, err.code, err.message);
                    }
                    guard.preempt_epoch()
                };
                self.dispatch_and_wait(req.id, MAIN_REPLY_TIMEOUT, |reply| {
                    BridgeCommand::KeyboardHotkey {
                        id: req.id,
                        expected_epoch,
                        keys,
                        reply,
                    }
                })
            }
            McpOp::ClipboardGet => {
                let expected_epoch = {
                    let mut guard = self.lock_guard();
                    if let Err(err) =
                        guard.authorize_action(now, "clipboard_get", &redact_clipboard_summary(0))
                    {
                        return McpIpcResponse::err(req.id, err.code, err.message);
                    }
                    guard.preempt_epoch()
                };
                self.dispatch_and_wait(req.id, MAIN_REPLY_TIMEOUT, |reply| {
                    BridgeCommand::ClipboardGet {
                        id: req.id,
                        expected_epoch,
                        reply,
                    }
                })
            }
            McpOp::ClipboardSet { text } => {
                let redacted = redact_clipboard_summary(text.len());
                let expected_epoch = {
                    let mut guard = self.lock_guard();
                    if let Err(err) = guard.authorize_action(now, "clipboard_set", &redacted) {
                        return McpIpcResponse::err(req.id, err.code, err.message);
                    }
                    guard.preempt_epoch()
                };
                self.dispatch_and_wait(req.id, MAIN_REPLY_TIMEOUT, |reply| {
                    BridgeCommand::ClipboardSet {
                        id: req.id,
                        expected_epoch,
                        text,
                        reply,
                    }
                })
            }
            McpOp::DevTelemetry => self.dispatch_and_wait(req.id, MAIN_REPLY_TIMEOUT, |reply| {
                BridgeCommand::DevTelemetry { id: req.id, reply }
            }),
            McpOp::DevLogs {
                level,
                target,
                limit,
            } => {
                let limit = limit.unwrap_or(DEFAULT_LOG_LIMIT).clamp(1, MAX_LOG_LIMIT);
                self.dispatch_and_wait(req.id, MAIN_REPLY_TIMEOUT, |reply| BridgeCommand::DevLogs {
                    id: req.id,
                    level,
                    target,
                    limit,
                    reply,
                })
            }
            McpOp::DevWatchdogs => self.dispatch_and_wait(req.id, MAIN_REPLY_TIMEOUT, |reply| {
                BridgeCommand::DevWatchdogs { id: req.id, reply }
            }),
            McpOp::DevConfig { .. } | McpOp::DevFaultInject { .. } => McpIpcResponse::err(
                req.id,
                McpErrorCode::Unsupported,
                format!(
                    "{} is not supported on Nightjar Desktop",
                    req.op.tool_name()
                ),
            ),
        }
    }

    fn handle_agent_control(
        &self,
        id: u64,
        now: u64,
        action: AgentControlAction,
        reason: Option<&str>,
        limit: Option<usize>,
    ) -> McpIpcResponse {
        let mut guard = self.lock_guard();
        let (result, released) = match action {
            AgentControlAction::RequestControl => {
                (guard.request_control(now, reason), HeldRelease::default())
            }
            AgentControlAction::ReleaseControl => {
                let held = guard.release_control(now);
                (Ok(guard.state(now)), held)
            }
            AgentControlAction::SelectSpectatorDisplay => (
                Err(nightjar_core::http::native_api::mcp_ipc::McpIpcError::new(
                    McpErrorCode::Unsupported,
                    "spectator virtual displays are managed by the Rubylight host",
                )),
                HeldRelease::default(),
            ),
            AgentControlAction::PauseForHuman => {
                let held = guard.note_human_input(now).unwrap_or_default();
                (Ok(guard.state(now)), held)
            }
            AgentControlAction::ApproveSession => {
                (guard.approve_session(now), HeldRelease::default())
            }
            AgentControlAction::DenySession => {
                let held = guard.deny_session(now);
                (Ok(guard.state(now)), held)
            }
            AgentControlAction::ResetKillSwitch => {
                guard.reset_kill_switch();
                (Ok(guard.state(now)), HeldRelease::default())
            }
            AgentControlAction::Status | AgentControlAction::AuditTail => {
                (Ok(guard.state(now)), HeldRelease::default())
            }
        };
        let hud = guard.hud_snapshot(now);
        let audit = if action == AgentControlAction::AuditTail {
            Some(guard.audit_tail(limit.unwrap_or(20).clamp(1, 64)))
        } else {
            None
        };
        drop(guard);
        if !released.is_empty() {
            self.enqueue_release(released);
        }
        (self.wake)();
        match result {
            Ok(state) => McpIpcResponse::ok(
                id,
                McpResult::AgentControl {
                    state,
                    hud: Some(hud),
                    audit,
                    spectator_display_id: None,
                    detail: None,
                },
            ),
            Err(err) => McpIpcResponse::err(id, err.code, err.message),
        }
    }

    fn dispatch_and_wait(
        &self,
        id: u64,
        timeout: Duration,
        build: impl FnOnce(SyncSender<McpIpcResponse>) -> BridgeCommand,
    ) -> McpIpcResponse {
        let (tx, rx) = mpsc::sync_channel(1);
        if let Err(code) = self.send_cmd(build(tx)) {
            return McpIpcResponse::err(id, code, "MCP main-loop command queue is full");
        }
        rx.recv_timeout(timeout).unwrap_or_else(|_| {
            McpIpcResponse::err(
                id,
                McpErrorCode::Internal,
                "timed out waiting for Nightjar main thread",
            )
        })
    }

    fn on_disconnect(&self) {
        let held = self.lock_guard().on_client_disconnect(now_ms());
        self.enqueue_release(held);
        (self.wake)();
    }
}

/// Owned handle to the localhost MCP IPC bridge listener and `AgentGuard`.
pub struct McpBridge {
    shared: Arc<BridgeShared>,
    cmd_rx: Receiver<BridgeCommand>,
    pending_captures: Vec<PendingCapture>,
    listener_thread: Option<JoinHandle<()>>,
    // Linux and macOS (unix): path to unlink when dropping the bridge listener.
    #[cfg(unix)]
    socket_path: PathBuf,
    // Windows: named pipe endpoint string (kernel destroys pipe on handle close).
    #[cfg(windows)]
    _pipe_name: String,
}

impl McpBridge {
    /// Starts the localhost IPC listener using CLI options and `AgentGuardConfig`.
    ///
    /// Fails closed: `AgentGuardConfig::default().enabled` is `false`, so control leases
    /// are rejected with `McpErrorCode::Disabled` unless `cli.allow_control` is `true`.
    pub fn start(cli: &McpBridgeCli, wake: Waker) -> Result<Self, String> {
        let guard_cfg = AgentGuardConfig {
            enabled: cli.allow_control,
            ..AgentGuardConfig::default()
        };
        Self::start_with_config(guard_cfg, cli.socket.as_deref(), wake)
    }

    /// Starts the localhost IPC listener with an explicit [`AgentGuardConfig`] and optional path.
    pub fn start_with_config(
        guard_cfg: AgentGuardConfig,
        socket_override: Option<&Path>,
        wake: Waker,
    ) -> Result<Self, String> {
        let (cmd_tx, cmd_rx) = mpsc::sync_channel(CMD_QUEUE_CAPACITY);
        let shared = Arc::new(BridgeShared {
            guard: Mutex::new(AgentGuard::new(guard_cfg)),
            shutdown: AtomicBool::new(false),
            capture_seq: AtomicU64::new(0),
            pending_capture: AtomicBool::new(false),
            last_human_epoch: AtomicU64::new(0),
            last_idle_overhead_us: AtomicU64::new(0),
            cmd_tx,
            wake,
        });

        // Linux and macOS (unix): bind local Unix domain socket with peer-UID check.
        #[cfg(unix)]
        let (socket_path, listener_thread) = {
            let path = os_unix::resolve_socket_path(socket_override)?;
            let thread = os_unix::spawn_listener(&path, shared.clone())?;
            (path, thread)
        };

        #[cfg(windows)]
        let (_pipe_name, listener_thread) = {
            let pipe = os_win::resolve_pipe_name(socket_override)?;
            let thread = os_win::spawn_listener(&pipe, shared.clone())?;
            (pipe, thread)
        };

        Ok(Self {
            shared,
            cmd_rx,
            pending_captures: Vec::new(),
            listener_thread: Some(listener_thread),
            // Linux and macOS (unix): store socket path for unlink on Drop.
            #[cfg(unix)]
            socket_path,
            #[cfg(windows)]
            _pipe_name,
        })
    }

    /// Returns the current [`AgentHudSnapshot`] for overlay rendering.
    pub fn hud_snapshot(&self) -> AgentHudSnapshot {
        self.shared.lock_guard().hud_snapshot(now_ms())
    }

    /// Records the last idle poll overhead in microseconds for `DevTelemetry`.
    pub fn set_idle_overhead_us(&self, us: u64) {
        self.shared
            .last_idle_overhead_us
            .store(us, Ordering::Relaxed);
    }

    /// Checks whether the physical human-input epoch advanced since the last poll.
    /// If so, notifies `AgentGuard` and returns any held agent inputs to release immediately.
    pub fn sync_human_input_epoch(&self, epoch: u64) -> Option<HeldRelease> {
        let prev = self.shared.last_human_epoch.load(Ordering::Acquire);
        if epoch == prev {
            return None;
        }
        self.shared.last_human_epoch.store(epoch, Ordering::Release);
        self.shared.lock_guard().note_human_input(now_ms())
    }

    /// Triggers the global panic kill switch and returns any held agent inputs to release.
    pub fn trigger_panic_kill_switch(&self) -> HeldRelease {
        self.shared.lock_guard().trigger_panic_kill_switch(now_ms())
    }

    /// Pauses active agent control for human override cooldown without modifying the physical
    /// input epoch, returning any held agent inputs that must be released immediately.
    pub fn pause_for_human(&self) -> Option<HeldRelease> {
        self.shared.lock_guard().note_human_input(now_ms())
    }

    /// Sweeps the stuck-key/button watchdog and returns any expired held inputs to release.
    pub fn sweep_watchdog(&self) -> HeldRelease {
        self.shared.lock_guard().sweep_watchdog(now_ms())
    }

    /// Releases any active agent lease and returns held inputs when the stream ends.
    pub fn on_stream_end(&mut self) -> HeldRelease {
        self.fail_pending_captures(McpErrorCode::NoSession, "streaming session ended");
        self.shared.lock_guard().release_control(now_ms())
    }

    /// Returns `true` when at least one single-frame `ScreenCapture` is awaiting readback.
    pub fn has_pending_capture(&self) -> bool {
        !self.pending_captures.is_empty() || self.shared.pending_capture.load(Ordering::Acquire)
    }

    /// Queues a `PendingCapture` so the render callback fulfills it on the next frame.
    pub(crate) fn queue_capture(&mut self, cap: PendingCapture) {
        self.shared.pending_capture.store(true, Ordering::Release);
        self.pending_captures.push(cap);
    }

    /// Verifies that `expected_epoch` still matches `AgentGuard::preempt_epoch()` and that
    /// the guard is still [`AgentState::Active`].
    pub fn check_action_epoch(&self, expected_epoch: u64) -> Result<(), (McpErrorCode, String)> {
        let now = now_ms();
        let guard = self.shared.lock_guard();
        if guard.preempt_epoch() != expected_epoch {
            return Err((
                McpErrorCode::Preempted,
                "action dropped because agent control was preempted or reset".to_owned(),
            ));
        }
        let state = guard.state(now);
        match state {
            AgentState::Active => Ok(()),
            AgentState::Disabled => Err((
                McpErrorCode::Disabled,
                "agent control is disabled".to_owned(),
            )),
            AgentState::Killed => Err((
                McpErrorCode::KillSwitch,
                "panic kill switch is active".to_owned(),
            )),
            AgentState::HumanPaused => Err((
                McpErrorCode::Preempted,
                "human takeover cooldown is active".to_owned(),
            )),
            AgentState::AwaitingApproval | AgentState::Idle => Err((
                McpErrorCode::AwaitingApproval,
                "agent control lease is no longer active".to_owned(),
            )),
        }
    }

    /// Builds a [`SessionStatusResult`] snapshot from live stream/app metadata and `AgentGuard`.
    pub fn build_session_status(
        &self,
        streaming: bool,
        mode: &str,
        active_app: Option<String>,
        geometry: DisplayGeometry,
        stream_held: (usize, usize),
    ) -> SessionStatusResult {
        let now = now_ms();
        let guard = self.shared.lock_guard();
        let agent_state = guard.state(now);
        SessionStatusResult {
            target: McpTarget::Nightjar,
            streaming,
            mode: mode.to_owned(),
            active_app,
            geometry,
            agent_state,
            human_override_active: agent_state == AgentState::HumanPaused,
            cooldown_remaining_ms: guard.cooldown_remaining_ms(now),
            takeover_hotkey: guard.config().panic_hotkey.clone(),
            held_keys: stream_held.0.max(guard.held_keys_count()),
            held_buttons: stream_held.1.max(guard.held_buttons_count()),
            audit_count: guard.audit_len(),
        }
    }

    /// Builds a [`WatchdogReport`] for `DevWatchdogs`.
    pub fn build_watchdog_report(&self, stream_held: (usize, usize)) -> WatchdogReport {
        let guard = self.shared.lock_guard();
        let held_keys_count = stream_held.0.max(guard.held_keys_count());
        let held_buttons_count = stream_held.1.max(guard.held_buttons_count());
        WatchdogReport {
            virtual_display_active: false,
            virtual_display_orphaned: false,
            audio_route_active: false,
            audio_restored_cleanly: true,
            held_keys_count,
            held_buttons_count,
            agent_watchdog_ok: held_keys_count == 0 && held_buttons_count == 0,
        }
    }

    /// Drains all pending commands currently queued from IPC threads (non-blocking).
    pub(crate) fn drain_commands(&mut self) -> Vec<BridgeCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = self.cmd_rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    /// Fulfills all pending single-frame capture requests using the raw RGBA buffer read
    /// from the renderer. Heavy cropping/resizing/PNG/JPEG/base64 encoding runs off the
    /// render thread.
    pub fn fulfill_captures(
        &mut self,
        captured: Result<(u32, u32, Vec<u8>), String>,
        geometry: DisplayGeometry,
    ) {
        self.shared.pending_capture.store(false, Ordering::Release);
        let pending = std::mem::take(&mut self.pending_captures);
        if pending.is_empty() {
            return;
        }
        let (width, height, rgba) = match captured {
            Ok(data) => data,
            Err(err) => {
                for cap in pending {
                    let _ = cap.reply.send(McpIpcResponse::err(
                        cap.id,
                        McpErrorCode::Internal,
                        format!("frame readback failed: {err}"),
                    ));
                }
                return;
            }
        };
        let seq = self.shared.capture_seq.fetch_add(1, Ordering::Relaxed) + 1;
        let rgba = Arc::new(rgba);
        let _ = std::thread::Builder::new()
            .name("nightjar-mcp-encode".into())
            .spawn(move || {
                for cap in pending {
                    let resp = encode_capture_response(&cap, width, height, &rgba, &geometry, seq);
                    let _ = cap.reply.send(resp);
                }
            });
    }

    /// Fails all queued captures immediately (e.g. when no session is active).
    pub fn fail_pending_captures(&mut self, code: McpErrorCode, message: &str) {
        self.shared.pending_capture.store(false, Ordering::Release);
        for cap in self.pending_captures.drain(..) {
            let _ = cap
                .reply
                .send(McpIpcResponse::err(cap.id, code, message.to_owned()));
        }
    }

    /// Last measured idle overhead in microseconds.
    pub fn idle_overhead_us(&self) -> u64 {
        self.shared.last_idle_overhead_us.load(Ordering::Relaxed)
    }

    /// Returns a default [`DisplayGeometry`] when not actively streaming.
    pub fn idle_geometry() -> DisplayGeometry {
        DisplayGeometry {
            stream_width: 0,
            stream_height: 0,
            logical_width: 0,
            logical_height: 0,
            dpi_scale: 1.0,
            display_id: None,
            spectator_isolated: false,
        }
    }

    /// Reads the tail of the persistent Nightjar log file for `DevLogs`.
    pub fn read_dev_logs(
        level: Option<&str>,
        target: Option<&str>,
        limit: usize,
    ) -> Result<Vec<DevLogEntry>, String> {
        let dir = crate::logfile::logs_dir().map_err(|e| e.to_string())?;
        let path = dir.join(crate::logfile::CURRENT);
        let content = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let level_filter = level.map(str::to_ascii_lowercase);
        let target_filter = target.map(str::to_ascii_lowercase);
        let mut entries = Vec::new();
        for line in content.lines().rev() {
            if let Some(ref lvl) = level_filter
                && !line.to_ascii_lowercase().contains(lvl)
            {
                continue;
            }
            if let Some(ref tgt) = target_filter
                && !line.to_ascii_lowercase().contains(tgt)
            {
                continue;
            }
            entries.push(DevLogEntry {
                timestamp_ms: now_ms(),
                level: "INFO".to_owned(),
                target: "nightjar".to_owned(),
                message: line.to_owned(),
            });
            if entries.len() >= limit {
                break;
            }
        }
        entries.reverse();
        Ok(entries)
    }

    /// Fills a default `DevTelemetry` response when no session is active.
    pub fn no_session_telemetry(id: u64) -> McpIpcResponse {
        McpIpcResponse::err(id, McpErrorCode::NoSession, "no active streaming session")
    }

    /// Helper wrapping a live [`TelemetrySnapshot`] into an OK IPC response.
    pub fn ok_telemetry(id: u64, snap: TelemetrySnapshot) -> McpIpcResponse {
        McpIpcResponse::ok(id, McpResult::DevTelemetry(snap))
    }
}

impl Drop for McpBridge {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Release);
        self.fail_pending_captures(McpErrorCode::NoSession, "MCP bridge shutting down");
        if let Some(handle) = self.listener_thread.take() {
            let _ = handle.join();
        }
        // Linux and macOS (unix): unlink the socket file when the bridge shuts down.
        #[cfg(unix)]
        {
            let _ = std::fs::remove_file(&self.socket_path);
        }
    }
}

/// Reads bounded NDJSON lines from `reader`, dispatches each request, writes responses to `writer`,
/// and unconditionally runs `shared.on_disconnect()` when the connection closes.
fn serve_connection<R: Read, W: Write>(mut reader: R, mut writer: W, shared: &Arc<BridgeShared>) {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut overflow = false;
    loop {
        if shared.shutdown.load(Ordering::Acquire) {
            break;
        }
        let n = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => break,
        };
        let mut slice = &chunk[..n];
        while let Some(pos) = slice.iter().position(|&b| b == b'\n') {
            let part = &slice[..pos];
            slice = &slice[pos + 1..];
            let resp = if overflow || buf.len() + part.len() > MAX_IPC_REQUEST_BYTES {
                overflow = false;
                buf.clear();
                McpIpcResponse::err(
                    0,
                    McpErrorCode::Invalid,
                    "request frame exceeded 64 KiB limit",
                )
            } else {
                buf.extend_from_slice(part);
                let line = std::mem::take(&mut buf);
                if line.iter().all(|b| b.is_ascii_whitespace()) {
                    continue;
                }
                match serde_json::from_slice::<McpIpcRequest>(&line) {
                    Ok(req) => shared.handle_request(req),
                    Err(e) => {
                        McpIpcResponse::err(0, McpErrorCode::Invalid, format!("invalid JSON: {e}"))
                    }
                }
            };
            if !write_response(&mut writer, resp) {
                shared.on_disconnect();
                return;
            }
        }
        if !slice.is_empty() {
            if buf.len() + slice.len() > MAX_IPC_REQUEST_BYTES {
                overflow = true;
                buf.clear();
            } else if !overflow {
                buf.extend_from_slice(slice);
            }
        }
    }
    shared.on_disconnect();
}

fn write_response<W: Write>(writer: &mut W, resp: McpIpcResponse) -> bool {
    let id = resp.id;
    let mut encoded = match serde_json::to_vec(&resp) {
        Ok(bytes) => bytes,
        Err(e) => {
            let fallback = McpIpcResponse::err(
                id,
                McpErrorCode::Internal,
                format!("failed to serialize response: {e}"),
            );
            match serde_json::to_vec(&fallback) {
                Ok(b) => b,
                Err(_) => return false,
            }
        }
    };
    if encoded.len() + 1 > MAX_IPC_RESPONSE_BYTES {
        let fallback = McpIpcResponse::err(
            id,
            McpErrorCode::Internal,
            "response frame exceeded 16 MiB limit",
        );
        encoded = match serde_json::to_vec(&fallback) {
            Ok(b) => b,
            Err(_) => return false,
        };
    }
    encoded.push(b'\n');
    writer.write_all(&encoded).is_ok() && writer.flush().is_ok()
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3_u64);
    }
    hash
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, rem) = input.as_chunks::<3>();
    for chunk in chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push(TABLE[(n & 0x3F) as usize] as char);
    }
    match rem.len() {
        1 => {
            let n = u32::from(rem[0]) << 16;
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = (u32::from(rem[0]) << 16) | (u32::from(rem[1]) << 8);
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

fn crop_and_scale_rgba(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    crop: Option<CaptureCrop>,
    max_width: Option<u32>,
    max_height: Option<u32>,
) -> Result<(u32, u32, Vec<u8>), String> {
    if src_w == 0 || src_h == 0 || src.len() < (src_w as usize) * (src_h as usize) * 4 {
        return Err("invalid RGBA frame buffer dimensions".to_owned());
    }
    let (cx, cy, cw, ch) = match crop {
        Some(c) => {
            if c.width == 0 || c.height == 0 || c.x >= src_w || c.y >= src_h {
                return Err("crop rectangle is out of bounds".to_owned());
            }
            let cw = c.width.min(src_w - c.x);
            let ch = c.height.min(src_h - c.y);
            (c.x, c.y, cw, ch)
        }
        None => (0, 0, src_w, src_h),
    };
    let mut scale = 1.0_f64;
    if let Some(mw) = max_width
        && mw > 0
        && cw > mw
    {
        scale = scale.min(f64::from(mw) / f64::from(cw));
    }
    if let Some(mh) = max_height
        && mh > 0
        && ch > mh
    {
        scale = scale.min(f64::from(mh) / f64::from(ch));
    }
    let out_w = ((f64::from(cw) * scale).round() as u32).max(1);
    let out_h = ((f64::from(ch) * scale).round() as u32).max(1);
    let mut out = Vec::with_capacity((out_w as usize) * (out_h as usize) * 4);
    for dy in 0..out_h {
        let sy = cy + ((u64::from(dy) * u64::from(ch)) / u64::from(out_h)) as u32;
        for dx in 0..out_w {
            let sx = cx + ((u64::from(dx) * u64::from(cw)) / u64::from(out_w)) as u32;
            let idx = ((sy as usize) * (src_w as usize) + (sx as usize)) * 4;
            out.extend_from_slice(&src[idx..idx + 3]);
            out.push(255);
        }
    }
    Ok((out_w, out_h, out))
}

fn encode_capture_response(
    cap: &PendingCapture,
    src_w: u32,
    src_h: u32,
    src_rgba: &[u8],
    geometry: &DisplayGeometry,
    seq: u64,
) -> McpIpcResponse {
    let (w, h, rgba) = match crop_and_scale_rgba(
        src_rgba,
        src_w,
        src_h,
        cap.crop,
        cap.max_width,
        cap.max_height,
    ) {
        Ok(res) => res,
        Err(e) => return McpIpcResponse::err(cap.id, McpErrorCode::Invalid, e),
    };
    let frame_hash = fnv1a_64(&rgba);
    if cap.raw_rgba {
        return McpIpcResponse::ok(
            cap.id,
            McpResult::ScreenCapture(FrameCaptureResult {
                width: w,
                height: h,
                rgba_base64: Some(base64_encode(&rgba)),
                encoded_base64: None,
                format: None,
                geometry: geometry.clone(),
                seq,
                frame_hash,
            }),
        );
    }
    let fmt = cap.format.unwrap_or(CaptureFormat::Png);
    let mut encoded = std::io::Cursor::new(Vec::new());
    let encode_res = match fmt {
        CaptureFormat::Png => image::write_buffer_with_format(
            &mut encoded,
            &rgba,
            w,
            h,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .map_err(|e| e.to_string()),
        CaptureFormat::Jpeg => {
            let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
            for px in rgba.as_chunks::<4>().0 {
                rgb.extend_from_slice(&px[..3]);
            }
            let quality = cap.quality.unwrap_or(85).clamp(1, 100);
            let mut encoder =
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, quality);
            encoder
                .encode(&rgb, w, h, image::ColorType::Rgb8.into())
                .map_err(|e| e.to_string())
        }
        CaptureFormat::Webp => {
            return McpIpcResponse::err(
                cap.id,
                McpErrorCode::Unsupported,
                "WebP encoding is not built into Nightjar Desktop; request png, jpeg, or raw_rgba",
            );
        }
    };
    if let Err(e) = encode_res {
        return McpIpcResponse::err(
            cap.id,
            McpErrorCode::Internal,
            format!("image encoding failed: {e}"),
        );
    }
    McpIpcResponse::ok(
        cap.id,
        McpResult::ScreenCapture(FrameCaptureResult {
            width: w,
            height: h,
            rgba_base64: None,
            encoded_base64: Some(base64_encode(encoded.get_ref())),
            format: Some(fmt),
            geometry: geometry.clone(),
            seq,
            frame_hash,
        }),
    )
}

// Linux and macOS (unix): local Unix domain socket IPC with peer-UID verification.
#[cfg(unix)]
mod os_unix {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};

    const IO_POLL_TIMEOUT: Duration = Duration::from_millis(100);

    pub(super) fn resolve_socket_path(override_path: Option<&Path>) -> Result<PathBuf, String> {
        let path = if let Some(custom) = override_path {
            custom.to_path_buf()
        } else {
            default_socket_path()?
        };
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            if !parent.exists() {
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(parent)
                    .map_err(|e| format!("create MCP socket dir {}: {e}", parent.display()))?;
            }
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
        Ok(path)
    }

    #[cfg(target_os = "linux")]
    fn default_socket_path() -> Result<PathBuf, String> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .ok_or_else(|| "XDG_RUNTIME_DIR is not set for nightjar-mcp socket".to_owned())?;
        Ok(PathBuf::from(runtime).join("nightjar-mcp").join("mcp.sock"))
    }

    #[cfg(target_os = "macos")]
    fn default_socket_path() -> Result<PathBuf, String> {
        // SAFETY: geteuid takes no arguments and cannot fail.
        let uid = unsafe { libc::geteuid() };
        Ok(std::env::temp_dir()
            .join(format!("nightjar-mcp-{uid}"))
            .join("mcp.sock"))
    }

    #[cfg(any(target_os = "ios", target_os = "tvos"))]
    fn default_socket_path() -> Result<PathBuf, String> {
        Err("MCP bridge Unix socket is not supported on iOS/tvOS".to_owned())
    }

    #[cfg(target_os = "linux")]
    fn peer_user(conn: &UnixStream) -> Option<u32> {
        // SAFETY: zeroed ucred is valid; getsockopt writes at most size_of::<libc::ucred>().
        unsafe {
            let mut peer: libc::ucred = std::mem::zeroed();
            let mut size = size_of::<libc::ucred>() as libc::socklen_t;
            let rc = libc::getsockopt(
                conn.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut peer).cast(),
                &mut size,
            );
            (rc == 0 && size as usize == size_of::<libc::ucred>()).then_some(peer.uid)
        }
    }

    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos"))]
    fn peer_user(conn: &UnixStream) -> Option<u32> {
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: getpeereid writes effective peer UID/GID for the connected Unix socket.
        (unsafe { libc::getpeereid(conn.as_raw_fd(), &mut uid, &mut gid) } == 0).then_some(uid)
    }

    pub(super) fn same_user(peer: Option<u32>, me: u32) -> bool {
        peer == Some(me)
    }

    pub(super) fn with_this_user(conn: &UnixStream) -> bool {
        // SAFETY: geteuid takes no arguments and cannot fail.
        same_user(peer_user(conn), unsafe { libc::geteuid() })
    }

    pub(super) fn spawn_listener(
        path: &Path,
        shared: Arc<BridgeShared>,
    ) -> Result<JoinHandle<()>, String> {
        let listener = match UnixListener::bind(path) {
            Ok(l) => l,
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                if UnixStream::connect(path).is_ok() {
                    return Err(format!("MCP socket already in use: {}", path.display()));
                }
                std::fs::remove_file(path)
                    .map_err(|rm| format!("remove stale MCP socket {}: {rm}", path.display()))?;
                UnixListener::bind(path)
                    .map_err(|b| format!("bind MCP socket {}: {b}", path.display()))?
            }
            Err(e) => return Err(format!("bind MCP socket {}: {e}", path.display())),
        };
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("set MCP socket nonblocking: {e}"))?;
        std::thread::Builder::new()
            .name("nightjar-mcp-ipc".into())
            .spawn(move || {
                while !shared.shutdown.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((conn, _)) => {
                            if !with_this_user(&conn) {
                                eprintln!(
                                    "nightjar: mcp_bridge: rejected peer with mismatched UID"
                                );
                                continue;
                            }
                            let _ = conn.set_nonblocking(false);
                            let _ = conn.set_read_timeout(Some(IO_POLL_TIMEOUT));
                            let _ = conn.set_write_timeout(Some(Duration::from_secs(2)));
                            let Ok(writer) = conn.try_clone() else {
                                continue;
                            };
                            serve_connection(conn, writer, &shared);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        Err(e) => {
                            eprintln!("nightjar: mcp_bridge: accept error: {e}");
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                }
            })
            .map_err(|e| format!("spawn MCP listener thread: {e}"))
    }
}

#[cfg(windows)]
mod os_win {
    use super::*;
    use std::io;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL,
        LocalFree, WAIT_OBJECT_0,
    };
    use windows::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT,
    };
    use windows::Win32::Security::{
        EqualSid, GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
        SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile,
        WriteFile,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, GetCurrentProcess, OpenProcessToken, WaitForSingleObject,
    };
    use windows::core::{PCWSTR, PWSTR};

    const IO_TIMEOUT_MS: u32 = 250;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    struct User(Vec<u64>);

    impl User {
        fn current() -> Option<Self> {
            // SAFETY: token handle closed locally; buffer sized by first call.
            unsafe {
                let mut token = HANDLE::default();
                OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
                let mut size = 0;
                let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
                let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
                let read = GetTokenInformation(
                    token,
                    TokenUser,
                    Some(buffer.as_mut_ptr().cast()),
                    size,
                    &mut size,
                );
                let _ = CloseHandle(token);
                read.ok()?;
                Some(Self(buffer))
            }
        }

        fn sid(&self) -> PSID {
            // SAFETY: buffer holds a valid TOKEN_USER returned by GetTokenInformation.
            unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
        }

        fn text(&self) -> Option<String> {
            let mut text = PWSTR::null();
            // SAFETY: valid SID; copied string freed with LocalFree.
            unsafe {
                ConvertSidToStringSidW(self.sid(), &mut text).ok()?;
                let copy = text.to_string().ok();
                let _ = LocalFree(Some(HLOCAL(text.0.cast())));
                copy
            }
        }

        fn owns(&self, pipe: HANDLE) -> bool {
            let mut owner = PSID::default();
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            // SAFETY: valid pipe handle; descriptor freed after EqualSid.
            unsafe {
                if GetSecurityInfo(
                    pipe,
                    SE_KERNEL_OBJECT,
                    OWNER_SECURITY_INFORMATION,
                    Some(&mut owner),
                    None,
                    None,
                    None,
                    Some(&mut descriptor),
                )
                .is_err()
                {
                    return false;
                }
                let same = EqualSid(owner, self.sid()).is_ok();
                let _ = LocalFree(Some(HLOCAL(descriptor.0)));
                same
            }
        }
    }

    pub(super) fn resolve_pipe_name(override_path: Option<&Path>) -> Result<String, String> {
        if let Some(custom) = override_path {
            return Ok(custom.to_string_lossy().into_owned());
        }
        let sid = User::current()
            .and_then(|u| u.text())
            .ok_or_else(|| "cannot determine current user SID for MCP named pipe".to_owned())?;
        Ok(format!(r"\\.\pipe\nightjar-mcp-{sid}"))
    }

    struct Owned(HANDLE);
    // SAFETY: kernel handle used by one thread at a time.
    unsafe impl Send for Owned {}

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: owned kernel handle closed once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    struct Conn {
        pipe: Owned,
        done: Owned,
    }

    impl Conn {
        fn new(pipe: Owned) -> io::Result<Self> {
            // SAFETY: unnamed manual-reset event for overlapped I/O.
            let done = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }?;
            Ok(Self {
                pipe,
                done: Owned(done),
            })
        }

        fn overlapped(&self) -> OVERLAPPED {
            OVERLAPPED {
                hEvent: self.done.0,
                ..Default::default()
            }
        }

        fn finish(
            &self,
            started: windows::core::Result<()>,
            overlapped: &OVERLAPPED,
            timeout_ms: u32,
        ) -> io::Result<u32> {
            let mut moved = 0;
            if let Err(e) = started {
                if e.code() != ERROR_IO_PENDING.to_hresult() {
                    return Err(e.into());
                }
                // SAFETY: handles valid; overlapped kept alive until operation ends.
                unsafe {
                    if WaitForSingleObject(self.done.0, timeout_ms) != WAIT_OBJECT_0 {
                        let _ = CancelIoEx(self.pipe.0, Some(overlapped));
                        let _ = GetOverlappedResult(self.pipe.0, overlapped, &mut moved, true);
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                }
            }
            // SAFETY: operation finished.
            unsafe { GetOverlappedResult(self.pipe.0, overlapped, &mut moved, false) }?;
            Ok(moved)
        }

        fn accept_poll(&self) -> io::Result<bool> {
            let mut ov = self.overlapped();
            // SAFETY: valid pipe handle and overlapped struct.
            let started = unsafe { ConnectNamedPipe(self.pipe.0, Some(&raw mut ov)) };
            if matches!(&started, Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult()) {
                return Ok(true);
            }
            match self.finish(started, &ov, IO_TIMEOUT_MS) {
                Ok(_) => Ok(true),
                Err(e) if e.kind() == io::ErrorKind::TimedOut => Ok(false),
                Err(e) => Err(e),
            }
        }
    }

    impl Read for &Conn {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let mut ov = self.overlapped();
            // SAFETY: valid pipe handle, buffer, and overlapped struct.
            let started =
                unsafe { ReadFile(self.pipe.0, Some(&mut *buffer), None, Some(&raw mut ov)) };
            self.finish(started, &ov, IO_TIMEOUT_MS).map(|n| n as usize)
        }
    }

    impl Write for &Conn {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            let mut ov = self.overlapped();
            // SAFETY: valid pipe handle, buffer, and overlapped struct.
            let started = unsafe { WriteFile(self.pipe.0, Some(buffer), None, Some(&raw mut ov)) };
            self.finish(started, &ov, 2_000).map(|n| n as usize)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn create_pipe(name: &str) -> Result<Owned, String> {
        let user = User::current().ok_or_else(|| "cannot read current user SID".to_owned())?;
        let sid = user
            .text()
            .ok_or_else(|| "current user has no SID".to_owned())?;
        let rules = wide(&format!("O:{sid}D:P(A;;GA;;;{sid})"));
        let pipe_name = wide(name);
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: owner-only DACL, first instance, reject remote clients.
        let pipe = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(rules.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
            .map_err(|e| e.to_string())?;
            let attrs = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let handle = CreateNamedPipeW(
                PCWSTR(pipe_name.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                64 * 1024,
                64 * 1024,
                0,
                Some(&attrs),
            );
            let res = if handle.is_invalid() {
                Err(io::Error::last_os_error().to_string())
            } else {
                Ok(Owned(handle))
            };
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
            res
        }?;
        if !user.owns(pipe.0) {
            return Err("created MCP pipe owner SID verification failed".to_owned());
        }
        Ok(pipe)
    }

    pub(super) fn spawn_listener(
        name: &str,
        shared: Arc<BridgeShared>,
    ) -> Result<JoinHandle<()>, String> {
        let pipe = create_pipe(name)?;
        let conn = Conn::new(pipe).map_err(|e| e.to_string())?;
        std::thread::Builder::new()
            .name("nightjar-mcp-ipc".into())
            .spawn(move || {
                while !shared.shutdown.load(Ordering::Acquire) {
                    match conn.accept_poll() {
                        Ok(true) => {
                            serve_connection(&conn, &conn, &shared);
                            // SAFETY: owned pipe handle.
                            let _ = unsafe { DisconnectNamedPipe(conn.pipe.0) };
                        }
                        Ok(false) => continue,
                        Err(e) if e.raw_os_error() == Some(ERROR_NO_DATA.0 as i32) => {
                            // SAFETY: owned pipe handle.
                            let _ = unsafe { DisconnectNamedPipe(conn.pipe.0) };
                        }
                        Err(e) => {
                            eprintln!("nightjar: mcp_bridge: pipe accept error: {e}");
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                }
            })
            .map_err(|e| format!("spawn MCP pipe thread: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn test_waker() -> (Arc<AtomicUsize>, Waker) {
        let n = Arc::new(AtomicUsize::new(0));
        let inner = n.clone();
        let w: Waker = Arc::new(move || {
            inner.fetch_add(1, Ordering::SeqCst);
        });
        (n, w)
    }

    #[test]
    fn base64_and_crop_scale_round_trip() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        let rgba = vec![255u8; 4 * 4 * 4];
        let (w, h, out) = crop_and_scale_rgba(
            &rgba,
            4,
            4,
            Some(CaptureCrop {
                x: 1,
                y: 1,
                width: 2,
                height: 2,
            }),
            Some(2),
            Some(2),
        )
        .unwrap();
        assert_eq!((w, h, out.len()), (2, 2, 16));
    }

    // Linux and macOS (unix): real loopback Unix domain socket integration tests.
    #[cfg(unix)]
    mod unix_tests {
        use super::*;
        use std::io::{BufRead, BufReader};
        use std::os::unix::net::UnixStream;

        fn send_req(
            stream: &mut UnixStream,
            id: u64,
            profile: McpProfile,
            op: McpOp,
        ) -> McpIpcResponse {
            let req = McpIpcRequest {
                id,
                version: IPC_PROTOCOL_VERSION,
                profile,
                op,
            };
            let mut line = serde_json::to_vec(&req).unwrap();
            line.push(b'\n');
            stream.write_all(&line).unwrap();
            stream.flush().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut resp_line = String::new();
            reader.read_line(&mut resp_line).unwrap();
            serde_json::from_str(&resp_line).unwrap()
        }

        fn temp_socket(tag: &str) -> PathBuf {
            std::env::temp_dir()
                .join(format!("nightjar-mcp-test-{}-{tag}", std::process::id()))
                .join("mcp.sock")
        }

        #[test]
        fn peer_cred_verification_rejects_other_users_and_root() {
            let (a, _b) = UnixStream::pair().unwrap();
            assert!(os_unix::with_this_user(&a));
            assert!(os_unix::same_user(Some(1000), 1000));
            assert!(!os_unix::same_user(Some(1001), 1000));
            assert!(!os_unix::same_user(Some(0), 1000));
            assert!(!os_unix::same_user(None, 1000));
        }

        #[test]
        fn disabled_by_default_rejects_control_and_unlinks_socket_on_drop() {
            let sock = temp_socket("disabled");
            let (_woken, wake) = test_waker();
            let cli = McpBridgeCli {
                enabled: true,
                allow_control: false,
                socket: Some(sock.clone()),
            };
            let bridge = McpBridge::start(&cli, wake).unwrap();
            assert!(sock.exists());

            let mut client = UnixStream::connect(&sock).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let resp = send_req(
                &mut client,
                1,
                McpProfile::ComputerUse,
                McpOp::AgentControl {
                    action: AgentControlAction::RequestControl,
                    reason: Some("test".to_owned()),
                    limit: None,
                },
            );
            assert!(!resp.ok);
            assert_eq!(resp.error.unwrap().code, McpErrorCode::Disabled);

            // Profile isolation: ComputerUse must not invoke Dev ops.
            let dev_denied = send_req(&mut client, 2, McpProfile::ComputerUse, McpOp::DevTelemetry);
            assert!(!dev_denied.ok);
            assert_eq!(dev_denied.error.unwrap().code, McpErrorCode::Invalid);

            drop(client);
            drop(bridge);
            assert!(!sock.exists(), "socket file must be unlinked on Drop");
            let _ = std::fs::remove_dir(sock.parent().unwrap());
        }

        #[test]
        fn approval_preemption_kill_switch_disconnect_and_hud_snapshot() {
            let sock = temp_socket("lifecycle");
            let (_woken, wake) = test_waker();
            let cfg = AgentGuardConfig {
                enabled: true,
                require_session_approval: true,
                human_takeover_cooldown_ms: 5_000,
                ..AgentGuardConfig::default()
            };
            let mut bridge = McpBridge::start_with_config(cfg, Some(&sock), wake).unwrap();

            // Helper responder drains main-thread MouseAction commands concurrently.
            let shared_ref = bridge.shared.clone();
            let mut client = UnixStream::connect(&sock).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();

            // 1. RequestControl -> AwaitingApproval
            let r1 = send_req(
                &mut client,
                1,
                McpProfile::ComputerUse,
                McpOp::AgentControl {
                    action: AgentControlAction::RequestControl,
                    reason: Some("automate".to_owned()),
                    limit: None,
                },
            );
            assert!(r1.ok);
            match r1.result.unwrap() {
                McpResult::AgentControl { state, hud, .. } => {
                    assert_eq!(state, AgentState::AwaitingApproval);
                    assert!(!hud.unwrap().active);
                }
                other => panic!("unexpected result: {other:?}"),
            }

            // 2. Action denied while awaiting approval
            let r2 = send_req(
                &mut client,
                2,
                McpProfile::ComputerUse,
                McpOp::MouseAction(MouseActionReq {
                    kind: MouseActionKind::Down,
                    x: Some(10.0),
                    y: Some(20.0),
                    to_x: None,
                    to_y: None,
                    button: Some(MouseButton::Left),
                    scroll_x: 0,
                    scroll_y: 0,
                }),
            );
            assert!(!r2.ok);
            assert_eq!(r2.error.unwrap().code, McpErrorCode::AwaitingApproval);

            // 3. ApproveSession -> Active & HUD snapshot reflects active=true
            let r3 = send_req(
                &mut client,
                3,
                McpProfile::ComputerUse,
                McpOp::AgentControl {
                    action: AgentControlAction::ApproveSession,
                    reason: None,
                    limit: None,
                },
            );
            assert!(r3.ok);
            let hud = bridge.hud_snapshot();
            assert!(hud.active);
            assert!(!hud.paused);
            assert_eq!(hud.state, AgentState::Active);

            // 4. Hold left mouse button down via background thread while we ack from bridge
            let mut bg_client = client.try_clone().unwrap();
            let t = std::thread::spawn(move || {
                send_req(
                    &mut bg_client,
                    4,
                    McpProfile::ComputerUse,
                    McpOp::MouseAction(MouseActionReq {
                        kind: MouseActionKind::Down,
                        x: Some(10.0),
                        y: Some(20.0),
                        to_x: None,
                        to_y: None,
                        button: Some(MouseButton::Left),
                        scroll_x: 0,
                        scroll_y: 0,
                    }),
                )
            });
            let mut acked = false;
            for _ in 0..100 {
                for cmd in bridge.drain_commands() {
                    if let BridgeCommand::MouseAction { id, reply, .. } = cmd {
                        let _ = reply.send(McpIpcResponse::ok(id, McpResult::Ack { detail: None }));
                        acked = true;
                    }
                }
                if acked {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(acked, "expected MouseAction command");
            assert!(t.join().unwrap().ok);

            // 5. Disconnect releases stuck held mouse button and returns to Idle
            drop(client);
            let mut saw_release = false;
            for _ in 0..100 {
                for cmd in bridge.drain_commands() {
                    if let BridgeCommand::ReleaseHeld(held) = cmd
                        && held.buttons.contains(&MouseButton::Left)
                    {
                        saw_release = true;
                    }
                }
                if saw_release {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(
                saw_release,
                "disconnect must emit HeldRelease for held button"
            );
            assert_eq!(bridge.hud_snapshot().state, AgentState::Idle);

            // 6. Reconnect, activate, test physical human-input preemption + cooldown
            let mut c2 = UnixStream::connect(&sock).unwrap();
            c2.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let _ = send_req(
                &mut c2,
                5,
                McpProfile::ComputerUse,
                McpOp::AgentControl {
                    action: AgentControlAction::RequestControl,
                    reason: None,
                    limit: None,
                },
            );
            let _ = send_req(
                &mut c2,
                6,
                McpProfile::ComputerUse,
                McpOp::AgentControl {
                    action: AgentControlAction::ApproveSession,
                    reason: None,
                    limit: None,
                },
            );
            shared_ref
                .lock_guard()
                .note_key_down("Shift".to_owned(), now_ms());
            let held_preempt = bridge.sync_human_input_epoch(1).expect("must preempt");
            assert_eq!(held_preempt.keys, vec!["Shift".to_owned()]);
            let hud_paused = bridge.hud_snapshot();
            assert!(!hud_paused.active);
            assert!(hud_paused.paused);
            assert!(hud_paused.cooldown_remaining_ms > 0);
            let blocked = send_req(&mut c2, 7, McpProfile::ComputerUse, McpOp::ClipboardGet);
            assert!(!blocked.ok);
            assert_eq!(blocked.error.unwrap().code, McpErrorCode::Preempted);

            // 7. Panic kill switch blocks control until explicit reset
            let _ = bridge.trigger_panic_kill_switch();
            assert_eq!(bridge.hud_snapshot().state, AgentState::Killed);
            let killed = send_req(
                &mut c2,
                8,
                McpProfile::ComputerUse,
                McpOp::AgentControl {
                    action: AgentControlAction::RequestControl,
                    reason: None,
                    limit: None,
                },
            );
            assert!(!killed.ok);
            assert_eq!(killed.error.unwrap().code, McpErrorCode::KillSwitch);

            let reset = send_req(
                &mut c2,
                9,
                McpProfile::ComputerUse,
                McpOp::AgentControl {
                    action: AgentControlAction::ResetKillSwitch,
                    reason: None,
                    limit: None,
                },
            );
            assert!(reset.ok);
            assert_eq!(bridge.hud_snapshot().state, AgentState::Idle);

            drop(c2);
            drop(bridge);
            let _ = std::fs::remove_dir(sock.parent().unwrap());
        }
    }
}
