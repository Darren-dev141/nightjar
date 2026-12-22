//! Keeps a slower game's own rhythm on a faster screen: a game at a steady 30 fps in a 60 fps stream has every
//! picture on a 60 Hz screen for two refreshes.
//!
//! The host sends such a picture once, so half the screen's refreshes are free. One picture per refresh
//! ([`RefreshSlots`](crate::video_pacing::RefreshSlots)) says nothing then: each picture takes the first refresh it
//! can reach. While pictures arrive close to the last moment for a refresh, a millisecond more or less moves them
//! to the refresh before or after, and the game's pictures stay for 1, 3, 1, 3 refreshes instead of 2, 2, 2, 2.
//!
//! Here a picture goes to the refresh that lies as many refreshes after the previous one as the host's own picture
//! times say. It waits one refresh at most, and only while pictures really arrive on both sides of the limit: which
//! of the two refreshes the pictures take is decided by how many of the last [`LAST`] would miss the earlier one
//! ([`Hold`]). On average waiting costs three quarters of a refresh at most ([`SHARE`]), which only a game that
//! stays right on the limit or restless Wi-Fi comes close to.
//!
//! A screen is hardly ever at exactly twice the game's rate: at 59.92 Hz a 30 fps game passes through the whole
//! refresh every 12 s (measured on a handheld). Deciding by how many miss makes that one change for each time round.
//! Deciding by single late pictures changed back and forth all along the limit and gained nothing on that screen.
//!
//! This is only for a game whose period is a whole number of refreshes, two at least (30 fps on 60 Hz; 24, 30 and 40
//! on 120 Hz), and steady: the last [`LONG`] picture times lie on a line. Everything else keeps the caller's
//! own rule from the first picture that leaves the line: a game at the stream's full rate, one at 40 or 50 fps on
//! 60 Hz (measured, nothing helps there), one whose rate swings (a slow swing counts as steady only where it rests
//! on such a rate for seconds), and the pointer and menus of a desktop.

use std::collections::VecDeque;

use crate::vsync::first_vsync_ns;

/// Pictures that have to lie on a line before the rhythm is followed: 3.2 s at 30 fps. Half of that let games that
/// swing between 40 and 60 fps in, where they turn.
pub const LONG: usize = 96;
/// The same soon after a rhythm that was already known was interrupted.
const SHORT: usize = 8;
/// Pictures the host may have left out in a row without ending the rhythm.
const MAX_LEFT_OUT: i64 = 3;
/// How far a picture time may be off the line, before and while the rhythm is followed. A compositor
/// that shows a 30 fps game on its own refreshes moves pictures by a few milliseconds.
const OFF_LINE_NS: f64 = 4_500_000.0;
const OFF_LINE_KEEP_NS: f64 = 7_000_000.0;
/// A step this far off a whole number of periods starts the line anew.
const OFF_STEP_NS: i64 = 9_000_000;
/// How far the period may be from a whole number of refreshes, before and while the rhythm is followed.
const OFF_REFRESH: f64 = 0.006;
const OFF_REFRESH_KEEP: f64 = 0.01;
/// How long an interrupted rhythm is remembered. Interrupted twice within this time, it is forgotten.
const REMEMBER_NS: i64 = 5_000_000_000;
/// Over how many pictures the ones that miss a refresh are counted: a second at 30 fps.
const LAST: usize = 32;
/// Waiting may cost this share of a refresh on average. With half of one, Lowest latency ran out of it wherever a
/// quarter to a half of the pictures missed the earlier refresh, and went to and fro.
const SHARE: (i64, i64) = (3, 4);
/// Over how many pictures that average is kept.
const AVERAGE_OVER: i64 = 120;
/// Refreshes outside of this (10 to 1000 Hz) and times beyond this are no screen's.
const INTERVAL_NS: std::ops::RangeInclusive<i64> = 1_000_000..=100_000_000;
const MAX_TIME_NS: i64 = i64::MAX / 8;

/// How readily pictures wait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hold {
    /// Balanced and Smoothest: pictures take the later refresh once 6 of the last 32 missed the earlier one, and the
    /// earlier one again once at most 2 of 32 would miss it.
    #[default]
    Firm,
    /// Lowest latency: from 8 of 32, back at 3.
    Gentle,
}

/// See [`Hold`].
struct Limits {
    later: usize,
    earlier: usize,
}

/// Pictures count as making the earlier refresh with this much to spare.
const SPARE_NS: i64 = 500_000;

impl Hold {
    const fn limits(self) -> Limits {
        match self {
            Self::Firm => Limits {
                later: 6,
                earlier: 2,
            },
            Self::Gentle => Limits {
                later: 8,
                earlier: 3,
            },
        }
    }
}

/// A picture that came out of the decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeatPicture {
    /// The host's time of the picture, on any clock that runs evenly.
    pub source_ns: i64,
    /// When it is ready to be handed over, on the clock of the screen's refreshes.
    pub ready_ns: i64,
    /// The stream's frame interval.
    pub stream_interval_ns: i64,
}

/// The screen, which has to refresh at a fixed rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeatScreen {
    /// A refresh of the screen, its interval, and how long before a refresh a picture has to be handed over.
    pub vsync_ns: i64,
    pub interval_ns: i64,
    pub lead_ns: i64,
    /// The refresh the caller's own rule last gave away, 0 without one.
    pub taken_ns: i64,
}

impl BeatScreen {
    /// The refresh nearest to a time: they drift against the clock, so an earlier one is looked up again.
    fn nearest(&self, at_ns: i64) -> i64 {
        let iv = self.interval_ns;
        self.vsync_ns + (at_ns - self.vsync_ns + iv / 2).div_euclid(iv) * iv
    }
}

/// Where a picture goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeatPlan {
    pub vsync_ns: i64,
    /// How much later than the first refresh it could reach that is: 0 or one refresh.
    pub hold_ns: i64,
}

/// One stream's rhythm on one screen.
#[derive(Clone, Debug, Default)]
pub struct SourceBeat {
    interval_ns: i64,
    /// Picture times and their number in the rhythm.
    times: VecDeque<(i64, i64)>,
    /// The period while the rhythm is followed, and the last one known; 0 without.
    period_ns: f64,
    known_ns: f64,
    /// When the pictures last left the rhythm.
    left_ns: Option<i64>,
    /// The rhythm's refresh for the last picture, and the refresh that picture was given.
    beat_ns: i64,
    last_ns: i64,
    /// How long before the last moment for the rhythm's refresh each of the last [`LAST`] pictures was ready.
    ahead: VecDeque<i64>,
    /// What waiting may still cost, and whether it ran out and has yet to recover.
    credit_ns: Option<i64>,
    spent: bool,
    planned: i64,
    held: i64,
}

impl SourceBeat {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets the rhythm, for a new screen mode or stream; the counters stay.
    pub fn reset(&mut self) {
        *self = Self {
            planned: self.planned,
            held: self.held,
            ..Self::default()
        };
    }

    /// Pictures that were placed by the game's rhythm.
    pub fn planned(&self) -> i64 {
        self.planned
    }

    /// Those of them that waited a refresh.
    pub fn held(&self) -> i64 {
        self.held
    }

    /// Whether the last picture was placed by the game's rhythm.
    pub fn follows(&self) -> bool {
        self.period_ns > 0.0
    }

    /// The refresh for a picture, or None where the caller's own rule applies. To be called once for every
    /// picture, in order, also while it says None.
    pub fn plan(
        &mut self,
        picture: BeatPicture,
        screen: BeatScreen,
        hold: Hold,
    ) -> Option<BeatPlan> {
        let (iv, ready) = (screen.interval_ns, picture.ready_ns);
        let time = 1..MAX_TIME_NS;
        if !INTERVAL_NS.contains(&iv)
            || !time.contains(&ready)
            || !time.contains(&screen.vsync_ns)
            || !(0..MAX_TIME_NS).contains(&picture.source_ns)
            || !(0..=4 * iv).contains(&screen.lead_ns)
        {
            self.reset();
            return None;
        }
        if (iv - self.interval_ns).abs() > self.interval_ns / 100 {
            self.reset();
            self.interval_ns = iv;
        }
        let followed = self.follows();
        let steps = self.add(picture.source_ns);
        let Some((period, count)) = self.steady(picture.stream_interval_ns) else {
            if followed {
                self.leave(ready);
            }
            if self.left_ns.is_some_and(|left| ready - left > REMEMBER_NS) {
                self.known_ns = 0.0;
            }
            return None;
        };
        // Older times that were off the line do not count against the one found again.
        self.times.drain(..self.times.len() - count);
        self.period_ns = period;
        self.known_ns = period;
        let refreshes = (period / iv as f64).round() as i64 * steps;
        Some(self.place(screen, ready, hold, followed.then_some(refreshes)))
    }

    /// Adds a picture time: how many periods it lies after the last one, 1 where the line starts anew with it.
    fn add(&mut self, source_ns: i64) -> i64 {
        if let Some(&(at, last)) = self.times.back() {
            let step = source_ns - last;
            let steps = if self.known_ns > 0.0 {
                ((step as f64 / self.known_ns).round() as i64).max(1)
            } else {
                1
            };
            let off = if self.known_ns > 0.0 {
                (step - (steps as f64 * self.known_ns) as i64).abs()
            } else {
                0
            };
            if (2_000_000..=250_000_000).contains(&step)
                && steps <= MAX_LEFT_OUT + 1
                && off <= OFF_STEP_NS
            {
                if self.times.len() == LONG {
                    self.times.pop_front();
                }
                self.times.push_back((at + steps, source_ns));
                return steps;
            }
        }
        self.times.clear();
        self.times.push_back((0, source_ns));
        1
    }

    /// The period, once the picture times lie on a line and it is a whole number of refreshes, and how many times
    /// that rests on: the last [`SHORT`] are enough to find a known rhythm again.
    fn steady(&self, stream_interval_ns: i64) -> Option<(f64, usize)> {
        let follows = self.follows();
        let known = self.known_ns > 0.0;
        let all = self.times.len();
        let count = if known && !follows {
            all.min(SHORT)
        } else {
            all
        };
        if count < if known { SHORT } else { LONG } {
            return None;
        }
        let base = self.times[all - count].1;
        let points = || {
            self.times
                .iter()
                .skip(all - count)
                .map(move |&(at, ns)| (at as f64, (ns - base) as f64))
        };
        let (at_sum, ns_sum) = points().fold((0.0, 0.0), |sum, p| (sum.0 + p.0, sum.1 + p.1));
        let (at_mean, ns_mean) = (at_sum / count as f64, ns_sum / count as f64);
        let period = if count < LONG {
            self.known_ns
        } else {
            let (up, down) = points().fold((0.0, 0.0), |sum, (at, ns)| {
                let off = at - at_mean;
                (sum.0 + off * (ns - ns_mean), sum.1 + off * off)
            });
            up / down
        };
        let (off_refresh, off_line) = if follows {
            (OFF_REFRESH_KEEP, OFF_LINE_KEEP_NS)
        } else {
            (OFF_REFRESH, OFF_LINE_NS)
        };
        let iv = self.interval_ns as f64;
        let refreshes = (period / iv).round();
        let slower = period >= stream_interval_ns as f64 * 1.08;
        let whole = refreshes >= 2.0 && (period - refreshes * iv).abs() <= off_refresh * period;
        let on_line =
            || points().all(|(at, ns)| (ns - ns_mean - (at - at_mean) * period).abs() <= off_line);
        (slower && whole && on_line()).then_some((period, count))
    }

    /// The pictures left the rhythm. It is remembered for a while (a loading screen, a hitch, a host that shows one
    /// picture a refresh early), but not when that happens again and again: that is no steady game.
    fn leave(&mut self, now_ns: i64) {
        let again = self.left_ns.is_some_and(|left| now_ns - left < REMEMBER_NS);
        if again {
            self.known_ns = 0.0;
        }
        self.left_ns = Some(now_ns);
        self.period_ns = 0.0;
        self.last_ns = 0;
        let last = self.times.pop_back();
        self.times.clear();
        self.times.extend(last);
    }

    /// The rhythm goes on from another refresh, and so does what is known of the last pictures.
    fn change(&mut self, from_ns: i64, to_ns: i64) -> i64 {
        for ahead in &mut self.ahead {
            *ahead += to_ns - from_ns;
        }
        to_ns
    }

    /// `refreshes` after the last picture; None for the first one of a rhythm, which takes the first refresh it can.
    fn place(
        &mut self,
        screen: BeatScreen,
        ready_ns: i64,
        hold: Hold,
        refreshes: Option<i64>,
    ) -> BeatPlan {
        let (iv, lead) = (screen.interval_ns, screen.lead_ns);
        let limits = hold.limits();
        let first = first_vsync_ns(ready_ns, screen.vsync_ns, iv, lead);
        let mut beat = if let Some(refreshes) = refreshes {
            screen.nearest(self.beat_ns + refreshes * iv)
        } else {
            self.ahead.clear();
            first
        };
        if self.ahead.len() == LAST {
            self.ahead.pop_front();
        }
        // A later one than that cannot be made up by one refresh. Counted in full, a stall would move the rhythm again
        // with each of its pictures.
        self.ahead.push_back((beat - lead - ready_ns).max(1 - iv));
        let missing = |within: i64| self.ahead.iter().filter(|&&ahead| ahead <= within).count();
        let settled = self.ahead.len() == LAST && missing(iv + SPARE_NS) <= limits.earlier;
        if missing(0) >= limits.later && !self.spent {
            beat = self.change(beat, beat + iv);
        } else if settled || beat - first >= 2 * iv {
            beat = self.change(beat, beat - iv);
        }

        let part = iv * SHARE.0 / SHARE.1;
        let full = part * AVERAGE_OVER;
        let credit = (self.credit_ns.unwrap_or(full) + part).min(full);
        self.spent &= credit < full / 2;
        if beat > first && (self.spent || credit < iv) {
            self.spent = true;
            beat = self.change(beat, first);
        }

        // A refresh of its own, unless pictures come in a burst: then the newer one takes the older one's place.
        let taken = self.last_ns.max(screen.taken_ns);
        let free = if taken > 0 {
            screen.nearest(taken + iv)
        } else {
            first
        };
        let mut vsync = beat.max(first).max(free);
        if vsync - first >= 2 * iv {
            vsync = first + iv;
        }
        let hold_ns = vsync - first;
        self.beat_ns = beat;
        self.last_ns = vsync;
        self.credit_ns = Some(credit - hold_ns);
        self.planned += 1;
        self.held += i64::from(hold_ns > 0);
        BeatPlan {
            vsync_ns: vsync,
            hold_ns,
        }
    }
}

#[cfg(test)]
mod tests;
