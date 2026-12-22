//! AI troubleshooting over the local MCP bridge: what an assistant may ask, and
//! the owner's consent ([`AssistGuard`]) every answer needs.
//!
//! Separate from computer use: an assistant with this access reads stream
//! measurements and may *propose* a setting, but never sees the screen, sends
//! input or reads the clipboard. `rubylight-mcp` makes the token itself, sends
//! it with [`AssistCall::Request`] and keeps it in memory; the owner's Allow
//! makes that token valid for [`GRANT_MS`]. The assistant's model never sees it.
//!
//! Every `now_ms` here is a monotonic clock of the bridge's own, never the wall
//! clock, so setting the PC's clock back cannot lengthen an access.

use std::collections::VecDeque;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::{McpErrorCode, McpIpcError};

pub mod proposals;

/// How long an Allow lasts.
pub const GRANT_MS: u64 = 60 * 60 * 1000;
/// How long a request waits for the owner before it lapses.
pub const PENDING_MS: u64 = 5 * 60 * 1000;
/// How long after a Don't allow or End access nobody may ask again.
pub const DENIED_MS: u64 = 60 * 1000;
/// Calls an assistant may make in one second.
pub const CALLS_PER_SECOND: usize = 5;
/// Calls kept for the owner to read; the same call again and again counts as one.
pub const MAX_ACTIVITY: usize = 50;
/// Hex characters of an [`AssistToken`]: 256 bits.
pub const TOKEN_CHARS: usize = 64;
/// The longest assistant name and reason shown to the owner.
const MAX_CLIENT_CHARS: usize = 40;
const MAX_REASON_CHARS: usize = 200;

/// The secret that ties calls to the access the owner allowed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AssistToken(String);

impl AssistToken {
    pub fn new(hex: impl Into<String>) -> Self {
        Self(hex.into())
    }

    fn well_formed(&self) -> bool {
        self.0.len() == TOKEN_CHARS && self.0.bytes().all(|b| b.is_ascii_hexdigit())
    }

    /// Compares without stopping at the first difference.
    fn matches(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self
                .0
                .bytes()
                .zip(other.0.bytes())
                .fold(0, |different, (a, b)| different | (a ^ b))
                == 0
    }
}

impl fmt::Debug for AssistToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AssistToken(<redacted>)")
    }
}

/// One setting an assistant would like changed. The value is the text the
/// settings file holds; empty goes back to the default. `device` is a mark such
/// as `device-2`; without one the change is for all devices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistChange {
    pub setting: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

/// What an assistant asks the bridge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "call", rename_all = "snake_case")]
pub enum AssistCall {
    /// Ask the owner for access. `client` and `reason` are the assistant's own
    /// words and are shown as such.
    Request { client: String, reason: String },
    /// Whether there is access, and for how long.
    Status,
    /// The PC or app: version, encoder, displays, devices, warnings.
    Overview,
    /// Ended streams, newest first.
    Streams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
    },
    /// One reading of every running stream.
    Live,
    /// What limits a stream: the running one, or an ended one by its mark.
    Doctor {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stream: Option<String>,
    },
    /// Known problems found in the log, and its last lines, redacted.
    Logs {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
        /// Only warnings and errors.
        #[serde(default)]
        problems_only: bool,
    },
    /// The streaming settings an assistant may read and propose.
    Settings,
    /// Ask the owner to change settings. Nothing changes until they apply it.
    Propose {
        changes: Vec<AssistChange>,
        reason: String,
    },
    /// What became of the proposals.
    Proposals,
}

impl AssistCall {
    /// The name the owner reads in the activity list.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Request { .. } => "request",
            Self::Status => "status",
            Self::Overview => "overview",
            Self::Streams { .. } => "streams",
            Self::Live => "live",
            Self::Doctor { .. } => "doctor",
            Self::Logs { .. } => "logs",
            Self::Settings => "settings",
            Self::Propose { .. } => "propose",
            Self::Proposals => "proposals",
        }
    }
}

/// Where the owner's consent stands for one token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssistAccess {
    /// The owner has not turned AI troubleshooting on.
    Off,
    /// Nobody asked, the access ran out, or the owner ended it.
    None,
    /// The owner has not answered yet.
    Waiting,
    Allowed,
}

/// The answer to [`AssistCall::Request`] and [`AssistCall::Status`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistStatus {
    pub access: AssistAccess,
    /// Until the access or the request lapses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_seconds: Option<u64>,
}

/// One call, for the owner's activity list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AssistActivity {
    /// When it was last made.
    pub seconds_ago: u64,
    pub call: &'static str,
    pub ok: bool,
    /// How often in a row.
    pub times: u32,
}

/// A request waiting for the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AssistPending {
    pub id: String,
    pub client: String,
    pub reason: String,
    pub remaining_seconds: u64,
}

/// The access in force.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AssistGrant {
    pub client: String,
    pub reason: String,
    pub remaining_seconds: u64,
}

/// What the owner sees.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AssistSnapshot {
    pub enabled: bool,
    pub pending: Option<AssistPending>,
    pub grant: Option<AssistGrant>,
    /// Newest first.
    pub activity: Vec<AssistActivity>,
}

struct Asked {
    token: AssistToken,
    client: String,
    reason: String,
}

struct Pending {
    id: String,
    asked: Asked,
    until_ms: u64,
}

struct Grant {
    asked: Asked,
    until_ms: u64,
}

struct Noted {
    last_ms: u64,
    call: &'static str,
    ok: bool,
    times: u32,
}

/// The owner's consent: off, or on and then allowed for one token at a time.
#[derive(Default)]
pub struct AssistGuard {
    enabled: bool,
    pending: Option<Pending>,
    grant: Option<Grant>,
    denied_until_ms: u64,
    requests: u64,
    calls_ms: VecDeque<u64>,
    activity: VecDeque<Noted>,
}

impl AssistGuard {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Self::default()
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// The owner's switch. Off ends the access and forgets a waiting request.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.pending = None;
            self.grant = None;
        }
    }

    fn expire(&mut self, now_ms: u64) {
        if self.pending.as_ref().is_some_and(|p| now_ms >= p.until_ms) {
            self.pending = None;
        }
        if self.grant.as_ref().is_some_and(|g| now_ms >= g.until_ms) {
            self.grant = None;
        }
    }

    /// An assistant asks. Allowed already, it stays allowed; another assistant's
    /// access goes on until the owner allows the new one.
    pub fn request(
        &mut self,
        token: &AssistToken,
        client: &str,
        reason: &str,
        now_ms: u64,
    ) -> Result<AssistStatus, McpIpcError> {
        self.expire(now_ms);
        if !self.enabled {
            return Err(off());
        }
        if !token.well_formed() {
            return Err(McpIpcError::new(
                McpErrorCode::Invalid,
                "the access token must be 256 bits in hex",
            ));
        }
        if self.holds(token) {
            return Ok(self.status(token, now_ms));
        }
        if let Some(pending) = &self.pending {
            return if pending.asked.token.matches(token) {
                Ok(self.status(token, now_ms))
            } else {
                Err(McpIpcError::new(
                    McpErrorCode::Busy,
                    "another assistant is waiting for the owner's answer; it lapses after five minutes",
                ))
            };
        }
        if now_ms < self.denied_until_ms {
            return Err(McpIpcError::new(
                McpErrorCode::RateLimited,
                "the owner said no or ended the access; do not ask again unless they tell you to, and then after a minute",
            ));
        }
        self.requests += 1;
        self.pending = Some(Pending {
            id: format!("ask-{}", self.requests),
            asked: Asked {
                token: token.clone(),
                client: shown(client, MAX_CLIENT_CHARS),
                reason: shown(reason, MAX_REASON_CHARS),
            },
            until_ms: now_ms.saturating_add(PENDING_MS),
        });
        self.note("request", true, now_ms);
        Ok(self.status(token, now_ms))
    }

    fn holds(&self, token: &AssistToken) -> bool {
        self.grant
            .as_ref()
            .is_some_and(|grant| grant.asked.token.matches(token))
    }

    /// Where `token` stands.
    pub fn status(&mut self, token: &AssistToken, now_ms: u64) -> AssistStatus {
        self.expire(now_ms);
        let left = |until: u64| Some(until.saturating_sub(now_ms).div_ceil(1000));
        let (access, remaining_seconds) = if !self.enabled {
            (AssistAccess::Off, None)
        } else if let Some(grant) = self.grant.as_ref().filter(|g| g.asked.token.matches(token)) {
            (AssistAccess::Allowed, left(grant.until_ms))
        } else if let Some(pending) = self
            .pending
            .as_ref()
            .filter(|p| p.asked.token.matches(token))
        {
            (AssistAccess::Waiting, left(pending.until_ms))
        } else {
            (AssistAccess::None, None)
        };
        AssistStatus {
            access,
            remaining_seconds,
        }
    }

    /// Whether `token` may make a call now. Counts it against the rate.
    pub fn authorize(&mut self, token: &AssistToken, now_ms: u64) -> Result<(), McpIpcError> {
        match self.status(token, now_ms).access {
            AssistAccess::Off => return Err(off()),
            AssistAccess::None => {
                return Err(McpIpcError::new(
                    McpErrorCode::AwaitingApproval,
                    "no access: ask the owner first, an access lasts one hour",
                ));
            }
            AssistAccess::Waiting => {
                return Err(McpIpcError::new(
                    McpErrorCode::AwaitingApproval,
                    "the owner has not answered yet",
                ));
            }
            AssistAccess::Allowed => {}
        }
        while self
            .calls_ms
            .front()
            .is_some_and(|at| now_ms.saturating_sub(*at) >= 1000)
        {
            self.calls_ms.pop_front();
        }
        if self.calls_ms.len() >= CALLS_PER_SECOND {
            return Err(McpIpcError::new(
                McpErrorCode::RateLimited,
                format!("at most {CALLS_PER_SECOND} calls a second"),
            ));
        }
        self.calls_ms.push_back(now_ms);
        Ok(())
    }

    /// Lists a call for the owner.
    pub fn note(&mut self, call: &'static str, ok: bool, now_ms: u64) {
        // A watch asks every second; it must not push out that the log was read.
        if let Some(last) = self.activity.back_mut()
            && last.call == call
            && last.ok == ok
        {
            last.last_ms = now_ms;
            last.times = last.times.saturating_add(1);
            return;
        }
        if self.activity.len() == MAX_ACTIVITY {
            self.activity.pop_front();
        }
        self.activity.push_back(Noted {
            last_ms: now_ms,
            call,
            ok,
            times: 1,
        });
    }

    /// The owner allows request `id`. False when that request is gone, so a late
    /// click never allows somebody else's.
    pub fn allow(&mut self, id: &str, now_ms: u64) -> bool {
        self.expire(now_ms);
        match self.pending.take_if(|pending| pending.id == id) {
            Some(pending) if self.enabled => {
                self.grant = Some(Grant {
                    asked: pending.asked,
                    until_ms: now_ms.saturating_add(GRANT_MS),
                });
                true
            }
            _ => false,
        }
    }

    /// The owner refuses request `id`.
    pub fn deny(&mut self, id: &str, now_ms: u64) -> bool {
        self.expire(now_ms);
        let denied = self.pending.take_if(|pending| pending.id == id).is_some();
        if denied {
            self.denied_until_ms = now_ms.saturating_add(DENIED_MS);
        }
        denied
    }

    /// The owner ends the access in force. False when there was none.
    pub fn end(&mut self, now_ms: u64) -> bool {
        self.expire(now_ms);
        let ended = self.grant.take().is_some();
        if ended {
            self.denied_until_ms = now_ms.saturating_add(DENIED_MS);
        }
        ended
    }

    /// Whether `token` has access at `now_ms`, for an answer that took a while.
    pub fn holds_now(&mut self, token: &AssistToken, now_ms: u64) -> bool {
        self.expire(now_ms);
        self.enabled && self.holds(token)
    }

    pub fn snapshot(&mut self, now_ms: u64) -> AssistSnapshot {
        self.expire(now_ms);
        let left = |until: u64| until.saturating_sub(now_ms).div_ceil(1000);
        AssistSnapshot {
            enabled: self.enabled,
            pending: self.pending.as_ref().map(|pending| AssistPending {
                id: pending.id.clone(),
                client: pending.asked.client.clone(),
                reason: pending.asked.reason.clone(),
                remaining_seconds: left(pending.until_ms),
            }),
            grant: self.grant.as_ref().map(|grant| AssistGrant {
                client: grant.asked.client.clone(),
                reason: grant.asked.reason.clone(),
                remaining_seconds: left(grant.until_ms),
            }),
            activity: self
                .activity
                .iter()
                .rev()
                .map(|noted| AssistActivity {
                    seconds_ago: now_ms.saturating_sub(noted.last_ms) / 1000,
                    call: noted.call,
                    ok: noted.ok,
                    times: noted.times,
                })
                .collect(),
        }
    }
}

fn off() -> McpIpcError {
    McpIpcError::new(
        McpErrorCode::Disabled,
        "AI troubleshooting is off; the owner turns it on in Settings, Advanced",
    )
}

/// An assistant's own words as the owner reads them: one line, no control or
/// direction-changing characters that could disguise the text, at most `max`.
pub fn shown(text: &str, max: usize) -> String {
    let mut line = String::new();
    for word in text.split_whitespace() {
        let word: String = word
            .chars()
            .filter(|c| {
                !c.is_control()
                    && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
            })
            .collect();
        if word.is_empty() {
            continue;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    if line.chars().count() > max {
        line = line.chars().take(max.saturating_sub(1)).collect();
        line.push('…');
    }
    line
}

#[cfg(test)]
mod tests;
