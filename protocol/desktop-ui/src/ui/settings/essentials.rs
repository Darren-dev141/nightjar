//! A second view of the existing controls. The catalog, stored values, search results and
//! per-setting reset actions stay in their original sections.

use super::*;

pub(super) const ESSENTIALS: &str = en("Essentials");

pub(super) fn includes(key: &str) -> bool {
    group(key).is_some()
}

/// The heading of the group a row stands in on this page, empty for a group without one; None for
/// a row that is not on it.
pub(super) fn group(key: &str) -> Option<&'static str> {
    match key {
        "width" | "fps" | "bitrate_kbps" | "hdr" | "lower_bitrate" | "codec" | "frame_pacing" => {
            Some(en("Picture"))
        }
        "controllers" | "audio" => Some(""),
        _ => None,
    }
}
