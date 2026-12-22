//! Whether a Mac's Adaptive-Sync display really follows a Real VRR stream, by the times Metal tells
//! (`presentedTime`), and when it is free for the next picture.
//!
//! A display that follows shows a picture the same time after each present, however the presents
//! lie. One that refreshes on its own rounds them up to its next refresh, so that time wanders over a
//! whole refresh. macOS needs a fullscreen window and the variable rate chosen in System Settings, and
//! no call says whether it applies, so the stream looks at what came of its presents.

use std::collections::VecDeque;

use super::PRESENT_LEAD_US;

/// Presents to an idle display between two looks, and the most a look goes back.
const LOOK: usize = 60;
const KEPT: usize = 600;

/// The way to the screen may differ this much between the quickest and the slowest tenth. Rounded
/// up to refreshes it differs by 80 % of one: 3.3 ms at 240 Hz, 6.7 ms at 120 Hz.
const STEADY_US: i64 = 2_000;

/// Looks in a row that must find the display refreshing on its own.
const LOOKS: u32 = 2;

/// Presents without a word from the display after which nothing shows that it follows.
const UNTOLD: u32 = 600;

/// Presents that wait for their time.
const PENDING: usize = 8;

/// Why a stream leaves Real VRR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixed {
    /// The screen has one refresh rate, or fixed steps of it (ProMotion).
    Steps,
    /// The way to the screen differs by this much (us): the display refreshes on its own.
    Rounds(i64),
    /// The display does not tell when it shows a picture.
    Untold,
}

#[derive(Debug, Default)]
pub struct Follows {
    /// The display's shortest and longest time between two refreshes (us), None until it is asked.
    range_us: Option<(i64, i64)>,
    /// Real VRR was asked for by hand (`NIGHTJAR_MAC_VRR=1`): nothing is judged.
    forced: bool,
    fixed: Option<Fixed>,
    pending: VecDeque<(u64, u64)>,
    /// The last present the display told about, and when it was shown.
    last_shown: Option<(u64, i64)>,
    /// When the display shows the last present, as far as known, and which it was.
    shows_at_us: Option<(Option<u64>, i64)>,
    ways: VecDeque<i64>,
    since_look: usize,
    rounded: u32,
    way_us: Option<i64>,
    untold: u32,
}

impl Follows {
    /// The display was asked, this one or another one now: `range_us` where it can refresh at any moment between the two.
    pub fn asked(&mut self, range_us: Option<(i64, i64)>, forced: bool) {
        *self = Self {
            range_us: Some(range_us.unwrap_or_default()),
            forced,
            fixed: (range_us.is_none() && !forced).then_some(Fixed::Steps),
            ..Self::default()
        };
    }

    /// Whether the display follows, as far as is known; None before it was asked.
    pub fn follows(&self) -> Option<bool> {
        self.range_us.map(|_| self.fixed.is_none())
    }

    pub fn fixed(&self) -> Option<Fixed> {
        self.fixed
    }

    /// When the display takes the next picture: later than `now_us` while it still draws the last
    /// one, by one refresh at most. A present before that would wait in Metal's queue, where a stream at
    /// the display's top rate piles up pictures.
    pub fn free_at(&self, now_us: u64) -> u64 {
        let (Some((shortest, _)), Some((_, shows_at))) = (self.range_us, self.shows_at_us) else {
            return now_us;
        };
        let now = now_us as i64;
        (shows_at + shortest - self.way_us()).clamp(now, now + shortest) as u64
    }

    fn way_us(&self) -> i64 {
        self.way_us.unwrap_or(PRESENT_LEAD_US)
    }

    /// A picture was presented; `serial` is its number, None when it is not known.
    pub fn presented(&mut self, issued_us: u64, serial: Option<u64>) {
        let shortest = self.range_us.map_or(0, |(shortest, _)| shortest);
        let soonest = issued_us as i64 + self.way_us();
        let shows_at = self
            .shows_at_us
            .map_or(soonest, |(_, last)| soonest.max(last + shortest));
        self.shows_at_us = Some((serial, shows_at));
        if let Some(serial) = serial {
            if self.pending.len() == PENDING {
                self.pending.pop_front();
            }
            self.pending.push_back((serial, issued_us));
        }
        self.untold = self.untold.saturating_add(1);
        if self.untold >= UNTOLD && !self.forced && self.fixed.is_none() {
            self.fixed = Some(Fixed::Untold);
        }
    }

    /// The display told when it showed present `serial` (session clock, us); None for a dropped one.
    pub fn shown(&mut self, serial: u64, shown_us: Option<i64>) {
        let Some(place) = self.pending.iter().position(|(own, _)| *own == serial) else {
            return;
        };
        let (_, issued_us) = self.pending[place];
        self.pending.drain(..=place);
        let Some(shown_us) = shown_us else {
            return;
        };
        self.untold = 0;
        if let Some((Some(last), at)) = &mut self.shows_at_us
            && *last == serial
        {
            *at = shown_us;
        }
        let before = self.last_shown.replace((serial, shown_us));
        let Some((shortest, longest)) = self.range_us else {
            return;
        };
        let Some((_, before_us)) = before.filter(|(last, _)| last.wrapping_add(1) == serial) else {
            return;
        };
        // Only a display that had drawn the picture before, and had not yet to repeat it by itself,
        // was free to show this one at once. Less than `STEADY_US` before that is free too: it cannot
        // make a steady way look uneven, and a fixed display is rarely free for longer.
        let idle_us = issued_us as i64 - before_us;
        if idle_us + STEADY_US < shortest || shown_us - before_us > longest {
            return;
        }
        if self.ways.len() == KEPT {
            self.ways.pop_front();
        }
        self.ways.push_back(shown_us - issued_us as i64);
        self.since_look += 1;
        if self.since_look == LOOK {
            self.since_look = 0;
            self.look();
        }
    }

    fn look(&mut self) {
        let mut ways: Vec<i64> = self.ways.iter().copied().collect();
        ways.sort_unstable();
        let tenth = ways.len() / 10;
        self.way_us = Some(ways[ways.len() / 2].max(0));
        let spread_us = ways[ways.len() - 1 - tenth] - ways[tenth];
        if spread_us <= STEADY_US {
            self.rounded = 0;
            return;
        }
        self.rounded += 1;
        if self.rounded >= LOOKS && !self.forced && self.fixed.is_none() {
            self.fixed = Some(Fixed::Rounds(spread_us));
        }
    }
}
