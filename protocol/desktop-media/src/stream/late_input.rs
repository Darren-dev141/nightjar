//! How long input waited before Nightjar took it, for the log a problem report carries and for
//! the latency benchmark. On Linux an event's time comes from a clock that NTP corrects, while SDL
//! counts in the uncorrected one (`CLOCK_MONOTONIC_RAW`): the two drift apart, 33 millionths on the
//! PC whose log called every controller event late after 25 minutes. That drift is measured here
//! and taken off an event's age. Elsewhere one hardware counter does both.

use std::time::Duration;

use nightjar_core::input::queue::{InputKind, LATE_INPUT};
use sdl3_sys::everything::*;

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

/// How far the clock that stamps input of this kind has fallen behind SDL's since Nightjar first
/// looked, in nanoseconds; less than nothing where it ran ahead. SDL lines the two up with the
/// first event, and again whenever an event would come from the future.
#[cfg(target_os = "linux")]
fn behind(kind: InputKind) -> i64 {
    use std::sync::OnceLock;
    static PADS: OnceLock<i64> = OnceLock::new();
    static OTHERS: OnceLock<i64> = OnceLock::new();
    let read = |clock| {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `time` is a live timespec; a clock that can't be read leaves it at 0.
        unsafe { libc::clock_gettime(clock, &mut time) };
        #[allow(clippy::unnecessary_cast)] // 32 bits on 32-bit TVs.
        let (seconds, rest) = (time.tv_sec as i64, time.tv_nsec as i64);
        seconds * 1_000_000_000 + rest
    };
    // The kernel stamps a controller's events with the time of day unless asked for another
    // clock, and SDL doesn't ask. A compositor stamps with the monotonic one.
    let (first, clock) = match kind {
        InputKind::Controller => (&PADS, libc::CLOCK_REALTIME),
        _ => (&OTHERS, libc::CLOCK_MONOTONIC),
    };
    let apart = read(libc::CLOCK_MONOTONIC_RAW) - read(clock);
    apart - first.get_or_init(|| apart)
}

#[cfg(not(target_os = "linux"))]
fn behind(_kind: InputKind) -> i64 {
    0
}

/// Which device an event is from: its number for a controller, whose drivers stamp by different
/// clocks (SDL's own drivers by SDL's), 0 for the others.
fn device(event: &SDL_Event) -> u32 {
    // SAFETY: union members read by event type.
    unsafe {
        match SDL_EventType(event.r#type) {
            SDL_EVENT_GAMEPAD_AXIS_MOTION => event.gaxis.which.0,
            SDL_EVENT_GAMEPAD_BUTTON_DOWN | SDL_EVENT_GAMEPAD_BUTTON_UP => event.gbutton.which.0,
            _ => 0,
        }
    }
}

/// One source of input, and how much of what its clock may be behind it is not, in nanoseconds:
/// all of it where SDL stamps the events itself.
struct Source {
    kind: InputKind,
    device: u32,
    not_behind: i64,
}

/// Tells input that waited from input whose clock only runs apart from SDL's.
pub struct Lateness {
    sources: Vec<Source>,
}

impl Default for Lateness {
    fn default() -> Self {
        // The clocks are compared from here on, before the first event.
        behind(InputKind::Controller);
        behind(InputKind::Key);
        Self {
            sources: Vec::new(),
        }
    }
}

impl Lateness {
    /// How long an event of `age` waited while its kind's clock was `behind`. An event is at least
    /// as old as its clock is behind, so one that is younger shows how much of that is wrong.
    fn without_drift(&mut self, kind: InputKind, device: u32, age: u64, behind: i64) -> Duration {
        let age = i64::try_from(age).unwrap_or(i64::MAX);
        let of = |source: &Source| (source.kind, source.device) == (kind, device);
        let index = self.sources.iter().position(of).unwrap_or_else(|| {
            self.sources.push(Source {
                kind,
                device,
                not_behind: 0,
            });
            self.sources.len() - 1
        });
        let not_behind = &mut self.sources[index].not_behind;
        *not_behind = (*not_behind).min(behind).max(behind.saturating_sub(age));
        let waited = age - (behind - *not_behind);
        Duration::from_nanos(u64::try_from(waited).unwrap_or(0))
    }

    /// What a player did with an event taken at `now_ns` on SDL's clock, and how long it waited
    /// until then. An event without a time of its own has none.
    pub fn waited(&mut self, event: &SDL_Event, now_ns: u64) -> Option<(InputKind, Duration)> {
        // SAFETY: every event starts with its type and timestamp.
        let (kind, at) = unsafe { (SDL_EventType(event.r#type), event.common.timestamp) };
        let kind = input_kind(kind).filter(|_| at != 0)?;
        let age = now_ns.saturating_sub(at);
        Some((
            kind,
            self.without_drift(kind, device(event), age, behind(kind)),
        ))
    }

    /// [`Self::waited`] for an event that waited long enough to be felt.
    pub(super) fn late(&mut self, event: &SDL_Event, now: u64) -> Option<(InputKind, Duration)> {
        self.waited(event, now)
            .filter(|(_, waited)| *waited >= LATE_INPUT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;
    const SECOND: u64 = 1000 * MS;
    const PAD: SDL_EventType = SDL_EVENT_GAMEPAD_AXIS_MOTION;

    /// How far a clock 33 millionths slower than SDL's is behind after `at` nanoseconds.
    fn drift(at: u64) -> i64 {
        (at / 1_000_000 * 33) as i64
    }

    /// How long an event of controller `pad` made `ago` before `at` is said to have waited.
    fn told(late: &mut Lateness, pad: u32, at: u64, ago: u64) -> u64 {
        let age = ago + drift(at) as u64;
        let waited = late.without_drift(InputKind::Controller, pad, age, drift(at));
        waited.as_nanos() as u64
    }

    fn event(kind: SDL_EventType, at: u64) -> SDL_Event {
        SDL_Event {
            common: SDL_CommonEvent {
                r#type: kind.0,
                timestamp: at,
                ..Default::default()
            },
        }
    }

    /// nightjar#346: input that waited for a busy window is told by its kind and age.
    #[test]
    fn an_event_that_waited_for_the_window_is_late() {
        let mut late = Lateness::default();
        let mut late = |kind, at, now| late.late(&event(kind, at), now);
        let (kind, waited) = late(SDL_EVENT_KEY_DOWN, 100 * MS, 190 * MS).expect("late");
        assert_eq!(kind, InputKind::Key);
        assert!(waited.abs_diff(Duration::from_millis(90)) < Duration::from_millis(5));
        assert_eq!(late(SDL_EVENT_KEY_DOWN, 100 * MS, 116 * MS), None);
        assert_eq!(late(SDL_EVENT_KEY_DOWN, 0, 5000 * MS), None);
        assert_eq!(late(SDL_EVENT_WINDOW_EXPOSED, MS, 900 * MS), None);
    }

    /// Two hours at 33 millionths, 238 ms at the end: that is no waiting, and a real delay keeps
    /// its full length, also one that every event has.
    #[test]
    fn a_clock_that_drifts_is_not_late_and_waiting_still_is() {
        let mut late = Lateness::default();
        for tick in 1..7200 * 50u64 {
            let at = tick * SECOND / 50;
            let delay = match at / SECOND {
                600 | 7190 => 200 * MS,
                3600..4200 => 60 * MS,
                _ => 2 * MS,
            };
            assert_eq!(told(&mut late, 0, at, delay), delay, "at {} s", at / SECOND);
        }
    }

    /// The first input after the launcher stood open for hours, in a stream that has just begun.
    #[test]
    fn the_first_event_after_hours_hides_no_delay() {
        let hours = 3 * 3600 * SECOND;
        assert_eq!(told(&mut Lateness::default(), 0, hours, 90 * MS), 90 * MS);
        assert_eq!(told(&mut Lateness::default(), 0, hours, 2 * MS), 2 * MS);
    }

    /// SDL's own drivers stamp by SDL's clock, beside a controller whose events the kernel stamps.
    #[test]
    fn a_controller_stamped_by_sdl_does_not_tell_another_ones_drift() {
        let mut late = Lateness::default();
        for i in 0..5000u64 {
            let at = 7200 * SECOND + i * 20 * MS;
            let own = if i == 4000 { 80 * MS } else { MS };
            let waited = late.without_drift(InputKind::Controller, 1, own, drift(at));
            let off = waited.abs_diff(Duration::from_nanos(own));
            assert!(off <= Duration::from_millis(2), "{waited:?}");
            assert_eq!(told(&mut late, 2, at, 2 * MS), 2 * MS);
        }
    }

    /// The time of day is set, a second at once: SDL lines a clock that ran ahead up again, and
    /// goes on with one that was put back.
    #[test]
    fn setting_the_time_of_day_makes_nothing_late() {
        let mut late = Lateness::default();
        let mut pad = |age: u64, behind: i64| {
            let waited = late.without_drift(InputKind::Controller, 0, age, behind);
            waited.as_nanos() as u64
        };
        let second = SECOND as i64;
        assert_eq!(pad(2 * MS, 0), 2 * MS);
        assert_eq!(pad(SECOND + 2 * MS, second), 2 * MS, "put back");
        assert_eq!(pad(0, -second), 0, "put forward");
        assert_eq!(pad(90 * MS, -second), 90 * MS);
        assert_eq!(pad(SECOND + 3 * MS, 0), 3 * MS, "put back again");
    }

    /// What the clocks of this computer say, which run apart by far less than this in a test.
    #[test]
    fn this_computers_clocks_are_compared_from_the_start() {
        let _ = Lateness::default();
        for kind in [InputKind::Controller, InputKind::MouseMove, InputKind::Key] {
            assert!(behind(kind).unsigned_abs() < SECOND, "{}", behind(kind));
        }
        let mut pad = event(PAD, 1);
        pad.gaxis.which = SDL_JoystickID(7);
        assert_eq!(device(&pad), 7);
        assert_eq!(device(&event(SDL_EVENT_MOUSE_MOTION, 1)), 0);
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
}
