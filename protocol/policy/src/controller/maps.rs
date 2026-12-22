//! The `Connect as` choice of a controller's button map. Android keeps the maps themselves in Java
//! (`ControllerButtonMap`, `ControllerAxisMap`), because they run for every input.

use crate::controller::controller_type;

/// Returns whether `connect_as` is a supported `Connect as` controller type
/// (`UNKNOWN`/Automatic, `XBOX`, `PS`, `NINTENDO`, or `STEAM`).
pub fn valid_connect_as(connect_as: u8) -> bool {
    matches!(
        connect_as,
        controller_type::UNKNOWN
            | controller_type::XBOX
            | controller_type::PS
            | controller_type::NINTENDO
            | controller_type::STEAM
    )
}

/// Normalizes a raw `Connect as` controller type, falling back to [`controller_type::UNKNOWN`]
/// (Automatic) for unrecognized values.
pub fn lenient_connect_as(connect_as: u8) -> u8 {
    if valid_connect_as(connect_as) {
        connect_as
    } else {
        controller_type::UNKNOWN
    }
}
