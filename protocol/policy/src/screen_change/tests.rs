use super::*;

const COVER: (u32, u32) = (1972, 1248);
const INNER: (u32, u32) = (2448, 1848);
/// What a Galaxy Z Fold reports on the way from one screen to the other (#275).
const PASSING: [(u32, u32); 3] = [(746, 1446), (494, 1490), (2018, 1090)];

fn fold() -> Screens {
    Screens {
        first: (1972, 1248),
        other: (2448, 1848),
    }
}

fn at(size: (u32, u32)) -> Sample {
    Sample {
        bounds: size,
        mode: size,
        in_front: true,
    }
}

fn hidden(size: (u32, u32)) -> Sample {
    Sample {
        in_front: false,
        ..at(size)
    }
}

fn select(sequence: u32, panel: Panel, (width, height): (u16, u16)) -> Action {
    Action::Select {
        sequence,
        panel,
        width,
        height,
    }
}

/// A stream that started on the cover, or on the inner screen, and was looked at once.
fn started(screens: Screens) -> Follow {
    let mut follow = Follow::new(screens);
    let first = (screens.first.0.into(), screens.first.1.into());
    assert_eq!(follow.sample(0, at(first)), []);
    assert_eq!((follow.held_ms(0), follow.wait_ms(0)), (0, None));
    follow
}

/// The cover's stream, unfolded at 1000 ms and told to the PC at 1600 ms with sequence 1.
fn asked() -> Follow {
    let mut follow = started(fold());
    assert_eq!(follow.sample(1000, at(INNER)), []);
    assert_eq!(follow.sample(1500, at(INNER)), [Action::Picture]);
    assert_eq!(
        follow.shown(1600, at(INNER), 2448, 1848),
        [select(1, Panel::B, (2448, 1848))]
    );
    follow
}

#[test]
fn two_shapes_make_the_pair_and_the_screen_in_use_comes_first() {
    // Both ways round, with the lower resolutions Android lists for the same screens.
    let modes = [(1248, 1972), (624, 986), (1848, 2448), (2448, 1848)];
    let cover = screens(&modes, (1248, 1972), (1248, 1972), true);
    assert_eq!(cover, Some(fold()));
    let inner = screens(&modes, (2448, 1848), (1848, 2448), true).unwrap();
    assert_eq!((inner.first, inner.other), ((2448, 1848), (1972, 1248)));
    let portrait = screens(&modes, COVER, COVER, false).unwrap();
    assert_eq!(
        (portrait.first, portrait.other),
        ((1248, 1972), (1848, 2448))
    );
    // A lower resolution set in Android's settings is still that screen.
    let lowered = screens(&modes, (986, 624), (1248, 1972), true);
    assert_eq!(lowered, Some(fold()));
    // The other screen is named with even sides.
    let odd = screens(&[COVER, (2449, 1849)], COVER, COVER, true).unwrap();
    assert_eq!(odd.other, (2448, 1848));
}

#[test]
fn anything_but_two_certain_screens_is_no_pair() {
    let pair = [COVER, INNER];
    type Size = (u32, u32);
    let cases: [(&[Size], Size, Size, &str); 9] = [
        (&pair[..1], COVER, COVER, "the other screen is not listed"),
        (&[], COVER, COVER, "no mode at all"),
        (&[(0, 0), COVER], COVER, COVER, "an empty mode"),
        (
            &[COVER, INNER, (2560, 1440)],
            COVER,
            COVER,
            "a third shape could be either",
        ),
        (&pair, PASSING[0], COVER, "bounds of neither screen"),
        (&pair, COVER, INNER, "bounds and mode disagree"),
        (&pair, (0, 0), COVER, "no bounds"),
        (
            &[(1971, 1247), INNER],
            (1971, 1247),
            (1971, 1247),
            "an odd launch size",
        ),
        (
            &[COVER, (9000, 6000)],
            COVER,
            COVER,
            "larger than a virtual display",
        ),
    ];
    for (modes, bounds, mode, why) in cases {
        assert_eq!(screens(modes, bounds, mode, true), None, "{why}");
    }
}

#[test]
fn an_unfold_is_reported_once_after_the_picture() {
    let mut follow = started(fold());
    // The burst of a real unfold: every size on the way starts the wait again.
    let mut now = 1000;
    for size in PASSING {
        assert_eq!(follow.sample(now, at(size)), []);
        assert!(follow.held_ms(now) > 0, "the picture waits too");
        now += 80;
    }
    assert_eq!(follow.sample(now, at(INNER)), []);
    assert_eq!(follow.wait_ms(now), Some(QUIET_MS));
    // Callbacks without a change, such as a refresh rate, don't prolong it.
    assert_eq!(follow.sample(now + 300, at(INNER)), []);
    assert_eq!(follow.wait_ms(now + 300), Some(QUIET_MS - 300));
    assert_eq!(follow.sample(now + 499, at(INNER)), []);
    assert_eq!(follow.sample(now + 500, at(INNER)), [Action::Picture]);
    assert_eq!(follow.held_ms(now + 500), 0);
    // Frames of the old picture prove nothing.
    assert_eq!(follow.shown(now + 510, at(INNER), 1972, 1248), []);
    assert_eq!(
        follow.shown(now + 540, at(INNER), 2448, 1848),
        [select(1, Panel::B, (2448, 1848))]
    );
    assert_eq!(follow.shown(now + 550, at(INNER), 2448, 1848), []);
    assert_eq!(follow.result(1, Reason::Applied, Some(Panel::B)), []);
    assert_eq!(follow.wait_ms(now + 600), None);
    // Nothing more, whatever Android repeats, and however the device is held.
    assert_eq!(follow.sample(now + 9000, at((1848, 2448))), []);
    assert_eq!(follow.wait_ms(now + 9000), None);
}

#[test]
fn a_fold_and_the_way_back_use_new_sequences_from_either_screen() {
    for (screens, home, away) in [
        (fold(), COVER, INNER),
        (
            Screens {
                first: (2448, 1848),
                other: (1972, 1248),
            },
            INNER,
            COVER,
        ),
    ] {
        let mut follow = started(screens);
        let mut now = 1000;
        for (sequence, (size, panel)) in [(away, Panel::B), (home, Panel::A), (away, Panel::B)]
            .into_iter()
            .enumerate()
        {
            for passing in PASSING.iter().rev() {
                assert_eq!(follow.sample(now, at(*passing)), []);
                now += 60;
            }
            assert_eq!(follow.sample(now, at(size)), []);
            now += QUIET_MS;
            assert_eq!(follow.sample(now, at(size)), [Action::Picture]);
            let sequence = sequence as u32 + 1;
            let picture = (size.0 as u16, size.1 as u16);
            assert_eq!(
                follow.shown(now + 40, at(size), size.0 as i32, size.1 as i32),
                [select(sequence, panel, picture)]
            );
            assert_eq!(follow.result(sequence, Reason::Applied, Some(panel)), []);
            now += 1000;
        }
    }
}

#[test]
fn a_size_that_only_passes_by_never_reaches_the_pc() {
    for size in PASSING {
        let mut follow = started(fold());
        assert_eq!(follow.sample(1000, at(size)), []);
        assert_eq!(follow.sample(1000 + QUIET_MS, at(size)), []);
        assert_eq!(follow.wait_ms(1500), Some(ASTRAY_MS - QUIET_MS));
        assert_eq!(follow.held_ms(2999), 1);
        // It stays: the picture may follow it as it always did, the PC is left alone.
        assert_eq!(follow.sample(3000, at(size)), []);
        assert_eq!((follow.held_ms(3000), follow.wait_ms(3000)), (0, None));
        // Another odd size does not hold the picture back again.
        assert_eq!(follow.sample(3100, at((900, 700))), []);
        assert_eq!(follow.held_ms(3100), 0);
        // Back on the cover nothing changed; the inner screen is a fold like any other.
        assert_eq!(follow.sample(4000, at(COVER)), []);
        assert_eq!(follow.sample(4500, at(COVER)), []);
        assert_eq!(follow.sample(5000, at(INNER)), []);
        assert_eq!(follow.sample(5500, at(INNER)), [Action::Picture]);
    }
    // Several odd sizes in a row share one limit.
    let mut follow = started(fold());
    follow.sample(1000, at(PASSING[0]));
    follow.sample(2900, at(PASSING[1]));
    assert_eq!(follow.wait_ms(2900), Some(100));
}

#[test]
fn bounds_and_mode_must_agree() {
    let mut follow = started(fold());
    let halfway = Sample {
        mode: INNER,
        ..at(COVER)
    };
    assert_eq!(follow.sample(1000, halfway), []);
    assert_eq!(follow.sample(1400, at(INNER)), []);
    assert_eq!(follow.sample(1500, at(INNER)), []);
    assert_eq!(follow.sample(1900, at(INNER)), [Action::Picture]);
}

#[test]
fn turning_or_another_mode_of_the_same_screen_is_no_fold() {
    let mut follow = started(fold());
    for size in [(1248, 1972), (986, 624), COVER] {
        assert_eq!(follow.sample(1000, at(size)), []);
        assert_eq!((follow.held_ms(1000), follow.wait_ms(1000)), (0, None));
    }
    // Nor does it take back a request for that screen.
    let mut follow = asked();
    assert_eq!(follow.sample(1700, at((1848, 2448))), []);
    assert_eq!(follow.result(1, Reason::Applied, Some(Panel::B)), []);
}

#[test]
fn folding_back_before_the_pc_heard_of_it_sends_nothing() {
    // Before the screen was certain.
    let mut follow = started(fold());
    follow.sample(1000, at(INNER));
    assert_eq!(follow.sample(1300, at(COVER)), []);
    assert_eq!(follow.sample(1800, at(COVER)), []);
    assert_eq!(follow.wait_ms(1800), None);
    // While the picture was on its way: only the picture turns back.
    let mut follow = started(fold());
    follow.sample(1000, at(INNER));
    assert_eq!(follow.sample(1500, at(INNER)), [Action::Picture]);
    assert_eq!(follow.sample(1550, at(COVER)), []);
    assert_eq!(follow.shown(1560, at(COVER), 2448, 1848), []);
    assert_eq!(follow.sample(2050, at(COVER)), [Action::Picture]);
    assert_eq!(follow.shown(2060, at(COVER), 1972, 1248), []);
    assert_eq!(follow.wait_ms(2060), None);
}

#[test]
fn a_newer_change_takes_an_unanswered_request_back_at_once() {
    let mut follow = asked();
    assert_eq!(
        follow.sample(1700, at(PASSING[1])),
        [Action::Cancel { sequence: 2 }]
    );
    // Too late to mean anything: the PC may have gone back since.
    assert_eq!(follow.result(1, Reason::Applied, Some(Panel::B)), []);
    assert_eq!(follow.result(2, Reason::Cancelled, Some(Panel::A)), []);
    assert_eq!(follow.sample(1800, at(COVER)), []);
    assert_eq!(follow.sample(2300, at(COVER)), [Action::Picture]);
    // The PC is told in any case, as nobody knows how far it got.
    assert_eq!(
        follow.shown(2340, at(COVER), 1972, 1248),
        [select(3, Panel::A, (1972, 1248))]
    );
    assert_eq!(follow.result(3, Reason::Applied, Some(Panel::A)), []);
    // The same for a screen that comes back to where it was.
    let mut follow = asked();
    follow.sample(1700, at(PASSING[1]));
    follow.sample(1800, at(INNER));
    assert_eq!(follow.sample(2300, at(INNER)), [Action::Picture]);
    assert_eq!(
        follow.shown(2310, at(INNER), 2448, 1848),
        [select(3, Panel::B, (2448, 1848))]
    );
}

#[test]
fn a_frame_is_checked_against_the_screen_of_that_moment() {
    let mut follow = started(fold());
    follow.sample(1000, at(INNER));
    follow.sample(1500, at(INNER));
    // Android moved on before its callback came.
    assert_eq!(follow.shown(1550, at(COVER), 2448, 1848), []);
    assert_eq!(follow.wait_ms(1550), Some(QUIET_MS));
}

#[test]
fn a_smaller_picture_of_the_same_shape_counts_and_another_shape_does_not() {
    let shown = |width, height| {
        let mut follow = started(fold());
        follow.sample(1000, at(INNER));
        follow.sample(1500, at(INNER));
        follow.shown(1550, at(INNER), width, height)
    };
    for (width, height) in [(2448, 1848), (1632, 1232), (1280, 966), (1280, 965)] {
        assert_eq!(
            shown(width, height),
            [select(1, Panel::B, (width as u16, height as u16))]
        );
    }
    for (width, height) in [
        (1972, 1248),
        (1280, 960),
        (1848, 2448),
        (1920, 1080),
        (0, 0),
        (-1, 1848),
        (70_000, 52_843),
    ] {
        assert_eq!(shown(width, height), [], "{width}x{height}");
    }
}

#[test]
fn a_window_or_another_display_takes_the_request_back_and_asks_nothing_by_itself() {
    let mut follow = asked();
    assert_eq!(
        follow.sample(1700, hidden(INNER)),
        [Action::Cancel { sequence: 2 }]
    );
    assert_eq!(follow.sample(1800, hidden(COVER)), []);
    assert_eq!((follow.held_ms(1800), follow.wait_ms(1800)), (0, None));
    assert_eq!(follow.shown(1900, hidden(INNER), 2448, 1848), []);
    // Back in front: what was under way is finished, on the screen in use then.
    assert_eq!(follow.sample(9000, at(INNER)), []);
    assert_eq!(follow.sample(9500, at(INNER)), [Action::Picture]);

    // Without anything under way, going and coming back is no reason to ask.
    let mut follow = started(fold());
    for now in [1000, 3000] {
        assert_eq!(follow.sample(now, hidden((900, 700))), []);
        assert_eq!(follow.sample(now + 1000, at(COVER)), []);
        assert_eq!(follow.wait_ms(now + 1000), None);
    }
    // Folded meanwhile: that is a real change once the stream is in front again.
    follow.sample(5000, hidden(INNER));
    assert_eq!(follow.sample(6000, at(INNER)), []);
    assert_eq!(follow.sample(6500, at(INNER)), [Action::Picture]);
    // A window opened while the picture was on its way only delays it.
    assert_eq!(follow.sample(6600, hidden(INNER)), []);
    assert_eq!(follow.sample(8000, at(INNER)), []);
    assert_eq!(follow.sample(8500, at(INNER)), [Action::Picture]);
    assert_eq!(
        follow.shown(8510, at(INNER), 2448, 1848),
        [select(1, Panel::B, (2448, 1848))]
    );
}

#[test]
fn a_fold_during_the_start_counts_once_the_stream_is_in_front() {
    let mut follow = Follow::new(fold());
    assert_eq!(follow.sample(0, hidden(COVER)), []);
    assert_eq!(follow.sample(400, hidden(INNER)), []);
    assert_eq!(follow.held_ms(400), 0, "the picture follows as always");
    assert_eq!(follow.sample(3000, at(INNER)), []);
    assert_eq!(follow.sample(3500, at(INNER)), [Action::Picture]);
}

#[test]
fn a_refusal_is_said_once_and_the_next_fold_may_ask_again() {
    let mut follow = asked();
    assert_eq!(
        follow.result(1, Reason::WindowsRefused, Some(Panel::A)),
        [Action::Notice]
    );
    // Scaled on the inner screen; no second try there.
    assert_eq!(follow.sample(3000, at((1848, 2448))), []);
    assert_eq!(follow.sample(3100, hidden(INNER)), []);
    assert_eq!(follow.sample(4000, at(INNER)), []);
    assert_eq!(follow.wait_ms(4000), None);
    // Folded again the PC already has that size.
    follow.sample(5000, at(COVER));
    assert_eq!(follow.sample(5500, at(COVER)), [Action::Picture]);
    assert_eq!(follow.shown(5600, at(COVER), 1972, 1248), []);
    // Unfolded once more it is asked, and a second refusal stays quiet.
    follow.sample(7000, at(INNER));
    follow.sample(7500, at(INNER));
    assert_eq!(
        follow.shown(7600, at(INNER), 2448, 1848),
        [select(2, Panel::B, (2448, 1848))]
    );
    assert_eq!(follow.result(2, Reason::Busy, Some(Panel::A)), []);
}

#[test]
fn only_the_screen_in_use_counts_as_applied() {
    for display in [None, Some(Panel::A)] {
        let mut follow = asked();
        assert_eq!(
            follow.result(1, Reason::Applied, display),
            [Action::Notice],
            "{display:?}"
        );
    }
    let mut follow = asked();
    assert_eq!(follow.result(7, Reason::Applied, Some(Panel::B)), []);
    assert_eq!(follow.result(1, Reason::Applied, Some(Panel::B)), []);
    // The same answer again says nothing new.
    assert_eq!(follow.result(1, Reason::Unknown, None), []);
}

#[test]
fn silence_or_a_lost_display_ends_it_for_this_connection() {
    let mut silent = asked();
    assert_eq!(silent.wait_ms(1600), Some(ANSWER_MS));
    let late = 1600 + ANSWER_MS;
    assert_eq!(silent.sample(late - 1, at(INNER)), []);
    assert_eq!(
        silent.sample(late, at(INNER)),
        [Action::Cancel { sequence: 2 }, Action::Notice]
    );
    let mut lost = asked();
    assert_eq!(
        lost.result(1, Reason::RollbackUnverified, None),
        [Action::Notice]
    );
    let mut unsent = asked();
    assert_eq!(unsent.not_sent(), [Action::Notice]);
    assert_eq!(unsent.not_sent(), []);
    for mut follow in [silent, lost, unsent] {
        assert_eq!(follow.result(1, Reason::Applied, Some(Panel::B)), []);
        assert_eq!(follow.sample(late + 1000, at(COVER)), []);
        assert_eq!(follow.sample(late + 2000, at(COVER)), []);
        assert_eq!(follow.shown(late + 2100, at(COVER), 1972, 1248), []);
        assert_eq!(
            (follow.held_ms(late + 2100), follow.wait_ms(late + 2100)),
            (0, None)
        );
    }
}

/// A slow PC first undoes an earlier change and then fails at this one: its answer comes after
/// many seconds, and the next fold is followed as ever.
#[test]
fn a_slow_answer_does_not_end_the_following() {
    let mut follow = asked();
    assert_eq!(follow.sample(1600 + 15_000, at(INNER)), []);
    assert_eq!(
        follow.result(1, Reason::CaptureTimeout, Some(Panel::A)),
        [Action::Notice]
    );
    follow.sample(18_000, at(COVER));
    follow.sample(18_500, at(COVER));
    follow.sample(20_000, at(INNER));
    assert_eq!(follow.sample(20_500, at(INNER)), [Action::Picture]);
    assert_eq!(
        follow.shown(20_600, at(INNER), 2448, 1848),
        [select(2, Panel::B, (2448, 1848))]
    );
}

#[test]
fn a_picture_that_never_comes_leaves_the_pc_alone() {
    let mut follow = started(fold());
    follow.sample(1000, at(INNER));
    follow.sample(1500, at(INNER));
    assert_eq!(follow.wait_ms(1500), Some(PICTURE_MS));
    assert_eq!(follow.sample(4499, at(INNER)), []);
    assert_eq!(follow.sample(4500, at(INNER)), [Action::Notice]);
    assert_eq!(follow.shown(4600, at(INNER), 2448, 1848), []);
    assert_eq!(follow.wait_ms(4600), None);
}

/// What can happen in any order: to the device, to the picture, on the PC and on the way back.
#[derive(Clone, Copy, Debug)]
enum Event {
    Cover,
    Inner,
    Passing,
    Hide,
    Front,
    Wait,
    Frame,
    PcActs,
    Answer,
}

const EVENTS: [Event; 9] = [
    Event::Cover,
    Event::Inner,
    Event::Passing,
    Event::Hide,
    Event::Front,
    Event::Wait,
    Event::Frame,
    Event::PcActs,
    Event::Answer,
];

/// A device, its picture and a PC that does what it is asked, one step at a time.
struct World {
    follow: Follow,
    now: u64,
    sample: Sample,
    /// Since when the display has looked like this.
    since: u64,
    picture: (u32, u32),
    /// The requests under way to the PC, and its answers.
    to_pc: Vec<Action>,
    answers: Vec<(u32, Reason, Panel)>,
    pc: Panel,
    sequence: u32,
    /// The request without an answer or a withdrawal.
    open: bool,
}

impl World {
    fn new() -> Self {
        Self {
            follow: started(fold()),
            now: 0,
            sample: at(COVER),
            since: 0,
            picture: COVER,
            to_pc: Vec::new(),
            answers: Vec::new(),
            pc: Panel::A,
            sequence: 0,
            open: false,
        }
    }

    fn screen(&self) -> Option<Panel> {
        match self.sample.bounds {
            COVER => Some(Panel::A),
            INNER => Some(Panel::B),
            _ => None,
        }
    }

    fn look(&mut self, sample: Sample) {
        if sample != self.sample {
            self.since = self.now;
        }
        self.sample = sample;
        let actions = self.follow.sample(self.now, sample);
        self.act(actions);
    }

    fn step(&mut self, event: Event) {
        self.now += 20;
        let in_front = self.sample.in_front;
        let bounds = |size| Sample {
            in_front,
            ..at(size)
        };
        match event {
            Event::Cover => self.look(bounds(COVER)),
            Event::Inner => self.look(bounds(INNER)),
            Event::Passing => self.look(bounds(PASSING[1])),
            Event::Hide => self.look(hidden(self.sample.bounds)),
            Event::Front => self.look(at(self.sample.bounds)),
            Event::Wait => {
                self.now += QUIET_MS;
                self.look(self.sample);
            }
            Event::Frame => {
                let (width, height) = self.picture;
                let actions = self
                    .follow
                    .shown(self.now, self.sample, width as i32, height as i32);
                self.act(actions);
            }
            Event::PcActs => self.pc_acts(),
            Event::Answer => {
                if !self.answers.is_empty() {
                    let (sequence, reason, panel) = self.answers.remove(0);
                    self.open &= sequence != self.sequence;
                    let actions = self.follow.result(sequence, reason, Some(panel));
                    self.act(actions);
                }
            }
        }
    }

    /// The PC takes one message: it follows a selection unless its withdrawal came with it.
    fn pc_acts(&mut self) {
        if self.to_pc.is_empty() {
            return;
        }
        if let Action::Select {
            sequence, panel, ..
        } = self.to_pc.remove(0)
        {
            let withdrawn = matches!(self.to_pc.first(), Some(Action::Cancel { .. }));
            let reason = if withdrawn {
                Reason::Cancelled
            } else {
                self.pc = panel;
                Reason::Applied
            };
            self.answers.push((sequence, reason, self.pc));
        }
    }

    fn act(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Picture => self.picture = self.sample.bounds,
                Action::Notice => panic!("a PC that follows is no reason for a notice"),
                Action::Cancel { sequence } => {
                    assert!(self.open, "nothing to take back");
                    assert_eq!(sequence, self.sequence + 1);
                    (self.sequence, self.open) = (sequence, false);
                    self.to_pc.push(action);
                }
                Action::Select {
                    sequence, panel, ..
                } => {
                    assert!(!self.open, "the earlier one was not taken back");
                    assert_eq!(sequence, self.sequence + 1);
                    assert!(self.sample.in_front);
                    assert_eq!(Some(panel), self.screen());
                    assert_eq!(self.picture, self.sample.bounds, "no picture of it yet");
                    assert!(self.now - self.since >= QUIET_MS, "not certain yet");
                    (self.sequence, self.open) = (sequence, true);
                    self.to_pc.push(action);
                }
            }
        }
    }
}

/// Every order of five events after an unfold: the rules above hold at each step, and once the device rests on
/// a screen the PC has that screen's size.
#[test]
fn the_pc_ends_up_with_the_screen_in_use_after_any_order_of_events() {
    let runs = EVENTS.len().pow(5);
    for run in 0..runs {
        let mut world = World::new();
        let mut rest = run;
        // Unfolded and certain, so that the short runs reach the interesting part.
        for event in [Event::Inner, Event::Wait] {
            world.step(event);
        }
        for _ in 0..5 {
            world.step(EVENTS[rest % EVENTS.len()]);
            rest /= EVENTS.len();
        }
        for screen in [Event::Inner, Event::Cover] {
            world.step(Event::Front);
            world.step(screen);
            for _ in 0..4 {
                for event in [Event::Frame, Event::PcActs, Event::PcActs] {
                    world.step(event);
                }
                for _ in 0..3 {
                    world.step(Event::Answer);
                }
                world.step(Event::Wait);
            }
            assert_eq!(Some(world.pc), world.screen(), "run {run}");
            assert_eq!(world.follow.wait_ms(world.now), None, "run {run}");
        }
    }
}
