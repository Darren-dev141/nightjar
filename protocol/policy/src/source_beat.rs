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
//! ([`Waiting`]). On average waiting costs three quarters of a refresh at most ([`SHARE`]), which only a game that
//! stays right on the limit or restless Wi-Fi comes close to, and over time 4 ms with Lowest latency ([`LATENCY`]).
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
/// The same while it is followed with Lowest latency. A game that limits itself to 30 fps drifts past the refreshes
/// of a 120 Hz PC screen and moves by one, 8.3 ms, every few seconds: at 7 ms that ended the rhythm each time, and it
/// was forgotten where both refreshes took turns for a while. In the other modes the PC fills such a game up instead
/// ([`OwnRhythm`](crate::slower_games::OwnRhythm)), and one that turns uneven has to leave the rhythm for that. Less than
/// half a period in any case: the app asks for the rhythm on screens up to about 60 Hz, where that is 16.7 ms at least.
const OFF_LINE_KEEP_LATENCY_NS: f64 = 9_000_000.0;
/// A step this far off a whole number of periods starts the line anew.
const OFF_STEP_NS: i64 = 9_000_000;
/// How far the period may be from a whole number of refreshes, before and while the rhythm is followed.
const OFF_REFRESH: f64 = 0.006;
const OFF_REFRESH_KEEP: f64 = 0.01;
/// How long an interrupted rhythm is remembered. Interrupted twice within this time, it is forgotten.
const REMEMBER_NS: i64 = 5_000_000_000;
/// Over how many pictures the ones that miss a refresh are counted: a second at 30 fps.
const LAST: usize = 32;
/// Pictures count as making the earlier refresh with this much to spare.
const SPARE_NS: i64 = 500_000;
/// Waiting may cost this share of a refresh on average. With half of one, it ran out wherever a quarter to a half of
/// the pictures missed the earlier refresh, and they went to and fro.
const SHARE: (i64, i64) = (3, 4);

/// When pictures wait, and what that may cost.
struct Waiting {
    /// They take the later refresh once so many of the last [`LAST`] missed the earlier one, and the earlier one again
    /// once at most so many would miss it.
    later: usize,
    earlier: usize,
    /// On average over so many pictures, waiting costs this at most, or [`SHARE`] where that is less.
    over: i64,
    most_ns: i64,
    /// Once that ran out, pictures wait again only when so many of the last [`LAST`] miss the earlier refresh by the
    /// screen's own deadline, without the time for the hand-over.
    again: usize,
}

const SMOOTH: Waiting = Waiting {
    later: 6,
    earlier: 2,
    over: 120,
    most_ns: i64::MAX,
    again: 0,
};
/// Lowest latency is what people have who chose nothing, so all the rhythm shows later there than without it, the time
/// for the hand-over included, is 4 ms at most on average. With the numbers above it was 4 to 6 ms with the arrivals of a
/// TV on restless Wi-Fi, and 12 ms for a game that stayed right on the limit. Ten seconds of a 30 fps game let one
/// through that drifts past the limit, not one that stays there; such ten seconds by themselves can cost 6 to 10 ms. One
/// that stays within the time for the hand-over is even without waiting on a screen that doesn't need that time: it went
/// to and fro there as often as the 4 ms let it.
const LATENCY: Waiting = Waiting {
    later: 7,
    earlier: 3,
    over: 300,
    most_ns: 4_000_000,
    again: 2,
};
/// Refreshes outside of this (10 to 1000 Hz) and times beyond this are no screen's.
const INTERVAL_NS: std::ops::RangeInclusive<i64> = 1_000_000..=100_000_000;
const MAX_TIME_NS: i64 = i64::MAX / 8;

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
    /// What the hand-over takes on top of that: only the rhythm reckons with it.
    pub handoff_ns: i64,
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
    /// How much later that is than the refresh it would get without the rhythm: 0 or one refresh, or two where too little
    /// time was left for the hand-over.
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

    /// Forgets the rhythm, for a new screen mode or stream. The counters stay, and so does what waiting has used up: it
    /// could cost more than its limit where this happens again and again.
    pub fn reset(&mut self) {
        *self = Self {
            planned: self.planned,
            held: self.held,
            credit_ns: self.credit_ns,
            spent: self.spent,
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
    ///
    /// With `lowest_latency`, pictures a stall held up, which then arrive together, share the first refresh and the
    /// newest is seen, as that mode has it without the rhythm: what is on the screen is up to date at once and moves
    /// as far as the game did in that time. Else each is shown while a refresh is free for it: the game runs too fast
    /// for a moment and catches up.
    pub fn plan(
        &mut self,
        picture: BeatPicture,
        screen: BeatScreen,
        lowest_latency: bool,
    ) -> Option<BeatPlan> {
        let (iv, ready) = (screen.interval_ns, picture.ready_ns);
        let time = 1..MAX_TIME_NS;
        if !INTERVAL_NS.contains(&iv)
            || !time.contains(&ready)
            || !time.contains(&screen.vsync_ns)
            || !(0..MAX_TIME_NS).contains(&picture.source_ns)
            || !(0..=4 * iv).contains(&screen.lead_ns)
            || !(0..=iv).contains(&screen.handoff_ns)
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
        let steady = self.steady(picture.stream_interval_ns, lowest_latency);
        let Some((period, count)) = steady else {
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
        Some(self.place(screen, ready, lowest_latency, followed.then_some(refreshes)))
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
    fn steady(&self, stream_interval_ns: i64, lowest_latency: bool) -> Option<(f64, usize)> {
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
        let (off_refresh, off_line) = match (follows, lowest_latency) {
            (false, _) => (OFF_REFRESH, OFF_LINE_NS),
            (true, false) => (OFF_REFRESH_KEEP, OFF_LINE_KEEP_NS),
            (true, true) => (OFF_REFRESH_KEEP, OFF_LINE_KEEP_LATENCY_NS),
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
        lowest_latency: bool,
        refreshes: Option<i64>,
    ) -> BeatPlan {
        let (iv, lead) = (screen.interval_ns, screen.lead_ns + screen.handoff_ns);
        let first = first_vsync_ns(ready_ns, screen.vsync_ns, iv, lead);
        // Lowest latency's own rule doesn't reckon with the hand-over. A picture with less time than that left still goes
        // to the rhythm's refresh there: if it misses it, it is shown at the next one, where it would have been put.
        let least = if lowest_latency {
            first_vsync_ns(ready_ns, screen.vsync_ns, iv, screen.lead_ns)
        } else {
            first
        };
        let mut beat = if let Some(refreshes) = refreshes {
            screen.nearest(self.beat_ns + refreshes * iv)
        } else {
            self.ahead.clear();
            least
        };
        if self.ahead.len() == LAST {
            self.ahead.pop_front();
        }
        // A later one than that cannot be made up by one refresh. Counted in full, a stall would move the rhythm again
        // with each of its pictures.
        self.ahead.push_back((beat - lead - ready_ns).max(1 - iv));
        let waiting = if lowest_latency { LATENCY } else { SMOOTH };
        let missing = |within: i64| self.ahead.iter().filter(|&&ahead| ahead <= within).count();
        let settled = self.ahead.len() == LAST && missing(iv + SPARE_NS) <= waiting.earlier;
        let uneven = missing(-screen.handoff_ns) >= waiting.again;
        if missing(0) >= waiting.later && !self.spent {
            beat = self.change(beat, beat + iv);
        } else if settled || beat - first >= 2 * iv {
            beat = self.change(beat, beat - iv);
        }

        let part = (iv * SHARE.0 / SHARE.1).min(waiting.most_ns);
        let full = part * waiting.over;
        let credit = (self.credit_ns.unwrap_or(full) + part).min(full);
        self.spent &= credit < full / 2 || !uneven;
        // Used up: a picture goes where it would without the rhythm.
        if beat > least && (self.spent || credit < iv) {
            self.spent = true;
            beat = self.change(beat, least);
        }

        // A refresh of its own, unless too many come in a burst: then the newer one takes the older one's place.
        let taken = self.last_ns.max(screen.taken_ns);
        let free = if taken <= 0 {
            least
        } else if lowest_latency {
            screen.nearest(taken)
        } else {
            screen.nearest(taken + iv)
        };
        let mut vsync = beat.max(least).max(free);
        if vsync - first >= 2 * iv {
            vsync = first + iv;
        }
        let hold_ns = vsync - least;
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
