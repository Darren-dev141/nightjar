//! What a stream keeps in reserve against uneven arrival, in steps: nothing, pictures asked for a
//! little earlier, or a second picture that may wait in front of the display.
//!
//! Without a reserve the delay is the shortest, but a picture that comes a few milliseconds late
//! leaves its refresh without a new one, and the next one gives way. On Wi-Fi that shows as small
//! jumps. A PC that times pictures to the screen can send them a quarter of a refresh earlier, which
//! is enough at 60 Hz. A second picture hides the rest for a refresh of delay, still less than Metal's
//! own queue, which never gets shorter again after a stall. The reserve grows when pictures keep
//! giving way, and shrinks when they stopped.
//!
//! While it is still being learned how early the display needs a picture (`Lead`), pictures give way
//! for the wrong guess, however evenly they come. What they caused is taken back.

const SECOND_US: u64 = 1_000_000;
/// The seconds looked back at, and in how many of them a picture has to have given way.
const LOOK_BACK: u32 = 10;
const UNEVEN_SECONDS: u32 = 3;
/// How long a step stays before the one below is tried again, doubled each time that was too early.
const KEEP_SECONDS: u64 = 30;
const KEEP_MOST_SECONDS: u64 = 480;
/// The first seconds of a display, in which what is learned about it takes the reserve back. Only
/// those: a display that is learned anew again and again would never get one.
const LEARNING_SECONDS: u64 = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reserve {
    #[default]
    None,
    /// The phase lock asks for pictures a quarter of a refresh earlier.
    Earlier,
    /// Two pictures may wait, the one about to be presented included.
    Picture,
}

#[derive(Debug, Default)]
pub struct Depth {
    second: u64,
    /// A bit for each of the last seconds in which a picture gave way, this one lowest.
    uneven: u32,
    reserve: Reserve,
    /// Balanced keeps the whole reserve for good.
    whole: bool,
    /// The last second a picture gave way, or the one the reserve grew.
    since: u64,
    /// The second the reserve shrank last.
    shrank: Option<u64>,
    keep: u64,
    /// The first second of this display, and the reserve, `shrank` and `keep` it began with.
    first: Option<u64>,
    began: (Reserve, Option<u64>, u64),
}

impl Depth {
    pub fn reserve(&self) -> Reserve {
        self.reserve
    }

    /// Whether the frame pacing asks for the whole reserve, whatever the pictures do.
    pub fn set_whole(&mut self, whole: bool) {
        if self.whole != whole {
            *self = Self {
                whole,
                reserve: if whole {
                    Reserve::Picture
                } else {
                    Reserve::None
                },
                ..Self::default()
            };
        }
    }

    /// The stream moved to another display, whose need is learned anew.
    pub fn new_display(&mut self) {
        self.first = None;
        self.began = (self.reserve, self.shrank, self.keep);
    }

    /// At `now_us` the display taught how early it needs a picture. Those that gave way until then did
    /// so for the wrong guess. Returns true when that took a reserve back.
    pub fn learned(&mut self, now_us: u64) -> bool {
        let second = now_us / SECOND_US;
        let first = *self.first.get_or_insert(second);
        if self.whole || second.saturating_sub(first) >= LEARNING_SECONDS {
            return false;
        }
        self.uneven = 0;
        if self.reserve <= self.began.0 {
            return false;
        }
        (self.reserve, self.shrank, self.keep) = self.began;
        self.since = second;
        true
    }

    /// A picture was presented (`gave_way` false) or gave way at `now_us`. Returns true when the
    /// reserve changed.
    pub fn picture(&mut self, now_us: u64, gave_way: bool) -> bool {
        if self.whole {
            return false;
        }
        let second = now_us / SECOND_US;
        self.first.get_or_insert(second);
        let passed = second.saturating_sub(self.second);
        self.second = second;
        self.uneven = if passed >= u64::from(LOOK_BACK) {
            0
        } else {
            (self.uneven << passed) & ((1 << LOOK_BACK) - 1)
        };
        if gave_way {
            self.uneven |= 1;
            self.since = second;
        }
        if self.reserve != Reserve::Picture && self.uneven.count_ones() >= UNEVEN_SECONDS {
            // Soon after it shrank: that was too early, so it stays longer now.
            let soon = self
                .shrank
                .is_some_and(|at| second.saturating_sub(at) < KEEP_SECONDS);
            self.keep = if soon {
                (self.keep * 2).min(KEEP_MOST_SECONDS)
            } else {
                self.keep.max(KEEP_SECONDS)
            };
            self.reserve = if self.reserve == Reserve::None {
                Reserve::Earlier
            } else {
                Reserve::Picture
            };
            (self.uneven, self.since) = (0, second);
            return true;
        }
        if self.reserve != Reserve::None && second.saturating_sub(self.since) >= self.keep {
            self.reserve = if self.reserve == Reserve::Picture {
                Reserve::Earlier
            } else {
                Reserve::None
            };
            (self.uneven, self.since, self.shrank) = (0, second, Some(second));
            return true;
        }
        false
    }
}

/// Notices refresh times that cannot be right: far fewer pictures reach the display than came and it
/// has refreshes for. The stream then goes on with Metal's queue.
#[derive(Debug, Default)]
pub struct Watch {
    since_us: Option<u64>,
    presents: u32,
    gave_way: u32,
}

impl Watch {
    const WINDOW_US: u64 = 5 * SECOND_US;

    /// Once a picture. True when these presents have to stop.
    pub fn picture(&mut self, now_us: u64, gave_way: bool, refresh_hz: f64) -> bool {
        let since = *self.since_us.get_or_insert(now_us);
        if gave_way {
            self.gave_way += 1;
        } else {
            self.presents += 1;
        }
        let past_us = now_us.saturating_sub(since);
        if past_us < Self::WINDOW_US {
            return false;
        }
        let refreshes = past_us as f64 / 1e6 * refresh_hz;
        let possible = f64::from(self.presents + self.gave_way).min(refreshes);
        let broken = f64::from(self.presents) < 0.8 * possible;
        *self = Self::default();
        broken
    }
}
