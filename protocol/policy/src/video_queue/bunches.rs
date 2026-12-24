//! Whether Balanced lets a second picture wait for the display's vsync: only while the line delivers
//! pictures in bunches.
//!
//! Without the host's phase lock, and at 60 fps on a 120 Hz screen, a decoded picture waits for the
//! next vsync it is due at, and a newer one replaces it. On an even line that costs nothing. A line
//! that holds pictures back and then delivers several at once (a phone's hotspot, a crowded channel)
//! loses all of them but the last, and the screen repeats a picture until the next bunch.
//!
//! A bunch is a hole of at least [`HOLE`] frame intervals after which the single place throws a
//! picture away. That is counted for the single place also while there are two, so both states are
//! judged alike. [`BUNCHES`] of them within [`WITHIN_NS`] open the second place, and it closes
//! [`STAYS_NS`] after that last held, as Smoothest's spare refresh does. An even line and ordinary
//! Wi-Fi, which stalls now and then, don't get there. A picture that is late by a few milliseconds
//! makes no such hole, however often it misses its refresh. A decoder with long pauses or a game
//! that sends its pictures in pairs can get there, and then gains the same way. The price is up to
//! the time of one picture.
//!
//! While it is open and nothing has come late for [`STANDS_NS`], the picture in the second place only
//! adds delay: then the newest one goes on alone. Sooner than that made the motion less even than
//! with a single place.

use crate::video_pacing::RefreshSlots;

/// Bunches within [`WITHIN_NS`] that open the second place. Wi-Fi with a stall every 1.5 s reached 5
/// of them in the simulation of `bunches_tests.rs`, the reported hotspot has more than 20.
pub const BUNCHES: usize = 12;
pub const WITHIN_NS: i64 = 2_000_000_000;
/// How long the second place stays after the line last came in bunches.
pub const STAYS_NS: i64 = RefreshSlots::STAYS_AFTER_USE_NS;
/// The queue runs empty at least this often, or the picture in the second place goes.
pub const STANDS_NS: i64 = 200_000_000;
/// The shortest hole, in tenths of a frame interval, and at high frame rates in time: at 120 fps a few
/// milliseconds of jitter already are half an interval.
const HOLE_TENTHS: i64 = 16;
const HOLE_NS: i64 = 20_000_000;
/// The pictures of a bunch follow each other within this many quarters of a frame interval. A decoder
/// that needs half an interval for each still counts.
const FOLLOWS_QUARTERS: i64 = 3;
/// How soon after the hole the picture has to be thrown away.
const AFTER_HOLE_NS: i64 = 100_000_000;

/// What the queue does with the picture that comes now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Room {
    /// Two pictures may wait, not one.
    pub two: bool,
    /// The line comes in bunches. `two` is false meanwhile where the queue does not run empty. Once
    /// this ends, the caller starts the display's turns anew: with several refreshes to a picture a
    /// second one that waits hides that they have come to lie later than they need to.
    pub bunches: bool,
}

/// Balanced's queue on the display's vsync, one per stream.
#[derive(Debug, Default)]
pub struct Bunches {
    last_ns: Option<i64>,
    /// The end of a hole whose bunch is not counted yet.
    hole_ns: Option<i64>,
    /// A single place would be taken now.
    taken: bool,
    /// The last bunches, a ring that `next` goes round.
    seen_ns: [Option<i64>; BUNCHES],
    next: usize,
    /// When there last were enough of them.
    rhythm_ns: Option<i64>,
    empty_ns: Option<i64>,
    /// The next picture shown waited behind another.
    behind: bool,
    waited: i64,
    opened: i64,
}

impl Bunches {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets the line, for a new decoder. The counts stay.
    pub fn reset(&mut self) {
        *self = Self {
            waited: self.waited,
            opened: self.opened,
            ..Self::default()
        };
    }

    /// A decoded picture joins the queue at `now_ns`, in a stream with a picture every `frame_ns`.
    pub fn queued(&mut self, now_ns: i64, frame_ns: i64) -> Room {
        let since = self.last_ns.map_or(0, |last| now_ns.saturating_sub(last));
        if since >= (frame_ns.saturating_mul(HOLE_TENTHS) / 10).max(HOLE_NS) {
            self.hole_ns = Some(now_ns);
        } else if self.taken
            && since < frame_ns.saturating_mul(FOLLOWS_QUARTERS) / 4
            && let Some(hole) = self.hole_ns.take()
            && now_ns.saturating_sub(hole) < AFTER_HOLE_NS
        {
            self.bunch(now_ns);
        }
        self.last_ns = Some(now_ns);
        self.taken = true;
        let bunches = within(self.rhythm_ns, now_ns, STAYS_NS);
        Room {
            two: bunches && within(self.empty_ns, now_ns, STANDS_NS),
            bunches,
        }
    }

    fn bunch(&mut self, now_ns: i64) {
        self.seen_ns[self.next] = Some(now_ns);
        self.next = (self.next + 1) % BUNCHES;
        // The oldest one, which the next bunch replaces.
        if within(self.seen_ns[self.next], now_ns, WITHIN_NS) {
            if !within(self.rhythm_ns, now_ns, STAYS_NS) {
                self.opened += 1;
            }
            self.rhythm_ns = Some(now_ns);
        }
    }

    /// The display was due for a picture and took the oldest one, if there was any. `waiting`: another
    /// one waits behind it. Returns whether the picture taken had waited behind another: it is a frame
    /// interval late by choice, which says nothing about when the host should send.
    pub fn shown(&mut self, now_ns: i64, waiting: bool) -> bool {
        self.taken = false;
        if !waiting {
            self.empty_ns = Some(now_ns);
        }
        let behind = std::mem::replace(&mut self.behind, waiting);
        self.waited += i64::from(behind);
        behind
    }

    /// What waited was thrown away, by another way of pacing that shows its pictures itself.
    pub fn emptied(&mut self) {
        self.taken = false;
        self.behind = false;
    }

    /// Pictures shown that waited behind another, and how often the line began to come in bunches.
    /// For the report.
    pub fn waited(&self) -> i64 {
        self.waited
    }

    pub fn opened(&self) -> i64 {
        self.opened
    }
}

fn within(at_ns: Option<i64>, now_ns: i64, long_ns: i64) -> bool {
    at_ns.is_some_and(|at| now_ns.saturating_sub(at) < long_ns)
}

#[cfg(test)]
#[path = "bunches_tests.rs"]
mod tests;
