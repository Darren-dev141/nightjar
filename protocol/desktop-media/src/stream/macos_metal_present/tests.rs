//! `OneWaiting`, alone and in a simulated Mac display around the real decision code: the skip rule
//! (`SkippedPicture`), the client's phase reports (`Phase`) and the PC's phase lock (`PhaseLock`).
//!
//! The display and the arrivals are a model, so its numbers compare two ways of presenting. They
//! are no measurement of a Mac.

use std::time::Duration;

use rubylight_protocol::phase_lock::PhaseLock;

use super::{OneWaiting, PRESENT_LEAD_US, Turn};
use crate::config::FramePacing;
use crate::stream::phase::{Phase, aimed};
use crate::stream::present::{
    PacingMode, REFUSED_HOLD, SkippedPicture, phase_lock_aim_us, skips_instead_of_waiting,
    take_over_kept,
};

const HOLD: Option<Duration> = Some(REFUSED_HOLD);
/// A refresh at 1 s and 60 Hz.
const AT_60: (i64, i64) = (1_000_000, 16_666_667);

#[test]
fn of_a_burst_within_one_refresh_only_the_first_picture_is_presented() {
    let mut one = OneWaiting::default();
    assert_eq!(one.turn(1_001_000, HOLD), Turn::Now, "nothing waits yet");
    one.presented(1_001_000, AT_60);
    // It shows at the refresh 16.667 ms after the first.
    assert_eq!(one.turn(1_003_000, HOLD), Turn::NextPicture);
    assert_eq!(one.turn(1_004_500, HOLD), Turn::NextPicture);
    assert_eq!(
        one.turn(1_004_500, None),
        Turn::At(1_016_666),
        "one that waits its turn waits as long as that takes"
    );
    assert_eq!(
        one.turn(1_012_000, HOLD),
        Turn::At(1_016_666),
        "within its hold"
    );
    assert_eq!(one.turn(1_016_666, HOLD), Turn::Now, "it is on the screen");
}

#[test]
fn a_picture_presented_too_late_for_a_refresh_waits_for_the_one_after() {
    let mut one = OneWaiting::default();
    one.presented(1_016_666 - PRESENT_LEAD_US as u64 + 100, AT_60);
    assert_eq!(one.turn(1_020_000, None), Turn::At(1_033_333));
    let mut quick = OneWaiting::new(1_000);
    quick.presented(1_016_666 - PRESENT_LEAD_US as u64 + 100, AT_60);
    assert_eq!(quick.turn(1_020_000, None), Turn::Now, "a run's own lead");
}

#[test]
fn a_queue_that_was_let_grow_is_waited_out_and_never_counts_past_metals_three_drawables() {
    let mut one = OneWaiting::default();
    for _ in 0..3 {
        one.presented(1_001_000, AT_60);
    }
    assert_eq!(one.turn(1_001_000, None), Turn::At(1_049_999));
    for _ in 0..20 {
        one.presented(1_001_000, AT_60);
    }
    assert_eq!(one.turn(1_001_000, None), Turn::At(1_049_999));
    one.restart();
    assert_eq!(one.turn(1_001_000, None), Turn::Now, "another display");
}

/// The display link's period is rounded and its times move by some microseconds: over an hour of
/// presents neither may add up to a wait.
#[test]
fn small_errors_of_the_refresh_times_do_not_add_up() {
    let mut one = OneWaiting::default();
    let period_ns = 8_333_333_i64;
    for picture in 0..432_000_i64 {
        let refresh_us = 1_000_000 + picture * period_ns / 1000;
        let wobble_us = [0, 40, -40, 15][(picture % 4) as usize];
        let issued_us = (refresh_us + 1_000) as u64;
        assert_eq!(one.turn(issued_us, HOLD), Turn::Now, "picture {picture}");
        // Reported a little longer than it is.
        one.presented(issued_us, (refresh_us + wobble_us, period_ns + 400));
    }
}

/// How the client presents.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Presents {
    /// Behind up to two others, as Metal queues them. The phase lock aims at the refresh.
    Queued,
    /// `OneWaiting`, the phase lock aimed at the refresh.
    OneAtRefresh,
    /// `OneWaiting`, the phase lock aimed at the deadline before the refresh.
    One,
}

#[derive(Clone, Copy, Debug)]
struct Setup {
    hz: f64,
    fps: f64,
    /// Whether a picture starts a pass of the loop, or waits for the display link's next one, as
    /// it did on iOS and tvOS.
    woken: bool,
    presents: Presents,
    /// How long before a refresh a present really has to go out.
    lead_us: u64,
    /// Median and sigma of the lognormal delay on the way, ms: a cable's or Wi-Fi's.
    jitter: (f64, f64),
}

const CABLE: (f64, f64) = (0.8, 0.5);
const WIFI: (f64, f64) = (2.0, 0.6);
/// From the picture's wake-up to its present.
const DRAW_US: u64 = 700;
/// Refresh times are whole microseconds here and in `OneWaiting`, so a picture may go out this
/// little before the refresh that shows the last one.
const ROUNDING_US: u64 = 2;
/// From a refresh to the display link's call.
const TICK_US: u64 = 300;
/// When the one stall of 50 ms ends. The lock has long settled by then.
const STALL_END_US: u64 = 30_000_000;
const END_US: u64 = 60_000_000;

struct Random(u64);

impl Random {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn normal(&mut self) -> f64 {
        let (a, b) = (self.unit().max(1e-12), self.unit());
        (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
    }
}

/// The PC: captures at its own rate, or as the phase lock asks once it has a report.
struct Pc {
    lock: PhaseLock,
    random: Random,
    setup: Setup,
    capture_ns: f64,
    last_ready_us: u64,
}

impl Pc {
    fn next_ready_us(&mut self) -> u64 {
        let nominal_ns = 1e9 / self.setup.fps;
        let refresh_ns = 1e9 / self.setup.hz;
        let spare = (self.setup.hz / self.setup.fps).round() - 1.0;
        let interval_ns = if self.lock.locked() {
            self.lock.next_interval_ns(nominal_ns as i64) as f64 + spare * refresh_ns
        } else {
            nominal_ns
        };
        // Its clock runs 40 ppm slow against the display's.
        self.capture_ns += interval_ns * 1.000_04;
        let (median, sigma) = self.setup.jitter;
        let late_ms = 5.0 + median * (sigma * self.random.normal()).exp();
        let mut ready_us = (self.capture_ns / 1e3 + late_ms * 1e3) as u64;
        if (STALL_END_US - 50_000..STALL_END_US).contains(&ready_us) {
            ready_us = STALL_END_US;
        }
        // What queued up comes 1.5 ms apart.
        self.last_ready_us = ready_us.max(self.last_ready_us + 1_500);
        self.last_ready_us
    }
}

#[derive(Clone, Copy, Debug)]
struct Shown {
    ready_us: u64,
    shown_us: u64,
}

#[derive(Debug, Default)]
struct Outcome {
    shown: Vec<Shown>,
    /// The most pictures in front of the display at once, the one just presented included.
    waiting: usize,
}

impl Outcome {
    fn part(&self, from_us: u64, to_us: u64) -> &[Shown] {
        let at = |us| self.shown.partition_point(|s| s.ready_us < us);
        &self.shown[at(from_us)..at(to_us)]
    }

    /// Mean time from decoded to on the screen, ms.
    fn delay_ms(&self, from_us: u64, to_us: u64) -> f64 {
        let part = self.part(from_us, to_us);
        let total: u64 = part.iter().map(|s| s.shown_us - s.ready_us).sum();
        total as f64 / part.len() as f64 / 1e3
    }

    /// Pictures not held for as many refreshes as the stream's rate asks for, in percent.
    fn uneven(&self, setup: Setup, from_us: u64, to_us: u64) -> f64 {
        let part = self.part(from_us, to_us);
        let per = (setup.hz / setup.fps).round();
        let uneven = part
            .windows(2)
            .filter(|pair| {
                let held_us = (pair[1].shown_us - pair[0].shown_us) as f64;
                (held_us * setup.hz / 1e6).round() != per
            })
            .count();
        uneven as f64 * 100.0 / (part.len() - 1) as f64
    }
}

#[derive(Clone, Copy)]
struct Picture {
    ready_us: u64,
    sampled: bool,
}

/// The render loop: a picture wakes it, or the display link does, and it takes the newest one.
fn simulate(setup: Setup) -> Outcome {
    let period_ns = (1e9 / setup.hz).round() as i64;
    let refresh_us = period_ns as u64 / 1000;
    let frame_us = (1e6 / setup.fps) as u64;
    let hz = setup.hz as f32;
    let refresh = |index: u64| index * period_ns as u64 / 1000;
    let refresh_from = |at_us: u64| (at_us * 1000).div_ceil(period_ns as u64);
    let one_waits = setup.presents != Presents::Queued;
    let skips = one_waits
        && skips_instead_of_waiting(PacingMode::Vsync, FramePacing::Latency, frame_us, hz);

    let mut pc = Pc {
        lock: PhaseLock::default(),
        random: Random(0x9E37_79B9_7F4A_7C15),
        setup,
        capture_ns: 3.1e6,
        last_ready_us: 0,
    };
    let mut phase = Phase::default();
    let mut skipped = SkippedPicture::new(REFUSED_HOLD);
    let mut one = OneWaiting::default();
    let mut kept = None;
    let mut next_us = pc.next_ready_us();
    let mut now_us = 0;
    let mut on_glass: Vec<u64> = Vec::new();
    let mut outcome = Outcome::default();
    loop {
        now_us = skipped
            .due_us()
            .map_or(next_us, |due| due.min(next_us))
            .max(now_us);
        if !setup.woken {
            now_us = refresh(refresh_from(now_us)) + TICK_US;
        }
        if now_us >= END_US {
            return outcome;
        }
        let mut newest = None;
        while next_us <= now_us {
            newest = Some(Picture {
                ready_us: next_us,
                sampled: false,
            });
            next_us = pc.next_ready_us();
        }
        let overdue = skipped.take_due(now_us);
        let (Some(mut picture), _) = take_over_kept(newest, &mut kept, overdue) else {
            continue;
        };
        let latch = (refresh(refresh_from(now_us) - 1) as i64, period_ns);
        if !std::mem::replace(&mut picture.sampled, true) {
            let aim_us = match setup.presents {
                Presents::Queued | Presents::OneAtRefresh => 0,
                Presents::One => {
                    phase_lock_aim_us(skips && !skipped.waits(), false, None, None, hz)
                }
            };
            let timing = aimed(Some(latch), aim_us);
            if let Some(report) = phase.sample(picture.ready_us, now_us, timing, 0) {
                pc.lock.on_report(&report);
            }
        }
        let presented = on_glass.len();
        if !one_waits && presented >= 3 {
            // `nextDrawable` blocks until the last picture but one replaces the one before it.
            now_us = now_us.max(refresh(on_glass[presented - 2]));
        }
        now_us += DRAW_US;
        if one_waits {
            let hold = (skips && !skipped.must_wait()).then(|| skipped.hold());
            match one.turn(now_us, hold) {
                Turn::Now => {}
                Turn::At(at_us) => now_us = at_us + 100,
                Turn::NextPicture => {
                    kept = Some(picture);
                    skipped.skipped(now_us, frame_us, refresh_us);
                    continue;
                }
            }
            one.presented(now_us, latch);
            skipped.shown();
        }
        let last = on_glass.last().map_or(0, |last| last + 1);
        on_glass.push(refresh_from(now_us + setup.lead_us).max(last));
        let waiting = on_glass
            .iter()
            .rev()
            .take_while(|&&index| refresh(index) > now_us + ROUNDING_US)
            .count();
        outcome.waiting = outcome.waiting.max(waiting);
        outcome.shown.push(Shown {
            ready_us: picture.ready_us,
            shown_us: refresh(on_glass[presented]),
        });
    }
}

/// A stream at the display's rate had no refresh to spare for the pictures a stall queued up, so
/// each picture after it waited behind two others for good.
#[test]
fn after_a_stall_the_delay_is_back_under_a_refresh_within_a_second() {
    let after_us = (STALL_END_US + 1_000_000, STALL_END_US + 6_000_000);
    for hz in [60.0, 120.0] {
        let refresh_ms = 1e3 / hz;
        for lead_us in [1_000, 2_000, 3_000] {
            let setup = Setup {
                hz,
                fps: hz,
                woken: true,
                presents: Presents::One,
                lead_us,
                jitter: CABLE,
            };
            let after = simulate(setup);
            let before = simulate(Setup {
                presents: Presents::Queued,
                ..setup
            });
            let (now_ms, before_ms) = (
                after.delay_ms(after_us.0, after_us.1),
                before.delay_ms(after_us.0, after_us.1),
            );
            println!(
                "{hz} on {hz} Hz, lead {lead_us} us: {before_ms:.1} ms queued ({} waiting), {now_ms:.1} ms ({} waiting), uneven {:.2}%",
                before.waiting,
                after.waiting,
                after.uneven(setup, 10_000_000, END_US),
            );
            assert!(now_ms < refresh_ms, "{setup:?}: {now_ms} ms");
            assert_eq!(after.waiting, 1, "{setup:?}");
            assert!(before_ms > 2.0 * refresh_ms, "{setup:?}: {before_ms} ms");
            assert!(
                after.uneven(setup, after_us.0, END_US) < 0.5,
                "{setup:?}: the queue hid the jitter, its place in the refresh has to"
            );
        }
        let wifi = Setup {
            hz,
            fps: hz,
            woken: true,
            presents: Presents::One,
            lead_us: 3_000,
            jitter: WIFI,
        };
        let after = simulate(wifi);
        println!(
            "{hz} on {hz} Hz, Wi-Fi: {:.1} ms, uneven {:.2}%",
            after.delay_ms(after_us.0, after_us.1),
            after.uneven(wifi, 10_000_000, END_US),
        );
        assert_eq!(after.waiting, 1, "{wifi:?}");
        assert!(after.uneven(wifi, after_us.0, END_US) < 5.0, "{wifi:?}");
    }
}

/// With a refresh to spare no queue builds up, but aimed at the refresh itself half of the pictures
/// came just before the display's deadline and half just after it.
#[test]
fn sixty_on_120_hz_is_even_whatever_the_deadline_before_the_refresh() {
    let mut worst_before = 0.0_f64;
    for lead_us in [1_000, 2_000, 3_000, 4_000, 5_000] {
        let setup = Setup {
            hz: 120.0,
            fps: 60.0,
            woken: true,
            presents: Presents::One,
            lead_us,
            jitter: CABLE,
        };
        let uneven = |presents| {
            let setup = Setup { presents, ..setup };
            simulate(setup).uneven(setup, 10_000_000, END_US)
        };
        let (before, after) = (uneven(Presents::OneAtRefresh), uneven(Presents::One));
        println!(
            "60 on 120 Hz, lead {lead_us} us: uneven {before:.1}% aimed at the refresh, {after:.1}% at the deadline"
        );
        worst_before = worst_before.max(before);
        assert!(after < 5.0, "{setup:?}: {after}%");
    }
    assert!(worst_before > 20.0, "the fault this fixes: {worst_before}%");
}

/// On iOS and tvOS a picture used to wait for the display link's next pass, and then for the refresh
/// after it.
#[test]
fn a_picture_that_starts_its_own_pass_shows_sooner_than_one_that_waits_for_the_next() {
    let after_us = (STALL_END_US + 1_000_000, END_US);
    for (fps, hz) in [(60.0, 60.0), (120.0, 120.0), (60.0, 120.0)] {
        let woken = Setup {
            hz,
            fps,
            woken: true,
            presents: Presents::One,
            lead_us: 3_000,
            jitter: CABLE,
        };
        let before = Setup {
            woken: false,
            presents: Presents::OneAtRefresh,
            ..woken
        };
        let (now, was) = (simulate(woken), simulate(before));
        let (now_ms, was_ms) = (
            now.delay_ms(after_us.0, after_us.1),
            was.delay_ms(after_us.0, after_us.1),
        );
        println!(
            "{fps} on {hz} Hz, iOS: {was_ms:.1} ms with the display link's passes, {now_ms:.1} ms woken, uneven {:.2}% and {:.2}%",
            was.uneven(before, 10_000_000, END_US),
            now.uneven(woken, 10_000_000, END_US),
        );
        assert!(now_ms + 2.0 < was_ms, "{woken:?}: {now_ms} ms, {was_ms} ms");
        assert!(now_ms < 1e3 / hz, "{woken:?}: {now_ms} ms");
        assert_eq!(now.waiting, 1, "{woken:?}");
        assert!(now.uneven(woken, after_us.0, END_US) < 0.5, "{woken:?}");
    }
}
