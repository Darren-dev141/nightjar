//! Work input event translator converting SDL3 keyboard scancodes, mouse
//! buttons, wheel ticks, and pointer positions into USB HID usage page 0x07
//! codes and [`WindowController`] queued events.
//!
//! Routes every keyboard event through [`WorkShortcutPolicy`], unconditionally
//! intercepting the local `Ctrl+Alt+Shift+R` [`TranslatedKey::ReleaseInput`]
//! shortcut before any key can be queued or forwarded to the remote host.

use nightjar_policy::workstation::{
    InputId,
    windows::{Error as WindowError, PointerAction, ReleaseReport, SurfaceKey, ViewSize, WindowController},
};
use sdl3_sys::everything::*;

/// Maximum discrete wheel key taps emitted per single SDL mouse wheel event per axis.
const MAX_WHEEL_STEPS_PER_EVENT: usize = 3;

/// Routing decision made by [`WorkShortcutPolicy`] before any key enters the wire queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkShortcutDecision {
    /// Unconditional local emergency input release (`Ctrl+Alt+Shift+R`). Never forwarded.
    ReleaseInput,
    /// Stays local (media/volume keys, suppressed keys while locally released, or
    /// host-reserved OS chords when system-shortcut forwarding is disabled).
    LocalOnly,
    /// Eligible for USB HID translation and forwarding to the focused Work surface.
    ForwardToWorkstation,
}

/// Keyboard shortcut routing policy for Workstation Mode windows.
///
/// Guarantees `Ctrl+Alt+Shift+R` ALWAYS resolves to [`WorkShortcutDecision::ReleaseInput`]
/// regardless of any other option or capture state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkShortcutPolicy {
    /// Whether OS system shortcuts (Alt+Tab, Meta/Super) forward when a Work window is focused.
    pub forward_system_shortcuts: bool,
}

impl Default for WorkShortcutPolicy {
    fn default() -> Self {
        Self {
            forward_system_shortcuts: true,
        }
    }
}

impl WorkShortcutPolicy {
    pub const fn new(forward_system_shortcuts: bool) -> Self {
        Self {
            forward_system_shortcuts,
        }
    }

    /// Evaluates an SDL3 keyboard event before any HID translation or remote dispatch.
    pub fn evaluate(
        &self,
        scancode: SDL_Scancode,
        modifiers: SDL_Keymod,
        down: bool,
        repeat: bool,
        released_locally: bool,
    ) -> WorkShortcutDecision {
        // Hard safety invariant: Ctrl+Alt+Shift+R ALWAYS releases input locally.
        if down && !repeat && is_release_input_chord(scancode, modifiers) {
            return WorkShortcutDecision::ReleaseInput;
        }
        if released_locally {
            return WorkShortcutDecision::LocalOnly;
        }
        if matches!(
            scancode,
            SDL_SCANCODE_MUTE | SDL_SCANCODE_VOLUMEUP | SDL_SCANCODE_VOLUMEDOWN
        ) {
            return WorkShortcutDecision::LocalOnly;
        }
        if !self.forward_system_shortcuts && is_system_shortcut(scancode, modifiers) {
            return WorkShortcutDecision::LocalOnly;
        }
        WorkShortcutDecision::ForwardToWorkstation
    }
}

fn is_system_shortcut(scancode: SDL_Scancode, modifiers: SDL_Keymod) -> bool {
    let has_alt = (modifiers & SDL_KMOD_ALT) != 0;
    let has_gui = (modifiers & SDL_KMOD_GUI) != 0;
    matches!(scancode, SDL_SCANCODE_LGUI | SDL_SCANCODE_RGUI)
        || has_gui
        || (has_alt && scancode == SDL_SCANCODE_TAB)
}

/// Result of translating one local keyboard event for Workstation Mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslatedKey {
    /// Always-usable local input-release chord (`Ctrl+Alt+Shift+R`); never forwarded remotely.
    ReleaseInput,
    /// Valid USB HID usage page 0x07 keycode (`0x04..=0xA4` or `0xE0..=0xE7`).
    HidKey { code: u16, down: bool },
    /// Unmapped or local-only key (e.g. volume/mute/unsupported).
    Ignored,
}

/// Stateful local input translator for Workstation Mode.
#[derive(Default)]
pub struct WorkInputTranslator {
    /// When true, local input capture has been explicitly released by the user
    /// (`Ctrl+Alt+Shift+R` or toolbar button) and remote input is suppressed until re-engaged.
    released_locally: bool,
    shortcut_policy: WorkShortcutPolicy,
}

impl WorkInputTranslator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shortcut_policy(&self) -> WorkShortcutPolicy {
        self.shortcut_policy
    }

    pub fn shortcut_policy_mut(&mut self) -> &mut WorkShortcutPolicy {
        &mut self.shortcut_policy
    }

    pub fn is_released_locally(&self) -> bool {
        self.released_locally
    }

    /// Re-engages remote input forwarding (e.g. after the user clicks back into a Work surface).
    pub fn engage(&mut self) {
        self.released_locally = false;
    }

    /// Immediately releases all locally held/queued inputs on `controller` and marks input as
    /// locally released.
    pub fn release_all_held(&mut self, controller: &mut WindowController) -> ReleaseReport {
        self.released_locally = true;
        controller.emergency_release()
    }

    /// Translates an SDL3 keyboard event through [`WorkShortcutPolicy`] into either
    /// [`TranslatedKey::ReleaseInput`], a canonical USB HID usage code, or
    /// [`TranslatedKey::Ignored`].
    pub fn translate_key(
        &self,
        scancode: SDL_Scancode,
        modifiers: SDL_Keymod,
        down: bool,
        repeat: bool,
    ) -> TranslatedKey {
        match self
            .shortcut_policy
            .evaluate(scancode, modifiers, down, repeat, self.released_locally)
        {
            WorkShortcutDecision::ReleaseInput => TranslatedKey::ReleaseInput,
            WorkShortcutDecision::LocalOnly => TranslatedKey::Ignored,
            WorkShortcutDecision::ForwardToWorkstation => match sdl_scancode_to_hid(scancode) {
                Some(code) => TranslatedKey::HidKey { code, down },
                None => TranslatedKey::Ignored,
            },
        }
    }

    /// Translates an SDL3 mouse wheel delta into bounded discrete USB HID scroll key taps
    /// (`Up`/`Down`/`Left`/`Right`) when input is engaged, honoring `SDL_MOUSEWHEEL_FLIPPED`.
    /// Returns an empty vector when input is locally released.
    pub fn translate_wheel(&self, dx: f32, dy: f32, flipped: bool) -> Vec<u16> {
        if self.released_locally {
            return Vec::new();
        }
        let sign = if flipped { -1.0f32 } else { 1.0f32 };
        let vx = dx * sign;
        let vy = dy * sign;
        let mut keys = Vec::new();
        let v_steps = (vy.abs().ceil() as usize).min(MAX_WHEEL_STEPS_PER_EVENT);
        if v_steps > 0
            && let Some(code) = sdl_scancode_to_hid(if vy > 0.0 {
                SDL_SCANCODE_UP
            } else {
                SDL_SCANCODE_DOWN
            })
        {
            for _ in 0..v_steps {
                keys.push(code);
            }
        }
        let h_steps = (vx.abs().ceil() as usize).min(MAX_WHEEL_STEPS_PER_EVENT);
        if h_steps > 0
            && let Some(code) = sdl_scancode_to_hid(if vx > 0.0 {
                SDL_SCANCODE_RIGHT
            } else {
                SDL_SCANCODE_LEFT
            })
        {
            for _ in 0..h_steps {
                keys.push(code);
            }
        }
        keys
    }

    /// Translates and queues a keyboard event onto `controller`. Returns `Ok(None)` when
    /// ignored or when `ReleaseInput` triggered local emergency release.
    pub fn queue_sdl_key(
        &mut self,
        controller: &mut WindowController,
        scancode: SDL_Scancode,
        modifiers: SDL_Keymod,
        down: bool,
        repeat: bool,
    ) -> Result<Option<InputId>, WindowError> {
        match self.translate_key(scancode, modifiers, down, repeat) {
            TranslatedKey::ReleaseInput => {
                let _ = self.release_all_held(controller);
                Ok(None)
            }
            TranslatedKey::HidKey { code, down } => {
                controller.queue_key(u32::from(code), down).map(Some)
            }
            TranslatedKey::Ignored => Ok(None),
        }
    }

    /// Translates and queues a pointer event onto `controller` for `surface`, mapping
    /// viewport coordinates through DPI/letterbox bounds and silently dropping black-bar hits.
    pub fn queue_sdl_pointer(
        &self,
        controller: &mut WindowController,
        surface: SurfaceKey,
        view: ViewSize,
        x: f32,
        y: f32,
        action: PointerAction,
    ) -> Result<Option<InputId>, WindowError> {
        if self.released_locally {
            return Ok(None);
        }
        match controller.queue_pointer(surface, view, x, y, action) {
            Ok(id) => Ok(Some(id)),
            Err(WindowError::BlackBar) => Ok(None),
            Err(err) => Err(err),
        }
    }
}

/// Returns true when the chord is `Ctrl+Alt+Shift+R` (left or right modifiers).
pub fn is_release_input_chord(scancode: SDL_Scancode, modifiers: SDL_Keymod) -> bool {
    if scancode != SDL_SCANCODE_R {
        return false;
    }
    let has_ctrl = (modifiers & SDL_KMOD_CTRL) != 0;
    let has_alt = (modifiers & SDL_KMOD_ALT) != 0;
    let has_shift = (modifiers & SDL_KMOD_SHIFT) != 0;
    has_ctrl && has_alt && has_shift
}

/// Maps an SDL3 mouse button index (`SDL_BUTTON_*`) into the wire protocol's `1..=5` range.
pub fn sdl_mouse_button_to_work(button: u8) -> Option<u16> {
    match i32::from(button) {
        SDL_BUTTON_LEFT => Some(1),
        SDL_BUTTON_MIDDLE => Some(2),
        SDL_BUTTON_RIGHT => Some(3),
        SDL_BUTTON_X1 => Some(4),
        SDL_BUTTON_X2 => Some(5),
        _ => None,
    }
}

/// Maps an SDL3 scancode directly to its USB HID Usage Page 0x07 code.
/// SDL3 scancode values are defined directly from USB HID Usage Page 0x07, so we
/// filter strictly to the wire-accepted ranges (`0x04..=0xA4` and `0xE0..=0xE7`)
/// while excluding client-local volume/mute keys.
pub fn sdl_scancode_to_hid(scancode: SDL_Scancode) -> Option<u16> {
    if matches!(
        scancode,
        SDL_SCANCODE_MUTE | SDL_SCANCODE_VOLUMEUP | SDL_SCANCODE_VOLUMEDOWN
    ) {
        return None;
    }
    let raw = u16::try_from(scancode.0).ok()?;
    if (0x04..=0xA4).contains(&raw) || (0xE0..=0xE7).contains(&raw) {
        Some(raw)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightjar_policy::workstation::{
        AttachmentResponse, AttachmentResult, FrameStamp, PresentationId, Role, Scope, WorkOffer,
        windows::{Incarnation, Rect, Surface, SurfaceFrame, SurfaceKind, SurfaceSnapshot, WindowId},
    };

    fn ready_controller() -> (WindowController, SurfaceKey) {
        let mut controller = WindowController::new();
        controller.negotiate(WorkOffer::Compatible);
        let scope = Scope {
            presentation: PresentationId::new(1),
            role: Role::Control,
        };
        let req = controller.begin_attach(scope).unwrap().request;
        controller
            .receive_attachment(AttachmentResponse {
                request: req.request,
                selection_revision: req.selection_revision,
                result: AttachmentResult::Affirmative {
                    generation: 3,
                    isolation_verified: true,
                    scope,
                },
            })
            .unwrap();
        let stamp = FrameStamp {
            generation: 3,
            selection_revision: req.selection_revision,
            presentation: scope.presentation,
        };
        let key = SurfaceKey::new(WindowId::new(10), Incarnation::new(1));
        controller
            .apply_snapshot(SurfaceSnapshot {
                stamp,
                revision: 1,
                surfaces: vec![Surface {
                    key,
                    kind: SurfaceKind::Application,
                    parent: None,
                    modal: false,
                    bounds: Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                    scale_pct: 100,
                }],
                focused: Some(key),
            })
            .unwrap();
        controller
            .accept_surface_frame(SurfaceFrame {
                stamp,
                snapshot_revision: 1,
                surface: key,
                revision: 1,
            })
            .unwrap();
        (controller, key)
    }

    #[test]
    fn release_input_shortcut_intercepts_and_releases_held_keys() {
        let (mut controller, _key) = ready_controller();
        let mut translator = WorkInputTranslator::new();

        // Normal key A (HID 0x04) queues and becomes held after dispatch.
        let id = translator
            .queue_sdl_key(&mut controller, SDL_SCANCODE_A, SDL_KMOD_NONE, true, false)
            .unwrap()
            .expect("key A queued");
        controller.dispatch(id).unwrap();
        assert_eq!(controller.held_inputs().len(), 1);

        // Ctrl+Alt+Shift+R intercepts locally and releases held keys immediately.
        let mods = SDL_KMOD_LCTRL | SDL_KMOD_LALT | SDL_KMOD_LSHIFT;
        assert_eq!(
            translator.translate_key(SDL_SCANCODE_R, mods, true, false),
            TranslatedKey::ReleaseInput
        );
        let queued = translator
            .queue_sdl_key(&mut controller, SDL_SCANCODE_R, mods, true, false)
            .unwrap();
        assert!(queued.is_none());
        assert!(translator.is_released_locally());
        assert!(controller.held_inputs().is_empty());

        // Subsequent keys are suppressed until re-engaged.
        assert_eq!(
            translator.translate_key(SDL_SCANCODE_B, SDL_KMOD_NONE, true, false),
            TranslatedKey::Ignored
        );
        translator.engage();
        assert_eq!(
            translator.translate_key(SDL_SCANCODE_B, SDL_KMOD_NONE, true, false),
            TranslatedKey::HidKey {
                code: 0x05,
                down: true
            }
        );
    }

    #[test]
    fn volume_keys_stay_local_and_mouse_buttons_map_cleanly() {
        assert_eq!(sdl_scancode_to_hid(SDL_SCANCODE_MUTE), None);
        assert_eq!(sdl_scancode_to_hid(SDL_SCANCODE_VOLUMEUP), None);
        assert_eq!(sdl_scancode_to_hid(SDL_SCANCODE_VOLUMEDOWN), None);
        assert_eq!(sdl_scancode_to_hid(SDL_SCANCODE_LCTRL), Some(0xE0));
        assert_eq!(sdl_mouse_button_to_work(SDL_BUTTON_LEFT as u8), Some(1));
        assert_eq!(sdl_mouse_button_to_work(SDL_BUTTON_X2 as u8), Some(5));
        assert_eq!(sdl_mouse_button_to_work(99), None);
    }

    #[test]
    fn shortcut_policy_and_wheel_translation_enforce_release_invariant() {
        let mut translator = WorkInputTranslator::new();
        let release_mods = SDL_KMOD_LCTRL | SDL_KMOD_LALT | SDL_KMOD_LSHIFT;

        // Disabling system shortcut forwarding keeps Alt+Tab local, while Ctrl+Alt+Shift+R
        // ALWAYS resolves to ReleaseInput.
        translator.shortcut_policy_mut().forward_system_shortcuts = false;
        assert_eq!(
            translator.translate_key(SDL_SCANCODE_TAB, SDL_KMOD_LALT, true, false),
            TranslatedKey::Ignored
        );
        assert_eq!(
            translator.translate_key(SDL_SCANCODE_R, release_mods, true, false),
            TranslatedKey::ReleaseInput
        );

        // Wheel produces bounded Up/Down/Left/Right HID taps and honors flipped direction.
        let up = translator.translate_wheel(0.0, 2.0, false);
        assert_eq!(up, vec![SDL_SCANCODE_UP.0 as u16; 2]);
        let flipped_down = translator.translate_wheel(0.0, 2.0, true);
        assert_eq!(flipped_down, vec![SDL_SCANCODE_DOWN.0 as u16; 2]);
        let clamped = translator.translate_wheel(10.0, -10.0, false);
        assert_eq!(clamped.len(), MAX_WHEEL_STEPS_PER_EVENT * 2);

        // When released locally, wheel is completely suppressed while ReleaseInput still triggers.
        let (mut controller, _) = ready_controller();
        let _ = translator.release_all_held(&mut controller);
        assert!(translator.translate_wheel(0.0, 1.0, false).is_empty());
        assert_eq!(
            translator.translate_key(SDL_SCANCODE_R, release_mods, true, false),
            TranslatedKey::ReleaseInput
        );
    }
}
