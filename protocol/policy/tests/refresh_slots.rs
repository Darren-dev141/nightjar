//! The planner that gives each picture of a panel-rate stream its own refresh, run against a model
//! of the compositor: one latch per refresh, and the newest picture due by it is shown.

use std::collections::BTreeMap;

use nightjar_policy::video_pacing::{FramePacingMode, RefreshSlots, longest_hold_ns};

const MS: i64 = 1_000_000;
const LEAD_NS: i64 = MS;
const RATES: [i64; 4] = [60, 90, 120, 144];

struct Shown {
    /// Refreshes without a new picture and pictures never shown, a minute.
    lost_a_minute: f64,
    wait_ms: f64,
    /// When a picture was held, and how long after the last one that needed it.
    held: Vec<(i64, i64)>,
}

impl Shown {
    /// The longest a hold went on for nothing from `since_ns` on.
    fn idle_hold_ns(&self, since_ns: i64) -> i64 {
        let held = self.held.iter().filter(|(at, _)| *at >= since_ns);
        held.map(|(_, idle_ns)| *idle_ns).max().unwrap_or(0)
    }
}

fn play(ready: &[i64], interval_ns: i64, mode: FramePacingMode) -> Shown {
    let longest_ns = longest_hold_ns(mode as i32);
    let mut slots = RefreshSlots::new();
    let mut screen = BTreeMap::new();
    let (mut held, mut needed_at) = (Vec::new(), ready[0]);
    for &at in ready {
        let vsync_ns = at - at.rem_euclid(interval_ns);
        let slot = slots.plan(at, vsync_ns, interval_ns, LEAD_NS, longest_ns);
        if slot.hold_ns > 0 {
            held.push((at, at - needed_at));
        } else {
            needed_at = at;
        }
        let mut refresh = (at + LEAD_NS).div_euclid(interval_ns) + 1;
        while refresh * interval_ns < slot.target_ns {
            refresh += 1;
        }
        screen.insert(refresh, at);
    }
    let refreshes = screen.last_key_value().unwrap().0 - screen.first_key_value().unwrap().0 + 1;
    let lost = refreshes + ready.len() as i64 - 2 * screen.len() as i64;
    let wait: i64 = screen.iter().map(|(n, at)| n * interval_ns - at).sum();
    Shown {
        lost_a_minute: lost as f64 * 60e9 / (refreshes * interval_ns) as f64,
        wait_ms: wait as f64 / screen.len() as f64 / 1e6,
        held,
    }
}

/// Balanced, then Lowest latency, which gives every hold back after 300 ms.
fn both(ready: &[i64], interval_ns: i64) -> (Shown, Shown) {
    let run = |mode| play(ready, interval_ns, mode);
    (
        run(FramePacingMode::Balanced),
        run(FramePacingMode::MinLatency),
    )
}

/// Decoder output times of a real 4K stream, its phase against the panel moved by `shift_ns`.
fn recorded(interval_ns: i64, shift_ns: i64) -> Vec<i64> {
    let text = include_str!("arrivals/decoded-hevc-60.txt");
    let mut at = 1_000 * interval_ns + shift_ns;
    text.lines()
        .skip(2)
        .map(|line| {
            at += line.parse::<i64>().unwrap() * 1_000;
            at
        })
        .collect()
}

/// A minute of pictures at the panel's rate, ready `early_ns` before the latch give or take
/// `jitter_ns`, with the panel's clock `drift_ppm` off and an 8 ms stall every `stall_ns`.
fn stream(
    interval_ns: i64,
    early_ns: i64,
    jitter_ns: i64,
    drift_ppm: i64,
    stall_ns: i64,
) -> Vec<i64> {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut jitter = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % 2_001) as i64 * jitter_ns / 1_000 - jitter_ns
    };
    let mut ready: Vec<i64> = (0..60_000 * MS / interval_ns)
        .map(|n| {
            let stalled = (n + 1) * interval_ns % stall_ns < interval_ns;
            (1_001 + n) * interval_ns - LEAD_NS - early_ns
                + n * interval_ns / 1_000_000 * drift_ppm
                + jitter()
                + if stalled { 8 * MS } else { 0 }
        })
        .collect();
    ready.sort_unstable();
    ready
}

#[test]
fn a_recorded_stream_loses_half_as_many_pictures_averaged_over_its_phases() {
    let interval_ns = 16_666_666;
    let (mut balanced, mut timed) = ((0.0, 0.0), (0.0, 0.0));
    for phase in 0..32 {
        let (now, then) = both(
            &recorded(interval_ns, interval_ns * phase / 32),
            interval_ns,
        );
        for (sum, shown) in [(&mut balanced, now), (&mut timed, then)] {
            sum.0 += shown.lost_a_minute / 32.0;
            sum.1 += shown.wait_ms / 32.0;
        }
    }
    assert!(
        balanced.0 * 2.0 < timed.0 && balanced.1 < timed.1 + 1.0,
        "{balanced:.2?} lost a minute and ms waited, {timed:.2?} when holds end on time alone"
    );
}

#[test]
fn late_pictures_that_keep_returning_find_the_refresh_in_reserve() {
    for hz in RATES {
        let interval_ns = 1_000 * MS / hz;
        for stall_ns in [500 * MS, 1_500 * MS] {
            let ready = stream(interval_ns, 3 * MS, MS / 2, 0, stall_ns);
            let (now, timed) = both(&ready, interval_ns);
            assert!(
                now.lost_a_minute * 10.0 < timed.lost_a_minute,
                "{hz} Hz: {:.1} lost a minute, {:.1} when holds end on time alone",
                now.lost_a_minute,
                timed.lost_a_minute
            );
        }
    }
}

#[test]
fn one_late_picture_never_costs_a_lasting_hold() {
    // nightjar#7: wherever the pictures lie before the latch, with nothing steering them.
    for hz in RATES {
        let interval_ns = 1_000 * MS / hz;
        for early_us in [600, 1_000, 1_500, 2_000, 2_500, 3_000, 4_000] {
            let ready = stream(interval_ns, early_us * 1_000, MS / 4, 0, 30_000 * MS);
            let (now, timed) = both(&ready, interval_ns);
            assert_eq!(
                now.held.len(),
                timed.held.len(),
                "{hz} Hz, {early_us} us early"
            );
        }
    }
}

#[test]
fn a_hold_ends_two_seconds_after_the_last_picture_that_needed_it() {
    for hz in RATES {
        let interval_ns = 1_000 * MS / hz;
        for drift_ppm in [-50, -10, 10, 50] {
            let ready = stream(interval_ns, MS, MS, drift_ppm, 7_000 * MS);
            let (now, timed) = both(&ready, interval_ns);
            assert!(
                now.idle_hold_ns(0) <= 2_000 * MS + 2 * interval_ns,
                "{hz} Hz, {drift_ppm} ppm: held {} ms for nothing",
                now.idle_hold_ns(0) / MS
            );
            assert!(
                timed.idle_hold_ns(0) <= 300 * MS + 2 * interval_ns,
                "{hz} Hz, {drift_ppm} ppm: Lowest latency held {} ms for nothing",
                timed.idle_hold_ns(0) / MS
            );
            assert!(
                now.lost_a_minute <= timed.lost_a_minute,
                "{hz} Hz, {drift_ppm} ppm: {:.1} lost a minute, {:.1} when holds end on time alone",
                now.lost_a_minute,
                timed.lost_a_minute
            );
        }
    }
}

#[test]
fn a_hold_learned_from_late_pictures_is_forgotten_once_they_stop() {
    for hz in RATES {
        let interval_ns = 1_000 * MS / hz;
        for (stall_ns, hold_ns) in [(600 * MS, 1_200 * MS), (1_500 * MS, 2_000 * MS)] {
            // Ten seconds with stalls, then a stream faster than the panel, whose pictures keep
            // moving ahead of their turn.
            let mut ready = stream(interval_ns, 3 * MS, MS / 2, 0, stall_ns);
            ready.truncate((10_000 * MS / interval_ns) as usize);
            let later_ns = ready.len() as i64 * interval_ns;
            let faster = stream(interval_ns, 3 * MS, MS / 2, -1_000, i64::MAX);
            ready.extend(faster.iter().map(|at| at + later_ns));
            let (now, _) = both(&ready, interval_ns);
            let learned_ns = now.idle_hold_ns(0);
            assert!(
                (learned_ns - hold_ns).abs() <= 4 * interval_ns,
                "{hz} Hz: held {} ms after the last stall",
                learned_ns / MS
            );
            let after_ns = now.idle_hold_ns(ready[0] + 14_000 * MS);
            assert!(
                after_ns > 250 * MS && after_ns <= 300 * MS + 2 * interval_ns,
                "{hz} Hz: held {} ms long after the last stall",
                after_ns / MS
            );
        }
    }
}

#[test]
fn a_millisecond_of_room_from_phase_lock_loses_fewer_pictures_of_a_recorded_stream() {
    let interval_ns = 16_666_666;
    // The recording with its latest tenth `early_ns` before the latch, as phase lock parks it.
    let parked = |early_ns| {
        let (half, ready) = (interval_ns / 2, recorded(interval_ns, 0));
        let around = ready[ready.len() / 2].rem_euclid(interval_ns);
        let mut offsets: Vec<i64> = ready
            .iter()
            .map(|at| (at - around + half).rem_euclid(interval_ns) - half)
            .collect();
        offsets.sort_unstable();
        let edge = around + offsets[offsets.len() * 9 / 10];
        let ready = recorded(interval_ns, interval_ns - LEAD_NS - early_ns - edge);
        play(&ready, interval_ns, FramePacingMode::Balanced)
    };
    // The lock's own margin and half the recording's spread, then with the room.
    let (before, now) = (parked(2 * MS), parked(3 * MS));
    assert!(
        now.lost_a_minute * 1.5 < before.lost_a_minute && now.wait_ms <= before.wait_ms,
        "{:.1} lost a minute and {:.2} ms waited, {:.1} and {:.2} without the room",
        now.lost_a_minute,
        now.wait_ms,
        before.lost_a_minute,
        before.wait_ms
    );
}

#[test]
fn only_the_even_modes_keep_a_hold_past_300_ms() {
    let modes = [
        FramePacingMode::MinLatency,
        FramePacingMode::Balanced,
        FramePacingMode::CapFps,
        FramePacingMode::MaxSmoothness,
    ];
    assert_eq!(
        modes.map(|mode| longest_hold_ns(mode as i32) / MS),
        [300, 2_000, 300, 2_000]
    );
    assert_eq!(longest_hold_ns(-1), RefreshSlots::SUSTAINED_HOLD_NS);
}
