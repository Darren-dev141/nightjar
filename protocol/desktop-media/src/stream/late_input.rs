//! How long input waited before Nightjar took it, for the log a problem report carries and for
//! the latency benchmark. An event's age is read against the clock it was stamped with, which is
//! not SDL's: Linux stamps input with the clock NTP corrects (`CLOCK_MONOTONIC`) and SDL counts in
//! the uncorrected one, so the two drift apart, 33 millionths on the PC whose log called every
//! controller event late after 25 minutes. What all events of a kind have in common over a while
//! is that drift, not waiting.

use std::time::Duration;

use nightjar_core::input::queue::{InputKind, LATE_INPUT};
use sdl3_sys::everything::*;

/// The age all events of a kind share for this long, once or twice, is their clock's drift.
const WINDOW_NS: u64 = 30_000_000_000;

/// The most the clocks drift, in millionths: a kernel corrects its own by no more.
const MOST_PPM: u64 = 500;

/// What they are taken to drift while no event tells, in millionths: more than ordinary hardware
/// does, and little enough that a delay after a pause still shows.
const UNSEEN_PPM: u64 = 100;

/// What a player did with an event; None for an event that is no input of theirs.
fn input_kind(kind: SDL_EventType) -> Option<InputKind> {
    Some(match kind {
        SDL_EVENT_KEY_DOWN | SDL_EVENT_KEY_UP => InputKind::Key,
        SDL_EVENT_TEXT_INPUT => InputKind::Text,
        SDL_EVENT_MOUSE_MOTION => InputKind::MouseMove,
        SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP => InputKind::MouseButton,
        SDL_EVENT_MOUSE_WHEEL => InputKind::Wheel,
        SDL_EVENT_GAMEPAD_AXIS_MOTION
        | SDL_EVENT_GAMEPAD_BUTTON_DOWN
        | SDL_EVENT_GAMEPAD_BUTTON_UP => InputKind::Controller,
        SDL_EVENT_FINGER_DOWN | SDL_EVENT_FINGER_UP | SDL_EVENT_FINGER_MOTION => InputKind::Touch,
        SDL_EVENT_PEN_DOWN | SDL_EVENT_PEN_UP | SDL_EVENT_PEN_MOTION => InputKind::Pen,
        _ => return None,
    })
}

/// Whether an event is on its way to the PC when the main loop takes it, so that it was waiting:
/// `sent`: the input filter sent it when it was made; `pointer` and `pads`: whether the keyboard
/// and mouse, and the controllers, are the PC's now. Behind another window the controllers are
/// read every other second, and what they did meanwhile goes nowhere.
pub(super) fn waited_for_the_pc(
    kind: SDL_EventType,
    sent: bool,
    pointer: bool,
    pads: bool,
) -> bool {
    !sent
        && match input_kind(kind) {
            Some(InputKind::Controller) => pads,
            Some(_) => pointer,
            None => false,
        }
}

/// How far one kind's clock is behind SDL's, in nanoseconds.
struct Clock {
    kind: InputKind,
    /// The smallest age in the window that began at `since`, and in the whole one before it.
    since: u64,
    least: Option<u64>,
    before: Option<u64>,
    /// The drift last seen, and when.
    drift: (u64, u64),
}

impl Clock {
    fn new(kind: InputKind) -> Self {
        Self {
            kind,
            since: 0,
            least: None,
            before: None,
            // SDL counts from its start and lines the other clock up with the first event.
            drift: (0, 0),
        }
    }

    /// What is left of an event's `age` at `now` without the drift.
    fn waited(&mut self, age: u64, now: u64) -> u64 {
        let window = now.saturating_sub(self.since);
        if window >= WINDOW_NS {
            self.before = self.least.take().filter(|_| window < 2 * WINDOW_NS);
            self.since = now;
        }
        let least = self.least.unwrap_or(u64::MAX);
        let ppm = |ns: u64, millionths: u64| ns / 1_000_000 * millionths;
        let shared = match self.before {
            Some(before) => before.min(least).min(ppm(now, MOST_PPM)),
            // At the start and after a pause: as far as it had come, and what it may have since.
            None => {
                let (drift, seen) = self.drift;
                least.min(drift + ppm(now.saturating_sub(seen), UNSEEN_PPM))
            }
        };
        let drift = shared.min(age);
        self.least = Some(least.min(age));
        self.drift = (drift, now);
        age - drift
    }
}

/// Tells input that waited from input whose clock only runs apart from SDL's.
#[derive(Default)]
pub struct Lateness {
    clocks: Vec<Clock>,
}

impl Lateness {
    /// What a player did with an event of the type `kind`, stamped `at_ns` and taken at `now_ns`
    /// on SDL's clock, and how long it waited. An event without a time of its own has none.
    pub fn waited(
        &mut self,
        kind: SDL_EventType,
        at_ns: u64,
        now_ns: u64,
    ) -> Option<(InputKind, Duration)> {
        let kind = input_kind(kind).filter(|_| at_ns != 0)?;
        let index = self.clocks.iter().position(|clock| clock.kind == kind);
        let index = index.unwrap_or_else(|| {
            self.clocks.push(Clock::new(kind));
            self.clocks.len() - 1
        });
        let waited = self.clocks[index].waited(now_ns.saturating_sub(at_ns), now_ns);
        Some((kind, Duration::from_nanos(waited)))
    }

    /// [`Self::waited`] for an event that waited long enough to be felt.
    pub(super) fn late(
        &mut self,
        kind: SDL_EventType,
        at_ns: u64,
        now_ns: u64,
    ) -> Option<(InputKind, Duration)> {
        self.waited(kind, at_ns, now_ns)
            .filter(|(_, waited)| *waited >= LATE_INPUT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;
    const SECOND: u64 = 1000 * MS;
    const PAD: SDL_EventType = SDL_EVENT_GAMEPAD_AXIS_MOTION;

    /// A clock 33 millionths behind SDL's: the stamp of an event made `ago` before `now`.
    fn drifting(now: u64, ago: u64) -> u64 {
        now - ago - now / 1_000_000 * 33
    }

    fn assert_waited(told: Option<(InputKind, Duration)>, ms: u64) {
        let (kind, waited) = told.expect("late");
        assert_eq!(kind, InputKind::Controller);
        let off = waited.abs_diff(Duration::from_millis(ms));
        assert!(off < Duration::from_millis(8), "{waited:?} and not {ms} ms");
    }

    /// nightjar#346: input that waited for a busy window is told by its kind and age.
    #[test]
    fn an_event_that_waited_for_the_window_is_late() {
        let mut late = Lateness::default();
        assert_eq!(
            late.late(SDL_EVENT_GAMEPAD_BUTTON_DOWN, 100 * MS, 190 * MS),
            Some((InputKind::Controller, Duration::from_micros(89_981)))
        );
        assert_eq!(late.late(SDL_EVENT_KEY_DOWN, 100 * MS, 116 * MS), None);
        assert_eq!(late.late(SDL_EVENT_KEY_DOWN, 0, 5000 * MS), None);
        assert_eq!(late.late(SDL_EVENT_WINDOW_EXPOSED, MS, 900 * MS), None);
    }

    /// Two hours at 33 millionths, 238 ms at the end: no line for that, one for each real delay.
    #[test]
    fn a_clock_that_drifts_is_not_late_and_waiting_still_is() {
        let mut late = Lateness::default();
        let delays = [
            (600, 200),
            (3600, 60),
            (3605, 200),
            (7000, 544),
            (7190, 200),
        ];
        let mut told = Vec::new();
        for tick in 1..7200 * 50u64 {
            let now = tick * SECOND / 50;
            let delay = delays
                .iter()
                .find(|(at, _)| at * SECOND == now)
                .map_or(2, |(_, ms)| *ms);
            if let Some((_, waited)) = late.late(PAD, drifting(now, delay * MS), now) {
                told.push((now / SECOND, waited.as_millis() as u64));
            }
        }
        assert_eq!(told.len(), delays.len(), "{told:?}");
        for ((at, waited), (when, ms)) in told.into_iter().zip(delays) {
            assert_eq!(at, when);
            assert!(waited.abs_diff(ms - 2) <= 2, "{waited} and not {ms} ms");
        }
    }

    /// The first input after the launcher stood open for hours, and after a pause: the drift since
    /// is not taken for waiting, and a delay is still told.
    #[test]
    fn a_pause_neither_makes_input_late_nor_hides_a_delay() {
        let mut late = Lateness::default();
        let start = 3 * 3600 * SECOND;
        for i in 0..500 {
            let now = start + i * 20 * MS;
            assert_eq!(late.late(PAD, drifting(now, 2 * MS), now), None);
        }
        let after = start + 600 * SECOND;
        assert_waited(late.late(PAD, drifting(after, 250 * MS), after), 210);
        for i in 1..5000 {
            let now = after + i * 20 * MS;
            assert_eq!(late.late(PAD, drifting(now, 2 * MS), now), None);
        }
    }

    /// Input that stays late is more than clocks can make early in a stream, and later is told for
    /// as long as the time before it is remembered.
    #[test]
    fn a_delay_that_stays_is_told() {
        let mut late = Lateness::default();
        let lines = |late: &mut Lateness, from: u64, seconds: u64, delay: u64| {
            (0..seconds * 50)
                .filter(|i| {
                    let now = from + i * 20 * MS;
                    late.late(PAD, drifting(now, delay * MS), now).is_some()
                })
                .count() as u64
        };
        assert_eq!(lines(&mut late, 60 * SECOND, 100, 300), 5000);
        let mut late = Lateness::default();
        assert_eq!(lines(&mut late, 3600 * SECOND, 100, 2), 0);
        let told = lines(&mut late, 3700 * SECOND, 100, 300);
        assert!((30 * 50..=60 * 50).contains(&told), "{told}");
    }

    #[test]
    fn input_that_goes_nowhere_or_went_already_did_not_wait() {
        let told = waited_for_the_pc;
        assert!(told(PAD, false, false, true), "played in the background");
        assert!(!told(PAD, false, true, false), "behind a window or a menu");
        assert!(told(SDL_EVENT_KEY_DOWN, false, true, false));
        assert!(
            !told(SDL_EVENT_KEY_DOWN, true, true, true),
            "sent when made"
        );
        assert!(!told(SDL_EVENT_MOUSE_MOTION, false, false, true));
        assert!(!told(SDL_EVENT_WINDOW_EXPOSED, false, true, true));
    }

    /// Text has no time of its own and is as old as SDL's own clock says: that is nothing about
    /// the controllers'.
    #[test]
    fn a_kind_does_not_tell_another_ones_drift() {
        let mut late = Lateness::default();
        for i in 0..5000u64 {
            let now = 7200 * SECOND + i * 20 * MS;
            assert_eq!(late.late(SDL_EVENT_TEXT_INPUT, now, now), None);
            assert_eq!(late.late(PAD, drifting(now, 2 * MS), now), None);
        }
    }
}
