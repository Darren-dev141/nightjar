//! SETUP requests at the same time. Every RTSP request has its own TCP connection, two round trips
//! each, and Moonlight sends its three or four SETUPs one after the other. None needs another's
//! answer. A host that lists [`DESCRIBE_ATTRIBUTE`] takes them together and in any order; ANNOUNCE
//! still follows all of them, and PLAY follows ANNOUNCE.

/// RTSP `DESCRIBE` attribute of a host that takes a launch's SETUP requests together.
pub const DESCRIBE_ATTRIBUTE: &str = "x-rl-rtsp-parallel";
/// The version this crate speaks, and the attribute's value.
pub const VERSION: u8 = 1;

/// Whether the attribute's `value` offers it: this version or a later one.
pub fn offered(value: &str) -> bool {
    value.parse::<u8>().is_ok_and(|version| version >= VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_version_from_one_on_offers_it() {
        assert!(offered("1") && offered("2"));
        assert!(!offered("0") && !offered("") && !offered("yes") && !offered("-1"));
    }
}
