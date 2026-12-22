//! Watches how the TV's player takes a load. `NDL_DirectMediaLoad` returns before the player is
//! ready and says so later through its callback (`LOADCOMPLETED`). Most TVs do it before or right
//! after the first picture; an LG G5 with webOS 26 was seen to take over half a second
//! (GuiDev1994/ss4s#1), and a key frame fed before then may never be shown. The PC sends key frames
//! only when asked, so after such a late answer Nightjar asks for a fresh one. A TV that answers in
//! time, or never, streams as it did before.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// An answer this long after the first picture comes too late to trust that picture. TVs that
/// answer once they are fed do it within about 30 ms.
const LATE_US: u64 = 200_000;
/// After so long without an answer the log says that the TV gives none.
const SILENT_US: u64 = 5_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Nothing,
    /// The player was ready this long after the first picture, soon enough.
    InTime(u64),
    /// As above, but too late: ask for a key frame.
    Late(u64),
    /// Still no answer; said once per load.
    Silent,
}

#[derive(Default)]
pub struct LoadWatch {
    /// When the first picture went to a player that had not answered yet; 0 for none.
    fed_us: AtomicU64,
    told: AtomicBool,
}

impl LoadWatch {
    /// The TV took a frame at `now_us`; `confirmed`: its player has answered the load.
    pub fn fed(&self, confirmed: bool, now_us: u64) -> Seen {
        let since = self.fed_us.load(Ordering::Relaxed);
        if confirmed {
            if since == 0 {
                return Seen::Nothing;
            }
            self.restart();
            let waited = now_us.saturating_sub(since);
            return if waited >= LATE_US {
                Seen::Late(waited)
            } else {
                Seen::InTime(waited)
            };
        }
        if since == 0 {
            self.fed_us.store(now_us.max(1), Ordering::Relaxed);
        } else if now_us.saturating_sub(since) >= SILENT_US
            && !self.told.swap(true, Ordering::Relaxed)
        {
            return Seen::Silent;
        }
        Seen::Nothing
    }

    /// Another load began.
    pub fn restart(&self) {
        self.fed_us.store(0, Ordering::Relaxed);
        self.told.store(false, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_before_the_first_picture_or_soon_after_changes_nothing() {
        let watch = LoadWatch::default();
        assert_eq!(watch.fed(true, 10), Seen::Nothing);
        assert_eq!(watch.fed(false, 20_000), Seen::Nothing);
        assert_eq!(watch.fed(true, 46_000), Seen::InTime(26_000));
        assert_eq!(watch.fed(true, 54_000), Seen::Nothing);
    }

    #[test]
    fn a_late_answer_asks_for_one_key_frame() {
        let watch = LoadWatch::default();
        assert_eq!(watch.fed(false, 0), Seen::Nothing);
        assert_eq!(watch.fed(false, 16_000), Seen::Nothing);
        assert_eq!(watch.fed(true, 600_001), Seen::Late(600_000));
        assert_eq!(watch.fed(true, 616_000), Seen::Nothing);
    }

    #[test]
    fn a_tv_that_never_answers_is_logged_once_per_load() {
        let watch = LoadWatch::default();
        watch.fed(false, 1);
        assert_eq!(watch.fed(false, 5_000_001), Seen::Silent);
        assert_eq!(watch.fed(false, 11_000_000), Seen::Nothing);
        watch.restart();
        watch.fed(false, 12_000_000);
        assert_eq!(watch.fed(false, 17_000_000), Seen::Silent);
    }
}
