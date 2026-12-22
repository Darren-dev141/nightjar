//! Per-game emulated controller override wire contract shared by Rubylight and Nightjar.
//!
//! Advertised in `/serverinfo` as [`GAMEPAD_OVERRIDE_SERVERINFO_FIELD`]
//! (`GamepadOverrideVersion` = `1`) and sent on `/launch` and `/resume` via
//! [`GAMEPAD_PARAMETER`] (`rlGamepad`) only when the host advertises support.
//! When `rlGamepad` is absent, `"auto"`, or unrecognized, the host keeps its
//! configured global, per-device, or per-app `gamepad` setting untouched.

/// `/launch` and `/resume` query parameter selecting the virtual controller profile.
pub const GAMEPAD_PARAMETER: &str = "rlGamepad";

/// `/serverinfo` element advertising support for the `rlGamepad` launch parameter.
pub const GAMEPAD_OVERRIDE_SERVERINFO_FIELD: &str = "GamepadOverrideVersion";

/// Current wire version of [`GAMEPAD_OVERRIDE_SERVERINFO_FIELD`].
pub const GAMEPAD_OVERRIDE_VERSION: u32 = 1;

/// Canonical host `gamepad` profile values accepted in [`GAMEPAD_PARAMETER`]
/// (excluding `"auto"`, which leaves the host's own setting untouched).
pub const GAMEPAD_PROFILES: &[&str] = &[
    "vhf_xbox",
    "vhf_xbox_one",
    "vhf_ds4",
    "vhf_ds5",
    "usbip_ds5",
    "vhf_switch",
    "usbip_switch2",
    "vhf_steam",
    "vigem_x360",
    "vigem_ds4",
];

/// Parses a raw [`GAMEPAD_PARAMETER`] launch value into its canonical lowercase host
/// `gamepad` profile token, or `None` for `"auto"`, empty, missing, or unknown values.
pub fn parse_gamepad_choice(raw: Option<&str>) -> Option<&'static str> {
    let trimmed = raw?.trim();
    GAMEPAD_PROFILES
        .iter()
        .copied()
        .find(|profile| profile.eq_ignore_ascii_case(trimmed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_allowed_profile_case_insensitively() {
        assert_eq!(GAMEPAD_PROFILES.len(), 10);
        for &profile in GAMEPAD_PROFILES {
            assert_eq!(parse_gamepad_choice(Some(profile)), Some(profile));
            let upper = alloc::format!(" {} ", profile.to_ascii_uppercase());
            assert_eq!(parse_gamepad_choice(Some(&upper)), Some(profile));
        }
    }

    #[test]
    fn rejects_auto_empty_missing_and_unknown_values() {
        assert_eq!(parse_gamepad_choice(None), None);
        for ignored in [
            "",
            "   ",
            "auto",
            "AUTO",
            " auto ",
            "xbox",
            "playstation",
            "nintendo",
            "steam",
            "x360",
            "ds4",
            "ds5",
            "vhf",
            // Only the PC's owner chooses this one: every program there reads it.
            "xinput_x360",
            "bogus",
        ] {
            assert_eq!(parse_gamepad_choice(Some(ignored)), None, "{ignored}");
        }
    }
}
