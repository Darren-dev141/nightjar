//! Whether a Mac's display shows pictures only at whole refreshes: then it refreshes on its own and
//! does not follow the stream, however regularly the pictures come.
//!
//! Two pictures lie any time apart on a display that follows, from its shortest refresh on. On one that
//! does not they lie one, two or three refreshes apart, and a picture that came a little too late waits
//! for the next one. A stream at the display's own rate need not show either for minutes, so now and
//! then one picture goes a little later on purpose, until the first answer.

use std::collections::VecDeque;

/// Two pictures this close to whole refreshes apart lie on them.
const ON_GRID_US: i64 = 500;

/// How many of the last pictures tell the display's quickest way.
const RECENT: usize = 60;

/// Pictures that waited for a whole refresh after which the display is judged. At most one in
/// `SPACING` counts, so one short trouble is no evidence.
const WAITED: u32 = 6;
const SPACING: u32 = 30;

/// Regular pictures before the first one that goes later, and between two of them.
const FIRST_TRY: u32 = 240;
const NEXT_TRY: u32 = SPACING;

/// How much later the first one goes, and how that grows and shrinks (us).
const LATER_US: i64 = 1_000;
const EARLIER_US: i64 = 500;

/// One picture the display told about, right after another.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    /// From the last picture's showing to this one's present, and to its own showing (us).
    pub idle_us: i64,
    pub gap_us: i64,
    /// It went later on purpose.
    pub tried: bool,
}

#[derive(Debug)]
pub struct Grid {
    ways: VecDeque<i64>,
    /// Pictures that waited for a whole refresh, and those that lay between two, since the last verdict.
    waited: u32,
    between: u32,
    since_waited: u32,
    /// A picture lay between two refreshes: nothing is tried any more.
    follows: bool,
    until_try: u32,
    tries: bool,
    later_us: i64,
    /// Refreshes between two regular pictures.
    regular: i64,
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            ways: VecDeque::new(),
            waited: 0,
            between: 0,
            since_waited: SPACING,
            follows: false,
            until_try: FIRST_TRY,
            tries: false,
            later_us: LATER_US,
            regular: 1,
        }
    }
}

impl Grid {
    /// How much later than its time the next picture goes (us), None for one that goes in time.
    pub fn later_us(&self) -> Option<i64> {
        self.tries.then_some(self.later_us)
    }

    /// The next picture went.
    pub fn went(&mut self) {
        self.tries = false;
    }

    /// `range_us`: the display's shortest and longest time between two refreshes. Some once the display
    /// is found to refresh on its own: how much later than it could it showed the last picture (us).
    pub fn picture(&mut self, picture: Picture, range_us: (i64, i64)) -> Option<i64> {
        let (shortest, longest) = range_us;
        let Picture {
            idle_us,
            gap_us,
            tried,
        } = picture;
        if shortest <= 0 {
            return None;
        }
        if self.ways.len() == RECENT {
            self.ways.pop_front();
        }
        self.ways.push_back(gap_us - idle_us);
        self.since_waited = self.since_waited.saturating_add(1);
        let quickest = self.ways.iter().copied().min().unwrap_or(0);
        // When a display that follows would have shown it.
        let possible_us = (idle_us + quickest).max(shortest);
        let refreshes = ((gap_us + shortest / 2) / shortest).max(1);
        if (gap_us - refreshes * shortest).abs() > ON_GRID_US {
            if gap_us <= longest {
                self.between += 1;
                self.follows = true;
            }
            return None;
        }
        // A picture that went later on purpose is late by a known amount, so less of a wait shows.
        let spare = shortest / if tried { 4 } else { 2 };
        if refreshes > 1 && possible_us <= (refreshes * shortest - spare).min(longest) {
            if self.since_waited < SPACING {
                return None;
            }
            self.since_waited = 0;
            self.until_try = self.until_try.min(NEXT_TRY);
            self.waited += 1;
            if self.waited < WAITED {
                return None;
            }
            let on_its_own = self.between * 2 <= self.waited;
            (self.waited, self.between) = (0, 0);
            return on_its_own.then_some(gap_us - possible_us);
        }
        if tried {
            // Shown as if it had come in time: later still. A refresh later, but nearly due then:
            // not quite so late.
            self.later_us = if refreshes == self.regular {
                (self.later_us + LATER_US).min(shortest)
            } else {
                (self.later_us - EARLIER_US).max(EARLIER_US)
            };
        } else {
            self.regular = refreshes;
        }
        if !self.follows {
            self.until_try = self.until_try.saturating_sub(1);
            if self.until_try == 0 {
                self.until_try = NEXT_TRY;
                self.tries = true;
            }
        }
        None
    }
}
