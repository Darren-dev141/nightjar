//! The word at a stream's start that this network may charge for data, the same in every app:
//! once a day, naming the setting that limits it where that helps. It is about the player's
//! money, so Hide connection warnings does not hide it.

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// What the stream's start says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Notice {
    /// The network may charge for data.
    Metered = 1,
    /// The same, and which setting limits how much.
    NameTheCap = 2,
}

/// A stream's start, as the app sees it.
#[derive(Clone, Copy, Debug)]
pub struct Start {
    /// The system says that this network charges for data or should be spared.
    pub metered: bool,
    /// The mobile data limit counts on this network: it is mobile data, not a metered cable.
    pub on_mobile_data: bool,
    /// The mobile data limit the player set, 0 for none.
    pub cap_kbps: i32,
    /// Settings show the limit on this device.
    pub cap_shown: bool,
    /// When the notice was last given, in Unix milliseconds; 0 for never.
    pub told_at_ms: i64,
    pub now_ms: i64,
    /// The local time's offset from UTC, so that a day ends at the player's midnight.
    pub utc_offset_ms: i64,
}

/// What to say at this start; the app remembers `now_ms` as told when it says something.
pub fn at_start(start: Start) -> Option<Notice> {
    let day = |at_ms: i64| at_ms.saturating_add(start.utc_offset_ms).div_euclid(DAY_MS);
    // Another day, not a later one: a clock that was wrong once must not silence it.
    let told_today = start.told_at_ms != 0 && day(start.told_at_ms) == day(start.now_ms);
    if !start.metered || told_today {
        return None;
    }
    Some(
        if start.on_mobile_data && start.cap_kbps <= 0 && start.cap_shown {
            Notice::NameTheCap
        } else {
            Notice::Metered
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR_MS: i64 = 60 * 60 * 1000;
    /// 21 December 2026, 12:00 UTC.
    const NOON: i64 = 1_797_854_400_000;
    const START: Start = Start {
        metered: true,
        on_mobile_data: true,
        cap_kbps: 0,
        cap_shown: true,
        told_at_ms: 0,
        now_ms: NOON,
        utc_offset_ms: 0,
    };

    #[test]
    fn only_a_metered_network_is_told_of_and_once_a_day() {
        assert_eq!(at_start(START), Some(Notice::NameTheCap));
        assert_eq!(
            at_start(Start {
                metered: false,
                ..START
            }),
            None
        );
        for (told_hours_ago, told_again) in [(0, false), (11, false), (13, true), (48, true)] {
            let start = Start {
                told_at_ms: NOON - told_hours_ago * HOUR_MS,
                ..START
            };
            assert_eq!(at_start(start).is_some(), told_again, "{told_hours_ago}");
        }
        // Told while the clock was a year ahead.
        let ahead = Start {
            told_at_ms: NOON + 365 * DAY_MS,
            ..START
        };
        assert!(at_start(ahead).is_some());
    }

    #[test]
    fn a_day_ends_at_the_players_midnight() {
        let start = |utc_offset_ms| Start {
            told_at_ms: NOON - 3 * HOUR_MS,
            utc_offset_ms,
            ..START
        };
        assert_eq!(at_start(start(0)), None);
        // 23:00 the day before and 02:00.
        assert!(at_start(start(14 * HOUR_MS)).is_some());
        assert_eq!(at_start(start(-8 * HOUR_MS)), None);
    }

    #[test]
    fn the_limit_is_named_only_where_it_is_open_counts_and_can_be_found() {
        for start in [
            Start {
                cap_kbps: 10_000,
                ..START
            },
            Start {
                on_mobile_data: false,
                ..START
            },
            Start {
                cap_shown: false,
                ..START
            },
        ] {
            assert_eq!(at_start(start), Some(Notice::Metered), "{start:?}");
        }
    }
}
