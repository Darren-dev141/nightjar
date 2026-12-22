//! Whether somebody is playing with a controller, so nothing of Nightjar's own opens over the game
//! by itself: a keyboard that follows the PC's text fields would take the controller away in the
//! middle of a shot. Fed where every app's controller packets leave (nightjar-core's input queue).

use std::time::{Duration, Instant};

use rubylight_protocol::steam_controller as sc;

/// How long after the last button, stick or trigger the controller still counts as played with.
pub const RECENT: Duration = Duration::from_secs(5);

/// How far a stick or trigger is out before it counts: beyond what a worn one rests at (XInput's
/// own dead zones, about).
const STICK_OUT: u16 = 8192;
const TRIGGER_OUT: u8 = 30;
/// A Steam Controller tells of the hand on its grips and sticks: holding it is not playing.
const TOUCHES: u32 = sc::LEFT_GRIP_TOUCH_FLAG
    | sc::RIGHT_GRIP_TOUCH_FLAG
    | sc::LEFT_STICK_TOUCH_FLAG
    | sc::RIGHT_STICK_TOUCH_FLAG;

/// One stream's controllers, as the PC gets them: one that works the mouse is at rest there.
#[derive(Clone, Copy, Debug, Default)]
pub struct Play {
    /// The slots with a control in use.
    held: u16,
    last: Option<Instant>,
}

impl Play {
    /// The state of controller `number` that goes to the PC, with the controllers there are.
    pub fn controller(
        &mut self,
        number: usize,
        active_mask: u16,
        buttons: u32,
        triggers: [u8; 2],
        sticks: [(i16, i16); 2],
        now: Instant,
    ) {
        let used = buttons & !TOUCHES != 0
            || triggers.iter().any(|&pull| pull > TRIGGER_OUT)
            || sticks
                .iter()
                .any(|&(x, y)| x.unsigned_abs().max(y.unsigned_abs()) > STICK_OUT);
        let slot = 1u16.checked_shl(number as u32).unwrap_or(0);
        let before = self.held;
        self.held &= active_mask & !slot;
        if used {
            self.held |= slot & active_mask;
        }
        if used || self.held != before {
            self.last = Some(now);
        }
    }

    /// A click or tap of the player's own, a controller's mouse mode included: they are on the
    /// PC's desktop now, whatever they played a moment ago.
    pub fn pressed(&mut self) {
        self.last = None;
    }

    pub fn playing(&self, now: Instant) -> bool {
        self.held != 0
            || self
                .last
                .is_some_and(|at| now.saturating_duration_since(at) < RECENT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REST: [(i16, i16); 2] = [(0, 0); 2];

    #[test]
    fn a_held_control_plays_for_as_long_as_it_is_held() {
        let start = Instant::now();
        let later = start + Duration::from_secs(600);
        for (buttons, triggers, sticks) in [
            (0x1000, [0, 0], REST),
            (0, [0, 255], REST),
            (0, [0, 0], [(0, 0), (0, i16::MIN)]),
        ] {
            let mut play = Play::default();
            assert!(!play.playing(start), "nobody has played yet");
            play.controller(1, 0b11, buttons, triggers, sticks, start);
            assert!(play.playing(later));
            play.pressed();
            assert!(play.playing(later), "a click beside it lets nothing go");
            // Another controller at rest is not this one's release.
            play.controller(0, 0b11, 0, [0, 0], REST, later);
            assert!(play.playing(later));
            play.controller(1, 0b11, 0, [0, 0], REST, later);
            assert!(play.playing(later + RECENT / 2), "a moment ago");
            assert!(!play.playing(later + RECENT));
        }
    }

    #[test]
    fn a_controller_at_rest_or_only_in_the_hand_does_not_play() {
        let now = Instant::now();
        let mut play = Play::default();
        play.controller(0, 1, 0, [0, 0], REST, now);
        play.controller(0, 1, TOUCHES, [4, 0], [(900, -1200), (0, 0)], now);
        assert!(!play.playing(now));
    }

    #[test]
    fn a_click_after_playing_ends_it() {
        let now = Instant::now();
        let mut play = Play::default();
        play.controller(0, 1, 0x1000, [0, 0], REST, now);
        // Mouse mode: the PC gets the controller at rest, then the click.
        play.controller(0, 1, 0, [0, 0], REST, now);
        assert!(play.playing(now));
        play.pressed();
        assert!(!play.playing(now));
    }

    #[test]
    fn a_controller_that_leaves_holds_nothing() {
        let now = Instant::now();
        let mut play = Play::default();
        play.controller(0, 1, 0x1000, [0, 0], REST, now);
        play.controller(0, 0, 0, [0, 0], REST, now);
        assert!(!play.playing(now + RECENT));
        play.controller(0, 0b1, 0x1000, [0, 0], REST, now);
        play.controller(1, 0b10, 0, [0, 0], REST, now);
        assert!(!play.playing(now + RECENT), "gone with another's packet");
    }
}
