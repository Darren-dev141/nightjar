//! Whether the access point keeps leaving its Wi-Fi channel to listen to others.
//!
//! While it is away nobody gets a packet, then everything comes at once: short stalls without loss
//! on a perfect signal. It listens to one channel after another and does so again and again, so the
//! stalls follow one another at one distance, in series that return at another. Measured on a
//! Wi-Fi 7 router on 2026-12-22: up to 30 ms away, 3 to 6 times 225 ms apart, every 5.0 s, and a
//! second device on it stalled at the same moments. Jitter, loss, a phone's own search for networks
//! and power saving do not keep both distances from one minute to the next.
//!
//! The stalls of a series always come together, so the return is judged on whole series, each
//! weighed by the time it cost, and their evidence adds up over the last minutes.

use std::collections::VecDeque;
use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

/// The two distances of the stalls, and how long one lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Beat {
    /// From one stall to the next within a series.
    pub apart_ms: u32,
    /// From one series to the next.
    pub returns_ms: u32,
    /// The longest stall of a series, for the middle one of all series.
    pub pause_ms: u32,
}

/// Collects stalls as frames arrive ([`Self::stall`], cheap) and looks for the beat once a minute
/// ([`Self::tick`]).
#[derive(Clone, Debug, Default)]
pub struct ChannelScan {
    /// When this minute's first stall began, and all of them after it.
    first_us: Option<u64>,
    stalls: Vec<Stall>,
    /// When the last minute was looked at. One without a stall counts from here.
    looked_us: Option<u64>,
    /// The last minutes, the newest last.
    minutes: VecDeque<Minute>,
    found: Option<Beat>,
    /// Minutes since the beat was last there.
    without: usize,
}

#[derive(Clone, Copy, Debug)]
struct Stall {
    at_ms: u32,
    late_ms: u32,
}

const STALL_US: u64 = 12_000;
const MINUTE_MS: u32 = 60_000;
/// More than four a second is no access point that listens around.
const MAX_STALLS: usize = 240;
const APART_MS: std::ops::RangeInclusive<u32> = 80..=400;
const NEAR_MS: u32 = 12;
/// Stalls that must have their next one at the same distance, in a minute.
const MIN_FOLLOWED: usize = 8;
/// Stalls closer than this are one series.
const SERIES_GAP_MS: u32 = 500;
/// Fewer series in a minute say nothing about their return.
const MIN_SERIES: usize = 5;
/// Minutes whose evidence adds up, and after which a beat that is gone is forgotten.
const KEPT_MINUTES: usize = 5;
/// The returns tried: every `CYCLE_MS / k`, from 15 s down to 2 s.
const CYCLE_MS: f64 = 480_000.0;
const RETURNS: std::ops::RangeInclusive<usize> = 32..=240;
/// How sure the return must be: series that come whenever they like look this even once in e^14
/// (a million) times.
const SURE: f64 = 14.0;
/// The part of a cycle around the beat that still counts as on it, to each side.
const ON_BEAT: f64 = 0.17;
/// A stall shorter than this is hardly seen, and no visit to another channel is that short.
const SHORTEST_PAUSE_MS: u32 = 20;

impl ChannelScan {
    /// A frame came `late_us` later than the PC's own times explain; it was due at `due_us`.
    pub fn stall(&mut self, due_us: u64, late_us: u64) {
        if late_us < STALL_US || self.stalls.len() >= MAX_STALLS {
            return;
        }
        let first_us = *self.first_us.get_or_insert(due_us);
        self.stalls.push(Stall {
            at_ms: whole_ms(due_us.saturating_sub(first_us)),
            late_ms: whole_ms(late_us),
        });
    }

    /// Looks at the minute once it is over. Call it now and then, not on the receive path.
    pub fn tick(&mut self, now_us: u64) {
        let over = |since_us: u64| whole_ms(now_us.saturating_sub(since_us)) >= MINUTE_MS;
        if !self.first_us.or(self.looked_us).is_some_and(over) {
            return;
        }
        self.looked_us = Some(now_us);
        if self.minutes.len() == KEPT_MINUTES {
            self.minutes.pop_front();
        }
        self.minutes.push_back(Minute::new(&self.stalls));
        self.first_us = None;
        self.stalls.clear();
        match self.beat() {
            Some(beat) => {
                self.found = Some(beat);
                self.without = 0;
            }
            None => {
                self.without += 1;
                if self.without >= KEPT_MINUTES {
                    self.found = None;
                }
            }
        }
    }

    /// The beat, once it is certain and while it goes on.
    pub fn found(&self) -> Option<Beat> {
        self.found
    }

    fn beat(&self) -> Option<Beat> {
        let apart_ms = self.minutes.back()?.apart_ms?;
        let same = |minute: &&Minute| {
            minute
                .apart_ms
                .is_some_and(|other| other.abs_diff(apart_ms) <= 10)
        };
        if self.minutes.iter().filter(same).count() < 2 {
            return None;
        }
        // Stalled for more than a quarter of the time is a radio that keeps sleeping, not one that
        // listens around.
        let stalled_ms: u32 = self.minutes.iter().map(|minute| minute.stalled_ms).sum();
        if 4 * stalled_ms > MINUTE_MS * self.minutes.len() as u32 {
            return None;
        }
        let (returns_ms, pause_ms) = returns(&self.minutes)?;
        Some(Beat {
            apart_ms,
            returns_ms,
            pause_ms,
        })
    }
}

fn whole_ms(us: u64) -> u32 {
    u32::try_from(us / 1_000).unwrap_or(u32::MAX)
}

/// The value in the middle, `None` without any.
fn middle<T: Copy>(mut values: Vec<T>, order: fn(&T, &T) -> std::cmp::Ordering) -> Option<T> {
    values.sort_by(order);
    values.get(values.len() / 2).copied()
}

/// Stalls that came together.
#[derive(Clone, Copy, Debug)]
struct Series {
    /// Their middle, each weighed by its length.
    at_ms: f64,
    /// The time they cost, no more than four times a usual series: one long outage is no rhythm.
    weight: f64,
    longest_ms: u32,
}

/// What a minute says of the beat.
#[derive(Clone, Debug)]
struct Minute {
    apart_ms: Option<u32>,
    stalled_ms: u32,
    series: Vec<Series>,
    /// How closely the series keep to one place of the cycle `CYCLE_MS / k`, for each `k`: 1 on
    /// average when they come whenever they like, their number when all are on the beat.
    evenness: Vec<f64>,
}

impl Minute {
    fn new(stalls: &[Stall]) -> Self {
        let groups = stalls.chunk_by(|a, b| b.at_ms.saturating_sub(a.at_ms) <= SERIES_GAP_MS);
        let mut stalled_ms = 0;
        let mut series: Vec<Series> = groups
            .filter_map(|group| {
                let (first, last) = (group.first()?, group.last()?);
                stalled_ms += last.at_ms.saturating_sub(first.at_ms) + last.late_ms;
                let cost: f64 = group.iter().map(|stall| f64::from(stall.late_ms)).sum();
                let moment = |stall: &Stall| f64::from(stall.at_ms) * f64::from(stall.late_ms);
                Some(Series {
                    at_ms: group.iter().map(moment).sum::<f64>() / cost,
                    weight: cost,
                    longest_ms: group.iter().map(|stall| stall.late_ms).max()?,
                })
            })
            .collect();
        let usual = middle(series.iter().map(|s| s.weight).collect(), f64::total_cmp);
        for one in &mut series {
            one.weight = one.weight.min(4.0 * usual.unwrap_or(0.0));
        }
        Self {
            apart_ms: apart(stalls),
            stalled_ms,
            evenness: evenness(&series),
            series,
        }
    }

    /// The series on a beat of `returns_ms`: the longest stall of each, how many beats have one,
    /// and how many beats there were.
    fn on_beat(&self, returns_ms: f64) -> (Vec<u32>, usize, f64) {
        let (Some(first), Some(last)) = (self.series.first(), self.series.last()) else {
            return (Vec::new(), 0, 0.0);
        };
        let (sin, cos) = self.series.iter().fold((0.0, 0.0), |sum, one| {
            let (sin, cos) = (one.at_ms / returns_ms * TAU).sin_cos();
            (sum.0 + one.weight * sin, sum.1 + one.weight * cos)
        });
        let beat = f64::atan2(sin, cos) / TAU;
        let beats_after = |at_ms: f64| at_ms / returns_ms - beat;
        let near: Vec<&Series> = self
            .series
            .iter()
            .filter(|one| {
                let beats = beats_after(one.at_ms);
                (beats - beats.round()).abs() <= ON_BEAT
            })
            .collect();
        // A small stall that happens to fall on a beat is not its series.
        let usual = middle(near.iter().map(|one| one.weight).collect(), f64::total_cmp);
        let on: Vec<&Series> = near
            .into_iter()
            .filter(|one| 2.0 * one.weight >= usual.unwrap_or(0.0))
            .collect();
        let mut beats: Vec<i64> = on
            .iter()
            .map(|one| beats_after(one.at_ms).round() as i64)
            .collect();
        beats.dedup();
        let all = (last.at_ms - first.at_ms) / returns_ms + 1.0;
        let longest = on.iter().map(|one| one.longest_ms).collect();
        (longest, beats.len(), all)
    }
}

/// The distance at which most stalls have their next one, if chance does not explain it.
fn apart(stalls: &[Stall]) -> Option<u32> {
    let (first, last) = (stalls.first()?, stalls.last()?);
    let span_ms = last.at_ms.saturating_sub(first.at_ms).max(1);
    let followed = |apart_ms: u32| {
        let next = |at: &usize| {
            stalls[at + 1..]
                .iter()
                .map(|next| next.at_ms.saturating_sub(stalls[*at].at_ms))
                .take_while(|gap| *gap <= apart_ms + NEAR_MS)
                .any(|gap| gap.abs_diff(apart_ms) <= NEAR_MS)
        };
        (0..stalls.len()).filter(next).count()
    };
    let (followed, apart_ms) = APART_MS
        .step_by(5)
        .map(|apart_ms| (followed(apart_ms), apart_ms))
        .max_by_key(|(followed, _)| *followed)?;
    // As many would be followed by chance if the stalls were spread evenly over the minute.
    let chance = stalls.len().pow(2) as f64 * f64::from(2 * NEAR_MS) / f64::from(span_ms);
    (followed >= MIN_FOLLOWED && followed as f64 >= 4.0 * chance).then_some(apart_ms)
}

fn evenness(series: &[Series]) -> Vec<f64> {
    // Up to the first harmonic of the fastest return.
    let mut sums = vec![(0.0, 0.0); 2 * RETURNS.end() + 1];
    if series.len() < MIN_SERIES {
        return vec![0.0; sums.len()];
    }
    for one in series {
        // Each `k` turns by the same angle more than the one before it.
        let (step_sin, step_cos) = (one.at_ms / CYCLE_MS * TAU).sin_cos();
        let (mut sin, mut cos) = (0.0, one.weight);
        for sum in &mut sums {
            sum.0 += sin;
            sum.1 += cos;
            (sin, cos) = (
                sin * step_cos + cos * step_sin,
                cos * step_cos - sin * step_sin,
            );
        }
    }
    let squares: f64 = series.iter().map(|one| one.weight * one.weight).sum();
    sums.iter()
        .map(|(sin, cos)| (sin * sin + cos * cos) / squares)
        .collect()
}

/// How often the series of the last minutes return and how long they pause, in ms, if that is sure.
fn returns(minutes: &VecDeque<Minute>) -> Option<(u32, u32)> {
    // A cycle and its first harmonic: an access point may leave twice in a cycle, unevenly.
    let evidence = |k: usize| -> f64 {
        let both = |minute: &Minute| minute.evenness[k] + minute.evenness[2 * k];
        minutes.iter().map(both).sum()
    };
    let best_of = |tried: std::ops::RangeInclusive<usize>| {
        tried
            .map(|k| (evidence(k), k))
            .max_by(|a, b| a.0.total_cmp(&b.0))
    };
    let (best, mut k) = best_of(RETURNS)?;
    // Two numbers a minute, each exponentially distributed with a mean of 1 by chance: the odds
    // that they add up to this, for any of the returns tried.
    let (mut term, mut tail) = (1.0, 1.0);
    for n in 1..2 * minutes.len() {
        term *= best / n as f64;
        tail += term;
    }
    if best - f64::ln(tail) - (RETURNS.count() as f64).ln() < SURE {
        return None;
    }
    // Half a cycle fits as well as the cycle: take the longest that does.
    for times in [4, 3, 2] {
        let slower = (2 * k + times) / (2 * times);
        if slower < *RETURNS.start() {
            continue;
        }
        let around = (slower - 2).max(*RETURNS.start())..=slower + 2;
        if let Some((_, slower)) = best_of(around).filter(|(found, _)| *found >= 0.8 * best) {
            k = slower;
            break;
        }
    }
    let returns_ms = CYCLE_MS / k as f64;
    let (mut pauses, mut kept, mut all) = (Vec::new(), 0, 0.0);
    for minute in minutes {
        if minute.series.len() < MIN_SERIES {
            all += f64::from(MINUTE_MS) / returns_ms;
            continue;
        }
        let (longest, beats, of) = minute.on_beat(returns_ms);
        pauses.extend(longest);
        kept += beats;
        all += of;
    }
    // Series every 15 s also fit a beat of 5 s, but leave most of its beats empty.
    if (kept as f64) < 0.7 * all {
        return None;
    }
    let pause_ms = middle(pauses, u32::cmp).filter(|ms| *ms >= SHORTEST_PAUSE_MS)?;
    Some((returns_ms.round() as u32, pause_ms))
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

    fn recorded(text: &str) -> Vec<Vec<(u32, u32)>> {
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
        minutes
    }

    fn at_60_fps() -> Vec<Vec<(u32, u32)>> {
        recorded(include_str!(
            "../tests/arrivals/router-leaves-channel-60.txt"
        ))
    }

    #[test]
    fn a_router_that_leaves_its_channel_is_found_in_recorded_streams() {
        let at_120_fps = recorded(include_str!(
            "../tests/arrivals/router-leaves-channel-120.txt"
        ));
        for (minutes, enough) in [(at_60_fps(), 2), (at_120_fps, 4)] {
            let found = watch(&minutes[..enough]).unwrap();
            assert!(
                (215..=235).contains(&found.apart_ms)
                    && (4_950..=5_130).contains(&found.returns_ms)
                    && (25..=31).contains(&found.pause_ms),
                "{found:?}"
            );
            // One minute alone is not enough.
            assert_eq!(watch(&minutes[..1]), None);
        }
    }

    #[test]
    fn a_router_that_stopped_is_forgotten() {
        let mut minutes = at_60_fps();
        minutes.extend(vec![Vec::new(); 2]);
        assert!(watch(&minutes).is_some());
        minutes.extend(vec![Vec::new(); 6]);
        assert_eq!(watch(&minutes), None);
    }

    /// Stalls that come together say nothing about when they come again.
    #[test]
    fn series_that_come_whenever_they_like_are_no_beat() {
        let moved = |random: &mut Random| {
            let mut stalls = Vec::new();
            for _ in 0..12 {
                let at_ms = random.below(58_000);
                for n in 0..3 + random.below(3) {
                    let due_ms = at_ms + n * 225 + random.below(12);
                    stalls.push((due_ms, 18 + random.below(14)));
                }
            }
            stalls
        };
        assert_eq!(wrongly_found(moved), 0);
    }

    /// Which pictures wait for a radio that sleeps 25 of every 100 ms repeats too, as the picture
    /// rate and the sleep drift past each other.
    #[test]
    fn a_radio_that_keeps_sleeping_is_no_router() {
        let sleeping = |random: &mut Random| -> Vec<(u32, u32)> {
            let picture_ms = 1001.0 / 60.0;
            let shift_ms = f64::from(random.below(100));
            let arrival = |n: u32| {
                let sent_ms = f64::from(n) * picture_ms;
                let awake_ms = (sent_ms + shift_ms) % 100.0;
                sent_ms + (25.0 - awake_ms).max(0.0)
            };
            (1..3_596)
                .map(|n| (n, arrival(n) - arrival(n - 1) - picture_ms))
                .filter(|(_, late_ms)| *late_ms >= 12.5)
                .map(|(n, late_ms)| ((f64::from(n) * picture_ms) as u32, late_ms as u32))
                .collect()
        };
        assert_eq!(wrongly_found(sleeping), 0);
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
        assert_eq!(wrongly_found(grouped), 0);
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
