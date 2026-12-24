//! The rhythm against a model of a game, the way to the client and a screen: the compositor takes the newest picture
//! due before each refresh. What counts is how long the game's pictures stay on the screen.

use super::*;
use crate::video_pacing::{RefreshSlots, Reserve};

const MS: i64 = 1_000_000;
const START: i64 = 1_000_000 * MS;
const PHASES: u32 = 16;
/// Whether it is Lowest latency. Each with the pacing modes' own rule beside it: one picture per refresh, and Lowest
/// latency's release at once.
const BOTH: [bool; 2] = [false, true];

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
    /// How fast the client's clock runs against the host's: at 100 ppm a game passes through 6 ms of the refresh a minute.
    clock: f64,
    jitter_ms: f64,
    /// Pictures in a thousand that Wi-Fi delivers up to 20 ms late.
    late_per_mille: f64,
    /// Every 5 s nothing arrives for 40 to 120 ms, then all of it at once, as with a router that listens for others.
    stalls: bool,
    /// What the rhythm reckons with for the hand-over, and what the screen really needs of it: the caller's own rule
    /// doesn't know of that, and a picture that comes too late for its refresh is seen at the next one.
    handoff_ms: f64,
    needs_ms: f64,
}

const STEADY_30: Case = Case {
    hz: 60.0,
    stream_fps: 60.0,
    period_ms: |_, _| 1000.0 / 30.0,
    host_hz: 0.0,
    clock: 1.0001,
    jitter_ms: 1.0,
    late_per_mille: 0.0,
    stalls: false,
    handoff_ms: 0.0,
    needs_ms: 0.0,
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

/// Pictures as (host time, ready time). The place in the refresh they arrive at counts in [`PHASES`].
fn pictures(case: Case, phase: f64, seconds: f64) -> Vec<(i64, i64)> {
    let mut dice = Dice(11 + phase as u64);
    let iv = 1e9 / case.hz;
    let (mut game, mut out, mut last) = (0.0, Vec::<(i64, i64)>::new(), 0);
    let mut stall = (5_000.0, 5_080.0);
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
        let mut arrival = host * case.clock + 8.0 + case.jitter_ms * dice.normal() + late;
        if case.stalls && arrival > stall.0 {
            arrival = arrival.max(stall.1);
            if arrival > stall.1 {
                let from = stall.0 + 5_020.0;
                stall = (from, from + 40.0 + 80.0 * dice.unit());
            }
        }
        let ready = START + (phase * iv / f64::from(PHASES)) as i64 + (arrival * 1e6) as i64;
        last = ready.max(last + 300_000);
        out.push((host_ns, last));
    }
    out
}

/// The refresh of a picture by the caller's own rule.
fn own_rule(latency: bool, slots: &mut RefreshSlots, ready_ns: i64, screen: BeatScreen) -> i64 {
    let (vsync, iv, lead) = (screen.vsync_ns, screen.interval_ns, screen.lead_ns);
    if latency {
        first_vsync_ns(ready_ns, vsync, iv, lead).max(screen.taken_ns)
    } else {
        slots
            .plan(ready_ns, vsync, iv, lead, Reserve::WhileNeeded)
            .vsync_ns
    }
}

/// Runs the pictures through the rhythm with the caller's own rule beside it, or through that rule alone.
fn run(case: Case, phase: f64, latency: bool, rhythm: bool) -> Outcome {
    let seconds = 40.0;
    let iv = (1e9 / case.hz) as i64;
    let lead = iv * 6 / 10;
    let mut beat = SourceBeat::new();
    let mut slots = RefreshSlots::new();
    let mut out = Outcome::default();
    let (mut shown, mut taken, mut before) = (Vec::<(i64, i64, i64)>::new(), 0, false);
    let mut kept = None;
    let all = pictures(case, phase, seconds);
    for &(source_ns, ready_ns) in &all {
        let screen = BeatScreen {
            vsync_ns: ready_ns / iv * iv,
            interval_ns: iv,
            lead_ns: lead,
            handoff_ns: (case.handoff_ms * 1e6) as i64,
            taken_ns: taken,
        };
        let picture = BeatPicture {
            source_ns,
            ready_ns,
            stream_interval_ns: (1e9 / case.stream_fps) as i64,
        };
        let plan = rhythm
            .then(|| beat.plan(picture, screen, latency))
            .flatten();
        let vsync = if let Some(plan) = plan {
            out.longest_hold = out.longest_hold.max(plan.hold_ns);
            out.followed += 1.0 / all.len() as f64;
            assert!(plan.vsync_ns >= taken && plan.vsync_ns - lead > ready_ns);
            let at = (source_ns, beat.beat_ns);
            if let Some((source, refresh)) = kept.replace(at) {
                let refreshes = |ns: i64| (ns as f64 / iv as f64).round();
                let moved = refreshes(at.1 - refresh) != refreshes(at.0 - source);
                out.changes += f64::from(moved) * 60.0 / seconds;
            }
            slots.claim(plan.vsync_ns, iv);
            plan.vsync_ns
        } else {
            kept = None;
            own_rule(latency, &mut slots, ready_ns, screen)
        };
        out.switches += u32::from(plan.is_some() != before);
        before = plan.is_some();
        taken = vsync;
        let needed = lead + (case.needs_ms * 1e6) as i64;
        let seen = vsync.max(first_vsync_ns(ready_ns, screen.vsync_ns, iv, needed));
        if shown.last().is_some_and(|last| last.1 >= seen) {
            shown.pop();
            out.lost += 1;
        }
        shown.push((source_ns, seen, ready_ns));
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
fn sweep(case: Case, latency: bool, rhythm: bool) -> (Outcome, f64) {
    let all: Vec<_> = (0..PHASES)
        .map(|phase| run(case, f64::from(phase), latency, rhythm))
        .collect();
    let mean = |of: fn(&Outcome) -> f64| all.iter().map(of).sum::<f64>() / f64::from(PHASES);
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
        for latency in BOTH {
            let (today, _) = sweep(case, latency, false);
            let (run, worst) = sweep(case, latency, true);
            eprintln!("{name} latency {latency}: today {today:?}\n  {run:?} worst wait {worst:.1}");
            // The caller's own rule alone alternates: this is what the rhythm is for. Lowest latency doesn't wait for it
            // all the time where that costs more than its limit.
            let left = if latency { 0.6 } else { 0.25 };
            assert!(today.uneven > 60.0, "{name}: {today:?}");
            assert!(run.uneven < today.uneven * left, "{name}: {run:?}");
            assert!(run.wait_ms - today.wait_ms < refresh_ms / 2.0, "{name}");
            assert!(run.followed > 0.85 && run.switches == 1, "{name}: {run:?}");
            assert!(run.lost <= today.lost, "{name}: {run:?} {today:?}");
            assert!(run.longest_hold <= (1e9 / hz) as i64, "{name}: {run:?}");
            // No place in the refresh costs more than the share, on top of the wait for the first refresh.
            let most = SHARE.0 as f64 / SHARE.1 as f64 * refresh_ms;
            assert!(worst < 1.6 * refresh_ms + 0.5 + most, "{name}: {worst}");
        }
    }
}

/// A game that stays at one place in the refresh, whichever it is, shows no more than 4 ms later on average with Lowest
/// latency than without the rhythm, and no less evenly: also on a screen that doesn't need the time the rhythm adds for
/// the hand-over, where pictures within it are even without waiting. A picture nobody saw counts as two uneven ones,
/// itself and the one that stayed in its place. The rhythm may move there and back once when the 4 ms run out.
#[test]
fn with_lowest_latency_no_place_in_the_refresh_gets_worse_or_costs_more_than_its_limit() {
    // The first 120 of the pictures don't count, and what may be used up ahead comes on top.
    let all = 40.0 * 30.0;
    let most = 4.0 * (all - LONG as f64 + LATENCY.over as f64) / (all - 120.0);
    let mut dearest_of_all = 0.0_f64;
    for (needs_ms, jitter_ms) in [0.0, 1.4]
        .into_iter()
        .flat_map(|needs_ms| [0.3, 1.0, 3.0].map(|jitter_ms| (needs_ms, jitter_ms)))
    {
        let case = Case {
            clock: 1.0,
            handoff_ms: 1.7,
            needs_ms,
            jitter_ms,
            late_per_mille: 5.0,
            ..STEADY_30
        };
        let uneven = |run: &Outcome| run.uneven + f64::from(2 * run.lost) * 60.0 / 40.0;
        let (mut dearest, mut worst) = (0.0_f64, f64::MIN);
        for place in 0..4 * PHASES {
            let phase = f64::from(place) / 4.0;
            let (today, kept) = (run(case, phase, true, false), run(case, phase, true, true));
            dearest = dearest.max(kept.wait_ms - today.wait_ms);
            worst = worst.max(uneven(&kept) - uneven(&today));
        }
        let what = format!("needs {needs_ms} of 1.7 ms, jitter {jitter_ms} ms");
        eprintln!("{what}: {dearest:.2} ms, {most:.2} allowed; uneven {worst:+.1} a minute");
        assert!(dearest < most, "{what}: {dearest:.2}");
        assert!(worst <= 6.0, "{what}: {worst:.1}");
        dearest_of_all = dearest_of_all.max(dearest);
    }
    assert!(dearest_of_all > 4.0, "the dearest places are among them");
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
        for latency in BOTH {
            let (today, _) = sweep(case, latency, false);
            let (run, _) = sweep(case, latency, true);
            eprintln!("{hz} Hz latency {latency}: today {today:?}\n  {run:?}");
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
/// What Android names there.
const DEADLINE_NS: i64 = 15_800_000;
/// What the rhythm adds for the hand-over there.
const HANDOFF_NS: i64 = 1_530_000;

/// Uneven pictures a minute, wait and pictures shown later than planned, on a screen that needs [`NEEDED_NS`]: with the
/// rhythm, which adds so much for the hand-over, or without it.
fn replay(arrivals: &str, hz: f64, latency: bool, handoff_ns: Option<i64>) -> (f64, f64, usize) {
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
                lead_ns: DEADLINE_NS,
                handoff_ns: handoff_ns.unwrap_or(0),
                taken_ns: taken,
            };
            let picture = at_30(source_ns, ready_ns);
            let plan = handoff_ns.and_then(|_| beat.plan(picture, screen, latency));
            taken = if let Some(plan) = plan {
                slots.claim(plan.vsync_ns, iv);
                plan.vsync_ns
            } else {
                own_rule(latency, &mut slots, ready_ns, screen)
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
        // At the screen's very rate a game stays at one place in the refresh, and Lowest latency soon stops waiting there:
        // the hand-over saves less then.
        for (hz, part, less) in [(59.92, own, 0.9), (60.0, 0.85, 0.95), (60.05, 0.85, 0.9)] {
            for latency in BOTH {
                let today = replay(arrivals, hz, latency, None);
                let run = replay(arrivals, hz, latency, Some(HANDOFF_NS));
                let short = replay(arrivals, hz, latency, Some(0));
                eprintln!(
                    "{name} {hz} Hz latency {latency}: today {today:?} {run:?} without the hand-over {short:?}"
                );
                assert!(run.0 < today.0 * part, "{name} {hz} {latency}: {run:?}");
                let wait = if latency { 4.0 } else { 6.5 };
                assert!(run.1 - today.1 < wait, "{name} {hz} {latency}: {run:?}");
                // Without the hand-over, pictures come later than planned, which costs evenness on the handheld.
                assert!(short.2 > 50, "{name} {hz} {latency}: {short:?}");
                if name == "handheld" {
                    let part = if latency { less } else { 0.9 };
                    assert!(run.0 < short.0 * part, "{hz} {latency}: {run:?} {short:?}");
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
        for latency in BOTH {
            let (today, _) = sweep(case, latency, false);
            let (run, _) = sweep(case, latency, true);
            eprintln!("{hz} Hz latency {latency}: today {today:?}\n  {run:?}");
            assert!(run.uneven <= today.uneven, "{hz} Hz: {run:?} {today:?}");
            assert!(run.lost <= today.lost, "{hz} Hz: {run:?} {today:?}");
            assert!(run.wait_ms - today.wait_ms < 500.0 / hz, "{hz} Hz");
            // Now and then, not back and forth: once in five seconds at most.
            assert!(run.switches <= 16, "{hz} Hz: {run:?}");
        }
    }
}

/// The game's own limiter at 30 fps and a PC screen at 119.92 Hz (measured) drift apart: a picture moves to the PC's
/// next refresh every 12 s, and some go to and fro before.
#[test]
fn with_lowest_latency_a_limited_game_on_a_120_hz_pc_keeps_its_rhythm() {
    let case = Case {
        period_ms: |_, dice| 1000.0 / 30.0 + 0.1 * dice.normal(),
        host_hz: 119.92,
        jitter_ms: 0.5,
        ..STEADY_30
    };
    let (today, _) = sweep(case, true, false);
    let (run, _) = sweep(case, true, true);
    eprintln!("today {today:?}\n  {run:?}");
    assert!(run.followed > 0.88 && run.switches <= 5, "{run:?}");
    assert!(run.uneven < today.uneven / 2.0, "{run:?} {today:?}");
    assert!(run.wait_ms - today.wait_ms < 4.0, "{run:?} {today:?}");
    assert!(run.lost <= today.lost, "{run:?} {today:?}");
}

/// Even for 10 s, then steps of 25, 42 and 33 ms, as emulators have them.
#[test]
fn a_game_that_turns_uneven_is_no_worse_off_than_without_the_rhythm() {
    let turns: Pattern = |at, _| match (at + 1.0) % 100.0 {
        _ if at < 10_000.0 => 1000.0 / 30.0,
        past if past < 20.0 => 25.0,
        past if past < 60.0 => 125.0 / 3.0,
        _ => 1000.0 / 30.0,
    };
    let case = Case {
        period_ms: turns,
        ..STEADY_30
    };
    for latency in BOTH {
        let (today, _) = sweep(case, latency, false);
        let (run, _) = sweep(case, latency, true);
        eprintln!("latency {latency}: today {today:?}\n  {run:?}");
        assert!(run.followed > 0.1, "{latency}: {run:?}");
        assert!(run.uneven <= today.uneven, "{latency}: {run:?} {today:?}");
        assert!(
            run.wait_ms - today.wait_ms < 4.0,
            "{latency}: {run:?} {today:?}"
        );
        assert!(run.lost <= today.lost, "{latency}: {run:?} {today:?}");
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
        let (run, _) = sweep(case, false, true);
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
            for latency in BOTH {
                let (today, _) = sweep(case, latency, false);
                let (run, _) = sweep(case, latency, true);
                eprintln!("{hz} Hz latency {latency}: today {today:?}\n  {run:?}");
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
    for latency in BOTH {
        let (today, _) = sweep(case, latency, false);
        let (run, _) = sweep(case, latency, true);
        eprintln!("latency {latency}: today {today:?}\n  {run:?}");
        assert!(run.followed > 0.05, "{run:?}");
        // Four changes a run; the rest is today's own share at 60 fps on 60 Hz.
        assert!(run.lost <= today.lost + 4 * PHASES, "{run:?}");
        assert!(run.uneven < today.uneven, "{run:?}");
    }
}

/// A beat that follows 30 fps on 60 Hz, and the next picture's host and ready time.
fn following() -> (SourceBeat, i64, i64) {
    let mut beat = SourceBeat::new();
    let (mut source, mut ready) = (0, START + 2 * MS);
    for at in 0..120 {
        let plan = beat.plan(at_30(source, ready), SCREEN_60, false);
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
    handoff_ns: 0,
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
    for latency in BOTH {
        let (mut beat, mut source, mut ready) = following();
        // Back to 60 fps: the first picture after half the time is off the line already.
        source -= SCREEN_60.interval_ns;
        ready -= SCREEN_60.interval_ns;
        for _ in 0..200 {
            assert_eq!(beat.plan(at_30(source, ready), SCREEN_60, latency), None);
            source += SCREEN_60.interval_ns;
            ready += SCREEN_60.interval_ns;
        }
    }
}

/// How far the pictures' times may be off the line one after the other, and how many of them stay in the rhythm: in the
/// other modes, where the PC fills up what is uneven, and with Lowest latency, which a step by one refresh of a 120 Hz PC
/// screen (8.3 ms) doesn't end.
#[test]
fn a_picture_too_far_off_the_line_ends_the_rhythm() {
    let cases: [(&[i64], [usize; 2]); 4] = [
        (&[6_500_000], [1, 1]),
        (&[8_340_000], [0, 1]),
        (&[5 * MS, 5 * MS], [1, 1]),
        (&[8_340_000, 8_340_000], [0, 1]),
    ];
    for (off, stay) in cases {
        for (latency, stay) in BOTH.into_iter().zip(stay) {
            let (mut beat, mut source, mut ready) = following();
            let followed = off.iter().take_while(|&&off| {
                source += off;
                ready += off;
                let plan = beat.plan(at_30(source, ready), SCREEN_60, latency);
                source += 2 * SCREEN_60.interval_ns;
                ready += 2 * SCREEN_60.interval_ns;
                plan.is_some()
            });
            assert_eq!(followed.count(), stay, "{off:?}, {latency}");
        }
    }
}

#[test]
fn a_hitch_is_forgotten_after_eight_pictures() {
    let (mut beat, mut source, mut ready) = following();
    source += 400 * MS;
    ready += 400 * MS;
    let mut without = 0;
    while beat.plan(at_30(source, ready), SCREEN_60, false).is_none() {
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
        let plan = twice.plan(at_30(late, later), SCREEN_60, false);
        assert_eq!(plan.is_some(), at + 1 == LONG, "{at}");
        late += 2 * SCREEN_60.interval_ns;
        later += 2 * SCREEN_60.interval_ns;
    }
    // A picture the host left out does not end it.
    source += 4 * SCREEN_60.interval_ns;
    ready += 4 * SCREEN_60.interval_ns;
    let plan = beat.plan(at_30(source, ready), SCREEN_60, false);
    assert!(plan.is_some_and(|plan| plan.hold_ns == 0));
}

#[test]
fn a_burst_after_a_stall_is_not_queued_up() {
    // Four pictures that arrive together: how many refreshes after the first one's each has its own.
    for (latency, refreshes) in [(false, [0, 1, 1, 1]), (true, [0; 4])] {
        let (mut beat, mut source, ready) = following();
        let stalled = ready + 100 * MS;
        let mut first = 0;
        for (at, refreshes) in (0..).zip(refreshes) {
            let picture = at_30(source, stalled + at * MS / 2);
            let plan = beat.plan(picture, SCREEN_60, latency).unwrap();
            assert!(plan.hold_ns <= SCREEN_60.interval_ns);
            if at == 0 {
                first = plan.vsync_ns;
            }
            let own = first + refreshes * SCREEN_60.interval_ns;
            assert_eq!(plan.vsync_ns, own, "{latency}, picture {at}");
            source += 2 * SCREEN_60.interval_ns;
        }
    }
}

/// Lowest latency shows the newest picture after a stall. The rhythm must not make its many short stalls worse than they
/// are without it, as it did when each picture held up got a refresh of its own.
#[test]
fn stalls_get_no_worse_where_the_newest_picture_is_seen() {
    let case = Case {
        jitter_ms: 0.2,
        stalls: true,
        ..STEADY_30
    };
    let (today, _) = sweep(case, true, false);
    let (newest, _) = sweep(case, true, true);
    let (each, _) = sweep(case, false, true);
    eprintln!("today {today:?}\n  newest {newest:?}\n  each {each:?}");
    assert!(newest.uneven <= today.uneven, "{newest:?} {today:?}");
    assert!(newest.lost <= today.lost, "{newest:?} {today:?}");
    assert!(newest.wait_ms - today.wait_ms < 2.0, "{newest:?} {today:?}");
    assert!(each.uneven > newest.uneven * 1.5, "{each:?} {newest:?}");
}

#[test]
fn a_stall_moves_the_rhythm_there_and_back_once() {
    let iv = SCREEN_60.interval_ns;
    // Lowest latency doesn't move it for the six pictures that 200 ms hold up.
    let there_and_back: &[i64] = &[1, -1];
    for (stall_ms, latency, moves) in [
        (200, false, there_and_back),
        (300, false, there_and_back),
        (200, true, &[]),
        (300, true, there_and_back),
    ] {
        let (mut beat, mut source, mut on_time) = following();
        let (until, mut ready, mut changes) = (on_time + stall_ms * MS, 0, Vec::new());
        for _ in 0..90 {
            // What the stall held up comes at once, then all is as before.
            ready = on_time.max(until).max(ready + 300_000);
            let before = beat.beat_ns;
            beat.plan(at_30(source, ready), SCREEN_60, latency).unwrap();
            let refreshes = (beat.beat_ns - before + iv / 2) / iv;
            if refreshes != 2 {
                changes.push(refreshes - 2);
            }
            source += 2 * iv;
            on_time += 2 * iv;
        }
        assert_eq!(changes, moves, "{stall_ms} ms, {latency}");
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
    assert_eq!(beat.plan(at_30(source, ready), other, false), None);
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
        (
            at_30(source, ready),
            BeatScreen {
                handoff_ns: -1,
                ..SCREEN_60
            },
        ),
    ] {
        let (mut beat, _, _) = following();
        assert_eq!(beat.plan(picture, screen, false), None);
        assert!(!beat.follows());
    }
}

/// Pictures that are ready before the last moment for a refresh, within the hand-over before it and after it in turn, and
/// a rhythm that starts over every 8 s: what waiting may cost doesn't come back with that, and each wait counts from the
/// refresh the picture would get without the rhythm.
#[test]
fn starting_over_again_and_again_costs_no_more_than_the_limit() {
    let iv = SCREEN_60.interval_ns;
    let screen = BeatScreen {
        handoff_ns: 1_700_000,
        ..SCREEN_60
    };
    let mut beat = SourceBeat::new();
    let (mut waited, mut later) = (0, 0);
    for at in 0..3_600 {
        if at % 240 == 0 {
            beat.reset();
        }
        let source = i64::from(at) * 2 * iv;
        let off = [-2_700_000, -800_000, 1_000_000][at as usize % 3];
        let ready = START + source + iv - screen.lead_ns + off;
        if let Some(plan) = beat.plan(at_30(source, ready), screen, true) {
            let own = first_vsync_ns(ready, START, iv, screen.lead_ns);
            assert_eq!(plan.hold_ns, plan.vsync_ns - own, "{at}");
            waited += plan.hold_ns;
            later += i64::from(plan.hold_ns > 0);
        }
    }
    let planned = beat.planned();
    eprintln!("{later} of {planned} waited, {} ms in all", waited / MS);
    assert!(planned == 15 * (240 - 95) && later == beat.held() && later > planned / 5);
    assert!(waited <= LATENCY.most_ns * (planned + LATENCY.over));
}
