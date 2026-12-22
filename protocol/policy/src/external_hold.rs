//! Balanced on an external screen, where Android gives an app no vsync of the screen its video is on
//! (nightjar#334). The screen's refreshes, and how long before one a frame has to be handed over, are
//! learned from the times frames were really shown at (`MediaCodec.OnFrameRenderedListener`).
//!
//! Frames go out as they come, like in Lowest latency, until several narrowly miss a refresh within a
//! second. Two frames then fall into one refresh and the next one repeats, several times a second while
//! frames arrive that close to the limit. From there on a frame that would share a refresh waits for the
//! next one.
//!
//! What that costs is bounded: a frame waits one refresh at most, frames wait half a refresh on average
//! at most ([`AVERAGE_SHARE`]), and none waits while frames arrive clear of the limit. Now and then a late
//! frame (Wi-Fi, a slow decode) misses narrowly by chance, which starts no wait: with one in a hundred late
//! that made frames 5 ms later and saved none.
//!
//! Without the evidence (no shown times, times that follow no refresh, predictions that do not come
//! true) nothing is held.

use std::collections::VecDeque;

use crate::video_pacing::refresh_slots_applies;

/// Frames handed over and not known to be shown or dropped yet.
const MAX_PENDING: usize = 32;
/// How many hand-over to screen times are looked at for the limit: 2 s at 60 fps.
const MAX_WAITS: usize = 120;
const MIN_WAITS: usize = 30;
/// Frames just in time, and frames that just missed, before the limit is taken as known.
const LIMIT_SUPPORT: usize = 3;
/// Shown times in step with the screen before its refreshes are taken as known.
const GRID_SUPPORT: u32 = 30;
const GRID_MISSES: u32 = 8;
/// Predictions looked at, and how many may be wrong before the limit is learned again.
const MAX_PREDICTIONS: usize = 60;
const WRONG_PREDICTIONS: usize = 8;
/// A shown time this old says nothing about the refreshes now.
const MAX_GRID_AGE_NS: i64 = 1_000_000_000;
/// This many narrow misses within this time start the wait, and it ends once none came for the other.
const MISSES: usize = 3;
const MISSES_WITHIN_NS: i64 = 1_000_000_000;
const CLEAR_NS: i64 = 500_000_000;
/// How long the limit is not learned again after predictions failed; twice as long every further time.
const RETRY_NS: i64 = 5_000_000_000;
const MAX_RETRY_STEPS: u32 = 6;
/// Frames wait 1/2 refresh on average at most: 8.3 ms at 60 Hz, 4.2 ms at 120 Hz.
pub const AVERAGE_SHARE: i64 = 2;
/// Over how many refreshes that average is kept.
const AVERAGE_OVER: i64 = 240;
/// Times beyond this are no device clock's and are left alone.
const MAX_TIME_NS: i64 = i64::MAX / 4;

/// When to have a frame shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExternalRelease {
    /// The timestamp to release the frame with; the time it was asked at when it need not wait.
    pub target_ns: i64,
    /// How much later than the first refresh it could reach it is shown: 0 or one refresh.
    pub hold_ns: i64,
}

#[derive(Clone, Copy, Debug)]
struct Handed {
    pts_us: i64,
    at_ns: i64,
    /// The refresh it was planned for, 0 without a plan.
    plan_ns: i64,
    /// Released with a time of its own instead of at once.
    stamped: bool,
}

/// One external screen's state, for one stream.
#[derive(Debug, Default)]
pub struct ExternalHold {
    interval_ns: i64,
    /// A refresh of the screen, moved along with the shown times; 0 before the first.
    grid_ns: i64,
    grid_support: u32,
    grid_misses: u32,
    /// How long before a refresh a frame has to be handed over to be shown there.
    limit_ns: Option<i64>,
    waits: VecDeque<i64>,
    pending: VecDeque<Handed>,
    wrong: VecDeque<bool>,
    failures: u32,
    retry_ns: i64,
    /// The refresh the last frame was planned for.
    last_ns: i64,
    last_target_ns: i64,
    holding: bool,
    /// When the last narrow misses were, `MISSES` at most.
    misses: VecDeque<i64>,
    /// What waiting may still cost, and whether it ran out and has yet to recover.
    credit_ns: i64,
    spent: bool,
    /// How long before its refresh a waiting frame's timestamp lies. The compositor shows a frame at
    /// the first refresh it expects after that time, and what it expects may be off by part of one.
    stamp_lead_ns: i64,
    stamps_late: u32,
    stamps_early: u32,
    held: i64,
}

impl ExternalHold {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets the screen, for a new mode or stream; the count of held frames stays.
    pub fn reset(&mut self) {
        *self = Self {
            held: self.held,
            ..Self::default()
        };
    }

    /// Frames that waited a refresh.
    pub fn held(&self) -> i64 {
        self.held
    }

    /// How long before a refresh a frame has to be handed over, once known.
    pub fn limit_ns(&self) -> Option<i64> {
        self.limit_ns
    }

    /// The frame `pts_us` goes to the screen at `now_ns`.
    pub fn release(
        &mut self,
        pts_us: i64,
        now_ns: i64,
        interval_ns: i64,
        frame_ns: i64,
    ) -> ExternalRelease {
        let at_once = ExternalRelease {
            target_ns: now_ns,
            hold_ns: 0,
        };
        if !(1..MAX_TIME_NS).contains(&now_ns)
            || interval_ns > MAX_GRID_AGE_NS
            || !refresh_slots_applies(frame_ns, interval_ns)
        {
            self.reset();
            return at_once;
        }
        if interval_ns != self.interval_ns {
            self.reset();
            self.interval_ns = interval_ns;
            self.credit_ns = self.max_credit();
            self.stamp_lead_ns = interval_ns / 2;
        }
        self.credit_ns = (self.credit_ns + interval_ns / AVERAGE_SHARE).min(self.max_credit());
        self.spent &= self.credit_ns < self.max_credit() / 2;

        let (release, plan_ns, stamped) = self.plan(now_ns).unwrap_or((at_once, 0, false));
        if self.pending.len() == MAX_PENDING {
            self.pending.pop_front();
        }
        self.pending.push_back(Handed {
            pts_us,
            at_ns: now_ns,
            plan_ns,
            stamped,
        });
        release
    }

    /// The release, the refresh planned for and whether the frame has a time of its own; None while
    /// the screen's refreshes or the limit are not known.
    fn plan(&mut self, now_ns: i64) -> Option<(ExternalRelease, i64, bool)> {
        let limit = self.limit_ns?;
        let iv = self.interval_ns;
        if self.grid_support < GRID_SUPPORT || now_ns - self.grid_ns > MAX_GRID_AGE_NS {
            return None;
        }
        let first = self.refresh_from(now_ns + limit);
        let to_spare = first - limit - now_ns;
        let narrow = iv / 8;
        // The refreshes drift against the clock: the claim is looked up again on them as they are now.
        let claimed = if self.last_ns == 0 {
            first - iv
        } else {
            self.nearest_refresh(self.last_ns)
        };
        let mut plan = first;
        let mut hold = 0;
        let mut stamped = false;
        if first > claimed {
            // A refresh of its own. While frames wait, one that narrowly missed the refresh before is told
            // its own, so that it does not make that one after all.
            if to_spare > iv - narrow {
                if self.misses.len() == MISSES {
                    self.misses.pop_front();
                }
                self.misses.push_back(now_ns);
                self.holding |= !self.spent
                    && self.misses.len() == MISSES
                    && now_ns - self.misses[0] <= MISSES_WITHIN_NS;
                stamped = self.holding;
            }
        } else if self.holding && first == claimed {
            let clear = self
                .misses
                .back()
                .is_none_or(|miss| now_ns - miss >= CLEAR_NS);
            self.spent |= self.credit_ns < iv;
            if clear || self.spent {
                self.holding = false;
            } else {
                plan = claimed + iv;
                hold = iv;
                stamped = true;
                self.credit_ns -= iv;
                self.held += 1;
            }
        } else {
            self.holding = false;
        }
        // Behind a frame that still waits for its time, this one needs a time as well.
        stamped |= self.last_target_ns >= now_ns && plan > claimed;
        let target = if stamped {
            plan - self.stamp_lead_ns
        } else {
            now_ns
        };
        let target = target.max(self.last_target_ns + 1).max(now_ns);
        self.last_ns = plan;
        self.last_target_ns = target;
        let release = ExternalRelease {
            target_ns: target,
            hold_ns: hold,
        };
        Some((release, plan, stamped))
    }

    /// The screen showed the frame `pts_us` at `shown_ns`.
    pub fn shown(&mut self, pts_us: i64, shown_ns: i64) {
        if !(1..MAX_TIME_NS).contains(&shown_ns) {
            return;
        }
        let Some(at) = self.pending.iter().position(|frame| frame.pts_us == pts_us) else {
            return;
        };
        // The frame right before it, unless that was shown: it came too late for the refresh before
        // this one, and this frame took its place.
        let replaced = at.checked_sub(1).map(|before| self.pending[before]);
        let frame = self.pending[at];
        self.pending.drain(..=at);
        if !self.follow_grid(shown_ns) {
            return;
        }
        if !self.check_plan(&frame, shown_ns) {
            return;
        }
        for sent in replaced.iter().chain([&frame]) {
            let wait = shown_ns - sent.at_ns;
            if sent.stamped || wait <= 0 || wait >= 6 * self.interval_ns {
                continue;
            }
            if self.waits.len() == MAX_WAITS {
                self.waits.pop_front();
            }
            self.waits.push_back(wait);
        }
        if self.limit_ns.is_none() && shown_ns >= self.retry_ns {
            self.limit_ns = self.learn_limit();
        }
    }

    /// Moves the refreshes along with a shown time. False when it does not belong to them.
    fn follow_grid(&mut self, shown_ns: i64) -> bool {
        if self.grid_ns == 0 {
            self.grid_ns = shown_ns;
            return true;
        }
        let nearest = self.nearest_refresh(shown_ns);
        let off = shown_ns - nearest;
        if off.abs() <= self.interval_ns / 8 {
            self.grid_ns = nearest + off / 4;
            self.grid_support = self.grid_support.saturating_add(1);
            self.grid_misses = 0;
            return true;
        }
        self.grid_support = self.grid_support.saturating_sub(4);
        self.grid_misses += 1;
        if self.grid_misses >= GRID_MISSES {
            self.grid_ns = shown_ns;
            self.grid_support = 0;
            self.grid_misses = 0;
            self.forget_limit();
        }
        false
    }

    /// Compares a planned frame with where it was shown. False when the limit was given up over it.
    fn check_plan(&mut self, frame: &Handed, shown_ns: i64) -> bool {
        let Some(limit) = self.limit_ns.filter(|_| frame.plan_ns != 0) else {
            return true;
        };
        let half = self.interval_ns / 2;
        let off = shown_ns - frame.plan_ns;
        if frame.stamped {
            // Twice in a row a refresh late or early: the timestamps lie on the wrong side of what the
            // compositor expects.
            self.stamps_late = if off > half { self.stamps_late + 1 } else { 0 };
            self.stamps_early = if off < -half {
                self.stamps_early + 1
            } else {
                0
            };
            if self.stamps_late >= 2 {
                self.stamp_lead_ns = (self.stamp_lead_ns + half).min(3 * half);
                self.stamps_late = 0;
            } else if self.stamps_early >= 2 {
                self.stamp_lead_ns = (self.stamp_lead_ns - half).max(half);
                self.stamps_early = 0;
            }
        } else if (1..limit).contains(&(shown_ns - frame.at_ns)) {
            self.limit_ns = Some(shown_ns - frame.at_ns);
        }
        if self.wrong.len() == MAX_PREDICTIONS {
            self.wrong.pop_front();
        }
        self.wrong.push_back(off.abs() > half);
        if self.wrong.iter().filter(|wrong| **wrong).count() < WRONG_PREDICTIONS {
            return true;
        }
        self.retry_ns = shown_ns + (RETRY_NS << self.failures.min(MAX_RETRY_STEPS));
        self.failures += 1;
        self.forget_limit();
        false
    }

    /// The shortest wait seen, once several frames were just in time for a refresh and several others
    /// were a little later and missed it. Frames held up elsewhere fit neither.
    fn learn_limit(&self) -> Option<i64> {
        if self.waits.len() < MIN_WAITS {
            return None;
        }
        let near = self.interval_ns / 4;
        let shortest = self.waits.iter().copied().min()?;
        let in_time = self
            .waits
            .iter()
            .filter(|wait| **wait < shortest + near)
            .count();
        let missed = self
            .waits
            .iter()
            .map(|wait| wait - self.interval_ns)
            .filter(|spare| (shortest - near + 1..shortest).contains(spare))
            .count();
        (in_time >= LIMIT_SUPPORT && missed >= LIMIT_SUPPORT).then_some(shortest)
    }

    fn forget_limit(&mut self) {
        self.limit_ns = None;
        self.waits.clear();
        self.wrong.clear();
        self.holding = false;
        self.misses.clear();
        self.last_ns = 0;
    }

    fn max_credit(&self) -> i64 {
        self.interval_ns / AVERAGE_SHARE * AVERAGE_OVER
    }

    /// The first refresh at or after a time.
    fn refresh_from(&self, at_ns: i64) -> i64 {
        let iv = self.interval_ns;
        self.grid_ns + (at_ns - self.grid_ns + iv - 1).div_euclid(iv) * iv
    }

    fn nearest_refresh(&self, at_ns: i64) -> i64 {
        let iv = self.interval_ns;
        self.grid_ns + (at_ns - self.grid_ns + iv / 2).div_euclid(iv) * iv
    }
}

#[cfg(test)]
mod tests;
