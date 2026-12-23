//! One log line for every controller that connects, and one for a joystick that SDL has no gamepad
//! layout for: a report about a controller that does nothing then shows what Nightjar saw of it.

use std::ffi::{CStr, c_char};

use sdl3_sys::everything::*;

use super::{Gamepads, Pad};

/// What reads a controller, from the mark SDL's drivers leave in its GUID
/// (`SDL_CreateJoystickGUID`). A device without a vendor has its name in that place.
fn reader(guid: &SDL_GUID) -> &'static str {
    let mut vendor = 0u16;
    // SAFETY: SDL reads the GUID and fills in the vendor; it takes null for the rest.
    unsafe {
        SDL_GetJoystickGUIDInfo(
            *guid,
            &mut vendor,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
    }
    match guid.data[14] {
        _ if vendor == 0 => "read by the system's driver",
        b'h' => "read by SDL's own driver",
        b'x' => "read through XInput",
        b'r' => "read through Raw Input",
        b'w' => "read through Windows.Gaming.Input",
        b'm' => "read through Apple's GameController",
        b'v' => "virtual",
        _ => "read by the system's driver",
    }
}

/// SDL's text, quoted: a device chooses its name, so a line break in it stays visible.
///
/// # Safety
/// `text` is null or a C string that lives through the call.
unsafe fn quoted(text: *const c_char) -> String {
    if text.is_null() {
        return "without a name".into();
    }
    // SAFETY: the caller's promise.
    format!("{:?}", unsafe { CStr::from_ptr(text) }.to_string_lossy())
}

/// A controller SDL opened: `controller 3: "GameSir-G7 Pro 8K" 3537:10b8, type standard, read by
/// SDL's own driver`.
fn connected(pad: &Pad) -> String {
    let (vendor, product) = pad.usb_id;
    // SAFETY: read-only queries on the open gamepad; the type's name is a constant of SDL's.
    let (kind, guid) = unsafe {
        let kind = SDL_GetGamepadStringForType(SDL_GetGamepadType(pad.handle));
        let kind = if kind.is_null() {
            "unknown".into()
        } else {
            CStr::from_ptr(kind).to_string_lossy()
        };
        (kind, SDL_GetGamepadGUIDForID(pad.id))
    };
    let how = if pad.steam_virtual {
        "through Steam Input"
    } else {
        reader(&guid)
    };
    format!(
        "controller {}: {:?} {vendor:04x}:{product:04x}, type {kind}, {how}",
        pad.id.0, pad.name
    )
}

/// A joystick SDL has no gamepad layout for. The GUID is what a layout for it would be filed
/// under. None for one that is a gamepad, or that is gone again.
fn left_out(id: SDL_JoystickID) -> Option<String> {
    // SAFETY: read-only queries by instance id; `text` is as long as SDL is told, and SDL's strings
    // are read before the next call.
    unsafe {
        let guid = SDL_GetJoystickGUIDForID(id);
        if SDL_IsGamepad(id) || guid.data == [0; 16] {
            return None;
        }
        let kind = match SDL_GetJoystickTypeForID(id) {
            SDL_JOYSTICK_TYPE_GAMEPAD => "gamepad",
            SDL_JOYSTICK_TYPE_WHEEL => "wheel",
            SDL_JOYSTICK_TYPE_ARCADE_STICK => "arcade stick",
            SDL_JOYSTICK_TYPE_FLIGHT_STICK => "flight stick",
            SDL_JOYSTICK_TYPE_DANCE_PAD => "dance pad",
            SDL_JOYSTICK_TYPE_GUITAR => "guitar",
            SDL_JOYSTICK_TYPE_DRUM_KIT => "drum kit",
            SDL_JOYSTICK_TYPE_ARCADE_PAD => "arcade pad",
            SDL_JOYSTICK_TYPE_THROTTLE => "throttle",
            _ => "unknown",
        };
        let mut text = [0 as c_char; 33];
        SDL_GUIDToString(guid, text.as_mut_ptr(), text.len() as i32);
        Some(format!(
            "joystick {}: {} {:04x}:{:04x}, type {kind}, {}: not used, SDL has no gamepad layout for it ({})",
            id.0,
            quoted(SDL_GetJoystickNameForID(id)),
            SDL_GetJoystickVendorForID(id),
            SDL_GetJoystickProductForID(id),
            reader(&guid),
            CStr::from_ptr(text.as_ptr()).to_string_lossy(),
        ))
    }
}

impl Gamepads {
    /// Logs the controller opened last ([`Self::added`]).
    pub(super) fn note_connected(&mut self) {
        if let Some(pad) = self.pads.last() {
            let line = connected(pad);
            self.log(line);
        }
    }

    /// Logs a joystick that is not taken as a controller. Every SDL event may come in here.
    pub fn note_joystick(&mut self, event: &SDL_Event) {
        // SAFETY: reading the event type.
        if SDL_EventType(unsafe { event.r#type }) != SDL_EVENT_JOYSTICK_ADDED {
            return;
        }
        // SAFETY: union member matches `SDL_EVENT_JOYSTICK_ADDED`.
        if let Some(line) = left_out(unsafe { event.jdevice.which }) {
            self.log(line);
        }
    }

    fn log(&mut self, line: String) {
        eprintln!("nightjar: {line}");
        #[cfg(test)]
        self.arrivals.push(line);
    }
}

#[cfg(test)]
mod tests;
