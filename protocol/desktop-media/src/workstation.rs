//! Nightjar 8.0 Workstation Mode media adapters: per-surface video presentation,
//! bounded 5 ms PCM audio playback & microphone capture, revision-checked
//! clipboard bridging, and HID/pointer input translation.
//!
//! Every adapter keeps strict local bounds (8-block / 50 ms playback expiry,
//! immediate frame & audio/clipboard wipe on detach, focus loss, release-input,
//! handoff, or revocation) and never falls back to GameStream media pipelines.

pub mod audio;
pub mod clipboard;
pub mod input;
pub mod video;

/// Always-usable local keyboard shortcut that releases workstation input capture
/// before any key reaches the remote host.
pub const WORK_RELEASE_INPUT_SHORTCUT: &str = "Ctrl+Alt+Shift+R";
