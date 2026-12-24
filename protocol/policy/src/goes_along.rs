//! Whether the PC's cursor goes along with a controller's stick. On a desktop it does. A game that
//! shows its cursor and puts it back with every picture turns its view with it instead: there the
//! stick has to send relative moves at the speed the view expects, and a position would throw the
//! view about. The PC's reports alone do not tell the two apart, as each names only the cursor of
//! one captured picture, which in such a game is off its spot by what the stick sent meanwhile.
//! What tells them apart is distance: a game's cursor never gets further than one picture lets it.
//! So the stick sends relative moves until the PC's cursor has gone further than that.
//!
//! Pure: the caller passes a monotonic clock, the relative moves that went out and the reports.

/// A push is looked at in spans of at least this long and this many counts.
const SPAN_MS: u64 = 60;
const SPAN_COUNTS: f64 = 2.0;
/// The PC's cursor went on in each of this many spans in a row ...
const SPANS: u32 = 3;
/// ... and got this many times as far as the stick asked in its fastest span: further than a game
/// that puts it back at least every 90 ms lets it get, however the stick is pushed.
const FURTHER: f64 = 1.5;
/// A report this many stream pixels behind the furthest one: the cursor was put back.
const BACK_PIXELS: f64 = 1.5;
/// Without a move for this long the next one starts another push.
const PAUSE_MS: u64 = 300;
/// Pushed for this long without the cursor going along again, it does not any more.
const DOUBT_MS: u64 = 1000;

type Point = (f64, f64);

fn plus(a: Point, b: Point) -> Point {
    (a.0 + b.0, a.1 + b.1)
}

/// How far `to` is from `from` along `heading`.
fn along(from: Point, to: Point, heading: Point) -> f64 {
    let length = heading.0.hypot(heading.1);
    if length == 0.0 {
        return 0.0;
    }
    ((to.0 - from.0) * heading.0 + (to.1 - from.1) * heading.1) / length
}

/// A stick held out without a pause or a turn back, while the PC's cursor kept going on.
#[derive(Clone, Copy, Debug)]
struct Push {
    /// Where the PC's cursor was when it began, and at the start of this span.
    start: Point,
    from: Point,
    span_ms: u64,
    /// What the stick asked for in all finished spans, and in this one.
    asked: Point,
    span: Point,
    /// The way of the last span that asked for something.
    heading: Point,
    /// The most that one span asked for.
    fastest: f64,
    /// The furthest report of this span.
    furthest: f64,
    spans: u32,
}

impl Push {
    fn new(now_ms: u64, at: Point) -> Self {
        Self {
            start: at,
            from: at,
            span_ms: now_ms,
            asked: (0.0, 0.0),
            span: (0.0, 0.0),
            heading: (0.0, 0.0),
            fastest: 0.0,
            furthest: 0.0,
            spans: 0,
        }
    }

    fn turns_back(&self, by: Point) -> bool {
        self.heading.0 * by.0 + self.heading.1 * by.1 < 0.0
    }
}

/// Positions are in stream pixels, moves in the counts they were sent with.
#[derive(Clone, Copy, Debug, Default)]
pub struct GoesAlong {
    push: Option<Push>,
    moved_ms: u64,
    /// The PC's cursor went along.
    seen: bool,
    /// How long the stick has been pushed since it was last seen to.
    doubt_ms: u64,
}

impl GoesAlong {
    /// The stick sent the relative move `by`, in counts, while the PC reports its cursor `at`.
    pub fn moved(&mut self, now_ms: u64, by: Point, at: Point) {
        let since = now_ms.saturating_sub(self.moved_ms);
        self.moved_ms = now_ms;
        if since <= PAUSE_MS {
            self.doubt_ms += since;
            if self.doubt_ms > DOUBT_MS {
                self.seen = false;
            }
        }
        let going_on = self
            .push
            .filter(|push| since <= PAUSE_MS && !push.turns_back(by));
        let push = self.push.insert(going_on.unwrap_or(Push::new(now_ms, at)));
        push.span = plus(push.span, by);
        push.heading = push.span;
        let asked = push.span.0.hypot(push.span.1);
        if now_ms.saturating_sub(push.span_ms) < SPAN_MS || asked < SPAN_COUNTS {
            return;
        }
        if along(push.from, at, push.span) <= 0.0 {
            *push = Push::new(now_ms, at);
            return;
        }
        push.spans += 1;
        push.asked = plus(push.asked, push.span);
        push.fastest = push.fastest.max(asked);
        if push.spans >= SPANS && along(push.start, at, push.asked) >= FURTHER * push.fastest {
            self.push = None;
            self.seen = true;
            self.doubt_ms = 0;
            return;
        }
        push.from = at;
        push.span_ms = now_ms;
        push.span = (0.0, 0.0);
        push.furthest = 0.0;
    }

    /// The PC reports its cursor `at`.
    pub fn reported(&mut self, now_ms: u64, at: Point) {
        let Some(push) = self.push.as_mut() else {
            return;
        };
        let way = along(push.from, at, push.heading);
        if way < push.furthest - BACK_PIXELS {
            *push = Push::new(now_ms, at);
        } else {
            push.furthest = push.furthest.max(way);
        }
    }

    /// Something else moves the PC's cursor too: what it does now says nothing about the stick.
    pub fn interrupted(&mut self) {
        self.push = None;
    }

    /// Whether the PC's cursor was seen to go along, and nothing has spoken against it since.
    pub fn seen(&self) -> bool {
        self.seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stick asking for `speed(ms)` counts a second along `way(ms)`, against a cursor that a
    /// game puts back every `picture` ms (None: a desktop's), reported from pictures `capture` ms
    /// apart, `lag` ms late. When it was first taken for a cursor that goes along.
    fn first_seen(
        speed: impl Fn(f64) -> f64,
        way: impl Fn(f64) -> f64,
        gain: f64,
        picture: Option<f64>,
        (capture, offset): (f64, f64),
        lag: u64,
    ) -> Option<u64> {
        let home = (1920.0, 1080.0);
        let (mut cursor, mut rest) = (home, (0.0, 0.0));
        let (mut back, mut taken) = (offset, 0.0);
        let mut on_the_way = std::collections::VecDeque::new();
        let mut at = home;
        let mut goes = GoesAlong::default();
        for now in (0..3000u64).step_by(4) {
            let t = now as f64;
            if picture.is_some() && t >= back {
                back += picture.unwrap_or(0.0);
                cursor = home;
            }
            if t >= taken {
                taken += capture;
                on_the_way.push_back((now + lag, cursor));
            }
            while let Some((_, seen)) = on_the_way.pop_front_if(|(due, _)| *due <= now) {
                at = seen;
                goes.reported(now, at);
            }
            let (v, a) = (speed(t) * 0.004, way(t));
            rest = plus(rest, (v * a.cos(), v * a.sin()));
            let by = (rest.0.round(), rest.1.round());
            rest = (rest.0 - by.0, rest.1 - by.1);
            if by != (0.0, 0.0) {
                goes.moved(now, by, at);
                cursor = plus(cursor, (by.0 * gain, by.1 * gain));
            }
            if goes.seen() {
                return Some(now);
            }
        }
        None
    }

    /// Counts a second at this deflection (`mouse_stick_curve`).
    fn held(stick: f64) -> f64 {
        1280.0 * stick.powi(3)
    }

    #[test]
    fn a_desktops_cursor_is_seen_to_go_along_in_a_fifth_of_a_second() {
        let straight = |_: f64| 0.3;
        for (stick, within) in [(0.2, 700), (0.4, 260), (0.6, 220), (1.0, 220)] {
            for lag in [2, 20] {
                let at = first_seen(|_| held(stick), straight, 1.0, None, (8.3, 0.0), lag);
                assert!(
                    at.is_some_and(|at| at <= within),
                    "stick {stick}, {lag} ms: {at:?}"
                );
            }
        }
        // Windows' pointer speed set low, and a stick that builds up over a third of a second.
        let slow = first_seen(|_| held(0.6), straight, 0.4, None, (8.3, 0.0), 10);
        assert!(slow.is_some_and(|at| at <= 400), "{slow:?}");
        let gentle = |t: f64| held((t / 330.0).min(0.8));
        let gentle = first_seen(gentle, straight, 1.0, None, (8.3, 0.0), 10);
        assert!(gentle.is_some_and(|at| at <= 500), "{gentle:?}");
    }

    #[test]
    fn a_cursor_a_game_puts_back_never_goes_along() {
        type Of = fn(f64) -> f64;
        let speeds: [(&str, Of); 7] = [
            ("0.2", |_| held(0.2)),
            ("0.4", |_| held(0.4)),
            ("0.6", |_| held(0.6)),
            ("1.0", |_| held(1.0)),
            ("a flick", |t| held((t % 500.0 / 80.0).min(1.0))),
            ("a push of 250 ms", |t| held((t % 700.0 / 250.0).min(1.0))),
            ("a push of 600 ms", |t| held((t % 1500.0 / 600.0).min(1.0))),
        ];
        let ways: [(&str, Of); 3] = [
            ("straight", |_| 0.3),
            ("once round a second", |t| t * 0.001 * std::f64::consts::TAU),
            ("twice", |t| t * 0.002 * std::f64::consts::TAU),
        ];
        for (speed, of) in speeds {
            for (way, to) in ways {
                for fps in [30.0, 60.0, 120.0] {
                    let picture = 1000.0 / fps;
                    // The capture runs at the display's pace, or takes the game's own pictures.
                    for capture in [1000.0 / 120.0, picture] {
                        for part in 0..5 {
                            let offset = picture * f64::from(part) / 5.0;
                            let clock = (capture, offset);
                            for lag in [2, 20] {
                                let seen = first_seen(of, to, 1.0, Some(picture), clock, lag);
                                assert_eq!(
                                    seen, None,
                                    "{speed} {way} at {fps} fps, captured every {capture:.1} ms \
                                     from {offset:.1} ms, {lag} ms late"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// Where the moves stay relative, a game that starts later is noticed as well.
    #[test]
    fn a_cursor_that_stops_going_along_is_noticed() {
        let mut goes = GoesAlong::default();
        let mut at = (100.0, 100.0);
        for now in (0..300).step_by(8) {
            goes.reported(now, at);
            goes.moved(now, (8.0, 0.0), at);
            at.0 += 8.0;
        }
        assert!(goes.seen());
        // A pause is no doubt, however long.
        goes.moved(9_000, (8.0, 0.0), at);
        assert!(goes.seen());
        for now in (9_000..10_100).step_by(8) {
            goes.moved(now, (8.0, 0.0), at);
        }
        assert!(!goes.seen());
    }

    /// The mouse moved the PC's cursor meanwhile.
    #[test]
    fn what_the_mouse_does_is_not_the_sticks() {
        let mut goes = GoesAlong::default();
        for now in (0..600).step_by(8) {
            let at = (now as f64, 0.0);
            goes.reported(now, at);
            goes.interrupted();
            goes.moved(now, (8.0, 0.0), at);
        }
        assert!(!goes.seen());
    }
}
