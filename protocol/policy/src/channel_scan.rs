//! Whether the access point keeps leaving its Wi-Fi channel to listen to others.
//!
//! While it is away nobody gets a packet, then everything comes at once: short stalls without loss
//! on a perfect signal. It listens to one channel after another and does so again and again, so the
//! stalls follow one another at one distance, in series that return at another. Measured on a
//! Wi-Fi 7 router on 2026-12-22: up to 30 ms away, 3 to 6 times 225 ms apart, every 5.0 s, and a
//! second device on it stalled at the same moments. Jitter, loss, a phone's own search for networks
//! and power saving do not keep both distances from one minute to the next.

use std::f64::consts::TAU;

/// The two distances of the stalls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beat {
    /// From one stall to the next within a series.
    pub apart_ms: u32,
    /// From one series to the next.
    pub returns_ms: u32,
}

impl Beat {
    fn agrees(self, other: Self) -> bool {
        self.apart_ms.abs_diff(other.apart_ms) <= 10
            && self.returns_ms.abs_diff(other.returns_ms) * 50 <= self.returns_ms
    }
}

/// Collects stalls as frames arrive ([`Self::stall`], cheap) and looks for the beat once a minute
/// ([`Self::tick`]).
#[derive(Clone, Debug, Default)]
pub struct ChannelScan {
    /// When this minute's first stall began, and all of them in ms after it.
    first_us: Option<u64>,
    stalls_ms: Vec<u32>,
    /// The beats of the last minutes that had stalls, the newest last.
    minutes: [Option<Beat>; 3],
    found: Option<Beat>,
}

const STALL_US: u64 = 12_000;
const MINUTE_US: u64 = 60_000_000;
/// More than four a second is no access point that listens around.
const MAX_STALLS: usize = 240;
const APART_MS: std::ops::RangeInclusive<u32> = 80..=400;
const NEAR_MS: u32 = 12;
/// Stalls that must have their next one at the same distance, in a minute.
const MIN_FOLLOWED: usize = 8;
/// Series a minute must show.
const MIN_SERIES: usize = 3;
const RETURNS_MS: std::ops::RangeInclusive<f64> = 2_000.0..=15_000.0;

impl ChannelScan {
    /// A frame came `late_us` later than the PC's own times explain; it was due at `due_us`.
    pub fn stall(&mut self, due_us: u64, late_us: u64) {
        if late_us < STALL_US || self.stalls_ms.len() >= MAX_STALLS {
            return;
        }
        let first_us = *self.first_us.get_or_insert(due_us);
        let after_ms = due_us.saturating_sub(first_us) / 1_000;
        self.stalls_ms
            .push(after_ms.min(u64::from(u32::MAX)) as u32);
    }

    /// Looks at the minute once it is over. Call it now and then, not on the receive path.
    pub fn tick(&mut self, now_us: u64) {
        if self
            .first_us
            .is_none_or(|first_us| now_us.saturating_sub(first_us) < MINUTE_US)
        {
            return;
        }
        let beat = beat(&self.stalls_ms);
        self.first_us = None;
        self.stalls_ms.clear();
        self.minutes.rotate_left(1);
        self.minutes[2] = beat;
        let earlier = &self.minutes[..2];
        if let Some(beat) = beat.filter(|beat| earlier.iter().flatten().any(|e| beat.agrees(*e))) {
            self.found = Some(beat);
        }
    }

    /// The beat, once two of three minutes agreed on it.
    pub fn found(&self) -> Option<Beat> {
        self.found
    }
}

fn beat(stalls_ms: &[u32]) -> Option<Beat> {
    let span_ms = stalls_ms.last()?.saturating_sub(stalls_ms[0]).max(1);
    let follows = |at: usize, apart_ms: u32| {
        stalls_ms[at + 1..]
            .iter()
            .map(|next| next.saturating_sub(stalls_ms[at]))
            .take_while(|gap| *gap <= apart_ms + NEAR_MS)
            .position(|gap| gap.abs_diff(apart_ms) <= NEAR_MS)
            .map(|skipped| at + 1 + skipped)
    };
    let (followed, apart_ms) = APART_MS
        .step_by(5)
        .map(|apart_ms| {
            let all = 0..stalls_ms.len();
            let followed = all.filter(|at| follows(*at, apart_ms).is_some()).count();
            (followed, apart_ms)
        })
        .max_by_key(|(followed, _)| *followed)?;
    // As many would be followed by chance if the stalls were spread evenly over the minute.
    let chance = stalls_ms.len().pow(2) as f64 * f64::from(2 * NEAR_MS) / f64::from(span_ms);
    if followed < MIN_FOLLOWED || (followed as f64) < 4.0 * chance {
        return None;
    }
    let mut series = vec![false; stalls_ms.len()];
    let pairs = (0..stalls_ms.len()).filter_map(|at| Some((at, follows(at, apart_ms)?)));
    for (at, next) in pairs {
        series[at] = true;
        series[next] = true;
    }
    let in_series = || {
        let all = stalls_ms.iter().zip(&series);
        all.filter(|(_, member)| **member)
            .map(|(at, _)| f64::from(*at))
    };
    let members = in_series().count() as f64;
    // How closely the series keep to one place of a cycle: 1 all at the same, 0 all over it.
    let evenness = |returns_ms: f64| {
        let (sin, cos) = in_series()
            .map(|at_ms| (at_ms / returns_ms * TAU).sin_cos())
            .fold((0.0, 0.0), |sum, at| (sum.0 + at.0, sum.1 + at.1));
        f64::hypot(sin, cos) / members
    };
    let cycles = std::iter::successors(Some(*RETURNS_MS.start()), |ms| Some(ms * 1.004))
        .take_while(|ms| ms <= RETURNS_MS.end());
    let (best, returns_ms) = cycles
        .map(|returns_ms| (evenness(returns_ms), returns_ms))
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    // One long series fits any cycle, so there must be several.
    let mut series_seen: Vec<_> = in_series()
        .map(|at_ms| (at_ms / returns_ms) as u32)
        .collect();
    series_seen.dedup();
    // The best of 500 cycles looks this even by chance.
    let by_chance = (500_f64.ln() / members).sqrt();
    (series_seen.len() >= MIN_SERIES && best > by_chance + 0.1).then_some(Beat {
        apart_ms,
        returns_ms: returns_ms.round() as u32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minute for each entry, looked at before the next one begins.
    fn watch(minutes: &[Vec<(u32, u32)>]) -> Option<Beat> {
        let mut scan = ChannelScan::default();
        for (minute, stalls) in minutes.iter().enumerate() {
            let start_us = (minute as u64 + 1) * 75_000_000;
            for (due_ms, late_ms) in stalls {
                let due_us = start_us + u64::from(*due_ms) * 1_000;
                scan.stall(due_us, u64::from(*late_ms) * 1_000);
                scan.tick(due_us);
            }
            scan.tick(start_us + 74_000_000);
        }
        scan.found()
    }

    struct Random(u64);

    impl Random {
        fn below(&mut self, end: u32) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % u64::from(end)) as u32
        }
    }

    /// `stalls` a minute built from the numbers `random` gives, for 60 streams of ten minutes.
    fn wrongly_found(minute: impl Fn(&mut Random) -> Vec<(u32, u32)>) -> usize {
        let streams = (1..=60_u64).map(|seed| {
            let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let minutes: Vec<_> = (0..10)
                .map(|_| {
                    let mut stalls = minute(&mut random);
                    stalls.sort_unstable();
                    stalls
                })
                .collect();
            watch(&minutes)
        });
        streams.flatten().count()
    }

    #[test]
    fn a_router_that_leaves_its_channel_is_found_in_recorded_streams() {
        let text = include_str!("../tests/arrivals/router-leaves-channel-60.txt");
        let mut minutes: Vec<Vec<(u32, u32)>> = Vec::new();
        for line in text.lines().filter(|line| !line.starts_with('#')) {
            match line.split_once(' ') {
                Some((due, late)) => {
                    let stall = (due.parse().unwrap(), late.parse().unwrap());
                    minutes.last_mut().unwrap().push(stall);
                }
                None => minutes.push(Vec::new()),
            }
        }
        assert_eq!(minutes.len(), 4);
        let found = watch(&minutes).unwrap();
        assert!(
            (215..=235).contains(&found.apart_ms) && (4_950..=5_130).contains(&found.returns_ms),
            "{found:?}"
        );
        // One minute alone is not enough.
        assert_eq!(watch(&minutes[..1]), None);
    }

    #[test]
    fn random_stalls_are_not_taken_for_a_router() {
        let single = |random: &mut Random| -> Vec<(u32, u32)> {
            (0..50)
                .map(|_| (random.below(60_000), 12 + random.below(20)))
                .collect()
        };
        assert_eq!(wrongly_found(single), 0);
        let grouped = |random: &mut Random| {
            let mut stalls = Vec::new();
            for _ in 0..14 {
                let mut at_ms = random.below(58_000);
                for _ in 0..2 + random.below(4) {
                    stalls.push((at_ms, 12 + random.below(20)));
                    at_ms += 60 + random.below(360);
                }
            }
            stalls
        };
        assert!(wrongly_found(grouped) <= 1);
    }

    #[test]
    fn a_phones_own_search_and_power_saving_are_not_taken_for_a_router() {
        // A search of 28 channels every ten minutes, 225 ms from one to the next.
        let mut search = vec![Vec::new(); 21];
        for minute in [0, 10, 20] {
            search[minute] = (0..28).map(|n| (n * 225, 30)).collect();
        }
        assert_eq!(watch(&search), None);
        // Asleep for three beacons at a time, all the time.
        let asleep: Vec<_> = (0..195).map(|n| (n * 307, 12 + n * 7 % 25)).collect();
        assert_eq!(watch(&vec![asleep; 5]), None);
        assert_eq!(watch(&[]), None);
    }
}
