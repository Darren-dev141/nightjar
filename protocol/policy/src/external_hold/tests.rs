//! The hold against a model of an external screen: the compositor takes the newest frame that is there
//! and due before each refresh, and the shown times come back 30 ms later.

use super::*;

const MS: i64 = 1_000_000;

/// How frames arrive and what the screen does with them.
#[derive(Clone, Copy)]
struct Screen {
    hz: i64,
    /// Where in a refresh frames arrive, after the last moment that still makes it, in thousandths.
    phase: i64,
    /// How much longer than a refresh the frames are apart, in parts per million.
    drift_ppm: i64,
    jitter_ns: i64,
    /// Frames in a thousand that come more than a refresh late (Wi-Fi).
    late_per_mille: i64,
    /// How long before a refresh the compositor looks, and how much earlier than it the refresh is that
    /// it expects.
    limit_ns: i64,
    expects_early_ns: i64,
    seconds: i64,
}

const SCREEN: Screen = Screen {
    hz: 60,
    phase: 0,
    drift_ppm: 0,
    jitter_ns: MS,
    late_per_mille: 0,
    limit_ns: 12 * MS,
    expects_early_ns: 0,
    seconds: 60,
};

#[derive(Debug, Default)]
struct Outcome {
    /// Frames nobody saw and refreshes that repeated a frame, a minute.
    dropped: i64,
    repeated: i64,
    /// From the release to the screen, on average and at most.
    wait_us: i64,
    longest_wait_us: i64,
    held: i64,
    sent: i64,
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as i64
    }

    /// Bell-shaped around 0 with this deviation: twelve uniform numbers.
    fn around_zero(&mut self, deviation: i64) -> i64 {
        (0..12).map(|_| self.below(1_000)).sum::<i64>() * deviation / 1_000 - 6 * deviation
    }
}

fn stream(screen: Screen, mut hold: Option<&mut ExternalHold>) -> Outcome {
    let iv = 1_000_000_000 / screen.hz;
    let spacing = iv + iv * screen.drift_ppm / 1_000_000;
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let frames = screen.seconds * screen.hz;
    let first = 1_000_000_000;
    let mut arrivals = Vec::new();
    for frame in 0..frames {
        let mut at = first - screen.limit_ns
            + iv * screen.phase / 1_000
            + frame * spacing
            + random.around_zero(screen.jitter_ns);
        if random.below(1_000) < screen.late_per_mille {
            at += iv + random.below(iv);
        }
        arrivals.push(at.max(arrivals.last().map_or(0, |last| last + 100_000)));
    }
    let mut out = Outcome {
        sent: frames,
        ..Outcome::default()
    };
    let mut queue: VecDeque<(i64, i64, i64)> = VecDeque::new();
    let mut reports: VecDeque<(i64, i64, i64)> = VecDeque::new();
    let (mut next, mut shown, mut total_wait, mut refresh) = (0_usize, 0_i64, 0_i64, first);
    while next < arrivals.len() || !queue.is_empty() {
        refresh += iv;
        while next < arrivals.len() && arrivals[next] <= refresh - screen.limit_ns {
            let now = arrivals[next];
            let pts = next as i64;
            let mut target = now;
            if let Some(hold) = hold.as_deref_mut() {
                while reports.front().is_some_and(|report| report.0 <= now) {
                    let (_, pts, at) = reports.pop_front().unwrap();
                    hold.shown(pts, at);
                }
                let release = hold.release(pts, now, iv, iv);
                assert!(release.target_ns >= now, "never in the past");
                assert!(
                    release.hold_ns == 0 || release.hold_ns == iv,
                    "one refresh at most"
                );
                target = release.target_ns;
            }
            queue.push_back((pts, now, target));
            next += 1;
        }
        let mut taken: Option<(i64, i64, i64)> = None;
        while queue
            .front()
            .is_some_and(|frame| frame.2 <= refresh - screen.expects_early_ns)
        {
            out.dropped += i64::from(taken.is_some());
            taken = queue.pop_front();
        }
        if let Some((pts, sent, _)) = taken {
            shown += 1;
            total_wait += refresh - sent;
            out.longest_wait_us = out.longest_wait_us.max((refresh - sent) / 1_000);
            let read = refresh + random.around_zero(MS / 20);
            reports.push_back((refresh + 30 * MS, pts, read));
        } else {
            out.repeated += i64::from(shown > 0);
        }
    }
    out.dropped = out.dropped * 60 / screen.seconds;
    out.repeated = out.repeated * 60 / screen.seconds;
    out.wait_us = total_wait / shown / 1_000;
    out.held = hold.map_or(0, |hold| hold.held());
    out
}

/// The same frames shown at once and with the hold.
fn both(screen: Screen) -> (Outcome, Outcome) {
    let before = stream(screen, None);
    let mut hold = ExternalHold::new();
    let after = stream(screen, Some(&mut hold));
    println!(
        "{} Hz, phase {}, drift {} ppm: at once {before:?}, with the hold {after:?}, limit {:?}",
        screen.hz,
        screen.phase,
        screen.drift_ppm,
        hold.limit_ns()
    );
    (before, after)
}

#[test]
fn frames_right_at_the_limit_are_all_shown() {
    // What the report measured: 60 fps on 60 Hz HDMI with 1 ms of jitter loses several a second.
    for phase in [0, 30, 60] {
        let (before, after) = both(Screen { phase, ..SCREEN });
        assert!(before.dropped > 240, "{before:?}");
        assert!(after.dropped <= 30 && after.repeated <= 30, "{after:?}");
    }
    // Mostly in time, sometimes not: every frame would have to wait, and the budget ends that half of
    // the time.
    for phase in [900, 950] {
        let (before, after) = both(Screen { phase, ..SCREEN });
        assert!(before.dropped > 100, "{before:?}");
        assert!(
            after.dropped * 2 <= before.dropped + 20,
            "{before:?} {after:?}"
        );
    }
}

/// Late frames that miss a refresh narrowly by chance change nothing either.
#[test]
fn frames_clear_of_the_limit_never_wait() {
    for phase in [250, 400, 500, 750] {
        for late_per_mille in [0, 10] {
            let (before, after) = both(Screen {
                phase,
                late_per_mille,
                ..SCREEN
            });
            assert_eq!(after.held, 0, "{after:?}");
            assert_eq!(
                (after.dropped, after.wait_us),
                (before.dropped, before.wait_us)
            );
        }
    }
}

#[test]
fn a_screen_clock_that_drifts_past_the_frames_costs_a_few_milliseconds() {
    for (hz, limit_ns) in [(60, 12 * MS), (90, 8 * MS), (120, 8 * MS)] {
        for drift_ppm in [-1_000, -300, 300, 1_000] {
            let screen = Screen {
                hz,
                limit_ns,
                drift_ppm,
                phase: 500,
                seconds: 120,
                ..SCREEN
            };
            let (before, after) = both(screen);
            assert!(before.dropped >= 60, "{before:?}");
            assert!(after.dropped * 4 <= before.dropped, "{before:?} {after:?}");
            let refresh_us = 1_000_000 / hz;
            assert!(
                after.wait_us - before.wait_us <= refresh_us * 2 / 5,
                "{before:?} {after:?}"
            );
        }
    }
}

#[test]
fn the_added_wait_stays_within_its_bounds_whatever_arrives() {
    for phase in (0..1_000).step_by(50) {
        for (late_per_mille, jitter_ns) in [(0, MS), (40, MS), (10, 3 * MS)] {
            for expects_early_ns in [0, 5 * MS, 13 * MS] {
                let (before, after) = both(Screen {
                    phase,
                    late_per_mille,
                    jitter_ns,
                    expects_early_ns,
                    seconds: 30,
                    ..SCREEN
                });
                // Half of the frames, and what the budget starts with.
                assert!(
                    after.held <= (after.sent + AVERAGE_OVER) / AVERAGE_SHARE,
                    "{after:?}"
                );
                assert!(
                    after.wait_us - before.wait_us <= 13_000,
                    "{before:?} {after:?}"
                );
                // One refresh, and up to one more where the compositor expects the refresh early and
                // the timestamps have yet to follow.
                assert!(
                    after.longest_wait_us - before.longest_wait_us <= 2 * 16_667,
                    "{before:?} {after:?}"
                );
                assert!(after.dropped <= before.dropped + 10, "{before:?} {after:?}");
            }
        }
    }
}

#[test]
fn a_compositor_that_expects_the_refresh_early_is_followed() {
    let (before, after) = both(Screen {
        phase: 950,
        expects_early_ns: 13 * MS,
        ..SCREEN
    });
    assert!(before.dropped > 240, "{before:?}");
    assert!(after.dropped * 4 <= before.dropped, "{before:?} {after:?}");
}

#[test]
fn nothing_waits_without_shown_times_or_at_another_rate() {
    let iv = 16_666_667;
    let mut hold = ExternalHold::new();
    for frame in 0..600 {
        let now = 1_000_000_000 + frame * iv;
        assert_eq!(hold.release(frame, now, iv, iv).target_ns, now);
    }
    // 60 fps on 120 Hz, 90 fps on 60 Hz.
    let mut hold = ExternalHold::new();
    for frame in 0..600 {
        let now = 1_000_000_000 + frame * iv;
        assert_eq!(hold.release(frame, now, iv / 2, iv).target_ns, now);
        assert_eq!(hold.release(frame, now, iv, iv * 2 / 3).target_ns, now);
        hold.shown(frame, now + iv);
    }
    assert_eq!(hold.held(), 0);
}

#[test]
fn shown_times_that_follow_no_refresh_hold_nothing() {
    let iv = 16_666_667;
    let mut hold = ExternalHold::new();
    let mut random = Random(7);
    for frame in 0..3_600 {
        let now = 1_000_000_000 + frame * iv + random.below(2 * MS);
        assert_eq!(hold.release(frame, now, iv, iv).target_ns, now);
        hold.shown(frame, now + random.below(iv));
    }
    assert_eq!((hold.held(), hold.limit_ns()), (0, None));
}

#[test]
fn times_out_of_any_range_are_left_alone() {
    let mut hold = ExternalHold::new();
    for now in [0, -5, i64::MIN, i64::MAX, i64::MAX - 1] {
        assert_eq!(hold.release(1, now, 16_666_667, 16_666_667).target_ns, now);
        hold.shown(1, now);
    }
    for (interval, frame) in [(0, 0), (-1, 5), (i64::MAX, i64::MAX)] {
        hold.release(2, 1_000_000_000, interval, frame);
        hold.shown(2, 2_000_000_000);
        hold.release(3, 1_010_000_000, interval, frame);
        hold.shown(3, i64::MAX / 8);
    }
    assert_eq!(hold.held(), 0);
}
