//! At most one picture in front of an Apple display.
//!
//! A `CAMetalLayer` queues up to three drawables and never says which of them is on the screen, so
//! a picture counts as shown once the refresh it was in time for has passed. The refreshes come from
//! the display link, which phase lock already reads. Metal's presented handler alone would not do:
//! it calls some milliseconds after the refresh, which costs a picture each time at 120 Hz.

use std::time::Duration;

/// How long before a refresh a picture has to be presented to be on it. Not measured on any Apple
/// device: a longer real one leaves a picture waiting unseen, so `NIGHTJAR_PRESENT_LEAD_US` sets it
/// for a measurement run.
pub const PRESENT_LEAD_US: i64 = 3_000;

/// Refreshes a present can be behind the next one at most: a layer has three drawables, and one of
/// them is on the screen.
const QUEUED_REFRESHES: i64 = 2;

/// What a present does about the picture before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Nothing waits in front of the display: present now.
    Now,
    /// The picture before it is shown at this time (session clock, us): present then.
    At(u64),
    /// That is longer than this picture may wait: it gives way to the next one.
    NextPicture,
}

/// Presents since the last log line of a measurement run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub presents: u32,
    /// Presents that waited for the picture before them, and the longest such wait.
    pub waited: u32,
    pub longest_wait_us: u64,
    /// Pictures that gave way to the next one.
    pub gave_way: u32,
    /// The longest draw and present call, without that wait. One of them blocks while all drawables
    /// are in use: near a whole refresh, more pictures wait than `OneWaiting` knows of, and the lead
    /// is too short for this device.
    pub longest_draw_us: u64,
}

/// The last present, and when the display shows it.
#[derive(Debug)]
pub struct OneWaiting {
    lead_us: i64,
    shown_at_us: Option<i64>,
    tally: Tally,
}

impl Default for OneWaiting {
    fn default() -> Self {
        Self::new(PRESENT_LEAD_US)
    }
}

impl OneWaiting {
    pub fn new(lead_us: i64) -> Self {
        Self {
            lead_us,
            shown_at_us: None,
            tally: Tally::default(),
        }
    }

    /// The lead for this run: `NIGHTJAR_PRESENT_LEAD_US` or `PRESENT_LEAD_US`.
    pub fn from_env() -> Self {
        Self::new(
            std::env::var("NIGHTJAR_PRESENT_LEAD_US")
                .ok()
                .and_then(|us| us.parse().ok())
                .unwrap_or(PRESENT_LEAD_US),
        )
    }

    /// Whether to present at `now_us`. `hold`: how long this picture may wait before it gives way
    /// to the next one, None for one that waits its turn however long that takes. The time is known
    /// beforehand, so a picture that would wait in vain gives way at once.
    pub fn turn(&self, now_us: u64, hold: Option<Duration>) -> Turn {
        let now_us = now_us as i64;
        match self.shown_at_us {
            Some(shown_at) if shown_at > now_us => {
                let wait_us = (shown_at - now_us) as u128;
                if hold.is_some_and(|hold| wait_us > hold.as_micros()) {
                    Turn::NextPicture
                } else {
                    Turn::At(shown_at as u64)
                }
            }
            _ => Turn::Now,
        }
    }

    /// A present went out at `issued_us`, on the display of `refresh`: a refresh time (session
    /// clock, us) and the period (ns), as `DisplayLatch::to_phase_timing` gives them.
    pub fn presented(&mut self, issued_us: u64, refresh: (i64, i64)) {
        let (_, period_ns) = refresh;
        let in_time = refresh_at_or_after(issued_us as i64 + self.lead_us, refresh);
        // One picture a refresh. Half a refresh past the last picture's, so that a refresh time that
        // moved a little neither repeats that refresh nor adds up over many presents.
        let behind_last = self
            .shown_at_us
            .map(|last| refresh_at_or_after(last + period_ns / 2000, refresh));
        self.shown_at_us = Some(
            behind_last
                .map_or(in_time, |behind| behind.max(in_time))
                .min(in_time + QUEUED_REFRESHES * period_ns / 1000),
        );
        self.tally.presents += 1;
    }

    /// Another display, or one whose refreshes are not known: nothing is known about the last
    /// present either.
    pub fn restart(&mut self) {
        self.shown_at_us = None;
    }

    pub fn waited(&mut self, us: u64) {
        self.tally.waited += 1;
        self.tally.longest_wait_us = self.tally.longest_wait_us.max(us);
    }

    pub fn gave_way(&mut self) {
        self.tally.gave_way += 1;
    }

    pub fn drew(&mut self, us: u64) {
        self.tally.longest_draw_us = self.tally.longest_draw_us.max(us);
    }

    /// The presents since the last call.
    pub fn take_tally(&mut self) -> Tally {
        std::mem::take(&mut self.tally)
    }
}

/// The first refresh at or after `at_us`, from any refresh time and the period.
fn refresh_at_or_after(at_us: i64, (refresh_us, period_ns): (i64, i64)) -> i64 {
    let period_ns = i128::from(period_ns.max(1));
    let past_ns = i128::from(at_us - refresh_us) * 1000;
    let refreshes = -(-past_ns).div_euclid(period_ns);
    refresh_us + (refreshes * period_ns / 1000) as i64
}
