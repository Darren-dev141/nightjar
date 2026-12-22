//! "Gyro button": the controller button that lets the gyro through, held or as a switch. The gate
//! sits where every app's controller packets leave (nightjar-core's input queue), so a phone's
//! own sensor, a Steam Deck's and a controller's follow the same button.

use serde::{Deserialize, Serialize};

use super::MAX_GAMEPADS;
use crate::gamepad_constants::button;

/// When a controller's gyro reaches the PC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GyroButton {
    /// Whenever the game asks for it.
    #[default]
    Always,
    HoldL2,
    HoldR2,
    HoldL1,
    HoldR1,
    HoldL3,
    HoldR3,
    /// Off until the stick is clicked, then on until the next click.
    SwitchL3,
    SwitchR3,
}

/// A trigger pulled this far counts as pressed, and as released only under [`TRIGGER_OFF`], so a
/// finger resting between them doesn't flicker.
const TRIGGER_ON: u8 = 64;
const TRIGGER_OFF: u8 = 40;
/// Samples sent as zero after the gate closes. The last turn may have left on the unordered
/// path and arrive behind the first zero; one that stays would keep the view turning.
const REST_SAMPLES: u8 = 4;

impl GyroButton {
    pub const ALL: [Self; 9] = [
        Self::Always,
        Self::HoldL2,
        Self::HoldR2,
        Self::HoldL1,
        Self::HoldR1,
        Self::HoldL3,
        Self::HoldR3,
        Self::SwitchL3,
        Self::SwitchR3,
    ];

    /// The stored value.
    pub fn key(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::HoldL2 => "hold_l2",
            Self::HoldR2 => "hold_r2",
            Self::HoldL1 => "hold_l1",
            Self::HoldR1 => "hold_r1",
            Self::HoldL3 => "hold_l3",
            Self::HoldR3 => "hold_r3",
            Self::SwitchL3 => "switch_l3",
            Self::SwitchR3 => "switch_r3",
        }
    }

    /// The choice stored under `key`; anything unknown is [`Self::Always`].
    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|choice| choice.key() == key)
            .unwrap_or_default()
    }

    fn switches(self) -> bool {
        matches!(self, Self::SwitchL3 | Self::SwitchR3)
    }

    /// Whether the button is down in this state; `was` is the answer before.
    fn down(self, was: bool, buttons: u32, left_trigger: u8, right_trigger: u8) -> bool {
        let pulled = |trigger: u8| trigger >= if was { TRIGGER_OFF } else { TRIGGER_ON };
        match self {
            Self::Always => false,
            Self::HoldL2 => pulled(left_trigger),
            Self::HoldR2 => pulled(right_trigger),
            Self::HoldL1 => buttons & button::LB != 0,
            Self::HoldR1 => buttons & button::RB != 0,
            Self::HoldL3 | Self::SwitchL3 => buttons & button::LS_CLK != 0,
            Self::HoldR3 | Self::SwitchR3 => buttons & button::RS_CLK != 0,
        }
    }
}

/// What to do with a gyro sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GyroSample {
    Send,
    /// Send zero in its place.
    Rest,
    Drop,
}

#[derive(Clone, Copy, Debug, Default)]
struct Pad {
    down: bool,
    open: bool,
    /// A turn was sent that no zero has ended yet.
    turning: bool,
    rest: u8,
}

/// One stream's gate, for each controller slot by itself.
#[derive(Clone, Debug, Default)]
pub struct GyroGate {
    button: GyroButton,
    pads: [Pad; MAX_GAMEPADS],
}

impl GyroGate {
    pub fn new(button: GyroButton) -> Self {
        Self {
            button,
            pads: Default::default(),
        }
    }

    /// Takes controller `slot`'s state and the slots in use (`active`). True when the gate just
    /// closed on a turn, which the caller ends with a zero sample.
    pub fn controller(
        &mut self,
        slot: usize,
        active: u16,
        buttons: u32,
        left_trigger: u8,
        right_trigger: u8,
    ) -> bool {
        if self.button == GyroButton::Always {
            return false;
        }
        for (other, pad) in self.pads.iter_mut().enumerate() {
            if active & (1 << other) == 0 {
                *pad = Pad::default();
            }
        }
        let Some(pad) = self
            .pads
            .get_mut(slot)
            .filter(|_| active & (1 << slot) != 0)
        else {
            return false;
        };
        let was = pad.down;
        pad.down = self.button.down(was, buttons, left_trigger, right_trigger);
        let open = if self.button.switches() {
            pad.open != (pad.down && !was)
        } else {
            pad.down
        };
        let closed = pad.open && !open;
        pad.open = open;
        if closed && pad.turning {
            pad.turning = false;
            pad.rest = REST_SAMPLES;
            return true;
        }
        false
    }

    /// Whether controller `slot`'s gyro sample goes to the PC; `still` for one of only zeros.
    pub fn sample(&mut self, slot: usize, still: bool) -> GyroSample {
        if self.button == GyroButton::Always {
            return GyroSample::Send;
        }
        let Some(pad) = self.pads.get_mut(slot) else {
            return GyroSample::Drop;
        };
        if pad.open {
            pad.turning = !still;
            pad.rest = 0;
            GyroSample::Send
        } else if pad.rest > 0 {
            pad.rest -= 1;
            GyroSample::Rest
        } else {
            GyroSample::Drop
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use GyroSample::*;

    const LB: u32 = button::LB;
    const L3: u32 = button::LS_CLK;

    #[test]
    fn keys_are_the_stored_names_and_unknown_ones_change_nothing() {
        for choice in GyroButton::ALL {
            assert_eq!(GyroButton::from_key(choice.key()), choice);
            assert_eq!(serde_json::to_value(choice).unwrap(), choice.key());
        }
        for unknown in ["", "hold_a", "HOLD_L2"] {
            assert_eq!(GyroButton::from_key(unknown), GyroButton::Always);
        }
    }

    #[test]
    fn always_passes_every_sample_whatever_is_pressed() {
        let mut gate = GyroGate::default();
        for buttons in [0, LB, L3, u32::MAX] {
            assert!(!gate.controller(0, 1, buttons, 255, 255));
            assert_eq!(gate.sample(0, false), Send);
            assert_eq!(gate.sample(0, true), Send);
        }
        assert_eq!(gate.sample(3, false), Send, "a slot never heard of");
    }

    #[test]
    fn a_held_button_opens_and_its_release_ends_the_turn() {
        let mut gate = GyroGate::new(GyroButton::HoldL1);
        assert_eq!(gate.sample(0, false), Drop, "closed from the start");
        assert!(!gate.controller(0, 1, LB, 0, 0));
        assert_eq!(gate.sample(0, false), Send);
        assert!(gate.controller(0, 1, 0, 0, 0), "the caller sends a zero");
        // And a few more, for a turn that arrives late on the unordered path.
        for _ in 0..REST_SAMPLES {
            assert_eq!(gate.sample(0, false), Rest);
        }
        assert_eq!(gate.sample(0, false), Drop);
        // Nothing turned: nothing to end.
        assert!(!gate.controller(0, 1, LB, 0, 0));
        assert_eq!(gate.sample(0, true), Send);
        assert!(!gate.controller(0, 1, 0, 0, 0));
        assert_eq!(gate.sample(0, false), Drop);
    }

    #[test]
    fn a_trigger_resting_at_the_edge_does_not_flicker() {
        let mut gate = GyroGate::new(GyroButton::HoldL2);
        let mut open = |left| {
            gate.controller(0, 1, 0, left, 0);
            gate.pads[0].open
        };
        assert!(!open(TRIGGER_ON - 1));
        assert!(open(TRIGGER_ON));
        assert!(open(TRIGGER_OFF));
        assert!(!open(TRIGGER_OFF - 1));
        assert!(!open(TRIGGER_ON - 1));
        assert!(open(255), "a digital trigger");
        assert!(!open(0));
    }

    #[test]
    fn a_switch_turns_with_each_press_not_with_holding() {
        let mut gate = GyroGate::new(GyroButton::SwitchL3);
        let mut open = |buttons| {
            gate.controller(0, 1, buttons, 0, 0);
            gate.pads[0].open
        };
        assert!(!open(0));
        for buttons in [L3, L3 | LB, 0, LB] {
            assert!(open(buttons));
        }
        for buttons in [L3, L3, 0] {
            assert!(!open(buttons));
        }
        assert!(open(L3));
    }

    #[test]
    fn each_controller_has_its_own_and_a_new_one_starts_closed() {
        let mut gate = GyroGate::new(GyroButton::SwitchL3);
        gate.controller(0, 0b11, L3, 0, 0);
        gate.controller(1, 0b11, 0, 0, 0);
        assert_eq!(gate.sample(0, false), Send);
        assert_eq!(gate.sample(1, false), Drop);
        // The first one leaves; another takes its number.
        assert!(!gate.controller(1, 0b10, 0, 0, 0));
        gate.controller(0, 0b11, 0, 0, 0);
        assert_eq!(gate.sample(0, false), Drop);
        // Neither a slot past the last nor one that isn't in use opens anything.
        assert!(!gate.controller(16, 0xffff, L3, 0, 0));
        assert_eq!(gate.sample(16, false), Drop);
    }
}
