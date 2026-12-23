//! The rhythm against a model of a game, the way to the client and a screen: the compositor takes the newest picture
//! due before each refresh. What counts is how long the game's pictures stay on the screen.

use super::*;
use crate::video_pacing::{RefreshSlots, Reserve};

const MS: i64 = 1_000_000;
const START: i64 = 1_000_000 * MS;
const PHASES: i64 = 16;

/// The game's period at a time, both in ms.
type Pattern = fn(f64, &mut Dice) -> f64;

/// A small generator with a normal distribution, so that every run is the same.
struct Dice(u64);

impl Dice {
    fn unit(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as f64 / (1u64 << 31) as f64
    }
    fn normal(&mut self) -> f64 {
        (0..12).map(|_| self.unit()).sum::<f64>() - 6.0
    }
}

/// The game's picture times on the host, and how they reach the client.
#[derive(Clone, Copy)]
struct Case {
    hz: f64,
    stream_fps: f64,
    period_ms: Pattern,
    /// The host screen's rate when it moves the game's pictures onto its own refreshes, else 0.
    host_hz: f64,
    jitter_ms: f64,
    /// Pictures in a thousand that Wi-Fi delivers up to 20 ms late.
    late_per_mille: f64,
}

const STEADY_30: Case = Case {
    hz: 60.0,
    stream_fps: 60.0,
    period_ms: |_, _| 1000.0 / 30.0,
    host_hz: 0.0,
    jitter_ms: 1.0,
    late_per_mille: 0.0,
};

#[derive(Debug, Default, Clone, Copy)]
struct Outcome {
    /// Pictures a minute that stayed for another number of refreshes than the game gave them.
    uneven: f64,
    /// How long pictures wait for the screen on average.
    wait_ms: f64,
    longest_hold: i64,
    /// Share of the pictures placed by the rhythm, and how often it began or ended.
    followed: f64,
    switches: u32,
    /// How often a minute the rhythm moved to an earlier or later refresh.
    changes: f64,
    /// Pictures nobody saw, because the next one took the same refresh.
    lost: u32,
}

/// Pictures as (host time, ready time).
fn pictures(case: Case, phase: i64, seconds: f64) -> Vec<(i64, i64)> {
    let mut dice = Dice(11 + phase as u64);
    let iv = 1e9 / case.hz;
    let (mut game, mut out, mut last) = (0.0, Vec::<(i64, i64)>::new(), 0);
    while game < seconds * 1000.0 {
        game += (case.period_ms)(game, &mut dice).max(3.0);
        let host = if case.host_hz > 0.0 {
            ((game * case.host_hz / 1000.0).floor() + 1.0) * 1000.0 / case.host_hz
        } else {
            game
        };
        let host_ns = (host * 1e6) as i64;
        if out.last().is_some_and(|before| host_ns - before.0 < MS / 2) {
            continue;
        }
        let late = if dice.unit() * 1000.0 < case.late_per_mille {
            6.0 + 14.0 * dice.unit()
        } else {
            0.0
        };
        // The clocks differ by 100 ppm.
        let arrival = host * 1.0001 + 8.0 + case.jitter_ms * dice.normal() + late;
        let ready = START + (phase as f64 * iv / PHASES as f64) as i64 + (arrival * 1e6) as i64;
        last = ready.max(last + 300_000);
        out.push((host_ns, last));
    }
    out
}

/// Runs the pictures through the rhythm (`hold`) with one picture per refresh as the caller's own rule, or that
/// rule alone.
fn run(case: Case, phase: i64, hold: Option<Hold>) -> Outcome {
    let seconds = 40.0;
    let iv = (1e9 / case.hz) as i64;
    let lead = iv * 6 / 10;
    let mut beat = SourceBeat::new();
    let mut slots = RefreshSlots::new();
    let mut out = Outcome::default();
    let (mut shown, mut taken, mut before) = (Vec::<(i64, i64, i64)>::new(), 0, false);
    let mut rhythm = None;
    let all = pictures(case, phase, seconds);
    for &(source_ns, ready_ns) in &all {
        let screen = BeatScreen {
            vsync_ns: ready_ns / iv * iv,
            interval_ns: iv,
            lead_ns: lead,
            taken_ns: taken,
        };
        let picture = BeatPicture {
            source_ns,
            ready_ns,
            stream_interval_ns: (1e9 / case.stream_fps) as i64,
        };
        let plan = hold.and_then(|hold| beat.plan(picture, screen, hold));
        let vsync = if let Some(plan) = plan {
            out.longest_hold = out.longest_hold.max(plan.hold_ns);
            out.followed += 1.0 / all.len() as f64;
            assert!(plan.vsync_ns >= taken && plan.vsync_ns - lead > ready_ns);
            let at = (source_ns, beat.beat_ns);
            if let Some((source, refresh)) = rhythm.replace(at) {
                let refreshes = |ns: i64| (ns as f64 / iv as f64).round();
                let moved = refreshes(at.1 - refresh) != refreshes(at.0 - source);
                out.changes += f64::from(moved) * 60.0 / seconds;
            }
            slots.claim(plan.vsync_ns, iv);
            plan.vsync_ns
        } else {
            rhythm = None;
            slots
                .plan(ready_ns, screen.vsync_ns, iv, lead, Reserve::WhileNeeded)
                .vsync_ns
        };
        out.switches += u32::from(plan.is_some() != before);
        before = plan.is_some();
        taken = vsync;
        if shown.last().is_some_and(|last| last.1 == vsync) {
            shown.pop();
            out.lost += 1;
        }
        shown.push((source_ns, vsync, ready_ns));
    }
    shown.drain(..120);
    let minutes = (shown[shown.len() - 1].0 - shown[0].0) as f64 / 60e9;
    let uneven = shown.windows(2).filter(|two| {
        let on_screen = (two[1].1 - two[0].1) as f64 / iv as f64;
        (on_screen - (two[1].0 - two[0].0) as f64 / iv as f64).abs() > 0.75
    });
    out.uneven = uneven.count() as f64 / minutes;
    let wait: i64 = shown.iter().map(|picture| picture.1 - picture.2).sum();
    out.wait_ms = wait as f64 / shown.len() as f64 / 1e6;
    out
}

/// A game between 40 and 60 fps, there and back in `turn_ms`.
fn swing_fps(at: f64, turn_ms: f64) -> f64 {
    50.0 + 10.0 * (at / turn_ms * std::f64::consts::TAU).sin()
}

/// Every place in the refresh the pictures can arrive at: the mean, and the worst for the holds.
fn sweep(case: Case, hold: Option<Hold>) -> (Outcome, f64) {
    let all: Vec<_> = (0..PHASES).map(|phase| run(case, phase, hold)).collect();
    let mean = |of: fn(&Outcome) -> f64| all.iter().map(of).sum::<f64>() / PHASES as f64;
    let outcome = Outcome {
        uneven: mean(|run| run.uneven),
        wait_ms: mean(|run| run.wait_ms),
        longest_hold: all.iter().map(|run| run.longest_hold).max().unwrap(),
        followed: mean(|run| run.followed),
        switches: all.iter().map(|run| run.switches).max().unwrap(),
        changes: mean(|run| run.changes),
        lost: all.iter().map(|run| run.lost).sum(),
    };
    (
        outcome,
        all.iter().map(|run| run.wait_ms).fold(0.0, f64::max),
    )
}

#[test]
fn a_steady_slower_game_keeps_its_rhythm_wherever_it_lies_in_the_refresh() {
    let cases: [(&str, f64, Pattern); 6] = [
        ("30 on 60", 60.0, |_, _| 1000.0 / 30.0),
        ("45 on 90", 90.0, |_, _| 1000.0 / 45.0),
        ("24 on 120", 120.0, |_, _| 1000.0 / 24.0),
        ("30 on 120", 120.0, |_, _| 1000.0 / 30.0),
        ("40 on 120", 120.0, |_, _| 1000.0 / 40.0),
        ("48 on 144", 144.0, |_, _| 1000.0 / 48.0),
    ];
    for (name, hz, period_ms) in cases {
        let case = Case {
            hz,
            period_ms,
            late_per_mille: 5.0,
            ..STEADY_30
        };
        let refresh_ms = 1000.0 / hz;
        let (today, _) = sweep(case, None);
        let (firm, firm_worst) = sweep(case, Some(Hold::Firm));
        let (gentle, _) = sweep(case, Some(Hold::Gentle));
        eprintln!(
            "{name}: today {today:?}\n  firm {firm:?} worst wait {firm_worst:.1}\n  gentle {gentle:?}"
        );
        // One picture per refresh alone alternates: this is what the rhythm is for.
        assert!(today.uneven > 60.0, "{name}: {today:?}");
        assert!(firm.uneven < today.uneven / 4.0, "{name}: {firm:?}");
        assert!(gentle.uneven < today.uneven / 2.0, "{name}: {gentle:?}");
        assert!(firm.wait_ms - today.wait_ms < refresh_ms / 2.0, "{name}");
        assert!(gentle.wait_ms < firm.wait_ms, "{name}");
        assert!(gentle.wait_ms - today.wait_ms < 3.0, "{name}: {gentle:?}");
        for run in [firm, gentle] {
            assert!(run.followed > 0.85 && run.switches == 1, "{name}: {run:?}");
            assert!(run.lost <= today.lost, "{name}: {run:?} {today:?}");
            assert!(run.longest_hold <= (1e9 / hz) as i64, "{name}: {run:?}");
        }
        // No place in the refresh costs more than the share, on top of the wait for the first refresh.
        let most = SHARE.0 as f64 / SHARE.1 as f64 * refresh_ms;
        assert!(
            firm_worst < 1.6 * refresh_ms + 0.5 + most,
            "{name}: {firm_worst}"
        );
    }
}

#[test]
fn a_screen_slightly_off_the_games_rate_changes_refresh_once_each_time_round() {
    // 59.92 Hz is a handheld's true rate: the game passes through the whole refresh every 12 s, at 60.05 Hz the other
    // way every 20 s. The rule that went by single late pictures changed 10, 9 and 18 times a minute in Lowest
    // latency, and Balanced waited 7.7 ms longer than today at 59.92 Hz.
    for (hz, rounds, part) in [(59.92, 4.8, 0.1), (60.05, 3.0, 0.35), (119.84, 9.6, 0.1)] {
        let case = Case {
            hz,
            jitter_ms: 2.0,
            ..STEADY_30
        };
        let (today, _) = sweep(case, None);
        for hold in [Hold::Firm, Hold::Gentle] {
            let (run, _) = sweep(case, Some(hold));
            eprintln!("{hz} Hz {hold:?}: today {today:?}\n  {run:?}");
            assert!(run.uneven < today.uneven * part, "{hz} Hz: {run:?}");
            assert!(run.changes < rounds + 2.5, "{hz} Hz: {run:?}");
            assert!(run.wait_ms - today.wait_ms < 5.0, "{hz} Hz: {run:?}");
            assert!(run.lost <= today.lost, "{hz} Hz: {run:?}");
        }
    }
}

/// Pictures of a 30 fps game as they arrived over Wi-Fi on a handheld (Android 13) and on a TV (Android 14) with much
/// restless Wi-Fi: the step since the one before on the host, and when it was ready, both in 10 us.
const ARRIVALS: [(&str, &str); 2] = [
    ("handheld", include_str!("arrivals/handheld.txt")),
    ("tv", include_str!("arrivals/tv.txt")),
];
/// Both devices show a picture in a refresh it was handed over this long before, and not much later.
const NEEDED_NS: i64 = 17_200_000;
/// What the rule reckons with there: Android's deadline alone, and with the time the hand-over takes.
const DEADLINE_NS: i64 = 15_800_000;
const WITH_HANDOFF_NS: i64 = 17_330_000;

/// Uneven pictures a minute, wait and pictures shown later than planned, on a screen that needs [`NEEDED_NS`].
fn replay(arrivals: &str, hz: f64, hold: Option<Hold>, lead_ns: i64) -> (f64, f64, usize) {
    let numbers: Vec<i64> = arrivals
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    let iv = (1e9 / hz) as i64;
    let (mut uneven, mut wait_ms, mut later) = (0.0, 0.0, 0);
    for phase in 0..8 {
        let mut beat = SourceBeat::new();
        let mut slots = RefreshSlots::new();
        let (mut source_ns, mut ready_ns, mut taken) = (0, 0, 0);
        let mut shown = Vec::<(i64, i64, i64)>::new();
        for &[step, ready] in numbers.as_chunks::<2>().0 {
            source_ns += step * 10_000;
            ready_ns =
                (START + phase * iv / 8 + source_ns + ready * 10_000).max(ready_ns + 300_000);
            let screen = BeatScreen {
                vsync_ns: ready_ns / iv * iv,
                interval_ns: iv,
                lead_ns,
                taken_ns: taken,
            };
            let plan = hold.and_then(|hold| beat.plan(at_30(source_ns, ready_ns), screen, hold));
            taken = if let Some(plan) = plan {
                slots.claim(plan.vsync_ns, iv);
                plan.vsync_ns
            } else {
                slots
                    .plan(ready_ns, screen.vsync_ns, iv, lead_ns, Reserve::WhileNeeded)
                    .vsync_ns
            };
            let at = taken.max(first_vsync_ns(ready_ns, screen.vsync_ns, iv, NEEDED_NS));
            later += usize::from(at > taken);
            if shown.last().is_some_and(|last| last.1 >= at) {
                shown.pop();
            }
            shown.push((source_ns, at, ready_ns));
        }
        shown.drain(..120);
        let minutes = (shown[shown.len() - 1].0 - shown[0].0) as f64 / 60e9;
        let off = |two: &&[(i64, i64, i64)]| {
            ((two[1].1 - two[0].1) - (two[1].0 - two[0].0)).abs() > iv * 3 / 4
        };
        uneven += shown.windows(2).filter(off).count() as f64 / minutes / 8.0;
        let wait: i64 = shown.iter().map(|picture| picture.1 - picture.2).sum();
        wait_ms += wait as f64 / shown.len() as f64 / 8e6;
    }
    (uneven, wait_ms, later)
}

#[test]
fn recorded_arrivals_of_two_devices_get_steadier_for_a_few_ms() {
    // On the handheld's own screen (59.92 Hz) the rule that went by single late pictures left 0.55 of the uneven
    // pictures of today in Lowest latency, with the TV's arrivals 0.76; Balanced waited 10 and 13 ms longer.
    for ((name, arrivals), own) in ARRIVALS.into_iter().zip([0.5, 0.735]) {
        for (hz, part) in [(59.92, own), (60.0, 0.85), (60.05, 0.85)] {
            let today = replay(arrivals, hz, None, DEADLINE_NS);
            for hold in [Hold::Firm, Hold::Gentle] {
                let run = replay(arrivals, hz, Some(hold), WITH_HANDOFF_NS);
                let short = replay(arrivals, hz, Some(hold), DEADLINE_NS);
                eprintln!(
                    "{name} {hz} Hz {hold:?}: today {today:?} {run:?} without the hand-over {short:?}"
                );
                assert!(run.0 < today.0 * part, "{name} {hz} {hold:?}: {run:?}");
                assert!(run.1 - today.1 < 6.5, "{name} {hz} {hold:?}: {run:?}");
                // Without the hand-over, pictures come later than planned, which costs evenness on the handheld.
                assert!(short.2 > 50, "{name} {hz} {hold:?}: {short:?}");
                if name == "handheld" {
                    assert!(run.0 < short.0 * 0.9, "{hz} {hold:?}: {run:?} {short:?}");
                }
            }
        }
    }
}

#[test]
fn an_uneven_emulator_at_30_fps_on_a_60_hz_pc_gets_steadier() {
    // Pictures 25 to 45 ms apart, moved onto the host screen's refreshes by its compositor.
    let case = Case {
        period_ms: |_, dice| (1000.0 / 30.0 + 2.0 * dice.normal()).clamp(25.0, 45.0),
        host_hz: 60.0,
        late_per_mille: 5.0,
        ..STEADY_30
    };
    for hz in [60.0, 120.0] {
        let case = Case { hz, ..case };
        let (today, _) = sweep(case, None);
        let (firm, _) = sweep(case, Some(Hold::Firm));
        eprintln!("{hz} Hz: today {today:?}\n  firm {firm:?}");
        assert!(firm.uneven <= today.uneven, "{hz} Hz: {firm:?} {today:?}");
        assert!(firm.lost <= today.lost, "{hz} Hz: {firm:?} {today:?}");
        assert!(firm.wait_ms - today.wait_ms < 500.0 / hz, "{hz} Hz");
        // Now and then, not back and forth: once in five seconds at most.
        assert!(firm.switches <= 16, "{hz} Hz: {firm:?}");
    }
}

#[test]
fn everything_else_is_left_to_the_callers_rule() {
    let swing: Pattern = |at, dice| 1000.0 / swing_fps(at, 7000.0) + 0.5 * dice.normal();
    let steps: Pattern = |at, _| {
        if (at / 1500.0) as i64 % 2 == 0 {
            1000.0 / 60.0
        } else {
            1000.0 / 45.0
        }
    };
    let pointer: Pattern = |_, dice| 8.0 + 60.0 * dice.unit();
    let cases: [(&str, f64, f64, Pattern); 12] = [
        ("60 in 60 on 60", 60.0, 60.0, |_, _| 1000.0 / 60.0),
        ("59.94 in 60 on 120", 120.0, 60.0, |_, _| 1000.0 / 59.94),
        ("120 in 120 on 120", 120.0, 120.0, |_, _| 1000.0 / 120.0),
        ("40 on 60", 60.0, 60.0, |_, _| 1000.0 / 40.0),
        ("50 on 60", 60.0, 60.0, |_, _| 1000.0 / 50.0),
        ("45 on 120", 120.0, 60.0, |_, _| 1000.0 / 45.0),
        ("swinging on 60", 60.0, 60.0, swing),
        ("swinging on 90", 90.0, 90.0, swing),
        ("swinging on 120", 120.0, 60.0, swing),
        ("swinging on 144", 144.0, 60.0, swing),
        ("60 and 45 in turn on 120", 120.0, 60.0, steps),
        ("a pointer on the desktop", 60.0, 60.0, pointer),
    ];
    for (name, hz, stream_fps, period_ms) in cases {
        let case = Case {
            hz,
            stream_fps,
            period_ms,
            ..STEADY_30
        };
        let (run, _) = sweep(case, Some(Hold::Firm));
        assert_eq!(run.switches, 0, "{name}: {run:?}");
    }
}

#[test]
fn a_slow_swing_is_followed_only_where_it_rests_and_never_gets_worse() {
    let quarter_minute: Pattern = |at, dice| 1000.0 / swing_fps(at, 15_000.0) + 0.5 * dice.normal();
    let slower: Pattern = |at, dice| 1000.0 / swing_fps(at, 40_000.0) + 0.5 * dice.normal();
    for (hz, stream_fps) in [(60.0, 60.0), (90.0, 90.0), (120.0, 60.0), (144.0, 60.0)] {
        for period_ms in [quarter_minute, slower] {
            let case = Case {
                hz,
                stream_fps,
                period_ms,
                ..STEADY_30
            };
            let (today, _) = sweep(case, None);
            for hold in [Hold::Firm, Hold::Gentle] {
                let (run, _) = sweep(case, Some(hold));
                eprintln!("{hz} Hz {hold:?}: today {today:?}\n  {run:?}");
                assert!(run.uneven <= today.uneven * 1.02, "{hz} Hz: {run:?}");
                assert!(run.wait_ms < today.wait_ms + 0.5, "{hz} Hz: {run:?}");
                assert!(run.lost <= today.lost, "{hz} Hz: {run:?}");
                assert!(run.followed < 0.15, "{hz} Hz: {run:?}");
            }
        }
    }
}

/// 30 fps menus and 60 fps play in turn: letting go of a held picture costs one picture at most.
#[test]
fn speeding_up_loses_no_more_pictures_than_today() {
    let turns: Pattern = |at, _| {
        if (at / 5000.0) as i64 % 2 == 0 {
            1000.0 / 30.0
        } else {
            1000.0 / 60.0
        }
    };
    let case = Case {
        period_ms: turns,
        ..STEADY_30
    };
    let (today, _) = sweep(case, None);
    for hold in [Hold::Firm, Hold::Gentle] {
        let (run, _) = sweep(case, Some(hold));
        eprintln!("{hold:?}: today {today:?}\n  {run:?}");
        assert!(run.followed > 0.05, "{run:?}");
        // Four changes a run; the rest is today's own share at 60 fps on 60 Hz.
        assert!(run.lost <= today.lost + 4 * PHASES as u32, "{run:?}");
        assert!(run.uneven < today.uneven, "{run:?}");
    }
}

/// A beat that follows 30 fps on 60 Hz, and the next picture's host and ready time.
fn following() -> (SourceBeat, i64, i64) {
    let mut beat = SourceBeat::new();
    let (mut source, mut ready) = (0, START + 2 * MS);
    for at in 0..120 {
        let plan = beat.plan(at_30(source, ready), SCREEN_60, Hold::Firm);
        assert_eq!(plan.is_some(), at + 1 >= LONG, "{at}");
        source += 2 * SCREEN_60.interval_ns;
        ready += 2 * SCREEN_60.interval_ns;
    }
    (beat, source, ready)
}

const SCREEN_60: BeatScreen = BeatScreen {
    vsync_ns: START,
    interval_ns: 16_666_667,
    lead_ns: 10 * MS,
    taken_ns: 0,
};

fn at_30(source_ns: i64, ready_ns: i64) -> BeatPicture {
    BeatPicture {
        source_ns,
        ready_ns,
        stream_interval_ns: 16_666_667,
    }
}

#[test]
fn a_faster_game_ends_the_rhythm_at_once() {
    let (mut beat, mut source, mut ready) = following();
    // Back to 60 fps: the first picture after half the time is off the line already.
    source -= SCREEN_60.interval_ns;
    ready -= SCREEN_60.interval_ns;
    for _ in 0..200 {
        assert_eq!(beat.plan(at_30(source, ready), SCREEN_60, Hold::Firm), None);
        source += SCREEN_60.interval_ns;
        ready += SCREEN_60.interval_ns;
    }
}

#[test]
fn a_hitch_is_forgotten_after_eight_pictures() {
    let (mut beat, mut source, mut ready) = following();
    source += 400 * MS;
    ready += 400 * MS;
    let mut without = 0;
    while beat
        .plan(at_30(source, ready), SCREEN_60, Hold::Firm)
        .is_none()
    {
        without += 1;
        source += 2 * SCREEN_60.interval_ns;
        ready += 2 * SCREEN_60.interval_ns;
        assert!(without < 20);
    }
    assert_eq!(without, 7);
    // Again within five seconds: no steady game, all of it from the start.
    let mut twice = beat.clone();
    let (mut late, mut later) = (source + 400 * MS, ready + 400 * MS);
    for at in 0..LONG {
        let plan = twice.plan(at_30(late, later), SCREEN_60, Hold::Firm);
        assert_eq!(plan.is_some(), at + 1 == LONG, "{at}");
        late += 2 * SCREEN_60.interval_ns;
        later += 2 * SCREEN_60.interval_ns;
    }
    // A picture the host left out does not end it.
    source += 4 * SCREEN_60.interval_ns;
    ready += 4 * SCREEN_60.interval_ns;
    let plan = beat.plan(at_30(source, ready), SCREEN_60, Hold::Firm);
    assert!(plan.is_some_and(|plan| plan.hold_ns == 0));
}

#[test]
fn a_burst_after_a_stall_is_not_queued_up() {
    let (mut beat, mut source, ready) = following();
    let stalled = ready + 100 * MS;
    let mut last = 0;
    for at in 0..4 {
        let ready = stalled + at * MS / 2;
        let plan = beat
            .plan(at_30(source, ready), SCREEN_60, Hold::Firm)
            .unwrap();
        assert!(plan.hold_ns <= SCREEN_60.interval_ns);
        assert!(plan.vsync_ns >= last);
        last = plan.vsync_ns;
        source += 2 * SCREEN_60.interval_ns;
    }
}

#[test]
fn a_stall_moves_the_rhythm_there_and_back_once() {
    let iv = SCREEN_60.interval_ns;
    for (stall_ms, hold) in [(200, Hold::Firm), (300, Hold::Firm), (300, Hold::Gentle)] {
        let (mut beat, mut source, mut on_time) = following();
        let (until, mut ready, mut changes) = (on_time + stall_ms * MS, 0, Vec::new());
        for _ in 0..90 {
            // What the stall held up comes at once, then all is as before.
            ready = on_time.max(until).max(ready + 300_000);
            let before = beat.beat_ns;
            beat.plan(at_30(source, ready), SCREEN_60, hold).unwrap();
            let refreshes = (beat.beat_ns - before + iv / 2) / iv;
            if refreshes != 2 {
                changes.push(refreshes - 2);
            }
            source += 2 * iv;
            on_time += 2 * iv;
        }
        assert_eq!(changes, [1, -1], "{stall_ms} ms, {hold:?}");
    }
}

#[test]
fn a_new_screen_mode_or_nonsense_starts_over() {
    let (mut beat, source, ready) = following();
    assert!(beat.follows() && beat.planned() == 25);
    let other = BeatScreen {
        interval_ns: 8_333_333,
        ..SCREEN_60
    };
    assert_eq!(beat.plan(at_30(source, ready), other, Hold::Firm), None);
    for (picture, screen) in [
        (at_30(-1, ready), SCREEN_60),
        (at_30(source, 0), SCREEN_60),
        (at_30(source, i64::MAX), SCREEN_60),
        (
            at_30(source, ready),
            BeatScreen {
                interval_ns: 0,
                ..SCREEN_60
            },
        ),
        (
            at_30(source, ready),
            BeatScreen {
                lead_ns: -1,
                ..SCREEN_60
            },
        ),
    ] {
        let (mut beat, _, _) = following();
        assert_eq!(beat.plan(picture, screen, Hold::Firm), None);
        assert!(!beat.follows());
    }
}
