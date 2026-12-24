//! The codes that travel beside the PC's Work refusals, so a client can say each
//! one in its user's language. The words stay in the reply: older clients and
//! codes a client doesn't know show those. A code is never renamed or reused.

/// Every refusal the PC sends a device, as `(code, the PC's sentence)`.
pub const SENTENCES: &[(&str, &str)] = &[
    (
        "not_allowed",
        "This device's Work grant does not allow that action.",
    ),
    (
        "confirm_restart",
        "Confirm that you want to restart the workstation. Its apps will stop and start again.",
    ),
    (
        "confirm_end",
        "Confirm that you want to end the workstation. Unsaved work may be lost.",
    ),
    (
        "changed",
        "The workstation changed since this device last read its status. Refresh and retry.",
    ),
    (
        "blocked",
        "The workstation is blocked until its isolation is re-verified.",
    ),
    (
        "already_attached",
        "This device already holds a workstation attachment.",
    ),
    ("other_controls", "Another device controls the workstation."),
    ("not_running", "No workstation is running on this PC."),
    (
        "not_running",
        "No active workstation is running on this PC.",
    ),
    (
        "handoff_controller_only",
        "Only the controller can hand off control.",
    ),
    (
        "no_other_controller",
        "No other device controls the workstation.",
    ),
    (
        "not_attached",
        "This device holds no workstation attachment.",
    ),
    (
        "end_controller_only",
        "Only the controller can end or restart the workstation.",
    ),
    (
        "presentation_controller_only",
        "Only the controller can change the workstation presentation.",
    ),
    (
        "no_window_start",
        "Work didn't start, because its program opened no window that can be shown. Try again.",
    ),
    (
        "no_window",
        "Work is still running on the PC, but none of its windows can be shown right now. Try again in a moment.",
    ),
    (
        "desktop_unavailable",
        "Full desktop presentation is not available on this host.",
    ),
    (
        "viewers_changed",
        "The active viewer list changed before switching to the full desktop. Refresh and retry.",
    ),
    (
        "confirm_viewers",
        "Confirm whether to disconnect or reauthorize active viewers before sharing the full desktop.",
    ),
    ("ending", "Work is ending on the PC. Try again in a moment."),
];

/// The code for one of the PC's sentences.
pub fn code_for(sentence: &str) -> Option<&'static str> {
    SENTENCES
        .iter()
        .find(|(_, words)| *words == sentence)
        .map(|(code, _)| *code)
}
