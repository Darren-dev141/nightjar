//! Quick taps with three or four fingers on a touch screen whose touches go to the PC as they come.
//! [`FingerTaps`] only looks on: no touch waits for it. It says when a tap was one of the player's
//! gestures, and which fingers of it the PC should take back instead of seeing them lift.
//! No I/O and no clock: callers pass milliseconds and window points.

use crate::touch_modes::FingerTapAction;

/// The longest a tap lasts, from the first finger down to the last one up. Android's limit
/// (`FingerTapGesture.TIME_LIMIT_MS`).
pub const TAP_MS: u64 = 300;
/// How far a finger may slide in a tap, in window points: four fingers never lie quite still.
const SLOP: f32 = 28.0;

/// What a tap with three and with four fingers does; `None` leaves such a tap to the PC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TapActions {
    pub three: FingerTapAction,
    pub four: FingerTapAction,
}

impl TapActions {
    fn of(self, fingers: usize) -> FingerTapAction {
        match fingers {
            3 => self.three,
            4 => self.four,
            _ => FingerTapAction::None,
        }
    }

    /// Whether one of them opens the Control Center, the way out of a stream.
    pub fn opens_control_center(self) -> bool {
        [self.three, self.four].contains(&FingerTapAction::ControlCenter)
    }
}

/// A finished tap: what it does, and the middle of its fingers in window points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tap {
    pub action: FingerTapAction,
    pub at: (f32, f32),
}

/// What a lifted finger means.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lift {
    /// It belongs to one of the player's taps: the PC should take the touch back, so that the
    /// game or window under it sees no click.
    pub take_back: bool,
    /// The last finger of a tap.
    pub tap: Option<Tap>,
}

#[derive(Clone, Copy, Debug)]
struct Contact {
    id: (u64, u64),
    from: (f32, f32),
}

/// Follows the fingers on the screen. A tap counts only when all its fingers land before the first
/// one lifts, stay where they landed and are gone within [`TAP_MS`]; a finger that rested before
/// makes it too long, so one hand's thumb in a game never turns the other hand's into a gesture.
#[derive(Clone, Debug, Default)]
pub struct FingerTaps {
    contacts: Vec<Contact>,
    began: u64,
    /// Where the fingers landed, summed.
    landed: (f32, f32),
    /// How many fingers there were when the first one lifted; 0 until then.
    fingers: usize,
    /// Something in this touch was no tap.
    other: bool,
}

impl FingerTaps {
    /// A finger, named by its screen and its number there, landed.
    pub fn down(&mut self, id: (u64, u64), at: (f32, f32), now_ms: u64) {
        if self.contacts.is_empty() {
            *self = Self {
                contacts: std::mem::take(&mut self.contacts),
                began: now_ms,
                ..Self::default()
            };
        }
        // A finger that landed twice lost its release, and one that lands after another lifted is
        // typing or playing.
        self.other |= self.fingers != 0 || self.contacts.iter().any(|c| c.id == id);
        self.contacts.retain(|c| c.id != id);
        self.contacts.push(Contact { id, from: at });
        self.landed.0 += at.0;
        self.landed.1 += at.1;
    }

    pub fn moved(&mut self, id: (u64, u64), at: (f32, f32)) {
        if let Some(c) = self.contacts.iter().find(|c| c.id == id) {
            // Written so that a position that is no number ends the tap too.
            let still = (at.0 - c.from.0).hypot(at.1 - c.from.1) <= SLOP;
            self.other |= !still;
        }
    }

    /// A finger lifted, or the system took it away (`canceled`).
    pub fn up(&mut self, id: (u64, u64), now_ms: u64, canceled: bool, actions: TapActions) -> Lift {
        let Some(index) = self.contacts.iter().position(|c| c.id == id) else {
            return Lift::default();
        };
        if self.fingers == 0 {
            self.fingers = self.contacts.len();
        }
        self.contacts.swap_remove(index);
        self.other |= canceled || now_ms.saturating_sub(self.began) > TAP_MS;
        let action = actions.of(self.fingers);
        if self.other || action == FingerTapAction::None {
            return Lift::default();
        }
        let count = self.fingers as f32;
        Lift {
            take_back: true,
            tap: self.contacts.is_empty().then_some(Tap {
                action,
                at: (self.landed.0 / count, self.landed.1 / count),
            }),
        }
    }

    /// The touches went elsewhere (a menu opened, the window lost the focus): what is still on the
    /// screen is no part of a tap any more.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: TapActions = TapActions {
        three: FingerTapAction::PcKeyboard,
        four: FingerTapAction::ControlCenter,
    };

    /// Lands `fingers` 10 ms apart from `start`, lifts them 10 ms apart from `lift`.
    fn tap(taps: &mut FingerTaps, fingers: u64, start: u64, lift: u64) -> Vec<Lift> {
        for i in 0..fingers {
            taps.down((1, i), (100.0 * i as f32, 50.0), start + 10 * i);
        }
        (0..fingers)
            .map(|i| taps.up((1, i), lift + 10 * i, false, BOTH))
            .collect()
    }

    fn quiet(lifts: &[Lift]) -> bool {
        lifts.iter().all(|lift| *lift == Lift::default())
    }

    #[test]
    fn only_three_and_four_fingers_are_a_gesture() {
        for fingers in 1..=6 {
            let lifts = tap(&mut FingerTaps::default(), fingers, 1000, 1100);
            let action = match fingers {
                3 => FingerTapAction::PcKeyboard,
                4 => FingerTapAction::ControlCenter,
                _ => {
                    assert!(quiet(&lifts), "{fingers} fingers: {lifts:?}");
                    continue;
                }
            };
            assert!(lifts.iter().all(|lift| lift.take_back), "{lifts:?}");
            let (last, before) = lifts.split_last().unwrap();
            assert!(before.iter().all(|lift| lift.tap.is_none()));
            let middle = 50.0 * (fingers - 1) as f32;
            assert_eq!(
                last.tap,
                Some(Tap {
                    action,
                    at: (middle, 50.0)
                })
            );
        }
    }

    #[test]
    fn a_tap_set_to_off_is_left_alone() {
        let mut taps = FingerTaps::default();
        for i in 0..3 {
            taps.down((1, i), (0.0, 0.0), 0);
        }
        let off = TapActions {
            three: FingerTapAction::None,
            ..BOTH
        };
        for i in 0..3 {
            assert_eq!(taps.up((1, i), 50, false, off), Lift::default());
        }
    }

    #[test]
    fn a_slow_tap_is_none() {
        assert!(quiet(&tap(&mut FingerTaps::default(), 3, 0, TAP_MS + 1)));
        // Quick at first, but the last finger stayed: that one lifts as any other touch does.
        let mut taps = FingerTaps::default();
        for i in 0..3 {
            taps.down((1, i), (0.0, 0.0), 0);
        }
        assert!(taps.up((1, 0), 100, false, BOTH).take_back);
        assert!(taps.up((1, 1), 100, false, BOTH).take_back);
        assert_eq!(taps.up((1, 2), 900, false, BOTH), Lift::default());
    }

    #[test]
    fn moving_fingers_and_a_pinch_are_none() {
        let mut taps = FingerTaps::default();
        for i in 0..4 {
            taps.down((1, i), (0.0, 0.0), 0);
        }
        taps.moved((1, 2), (SLOP + 1.0, 0.0));
        // Back where it was: it still moved.
        taps.moved((1, 2), (0.0, 0.0));
        let lifts: Vec<_> = (0..4).map(|i| taps.up((1, i), 90, false, BOTH)).collect();
        assert!(quiet(&lifts));

        let mut taps = FingerTaps::default();
        taps.down((1, 0), (100.0, 100.0), 0);
        taps.down((1, 1), (200.0, 100.0), 0);
        taps.moved((1, 0), (50.0, 100.0));
        taps.moved((1, 1), (250.0, 100.0));
        assert_eq!(taps.up((1, 0), 80, false, BOTH), Lift::default());
        assert_eq!(taps.up((1, 1), 80, false, BOTH), Lift::default());

        // Fingers tremble.
        let mut taps = FingerTaps::default();
        for i in 0..3 {
            taps.down((1, i), (0.0, 0.0), 0);
            taps.moved((1, i), (SLOP - 1.0, 0.0));
        }
        let lifts: Vec<_> = (0..3).map(|i| taps.up((1, i), 90, false, BOTH)).collect();
        assert!(lifts[2].tap.is_some());
    }

    #[test]
    fn fingers_one_after_the_other_count_while_the_first_still_rests() {
        // A hand that lands unevenly.
        let mut taps = FingerTaps::default();
        for (i, at) in [(0, 0), (1, 60), (2, 140)] {
            taps.down((1, i), (0.0, 0.0), at);
        }
        let lifts: Vec<_> = (0..3).map(|i| taps.up((1, i), 220, false, BOTH)).collect();
        assert!(lifts[2].tap.is_some());

        // Typing: the third finger lands when the first one has left.
        let mut taps = FingerTaps::default();
        taps.down((1, 0), (0.0, 0.0), 0);
        taps.down((1, 1), (0.0, 0.0), 40);
        assert_eq!(taps.up((1, 0), 80, false, BOTH), Lift::default());
        for i in 2..4 {
            taps.down((1, i), (0.0, 0.0), 100);
        }
        let lifts: Vec<_> = (1..4).map(|i| taps.up((1, i), 160, false, BOTH)).collect();
        assert!(quiet(&lifts));
        // The next one is a tap of its own again.
        assert!(tap(&mut taps, 3, 1000, 1080)[2].tap.is_some());
    }

    #[test]
    fn a_tap_beside_a_resting_finger_stays_the_games() {
        let mut taps = FingerTaps::default();
        taps.down((1, 9), (500.0, 500.0), 0);
        assert!(quiet(&tap(&mut taps, 3, 2000, 2080)));
        assert!(quiet(&tap(&mut taps, 4, 3000, 3080)));
        assert_eq!(taps.up((1, 9), 4000, false, BOTH), Lift::default());
        assert!(tap(&mut taps, 3, 5000, 5080)[2].tap.is_some());
    }

    #[test]
    fn fingers_the_system_takes_or_that_were_forgotten_do_nothing() {
        let mut taps = FingerTaps::default();
        for i in 0..3 {
            taps.down((1, i), (0.0, 0.0), 0);
        }
        let lifts: Vec<_> = (0..3).map(|i| taps.up((1, i), 40, true, BOTH)).collect();
        assert!(quiet(&lifts));

        for i in 0..3 {
            taps.down((1, i), (0.0, 0.0), 100);
        }
        taps.forget();
        let lifts: Vec<_> = (0..3).map(|i| taps.up((1, i), 140, false, BOTH)).collect();
        assert!(quiet(&lifts));
        assert!(tap(&mut taps, 3, 200, 280)[2].tap.is_some());
    }

    #[test]
    fn a_lost_release_does_not_end_the_taps_for_good() {
        let mut taps = FingerTaps::default();
        taps.down((1, 0), (0.0, 0.0), 0);
        // Finger 0 lands again without having lifted.
        assert!(quiet(&tap(&mut taps, 3, 1000, 1080)));
        assert!(tap(&mut taps, 3, 2000, 2080)[2].tap.is_some());
    }

    #[test]
    fn two_touch_screens_do_not_share_finger_numbers() {
        let mut taps = FingerTaps::default();
        for (screen, finger) in [(1, 0), (2, 0), (1, 1)] {
            taps.down((screen, finger), (0.0, 0.0), 0);
        }
        assert!(taps.up((1, 0), 50, false, BOTH).take_back);
        assert!(taps.up((2, 0), 50, false, BOTH).take_back);
        assert!(taps.up((1, 1), 50, false, BOTH).tap.is_some());
    }
}
