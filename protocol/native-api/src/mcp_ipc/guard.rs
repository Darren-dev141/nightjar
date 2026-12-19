//! Non-negotiable MCP safety guardrail state machine.
//!
//! Enforces disabled-by-default agent control, explicit per-session human
//! approval, immediate human-input preemption with cooldown, global panic
//! kill switch, sliding 1-second rate limiting, stuck-key/button watchdog
//! release, disconnect cleanup, and a bounded redacted audit ring buffer.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use super::{
    AgentActionEntry, AgentActionOutcome, AgentHudSnapshot, AgentState, DEFAULT_PANIC_HOTKEY,
    McpErrorCode, McpIpcError, MouseButton, redact_clipboard_summary,
};

/// Maximum number of entries retained in the in-memory audit ring buffer.
pub const MAX_AUDIT_ENTRIES: usize = 64;
/// Number of most-recent audit entries included in [`AgentHudSnapshot`].
pub const HUD_AUDIT_TAIL_LEN: usize = 5;
/// Lower clamp bound for [`AgentGuardConfig::max_actions_per_sec`].
pub const MIN_MAX_ACTIONS_PER_SEC: u32 = 1;
/// Upper clamp bound for [`AgentGuardConfig::max_actions_per_sec`].
pub const MAX_MAX_ACTIONS_PER_SEC: u32 = 60;
/// Sliding window duration used for per-second action rate limiting.
const RATE_LIMIT_WINDOW_MS: u64 = 1_000;

/// Configuration for [`AgentGuard`].
///
/// Defaults are fail-closed: agent control starts disabled, requires explicit
/// human session approval, rate-limits actions to 10/s, pauses 5 s on human
/// input, releases stuck inputs after 5 s of inactivity, and prefers an
/// isolated spectator virtual display.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentGuardConfig {
    pub enabled: bool,
    pub require_session_approval: bool,
    pub panic_hotkey: String,
    pub human_takeover_cooldown_ms: u64,
    pub max_actions_per_sec: u32,
    pub stuck_key_timeout_ms: u64,
    pub prefer_spectator_virtual_display: bool,
}

impl Default for AgentGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            require_session_approval: true,
            panic_hotkey: DEFAULT_PANIC_HOTKEY.to_owned(),
            human_takeover_cooldown_ms: 5_000,
            max_actions_per_sec: 10,
            stuck_key_timeout_ms: 5_000,
            prefer_spectator_virtual_display: true,
        }
    }
}

impl AgentGuardConfig {
    fn normalized(mut self) -> Self {
        self.max_actions_per_sec = self
            .max_actions_per_sec
            .clamp(MIN_MAX_ACTIONS_PER_SEC, MAX_MAX_ACTIONS_PER_SEC);
        if self.panic_hotkey.trim().is_empty() {
            self.panic_hotkey = DEFAULT_PANIC_HOTKEY.to_owned();
        }
        self
    }
}

/// Held keyboard keys and mouse buttons that the host or client input injector
/// must release immediately.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldRelease {
    pub keys: Vec<String>,
    pub buttons: Vec<MouseButton>,
}

impl HeldRelease {
    /// Returns `true` when no keys or mouse buttons need releasing.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.buttons.is_empty()
    }
}

/// Stateful safety guardrail shared by Nightjar Desktop and Rubylight Host.
pub struct AgentGuard {
    config: AgentGuardConfig,
    state: AgentState,
    preempt_epoch: u64,
    resume_after_ms: Option<u64>,
    last_activity_ms: u64,
    held_keys: BTreeMap<String, u64>,
    held_buttons: BTreeMap<MouseButton, u64>,
    action_timestamps_ms: VecDeque<u64>,
    audit: VecDeque<AgentActionEntry>,
}

impl AgentGuard {
    /// Creates a new guardrail starting in [`AgentState::Disabled`] (unless
    /// `config.enabled` is `true`, in which case it starts in [`AgentState::Idle`]).
    pub fn new(config: AgentGuardConfig) -> Self {
        let config = config.normalized();
        let state = if config.enabled {
            AgentState::Idle
        } else {
            AgentState::Disabled
        };
        Self {
            config,
            state,
            preempt_epoch: 0,
            resume_after_ms: None,
            last_activity_ms: 0,
            held_keys: BTreeMap::new(),
            held_buttons: BTreeMap::new(),
            action_timestamps_ms: VecDeque::new(),
            audit: VecDeque::new(),
        }
    }

    /// Returns the normalized active configuration.
    pub fn config(&self) -> &AgentGuardConfig {
        &self.config
    }

    /// Monotonically incremented whenever control is preempted, denied, killed,
    /// disabled, or disconnected. Callers can compare this to drop stale queued actions.
    pub fn preempt_epoch(&self) -> u64 {
        self.preempt_epoch
    }

    /// Number of currently tracked held keyboard keys.
    pub fn held_keys_count(&self) -> usize {
        self.held_keys.len()
    }

    /// Number of currently tracked held mouse buttons.
    pub fn held_buttons_count(&self) -> usize {
        self.held_buttons.len()
    }

    /// Number of entries currently stored in the bounded audit ring buffer.
    pub fn audit_len(&self) -> usize {
        self.audit.len()
    }

    /// Updates guardrail configuration.
    ///
    /// Disabling immediately revokes any active lease, clears the rate-limit
    /// window, increments `preempt_epoch`, and returns all held keys/buttons to release.
    pub fn update_config(&mut self, config: AgentGuardConfig) -> HeldRelease {
        let config = config.normalized();
        let was_enabled = self.config.enabled;
        let now_enabled = config.enabled;
        self.config = config;

        if !now_enabled {
            self.state = AgentState::Disabled;
            self.resume_after_ms = None;
            self.action_timestamps_ms.clear();
            self.preempt_epoch = self.preempt_epoch.saturating_add(1);
            return self.release_all_held();
        }

        if !was_enabled && self.state == AgentState::Disabled {
            self.state = AgentState::Idle;
            self.resume_after_ms = None;
        }
        HeldRelease::default()
    }

    /// Returns remaining human-takeover cooldown in milliseconds at `now_ms`.
    pub fn cooldown_remaining_ms(&self, now_ms: u64) -> u64 {
        if self.state != AgentState::HumanPaused {
            return 0;
        }
        self.resume_after_ms
            .map(|end| end.saturating_sub(now_ms))
            .unwrap_or(0)
    }

    /// Returns the effective [`AgentState`] at `now_ms`.
    ///
    /// After a human-takeover cooldown expires, `HumanPaused` reports as
    /// [`AgentState::Idle`], requiring a fresh [`Self::request_control`] before
    /// actions can resume.
    pub fn state(&self, now_ms: u64) -> AgentState {
        if !self.config.enabled {
            return AgentState::Disabled;
        }
        if self.state == AgentState::HumanPaused && now_ms >= self.resume_after_ms.unwrap_or(0) {
            return AgentState::Idle;
        }
        self.state
    }

    /// Requests an agent control lease.
    ///
    /// Transitions to [`AgentState::AwaitingApproval`] when
    /// `require_session_approval` is enabled, otherwise directly to
    /// [`AgentState::Active`].
    pub fn request_control(
        &mut self,
        now_ms: u64,
        reason: Option<&str>,
    ) -> Result<AgentState, McpIpcError> {
        self.expire_cooldown_if_elapsed(now_ms);
        let summary = reason.unwrap_or("request_control");

        if !self.config.enabled {
            self.push_audit(now_ms, "agent_control", summary, AgentActionOutcome::Denied);
            return Err(McpIpcError::new(
                McpErrorCode::Disabled,
                "agent control is disabled",
            ));
        }

        if self.state == AgentState::Killed {
            self.push_audit(now_ms, "agent_control", summary, AgentActionOutcome::Denied);
            return Err(McpIpcError::new(
                McpErrorCode::KillSwitch,
                "panic kill switch is active; reset from the host or client UI",
            ));
        }

        if self.state == AgentState::HumanPaused {
            let rem = self.cooldown_remaining_ms(now_ms);
            self.push_audit(
                now_ms,
                "agent_control",
                format!("blocked by human cooldown ({rem} ms remaining)"),
                AgentActionOutcome::Preempted,
            );
            return Err(McpIpcError::new(
                McpErrorCode::Preempted,
                format!("human takeover cooldown active ({rem} ms remaining)"),
            ));
        }

        match self.state {
            AgentState::Active => Ok(AgentState::Active),
            AgentState::AwaitingApproval => Ok(AgentState::AwaitingApproval),
            AgentState::Idle | AgentState::Disabled => {
                if self.config.require_session_approval {
                    self.state = AgentState::AwaitingApproval;
                    self.push_audit(
                        now_ms,
                        "agent_control",
                        format!("awaiting approval: {summary}"),
                        AgentActionOutcome::Allowed,
                    );
                    Ok(AgentState::AwaitingApproval)
                } else {
                    self.state = AgentState::Active;
                    self.last_activity_ms = now_ms;
                    self.push_audit(
                        now_ms,
                        "agent_control",
                        format!("activated: {summary}"),
                        AgentActionOutcome::Allowed,
                    );
                    Ok(AgentState::Active)
                }
            }
            AgentState::HumanPaused | AgentState::Killed => unreachable!("handled above"),
        }
    }

    /// Approves a pending [`AgentState::AwaitingApproval`] lease request.
    pub fn approve_session(&mut self, now_ms: u64) -> Result<AgentState, McpIpcError> {
        self.expire_cooldown_if_elapsed(now_ms);

        if !self.config.enabled {
            return Err(McpIpcError::new(
                McpErrorCode::Disabled,
                "agent control is disabled",
            ));
        }
        if self.state == AgentState::Killed {
            return Err(McpIpcError::new(
                McpErrorCode::KillSwitch,
                "panic kill switch is active; reset from the host or client UI",
            ));
        }
        if self.state == AgentState::HumanPaused {
            let rem = self.cooldown_remaining_ms(now_ms);
            return Err(McpIpcError::new(
                McpErrorCode::Preempted,
                format!("human takeover cooldown active ({rem} ms remaining)"),
            ));
        }

        match self.state {
            AgentState::AwaitingApproval => {
                self.state = AgentState::Active;
                self.last_activity_ms = now_ms;
                self.push_audit(
                    now_ms,
                    "agent_control",
                    "session approved",
                    AgentActionOutcome::Allowed,
                );
                Ok(AgentState::Active)
            }
            AgentState::Active => Ok(AgentState::Active),
            AgentState::Idle | AgentState::Disabled => Err(McpIpcError::new(
                McpErrorCode::Invalid,
                "no pending agent session request to approve",
            )),
            AgentState::HumanPaused | AgentState::Killed => unreachable!("handled above"),
        }
    }

    /// Denies a pending or active agent session and returns any held inputs to release.
    pub fn deny_session(&mut self, now_ms: u64) -> HeldRelease {
        if self.config.enabled && self.state != AgentState::Killed {
            self.state = AgentState::Idle;
        }
        self.resume_after_ms = None;
        self.action_timestamps_ms.clear();
        self.preempt_epoch = self.preempt_epoch.saturating_add(1);
        self.push_audit(
            now_ms,
            "agent_control",
            "session denied",
            AgentActionOutcome::Denied,
        );
        self.release_all_held()
    }

    /// Voluntarily releases control and returns any held inputs to release.
    ///
    /// Does not clear an active human-takeover cooldown or kill switch.
    pub fn release_control(&mut self, now_ms: u64) -> HeldRelease {
        self.expire_cooldown_if_elapsed(now_ms);
        if self.config.enabled
            && self.state != AgentState::Killed
            && self.state != AgentState::HumanPaused
        {
            self.state = AgentState::Idle;
            self.resume_after_ms = None;
        }
        self.action_timestamps_ms.clear();
        self.push_audit(
            now_ms,
            "agent_control",
            "control released",
            AgentActionOutcome::Allowed,
        );
        self.release_all_held()
    }

    /// Records local human input.
    ///
    /// If the agent is [`AgentState::Active`] or holding any keys/buttons,
    /// immediately preempts into [`AgentState::HumanPaused`], increments
    /// `preempt_epoch`, sets the cooldown deadline, and returns `Some(HeldRelease)`.
    /// If already in an active [`AgentState::HumanPaused`] cooldown, refreshes
    /// the cooldown deadline and returns `Some(HeldRelease)`.
    ///
    /// Does not downgrade [`AgentState::Killed`] or [`AgentState::Disabled`],
    /// and does not block [`AgentState::AwaitingApproval`] when no inputs are held
    /// so the human can click Approve.
    pub fn note_human_input(&mut self, now_ms: u64) -> Option<HeldRelease> {
        let has_held = !self.held_keys.is_empty() || !self.held_buttons.is_empty();

        if !self.config.enabled || self.state == AgentState::Killed {
            return has_held.then(|| self.release_all_held());
        }

        let in_active_pause =
            self.state == AgentState::HumanPaused && now_ms < self.resume_after_ms.unwrap_or(0);

        if self.state == AgentState::Active || in_active_pause || has_held {
            let was_paused = in_active_pause;
            self.state = AgentState::HumanPaused;
            self.resume_after_ms =
                Some(now_ms.saturating_add(self.config.human_takeover_cooldown_ms));
            self.action_timestamps_ms.clear();
            self.preempt_epoch = self.preempt_epoch.saturating_add(1);
            let held = self.release_all_held();
            if !was_paused || !held.is_empty() {
                self.push_audit(
                    now_ms,
                    "human_override",
                    "human input preempted agent control",
                    AgentActionOutcome::Preempted,
                );
            }
            return Some(held);
        }

        if self.state == AgentState::HumanPaused {
            // Cooldown had already expired and nothing is held.
            self.state = AgentState::Idle;
            self.resume_after_ms = None;
        }
        None
    }

    /// Triggers the global panic kill switch immediately.
    ///
    /// Enters [`AgentState::Killed`], increments `preempt_epoch`, clears rate-limit
    /// state, logs an audit entry, and returns all held keys/buttons to release.
    pub fn trigger_panic_kill_switch(&mut self, now_ms: u64) -> HeldRelease {
        self.state = AgentState::Killed;
        self.resume_after_ms = None;
        self.action_timestamps_ms.clear();
        self.preempt_epoch = self.preempt_epoch.saturating_add(1);
        let held = self.release_all_held();
        self.push_audit(
            now_ms,
            "panic_kill_switch",
            "panic hotkey triggered; all inputs released",
            AgentActionOutcome::Preempted,
        );
        held
    }

    /// Explicit human-side reset from [`AgentState::Killed`] back to
    /// [`AgentState::Idle`] (or [`AgentState::Disabled`] if disabled).
    pub fn reset_kill_switch(&mut self) {
        if self.state == AgentState::Killed {
            self.state = if self.config.enabled {
                AgentState::Idle
            } else {
                AgentState::Disabled
            };
            self.resume_after_ms = None;
            self.action_timestamps_ms.clear();
            self.push_audit(
                self.last_activity_ms,
                "agent_control",
                "kill switch reset by human",
                AgentActionOutcome::Allowed,
            );
        }
    }

    /// Authorizes one agent action against enabled state, active lease, cooldown
    /// expiry, and the sliding 1-second rate limit.
    ///
    /// Always records a redacted audit entry (clipboard contents are redacted to
    /// `"<redacted N bytes>"`).
    pub fn authorize_action(
        &mut self,
        now_ms: u64,
        tool: &str,
        summary: &str,
    ) -> Result<(), McpIpcError> {
        let audit_summary = sanitize_audit_summary(tool, summary);

        if !self.config.enabled {
            self.push_audit(now_ms, tool, audit_summary, AgentActionOutcome::Denied);
            return Err(McpIpcError::new(
                McpErrorCode::Disabled,
                "agent control is disabled",
            ));
        }

        if self.state == AgentState::Killed {
            self.push_audit(now_ms, tool, audit_summary, AgentActionOutcome::Denied);
            return Err(McpIpcError::new(
                McpErrorCode::KillSwitch,
                "panic kill switch is active; reset from the host or client UI",
            ));
        }

        if self.state == AgentState::HumanPaused {
            if now_ms < self.resume_after_ms.unwrap_or(0) {
                let rem = self.cooldown_remaining_ms(now_ms);
                self.push_audit(now_ms, tool, audit_summary, AgentActionOutcome::Preempted);
                return Err(McpIpcError::new(
                    McpErrorCode::Preempted,
                    format!("human takeover cooldown active ({rem} ms remaining)"),
                ));
            }
            self.state = AgentState::Idle;
            self.resume_after_ms = None;
            self.push_audit(now_ms, tool, audit_summary, AgentActionOutcome::Preempted);
            return Err(McpIpcError::new(
                McpErrorCode::Preempted,
                "human takeover ended the session; request control again",
            ));
        }

        if self.state == AgentState::AwaitingApproval {
            self.push_audit(now_ms, tool, audit_summary, AgentActionOutcome::Denied);
            return Err(McpIpcError::new(
                McpErrorCode::AwaitingApproval,
                "waiting for human session approval",
            ));
        }

        if self.state != AgentState::Active {
            self.push_audit(now_ms, tool, audit_summary, AgentActionOutcome::Denied);
            return Err(McpIpcError::new(
                McpErrorCode::AwaitingApproval,
                "agent control lease is not active",
            ));
        }

        while let Some(&oldest) = self.action_timestamps_ms.front() {
            if now_ms.saturating_sub(oldest) >= RATE_LIMIT_WINDOW_MS {
                self.action_timestamps_ms.pop_front();
            } else {
                break;
            }
        }

        if self.action_timestamps_ms.len() >= self.config.max_actions_per_sec as usize {
            self.push_audit(now_ms, tool, audit_summary, AgentActionOutcome::RateLimited);
            return Err(McpIpcError::new(
                McpErrorCode::RateLimited,
                format!(
                    "rate limit exceeded ({}/s)",
                    self.config.max_actions_per_sec
                ),
            ));
        }

        self.action_timestamps_ms.push_back(now_ms);
        self.last_activity_ms = now_ms;
        self.push_audit(now_ms, tool, audit_summary, AgentActionOutcome::Allowed);
        Ok(())
    }

    /// Tracks a key pressed down by the agent.
    pub fn note_key_down(&mut self, key: String, now_ms: u64) {
        self.held_keys.insert(key, now_ms);
        self.last_activity_ms = now_ms;
    }

    /// Tracks a key released by the agent.
    pub fn note_key_up(&mut self, key: &str, now_ms: u64) {
        self.held_keys.remove(key);
        self.last_activity_ms = now_ms;
    }

    /// Tracks a mouse button pressed down by the agent.
    pub fn note_button_down(&mut self, btn: MouseButton, now_ms: u64) {
        self.held_buttons.insert(btn, now_ms);
        self.last_activity_ms = now_ms;
    }

    /// Tracks a mouse button released by the agent.
    pub fn note_button_up(&mut self, btn: MouseButton, now_ms: u64) {
        self.held_buttons.remove(&btn);
        self.last_activity_ms = now_ms;
    }

    /// Releases any held keys or mouse buttons if the agent has been inactive
    /// for at least `stuck_key_timeout_ms`.
    pub fn sweep_watchdog(&mut self, now_ms: u64) -> HeldRelease {
        if self.held_keys.is_empty() && self.held_buttons.is_empty() {
            return HeldRelease::default();
        }
        if now_ms.saturating_sub(self.last_activity_ms) >= self.config.stuck_key_timeout_ms {
            let held = self.release_all_held();
            self.push_audit(
                now_ms,
                "watchdog",
                format!(
                    "released {} keys and {} buttons after idle timeout",
                    held.keys.len(),
                    held.buttons.len()
                ),
                AgentActionOutcome::Preempted,
            );
            return held;
        }
        HeldRelease::default()
    }

    /// Releases the agent lease and all held keys/buttons immediately when an
    /// MCP client disconnects.
    ///
    /// Preserves [`AgentState::Killed`], [`AgentState::Disabled`], and any
    /// still-active human-takeover cooldown.
    pub fn on_client_disconnect(&mut self, now_ms: u64) -> HeldRelease {
        self.expire_cooldown_if_elapsed(now_ms);
        let held = self.release_all_held();
        self.action_timestamps_ms.clear();
        self.preempt_epoch = self.preempt_epoch.saturating_add(1);
        if self.config.enabled
            && self.state != AgentState::Killed
            && self.state != AgentState::HumanPaused
        {
            self.state = AgentState::Idle;
            self.resume_after_ms = None;
        }
        self.push_audit(
            now_ms,
            "agent_control",
            "client disconnected; lease and held inputs released",
            AgentActionOutcome::Preempted,
        );
        held
    }

    /// Returns a lightweight HUD snapshot containing the last
    /// [`HUD_AUDIT_TAIL_LEN`] (5) audit entries.
    pub fn hud_snapshot(&self, now_ms: u64) -> AgentHudSnapshot {
        let state = self.state(now_ms);
        AgentHudSnapshot {
            enabled: self.config.enabled,
            active: state == AgentState::Active,
            paused: state == AgentState::HumanPaused,
            state,
            takeover_hotkey: self.config.panic_hotkey.clone(),
            cooldown_remaining_ms: self.cooldown_remaining_ms(now_ms),
            recent_actions: self.audit_tail(HUD_AUDIT_TAIL_LEN),
        }
    }

    /// Returns up to `limit` most-recent entries from the bounded audit ring
    /// buffer in chronological order (oldest first).
    pub fn audit_tail(&self, limit: usize) -> Vec<AgentActionEntry> {
        let skip = self.audit.len().saturating_sub(limit);
        self.audit.iter().skip(skip).cloned().collect()
    }

    fn expire_cooldown_if_elapsed(&mut self, now_ms: u64) {
        if self.state == AgentState::HumanPaused && now_ms >= self.resume_after_ms.unwrap_or(0) {
            self.state = AgentState::Idle;
            self.resume_after_ms = None;
        }
    }

    fn release_all_held(&mut self) -> HeldRelease {
        let keys = std::mem::take(&mut self.held_keys).into_keys().collect();
        let buttons = std::mem::take(&mut self.held_buttons).into_keys().collect();
        HeldRelease { keys, buttons }
    }

    fn push_audit(
        &mut self,
        timestamp_ms: u64,
        tool: &str,
        summary: impl Into<String>,
        outcome: AgentActionOutcome,
    ) {
        if self.audit.len() >= MAX_AUDIT_ENTRIES {
            self.audit.pop_front();
        }
        self.audit.push_back(AgentActionEntry {
            timestamp_ms,
            tool: tool.to_owned(),
            summary: summary.into(),
            outcome,
        });
    }
}

fn sanitize_audit_summary(tool: &str, summary: &str) -> String {
    let is_clipboard = matches!(tool, "clipboard_get" | "clipboard_set");
    if is_clipboard && !is_already_redacted(summary) {
        return redact_clipboard_summary(summary.len());
    }
    summary.to_owned()
}

fn is_already_redacted(summary: &str) -> bool {
    summary
        .strip_prefix("<redacted ")
        .and_then(|s| s.strip_suffix(" bytes>"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled_config(require_approval: bool) -> AgentGuardConfig {
        AgentGuardConfig {
            enabled: true,
            require_session_approval: require_approval,
            ..AgentGuardConfig::default()
        }
    }

    #[test]
    fn default_config_is_fail_closed_disabled() {
        let cfg = AgentGuardConfig::default();
        assert!(!cfg.enabled);
        assert!(cfg.require_session_approval);
        assert_eq!(cfg.panic_hotkey, DEFAULT_PANIC_HOTKEY);
        assert_eq!(cfg.human_takeover_cooldown_ms, 5_000);
        assert_eq!(cfg.max_actions_per_sec, 10);
        assert_eq!(cfg.stuck_key_timeout_ms, 5_000);
        assert!(cfg.prefer_spectator_virtual_display);

        let mut guard = AgentGuard::new(cfg);
        assert_eq!(guard.state(0), AgentState::Disabled);
        let err = guard.request_control(0, Some("test")).unwrap_err();
        assert_eq!(err.code, McpErrorCode::Disabled);
        let err = guard
            .authorize_action(0, "mouse_action", "click")
            .unwrap_err();
        assert_eq!(err.code, McpErrorCode::Disabled);
    }

    #[test]
    fn max_actions_per_sec_clamped_and_blank_hotkey_restored() {
        let low = AgentGuard::new(AgentGuardConfig {
            max_actions_per_sec: 0,
            panic_hotkey: "   ".to_owned(),
            ..enabled_config(false)
        });
        assert_eq!(low.config().max_actions_per_sec, 1);
        assert_eq!(low.config().panic_hotkey, DEFAULT_PANIC_HOTKEY);

        let high = AgentGuard::new(AgentGuardConfig {
            max_actions_per_sec: 999,
            ..enabled_config(false)
        });
        assert_eq!(high.config().max_actions_per_sec, 60);
    }

    #[test]
    fn approval_flow_and_deny_flow() {
        let mut guard = AgentGuard::new(enabled_config(true));
        assert_eq!(guard.state(0), AgentState::Idle);
        assert_eq!(
            guard.request_control(10, Some("assist")).unwrap(),
            AgentState::AwaitingApproval
        );

        // Human mouse movement while awaiting approval must NOT block approval.
        assert!(guard.note_human_input(15).is_none());
        assert_eq!(guard.state(15), AgentState::AwaitingApproval);

        // Actions denied until approved.
        assert_eq!(
            guard
                .authorize_action(20, "keyboard_type", "hi")
                .unwrap_err()
                .code,
            McpErrorCode::AwaitingApproval
        );

        // Approve transitions to Active.
        assert_eq!(guard.approve_session(30).unwrap(), AgentState::Active);
        assert!(guard.authorize_action(35, "keyboard_type", "hi").is_ok());

        // Deny releases held inputs and returns to Idle.
        guard.note_key_down("Shift".to_owned(), 40);
        guard.note_button_down(MouseButton::Left, 40);
        let held = guard.deny_session(45);
        assert_eq!(held.keys, vec!["Shift".to_owned()]);
        assert_eq!(held.buttons, vec![MouseButton::Left]);
        assert_eq!(guard.state(45), AgentState::Idle);
        assert_eq!(
            guard.approve_session(50).unwrap_err().code,
            McpErrorCode::Invalid
        );
    }

    #[test]
    fn human_input_preempts_refreshes_cooldown_and_requires_new_request() {
        let mut guard = AgentGuard::new(enabled_config(false));
        assert_eq!(
            guard.request_control(100, None).unwrap(),
            AgentState::Active
        );
        guard.note_key_down("Ctrl".to_owned(), 110);
        guard.note_button_down(MouseButton::Right, 110);
        let epoch_before = guard.preempt_epoch();

        let held = guard
            .note_human_input(200)
            .expect("must preempt active agent");
        assert_eq!(held.keys, vec!["Ctrl".to_owned()]);
        assert_eq!(held.buttons, vec![MouseButton::Right]);
        assert_eq!(guard.state(200), AgentState::HumanPaused);
        assert_eq!(guard.cooldown_remaining_ms(200), 5_000);
        assert!(guard.preempt_epoch() > epoch_before);

        // Further human input refreshes cooldown deadline.
        let held2 = guard
            .note_human_input(1_000)
            .expect("must refresh cooldown");
        assert!(held2.is_empty());
        assert_eq!(guard.cooldown_remaining_ms(1_000), 5_000);
        assert_eq!(guard.cooldown_remaining_ms(5_999), 1);

        // release_control must not clear active human cooldown.
        let _ = guard.release_control(2_000);
        assert_eq!(guard.state(2_000), AgentState::HumanPaused);
        assert_eq!(
            guard.request_control(5_999, None).unwrap_err().code,
            McpErrorCode::Preempted
        );
        assert_eq!(
            guard
                .authorize_action(5_999, "mouse_action", "move")
                .unwrap_err()
                .code,
            McpErrorCode::Preempted
        );

        // At cooldown expiry, state becomes Idle (does NOT silently resume Active).
        assert_eq!(guard.state(6_000), AgentState::Idle);
        assert_eq!(
            guard
                .authorize_action(6_000, "mouse_action", "move")
                .unwrap_err()
                .code,
            McpErrorCode::Preempted
        );
        assert_eq!(
            guard.request_control(6_000, None).unwrap(),
            AgentState::Active
        );
        assert!(
            guard
                .authorize_action(6_001, "mouse_action", "move")
                .is_ok()
        );
    }

    #[test]
    fn panic_kill_switch_and_reset() {
        let mut guard = AgentGuard::new(enabled_config(false));
        assert_eq!(guard.request_control(0, None).unwrap(), AgentState::Active);
        guard.note_key_down("Alt".to_owned(), 10);
        guard.note_button_down(MouseButton::Left, 10);

        let held = guard.trigger_panic_kill_switch(20);
        assert_eq!(held.keys, vec!["Alt".to_owned()]);
        assert_eq!(held.buttons, vec![MouseButton::Left]);
        assert_eq!(guard.state(20), AgentState::Killed);

        // Human input must NOT downgrade Killed -> HumanPaused.
        assert!(guard.note_human_input(30).is_none());
        assert_eq!(guard.state(30), AgentState::Killed);

        assert_eq!(
            guard.request_control(40, None).unwrap_err().code,
            McpErrorCode::KillSwitch
        );
        assert_eq!(
            guard
                .authorize_action(40, "mouse_action", "click")
                .unwrap_err()
                .code,
            McpErrorCode::KillSwitch
        );

        guard.reset_kill_switch();
        assert_eq!(guard.state(50), AgentState::Idle);
        assert_eq!(guard.request_control(50, None).unwrap(), AgentState::Active);
    }

    #[test]
    fn disable_via_update_config_revokes_lease_and_releases_held() {
        let mut guard = AgentGuard::new(enabled_config(false));
        assert_eq!(guard.request_control(0, None).unwrap(), AgentState::Active);
        guard.note_key_down("Space".to_owned(), 5);
        guard.note_button_down(MouseButton::Middle, 5);
        let epoch_before = guard.preempt_epoch();

        let held = guard.update_config(AgentGuardConfig::default());
        assert_eq!(held.keys, vec!["Space".to_owned()]);
        assert_eq!(held.buttons, vec![MouseButton::Middle]);
        assert_eq!(guard.state(10), AgentState::Disabled);
        assert!(guard.preempt_epoch() > epoch_before);
        assert_eq!(guard.held_keys_count(), 0);
        assert_eq!(guard.held_buttons_count(), 0);
    }

    #[test]
    fn sliding_window_rate_limit_boundary() {
        let mut guard = AgentGuard::new(AgentGuardConfig {
            max_actions_per_sec: 3,
            ..enabled_config(false)
        });
        guard.request_control(0, None).unwrap();

        assert!(guard.authorize_action(1_000, "mouse_action", "1").is_ok());
        assert!(guard.authorize_action(1_200, "mouse_action", "2").is_ok());
        assert!(guard.authorize_action(1_500, "mouse_action", "3").is_ok());
        assert_eq!(
            guard
                .authorize_action(1_999, "mouse_action", "4")
                .unwrap_err()
                .code,
            McpErrorCode::RateLimited
        );
        // At t = 2000, action at t = 1000 falls out of the 1-second window.
        assert!(guard.authorize_action(2_000, "mouse_action", "4").is_ok());
        assert_eq!(
            guard
                .authorize_action(2_001, "mouse_action", "5")
                .unwrap_err()
                .code,
            McpErrorCode::RateLimited
        );
    }

    #[test]
    fn watchdog_releases_stuck_keys_and_buttons() {
        let mut guard = AgentGuard::new(enabled_config(false));
        guard.request_control(0, None).unwrap();
        guard.note_key_down("W".to_owned(), 100);
        guard.note_button_down(MouseButton::Left, 100);

        assert!(guard.sweep_watchdog(5_099).is_empty());
        assert_eq!(guard.held_keys_count(), 1);
        assert_eq!(guard.held_buttons_count(), 1);

        let held = guard.sweep_watchdog(5_100);
        assert_eq!(held.keys, vec!["W".to_owned()]);
        assert_eq!(held.buttons, vec![MouseButton::Left]);
        assert_eq!(guard.held_keys_count(), 0);
        assert_eq!(guard.held_buttons_count(), 0);
    }

    #[test]
    fn disconnect_releases_lease_and_held_inputs() {
        let mut guard = AgentGuard::new(enabled_config(false));
        guard.request_control(0, None).unwrap();
        guard.note_key_down("Meta".to_owned(), 10);
        guard.note_button_down(MouseButton::X1, 10);
        let epoch_before = guard.preempt_epoch();

        let held = guard.on_client_disconnect(20);
        assert_eq!(held.keys, vec!["Meta".to_owned()]);
        assert_eq!(held.buttons, vec![MouseButton::X1]);
        assert_eq!(guard.state(20), AgentState::Idle);
        assert!(guard.preempt_epoch() > epoch_before);
        assert_eq!(guard.held_keys_count(), 0);
        assert_eq!(guard.held_buttons_count(), 0);
    }

    #[test]
    fn audit_ring_cap_64_hud_tail_5_and_clipboard_redaction() {
        let mut guard = AgentGuard::new(AgentGuardConfig {
            max_actions_per_sec: 60,
            ..enabled_config(false)
        });
        guard.request_control(0, None).unwrap();

        for i in 0..100u64 {
            assert!(
                guard
                    .authorize_action(i * 50, "mouse_action", &format!("move {i}"))
                    .is_ok()
            );
        }
        assert_eq!(guard.audit_len(), MAX_AUDIT_ENTRIES);
        let all = guard.audit_tail(100);
        assert_eq!(all.len(), 64);
        assert_eq!(all.last().unwrap().summary, "move 99");
        assert_eq!(all.first().unwrap().summary, "move 36");

        let hud = guard.hud_snapshot(5_000);
        assert_eq!(hud.recent_actions.len(), HUD_AUDIT_TAIL_LEN);
        assert_eq!(hud.recent_actions[0].summary, "move 95");
        assert_eq!(hud.recent_actions[4].summary, "move 99");

        // Clipboard values must always be redacted in audit and HUD.
        let secret = "super-secret-token";
        assert!(
            guard
                .authorize_action(6_000, "clipboard_set", secret)
                .is_ok()
        );
        let last = guard.hud_snapshot(6_000).recent_actions.pop().unwrap();
        assert_eq!(last.summary, format!("<redacted {} bytes>", secret.len()));
        assert!(!last.summary.contains("super-secret"));

        // Pre-redacted clipboard summaries must not be double-redacted.
        assert!(
            guard
                .authorize_action(6_050, "clipboard_get", "<redacted 42 bytes>")
                .is_ok()
        );
        let last = guard.hud_snapshot(6_050).recent_actions.pop().unwrap();
        assert_eq!(last.summary, "<redacted 42 bytes>");
    }
}
