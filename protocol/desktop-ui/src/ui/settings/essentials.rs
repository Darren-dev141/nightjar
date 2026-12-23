//! A second view of the existing controls. The catalog, stored values, search results and
//! per-setting reset actions stay in their original sections. The page has groups of its own, whose rows come
//! from several sections: the sections are gone through once per entry of [`PASSES`].

use super::*;

pub(super) const ESSENTIALS: &str = en("Essentials");

const PICTURE: &str = en("Picture");
const CONNECTION: &str = en("Connection");
const SOUND_AND_INPUT: &str = en("Sound and input");

/// The rows of the page in their order, by the group they stand in. Rows that a section draws in the
/// other order take a pass each.
pub(super) const PASSES: [(&str, &[&str]); 4] = [
    (PICTURE, &["width", "fps", "hdr", "codec", "frame_pacing"]),
    (CONNECTION, &["bitrate_kbps", "lower_bitrate"]),
    (SOUND_AND_INPUT, &["audio"]),
    (SOUND_AND_INPUT, &["controllers"]),
];

/// The heading of the group a row stands in on this page; None for a row that is not on it.
pub(super) fn group(key: &str) -> Option<&'static str> {
    PASSES
        .iter()
        .find(|(_, keys)| keys.contains(&key))
        .map(|(group, _)| *group)
}
