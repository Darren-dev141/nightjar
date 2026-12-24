//! Nightjar's own words for the codes the PC sends beside its Work refusals.

use nightjar_desktop_config::strings::en;

/// `None` for a code this Nightjar doesn't know: the PC's words are shown then.
pub fn refusal_words(code: &str) -> Option<&'static str> {
    Some(match code {
        "not_allowed" => en("This device's Work grant does not allow that action."),
        "confirm_restart" => en(
            "Confirm that you want to restart the workstation. Its apps will stop and start again.",
        ),
        "confirm_end" => {
            en("Confirm that you want to end the workstation. Unsaved work may be lost.")
        }
        "changed" => {
            en("The workstation changed since this device last read its status. Refresh and retry.")
        }
        "blocked" => en("The workstation is blocked until its isolation is re-verified."),
        "already_attached" => en("This device already holds a workstation attachment."),
        "other_controls" => en("Another device controls the workstation."),
        "not_running" => en("No workstation is running on this PC."),
        "handoff_controller_only" => en("Only the controller can hand off control."),
        "no_other_controller" => en("No other device controls the workstation."),
        "not_attached" => en("This device holds no workstation attachment."),
        "end_controller_only" => en("Only the controller can end or restart the workstation."),
        "presentation_controller_only" => {
            en("Only the controller can change the workstation presentation.")
        }
        "no_window_start" => en(
            "Work didn't start, because its program opened no window that can be shown. Try again.",
        ),
        "no_window" => en(
            "Work is still running on the PC, but none of its windows can be shown right now. Try again in a moment.",
        ),
        "desktop_unavailable" => en("Full desktop presentation is not available on this host."),
        "viewers_changed" => en(
            "The active viewer list changed before switching to the full desktop. Refresh and retry.",
        ),
        "confirm_viewers" => en(
            "Confirm whether to disconnect or reauthorize active viewers before sharing the full desktop.",
        ),
        "ending" => en("Work is ending on the PC. Try again in a moment."),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightjar_core::http::native_api::workstation_refusals::SENTENCES;
    use nightjar_desktop_config::strings::{Lang, translate};

    /// Every code the PC can send has Nightjar's words on the computer, in every
    /// language, and on Android.
    #[test]
    fn every_code_has_words_on_computers_and_android() {
        let android = include_str!("../../../../app/src/main/res/values/strings.xml");
        for (code, _) in SENTENCES {
            let words = refusal_words(code).unwrap_or_else(|| panic!("no words: {code}"));
            assert_ne!(translate(Lang::De, words), words, "{code}");
            assert!(
                android.contains(&format!("\"ws_refused_{code}\"")),
                "no Android text: {code}"
            );
        }
        assert_eq!(refusal_words("from_a_newer_pc"), None);
    }
}
