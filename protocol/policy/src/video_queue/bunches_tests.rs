//! Tests of [`Bunches`]: single steps, and whole minutes on simulated lines against a single place.

use super::*;
use std::collections::VecDeque;

const MS: i64 = 1_000_000;

/// Reproducible random numbers, no more than the lines below need.
struct Dice(u64);

impl Dice {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.unit()
    }

    /// Late by `mean` ms on average, sometimes by much more.
    fn late(&mut self, mean: f64) -> f64 {
        -mean * (1.0 - self.unit()).ln()
    }

    /// Early or late by `spread` ms.
    fn jitter(&mut self, spread: f64) -> f64 {
        ((0..12).map(|_| self.unit()).sum::<f64>() - 6.0) * spread
    }
}

#[derive(Clone, Copy, Debug)]
enum Line {
    /// Nothing but jitter, in ms.
    Even(f64),
    /// 1.5 ms late on average, and held back for 15 to 40 ms about every 1.5 s.
    WiFi,
    /// Everything of the last so many ms at once.
    Every(f64),
    /// Held back for 20 to 55 ms about every 75 ms. Its 13 holes a second and 38 % of lost pictures
    /// are those of a report from a tablet on a phone's hotspot (24 December 2026).
    Hotspot,
}

/// When the decoder puts out each picture of `seconds`, in ms, and when it was taken.
fn decoded(line: Line, seconds: f64, fps: f64, decode: f64, dice: &mut Dice) -> Vec<(f64, f64)> {
    let (mut held, mut next, mut came, mut out) = (0.0, 0.0, 0.0f64, 0.0f64);
    (0..(seconds * fps) as u32)
        .map(|i| {
            let taken = f64::from(i) * 1000.0 / fps;
            let mut hold = |dice: &mut Dice, low, high, again| {
                if taken >= next {
                    held = taken + dice.between(low, high);
                    next = taken + again;
                }
                held
            };
            let arrives = taken
                + 6.0
                + match line {
                    Line::Even(spread) => dice.jitter(spread),
                    Line::WiFi | Line::Hotspot => dice.late(1.5),
                    Line::Every(_) => 0.0,
                };
            let arrives = match line {
                Line::Even(_) => arrives,
                Line::Every(ms) => (arrives / ms).ceil() * ms + dice.between(0.0, 2.0),
                Line::WiFi => {
                    let again = dice.late(1500.0);
                    arrives.max(hold(dice, 15.0, 40.0, again))
                }
                Line::Hotspot => {
                    let again = dice.between(45.0, 105.0);
                    arrives.max(hold(dice, 20.0, 55.0, again))
                }
            };
            came = came.max(arrives);
            out = out.max(came) + decode;
            (taken, out)
        })
        .collect()
}

#[derive(Debug, Default, PartialEq)]
struct Shown {
    /// Taken, decoded and shown, in ms.
    pictures: Vec<(f64, f64, f64)>,
    all: usize,
    /// When the queue last had room for two, in ms.
    two_until: f64,
}

impl Shown {
    fn lost(&self) -> f64 {
        1.0 - self.pictures.len() as f64 / self.all as f64
    }

    fn delay(&self) -> f64 {
        self.pictures.iter().map(|p| p.2 - p.1).sum::<f64>() / self.pictures.len() as f64
    }

    /// How long the 95th of a hundred pictures stays on the screen, in ms.
    fn stays_95(&self) -> f64 {
        let mut stays: Vec<f64> = self.pictures.windows(2).map(|w| w[1].2 - w[0].2).collect();
        stays.sort_by(f64::total_cmp);
        stays[stays.len() * 95 / 100]
    }
}

/// Balanced's queue as `MediaCodecVsyncPacer.onVsync` and `queueOutputForDisplay` run it.
fn show(pictures: &[(f64, f64)], fps: f64, hz: f64, rule: bool, phase: f64) -> Shown {
    let ns = |ms: f64| (ms * MS as f64) as i64;
    let (frame, refresh) = (1000.0 / fps, 1000.0 / (hz * 0.9995));
    let (mut bunches, mut queue) = (Bunches::new(), VecDeque::new());
    let mut shown = Shown {
        all: pictures.len(),
        ..Shown::default()
    };
    let (mut due, mut missed, mut vsync) = (0.0, true, phase);
    let mut coming = pictures.iter().copied().peekable();
    let mut in_bunches = false;
    while coming.peek().is_some() {
        while let Some(picture) = coming.next_if(|p| p.1 <= vsync) {
            let room = bunches.queued(ns(picture.1), ns(frame));
            let places = if rule && room.two { 2 } else { 1 };
            if rule && std::mem::replace(&mut in_bunches, room.bunches) && !room.bunches {
                due = 0.0;
            }
            if places == 2 {
                shown.two_until = picture.1;
            }
            while queue.len() >= places {
                queue.pop_front();
            }
            queue.push_back(picture);
        }
        if vsync >= due - refresh / 2.0 {
            let picture = queue.pop_front();
            bunches.shown(ns(vsync), !queue.is_empty());
            if let Some((taken, out)) = picture {
                shown.pictures.push((taken, out, vsync));
                let turn = if missed { vsync } else { due } + frame;
                due = if turn > vsync { turn } else { vsync + frame };
            }
            missed = picture.is_none();
        }
        vsync += refresh;
    }
    shown
}

/// Today's single place and the rule, over the same minute.
fn both(line: Line, fps: f64, hz: f64, decode: f64, seed: u64) -> (Shown, Shown) {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15 ^ (seed << 32));
    let pictures = decoded(line, 60.0, fps, decode, &mut dice);
    let phase = dice.between(0.0, 1000.0 / hz);
    (
        show(&pictures, fps, hz, false, phase),
        show(&pictures, fps, hz, true, phase),
    )
}

const SCREENS: [(f64, f64); 3] = [(60.0, 60.0), (60.0, 120.0), (120.0, 120.0)];
const SLOW: [(f64, f64); 3] = [(30.0, 60.0), (30.0, 120.0), (40.0, 120.0)];

#[test]
fn an_even_line_and_ordinary_wifi_keep_the_single_place() {
    for line in [Line::Even(0.5), Line::Even(2.0), Line::WiFi] {
        for (fps, hz) in SCREENS.into_iter().chain(SLOW) {
            for decode in [0.3, 2.0, 5.0] {
                for seed in 1..=6 {
                    let (one, rule) = both(line, fps, hz, decode, seed);
                    assert!(
                        one == rule,
                        "{line:?}, {fps} fps on {hz} Hz, {decode} ms, {seed}: {:.1} -> {:.1} ms",
                        one.delay(),
                        rule.delay()
                    );
                }
            }
        }
    }
}

#[test]
fn a_line_that_delivers_in_bunches_loses_half_as_many_pictures() {
    for line in [Line::Every(33.3), Line::Every(50.0), Line::Hotspot] {
        for (fps, hz) in &SCREENS[..2] {
            let (one, rule) = both(line, *fps, *hz, 2.0, 1);
            let what = format!("{line:?}, {fps} fps on {hz} Hz");
            assert!(one.lost() > 0.25, "{what}: {:.3}", one.lost());
            assert!(
                rule.lost() < 0.55 * one.lost(),
                "{what}: {:.3} -> {:.3}",
                one.lost(),
                rule.lost()
            );
            // A picture waits for the one before it, so about a frame interval at most.
            assert!(
                rule.delay() - one.delay() < 13.5,
                "{what}: {:.1} -> {:.1} ms",
                one.delay(),
                rule.delay()
            );
            assert!(rule.stays_95() <= one.stays_95(), "{what}");
        }
    }
}

/// At 120 fps a bunch holds more pictures than two places do: a quarter to a half is saved.
#[test]
fn at_120_fps_fewer_are_saved_and_the_price_is_smaller() {
    for (line, left) in [
        (Line::Every(33.3), 0.65),
        (Line::Every(50.0), 0.8),
        (Line::Hotspot, 0.8),
    ] {
        let (one, rule) = both(line, 120.0, 120.0, 2.0, 1);
        let lost = format!("{line:?}: {:.3} -> {:.3}", one.lost(), rule.lost());
        assert!(
            one.lost() > 0.35 && rule.lost() < left * one.lost(),
            "{lost}"
        );
        assert!(rule.delay() - one.delay() < 8.4, "{line:?}");
    }
}

/// The second place costs up to one picture's time, which is long in a slow stream. Nearly every
/// picture is saved there, so it is worth it, but no more than that one picture.
#[test]
fn a_slow_stream_saves_nearly_all_and_waits_one_picture_at_most() {
    for (fps, hz) in SLOW {
        let (one, rule) = both(Line::Hotspot, fps, hz, 2.0, 1);
        let what = format!(
            "{fps} fps on {hz} Hz: {:.3} -> {:.3}",
            one.lost(),
            rule.lost()
        );
        assert!(
            one.lost() > 0.15 && rule.lost() < 0.25 * one.lost(),
            "{what}"
        );
        let later = rule.delay() - one.delay();
        assert!(later < 1000.0 / fps, "{what}, {later:.1} ms later");
        assert!(rule.stays_95() <= one.stays_95(), "{what}");
    }
}

#[test]
fn once_the_line_is_even_again_the_second_place_goes_and_so_does_its_delay() {
    for (fps, hz) in SCREENS {
        let mut later = 0.0;
        for seed in 1..=40 {
            let mut dice = Dice(seed << 32 | 7);
            let phase = dice.between(0.0, 1000.0 / hz);
            let mut pictures = decoded(Line::Hotspot, 20.0, fps, 2.0, &mut dice);
            pictures.extend(
                decoded(Line::Even(0.5), 40.0, fps, 2.0, &mut dice)
                    .iter()
                    .map(|p| (p.0 + 20_000.0, p.1 + 20_000.0)),
            );
            let [one, rule] = [false, true].map(|rule| show(&pictures, fps, hz, rule, phase));
            assert!(rule.two_until > 20_000.0, "{:.0}", rule.two_until);
            assert!(rule.two_until < 30_100.0, "{:.0}", rule.two_until);
            let [one, rule] = [one, rule].map(|mut shown| {
                shown.pictures.retain(|p| p.1 > 30_200.0);
                shown
            });
            later += (rule.delay() - one.delay()) / 40.0;
            if fps == hz {
                assert_eq!(one.pictures, rule.pictures, "{fps} on {hz}, {seed}");
            }
        }
        assert!(later < 0.5, "{fps} fps on {hz} Hz: {later:.2} ms later");
    }
}

/// A hole of `hole` ms and then two pictures `apart` ms apart, before the display takes one.
fn bunch(line: &mut Bunches, at: &mut i64, hole: i64, apart: i64) -> Room {
    *at += hole * MS;
    line.queued(*at, 16_666_667);
    *at += apart * MS;
    let room = line.queued(*at, 16_666_667);
    line.shown(*at + MS, false);
    room
}

#[test]
fn twelve_bunches_within_two_seconds_open_the_second_place() {
    let (mut line, mut at) = (Bunches::new(), 0);
    line.queued(0, 16_666_667);
    line.shown(MS, false);
    for i in 1..12 {
        assert!(!bunch(&mut line, &mut at, 100, 3).bunches, "bunch {i}");
    }
    let open = Room {
        two: true,
        bunches: true,
    };
    assert_eq!(bunch(&mut line, &mut at, 100, 3), open);
    assert_eq!(line.opened(), 1);

    // One every 200 ms: never more than ten within two seconds.
    let (mut line, mut at) = (Bunches::new(), 0);
    line.queued(0, 16_666_667);
    line.shown(MS, false);
    assert!((0..100).all(|_| !bunch(&mut line, &mut at, 197, 3).bunches));
    assert_eq!(line.opened(), 0);
}

#[test]
fn a_short_hole_or_a_picture_that_follows_late_is_no_bunch() {
    for (hole, apart) in [(26, 3), (40, 13)] {
        let (mut line, mut at) = (Bunches::new(), 0);
        line.queued(0, 16_666_667);
        line.shown(MS, false);
        assert!(
            (0..100).all(|_| !bunch(&mut line, &mut at, hole, apart).bunches),
            "{hole} ms, then {apart} ms"
        );
    }
}

#[test]
fn a_picture_that_waited_behind_another_is_told_apart() {
    let mut line = Bunches::new();
    line.queued(0, 16_666_667);
    line.queued(MS, 16_666_667);
    assert!(!line.shown(2 * MS, true), "the first of two");
    assert!(line.shown(18 * MS, false), "the second one");
    assert!(!line.shown(35 * MS, false), "none was there");
    assert_eq!(line.waited(), 1);

    line.shown(40 * MS, true);
    line.emptied();
    assert!(
        !line.shown(50 * MS, false),
        "the second one was thrown away"
    );
}

#[test]
fn a_queue_that_does_not_run_empty_gives_the_second_place_back() {
    let (mut line, mut at) = (Bunches::new(), 0);
    line.queued(0, 16_666_667);
    line.shown(MS, false);
    for _ in 0..12 {
        bunch(&mut line, &mut at, 60, 3);
    }
    // From here one waits all the time.
    for (after, two) in [(100, true), (190, true), (210, false), (400, false)] {
        let now = at + after * MS;
        line.shown(now, true);
        let room = line.queued(now + MS, 16_666_667);
        assert!(room.bunches);
        assert_eq!(room.two, two, "after {after} ms");
    }
    line.shown(at + 410 * MS, false);
    assert!(line.queued(at + 411 * MS, 16_666_667).two);
}

#[test]
fn a_new_decoder_starts_with_a_single_place() {
    let (mut line, mut at) = (Bunches::new(), 0);
    line.queued(0, 16_666_667);
    for _ in 0..13 {
        bunch(&mut line, &mut at, 60, 3);
    }
    assert!(line.queued(at + 2 * MS, 16_666_667).two);
    line.reset();
    assert_eq!(line.queued(at + 3 * MS, 16_666_667), Room::default());
    assert_eq!(line.opened(), 1, "the count for the report stays");
}
