//! The controller mouse without a window: the ticks, the input queue, the input filter, the
//! warps, automatic mouse mode, its reading of the PC's states and the stick's seat are the
//! stream's own; the clock, the PC, the compositor and the loop around them are made up.

use super::sc26_warp_echo_tests::{TestInput, motion_event, test_shared};
use super::*;
use crate::stream::mouse_mode::{AutoMouse, PointerMap, host_state};
use crate::stream::stick_mouse::{Reading, Seat, mouse_lines, seat};
use nightjar_core::input::packets::magic;
use nightjar_policy::cursor_mode::{Mode, controller_follow_tolerance, echo_tolerance};
use nightjar_policy::stick_pointer::position_at;
use rubylight_protocol::cursor_shape::{CursorPosition, CursorState};
use std::time::{Duration, Instant};

const PICTURE: (u32, u32) = (3840, 2160);
/// Microseconds: how finely time goes by, a 120 Hz loop, the controller mouse's 250 Hz, a
/// compositor that tells of a warp after the next one was made.
const STEP: u64 = 100;
const PASS: u64 = 8_333;
const TICK: u64 = 4_000;
const COMPOSITOR: u64 = 10_000;
const CENTRE: (i32, i32) = (1920, 1080);

fn norm(at: i32, extent: u32) -> u16 {
    CursorPosition::normalize(at, extent)
}

/// The state of a cursor shown at `at`.
fn shown(at: (i32, i32), seq: u32) -> CursorState {
    CursorState {
        visible: true,
        composited: false,
        x_norm: norm(at.0, PICTURE.0),
        y_norm: norm(at.1, PICTURE.1),
        clip: None,
        seq,
    }
}

/// A game that shows its cursor, turns its view by where that is with each of its pictures, and
/// puts it back in the middle.
struct Game {
    period: u64,
    next: u64,
    /// How far it turned, in counts, to and fro.
    turned: f64,
}

/// Input since the PC last told its cursor (`ClientCursorRelay`'s `motion`).
#[derive(Clone, Copy)]
struct Motion {
    relative: bool,
    /// A picture was captured after it.
    fresh: bool,
}

/// A PC with a 4K desktop. It tells the cursor of the picture it captured last: when that
/// changed, and once more where something holds the cursor against the input
/// (rust/core/input-policy/src/client_cursor.rs, `take_state_with_os`).
struct Pc {
    cursor: (i32, i32),
    captured: (i32, i32),
    capture: u64,
    next_capture: u64,
    presented: bool,
    motion: Option<Motion>,
    injected: VecDeque<(i32, i32)>,
    game: Option<Game>,
    /// Input and states on their way: when they arrive.
    input: VecDeque<(u64, Vec<u8>)>,
    states: VecDeque<(u64, CursorState)>,
    one_way: u64,
    sent: (i32, i32),
    seq: u32,
}

impl Pc {
    fn new(one_way: u64, cursor: (i32, i32)) -> Self {
        Self {
            cursor,
            captured: cursor,
            capture: 1_000_000 / 120,
            next_capture: 3_000,
            presented: false,
            motion: None,
            injected: VecDeque::new(),
            game: None,
            input: VecDeque::new(),
            states: VecDeque::new(),
            one_way,
            sent: cursor,
            seq: 0,
        }
    }

    /// `take_state_with_os`: what the control loop tells after input and after each picture.
    fn tell(&mut self, now: u64) {
        if self.sent == self.captured {
            let Some(motion) = self.motion.filter(|motion| motion.fresh) else {
                return;
            };
            // 0.25 % of the longer side.
            let near = |at: &(i32, i32)| {
                (at.0 - self.captured.0).abs() <= 9 && (at.1 - self.captured.1).abs() <= 9
            };
            if !motion.relative && self.injected.iter().any(near) {
                self.motion = None;
                return;
            }
        }
        self.sent = self.captured;
        self.motion = None;
        self.seq += 1;
        let state = shown(self.captured, self.seq);
        self.states.push_back((now + self.one_way, state));
    }

    fn apply(&mut self, data: &[u8]) {
        let at = |i: usize| i32::from(i16::from_be_bytes([data[i], data[i + 1]]));
        let kind = u32::from_le_bytes(data[4..8].try_into().expect("four bytes"));
        let (to, relative) = if kind == magic::MOUSE_MOVE_ABS {
            let scale = |at: i32, of: i32, extent: u32| at * (extent as i32 - 1) / (of - 1);
            let to = (
                scale(at(8), at(14), PICTURE.0),
                scale(at(10), at(16), PICTURE.1),
            );
            if self.injected.len() == 16 {
                self.injected.pop_front();
            }
            self.injected.push_back(to);
            (to, false)
        } else if matches!(kind, magic::MOUSE_MOVE_REL | magic::MOUSE_MOVE_REL_LEGACY) {
            ((self.cursor.0 + at(8), self.cursor.1 + at(10)), true)
        } else {
            return;
        };
        self.cursor = (
            to.0.clamp(0, PICTURE.0 as i32 - 1),
            to.1.clamp(0, PICTURE.1 as i32 - 1),
        );
        self.motion = Some(Motion {
            relative: relative || self.motion.is_some_and(|motion| motion.relative),
            fresh: false,
        });
    }

    fn run(&mut self, now: u64) {
        while let Some((_, data)) = self.input.pop_front_if(|(at, _)| *at <= now) {
            self.apply(&data);
            self.tell(now);
        }
        if let Some(game) = self.game.as_mut().filter(|game| game.next <= now) {
            game.next += game.period;
            let off = (self.cursor.0 - CENTRE.0, self.cursor.1 - CENTRE.1);
            game.turned += f64::from(off.0).hypot(f64::from(off.1));
            self.cursor = CENTRE;
            self.presented = true;
        }
        if self.next_capture <= now {
            self.next_capture += self.capture;
            if std::mem::take(&mut self.presented) || self.captured != self.cursor {
                self.captured = self.cursor;
                if let Some(motion) = self.motion.as_mut() {
                    motion.fresh = true;
                }
                self.tell(now);
            }
        }
    }
}

/// The stream's side of it.
struct Rig {
    base: Instant,
    shared: Shared<TestInput>,
    auto: AutoMouse,
    pads: Gamepads,
    pc: Pc,
    /// The stick gets the pointer here when automatic mode gives it; without, as before it could.
    moves_here: bool,
    /// The rule the ticks go by, from the last pass (`Streaming::stick_may_point`).
    points: bool,
    /// The device's pointer, in stream pixels, and where SDL last heard it is.
    pointer: (f32, f32),
    sdl: (f32, f32),
    /// The compositor's own reports of warps, on their way.
    echoes: VecDeque<(u64, (f32, f32))>,
    /// Pointer motion that got past the filter, though no mouse moved.
    strays: usize,
    /// How often the pointer went where the PC put its cursor while the stick had it.
    followed: usize,
    /// Positions the PC was sent.
    positions: usize,
    next_pass: u64,
    next_tick: u64,
    /// A tick ran in this step.
    ticked: bool,
}

impl Rig {
    /// A stick held to the right at `deflection`, with the pointer and the PC's cursor at `start`.
    fn new(one_way: u64, deflection: i16, start: (i32, i32)) -> Self {
        let mut pads = Gamepads::default();
        pads.push_test_mouse_pad((deflection, 0), (0, 0));
        let mut auto = AutoMouse::new(PICTURE, None);
        let state = shown(start, 0);
        auto.policy.on_state(0, host_state(&state), None, (0, 0));
        assert_eq!(auto.policy.decision().mode, Mode::Absolute);
        assert!(!auto.policy.stick_may_point(0), "nothing says so yet");
        let start_at = (start.0 as f32, start.1 as f32);
        Self {
            base: Instant::now(),
            shared: test_shared(false),
            auto,
            pads,
            pc: Pc::new(one_way, start),
            moves_here: true,
            points: false,
            pointer: start_at,
            sdl: start_at,
            echoes: VecDeque::new(),
            strays: 0,
            followed: 0,
            positions: 0,
            next_pass: 0,
            next_tick: 0,
            ticked: false,
        }
    }

    /// [`Self::new`] after the stick got the pointer, with the time it is then.
    fn pointing(one_way: u64, deflection: i16, start: (i32, i32)) -> (Self, u64) {
        let mut rig = Self::new(one_way, deflection, start);
        let mut now = 0;
        while !rig.points {
            assert!(now < 1_000_000, "the PC's cursor went along all the time");
            rig.run(now, now + STEP, |_, _| ());
            now += STEP;
        }
        rig.run(now, now + 100_000, |_, _| ());
        (rig, now + 100_000)
    }

    fn deflect(&mut self, to: (i16, i16)) {
        self.pads = Gamepads::default();
        self.pads.push_test_mouse_pad(to, (0, 0));
    }

    fn at(&self, now: u64) -> Instant {
        self.base + Duration::from_micros(now)
    }

    /// Pointer motion SDL has to tell of; it says nothing where nothing moved.
    fn motion(&mut self, to: (f32, f32), now: u64) {
        let by = (to.0 - self.sdl.0, to.1 - self.sdl.1);
        self.sdl = to;
        if by == (0.0, 0.0) {
            return;
        }
        let mut event = motion_event(SDL_MouseID(0), to.0, to.1, by.0, by.1);
        let now = self.at(now);
        // SAFETY: a complete motion event.
        let kept = unsafe { route_with_now(&self.shared, &mut event, || now) };
        self.strays += usize::from(kept);
    }

    /// `Streaming::warp_pointer`, on Wayland: SDL reports the move itself at once, and the
    /// compositor does later.
    fn warp(&mut self, to: (f32, f32), now: u64) {
        self.pointer = to;
        let warps = self.shared.pending_warps.clone();
        warps.warp(to.0, to.1, self.at(now), || self.motion(to, now));
        self.echoes.push_back((now + COMPOSITOR, to));
    }

    /// `Streaming::follow_mouse` after the ticks' notices, with the picture as large as the window.
    fn pass(&mut self, now: u64) {
        let ms = now / 1000;
        let map = PointerMap {
            rect: (0.0, 0.0, PICTURE.0 as f32, PICTURE.1 as f32),
            flipped: false,
            density: 1.0,
            window: (PICTURE.0 as f32, PICTURE.1 as f32),
            picture: PICTURE,
        };
        let moved = self.pads.take_mouse_moves();
        if moved != (0, 0) {
            self.auto.policy.note_stick_move(ms, moved.0, moved.1);
        }
        for at in std::mem::take(&mut *lock(&self.shared.sent_positions)) {
            self.auto.policy.note_sent(at.0, at.1);
        }
        while let Some((_, state)) = self.pc.states.pop_front_if(|(at, _)| *at <= now) {
            self.auto.heard(state);
        }
        let may_point = |rig: &Self| rig.moves_here && rig.auto.policy.stick_may_point(ms);
        let stick = lock(&self.shared.stick).as_ref().map(StickPointer::at);
        let reading = Reading {
            now: ms,
            local: map.local(self.sdl.0, self.sdl.1),
            stick: stick.filter(|_| may_point(self)),
            controller_mouse: true,
            tolerance: echo_tolerance(PICTURE, map.stream_pixels_per_unit()),
            follow_tolerance: controller_follow_tolerance(PICTURE),
        };
        if let Some(moved) = self.auto.read_states(reading, |_| ()) {
            self.followed += usize::from(reading.stick.is_some());
            self.warp(map.window_point(moved.to), now);
            if moved.send {
                let at = position_at(PICTURE, moved.to);
                self.shared.input.with_input(|q| {
                    let _ = q.send_mouse_position(at.0, at.1, at.2, at.3);
                });
                self.auto.policy.note_sent(moved.to.0, moved.to.1);
            }
        }
        self.points = may_point(self);
        if !self.points {
            *lock(&self.shared.stick) = None;
            return;
        }
        let at = Seat {
            pointer: self.sdl,
            warping: self.shared.pending_warps.expected(self.at(now)),
            host: self.auto.policy.warp_target(),
            clip: None,
        };
        seat(&mut lock(&self.shared.stick), &map, at);
        // `Streaming::follow_stick`.
        let moved = lock(&self.shared.stick)
            .as_mut()
            .and_then(StickPointer::take_moved);
        if let Some(to) = moved {
            self.warp(map.stick_point(to), now);
        }
    }

    /// One tick, from the loop or from the controller thread while it waits in the present.
    fn tick(&mut self, now: u64) {
        let at = self.at(now);
        let desktop = self.auto.policy.stick_moves_desktop(now / 1000);
        let picture = (PICTURE.0 as i32, PICTURE.1 as i32);
        let lines = mouse_lines(Some(desktop && self.moves_here), false, picture);
        self.pads.set_mouse_lines(lines);
        let points = self.points;
        let (shared, pads) = (&self.shared, &mut self.pads);
        shared.input.with_input(|q| {
            shared.with_stick(points, |stick| pads.update_mouse_at(at, stick, q));
        });
        for packet in self
            .shared
            .input
            .drain_packets(at + Duration::from_millis(1))
        {
            let kind = u32::from_le_bytes(packet.data[4..8].try_into().expect("four bytes"));
            self.positions += usize::from(kind == magic::MOUSE_MOVE_ABS);
            let arrives = now + 1_000 + self.pc.one_way;
            self.pc.input.push_back((arrives, packet.data));
        }
    }

    /// Runs until `end`, telling `watch` of every step's time.
    fn run(&mut self, from: u64, end: u64, mut watch: impl FnMut(&mut Self, u64)) {
        for now in (from..end).step_by(STEP as usize) {
            if self.echoes.front().is_some_and(|(at, _)| *at <= now) {
                let (_, to) = self.echoes.pop_front().expect("checked");
                self.motion(to, now);
            }
            self.pc.run(now);
            if self.next_pass <= now {
                self.next_pass += PASS;
                self.pass(now);
            }
            self.ticked = self.next_tick <= now;
            if self.ticked {
                self.next_tick += TICK;
                self.tick(now);
            }
            watch(self, now);
        }
    }
}

/// The deflection as the pads tell it.
fn held(stick: f64) -> i16 {
    (stick * f64::from(i16::MAX)) as i16
}

/// How long the pointer takes to be where each tick of a held stick wants it, in microseconds:
/// the middle one and the longest.
fn delays(one_way: u64, here: bool) -> (u64, u64) {
    let (mut rig, from) = if here {
        Rig::pointing(one_way, i16::MAX, (100, 1000))
    } else {
        let mut rig = Rig::new(one_way, i16::MAX, (100, 1000));
        rig.moves_here = false;
        (rig, 0)
    };
    // What the stick asks for, tick by tick, and when the pointer got there.
    let mut plan = Gamepads::default();
    plan.push_test_mouse_pad((i16::MAX, 0), (0, 0));
    plan.set_mouse_lines(if here { PICTURE.1 as i32 } else { 0 });
    let start = lock(&rig.shared.stick).as_ref().map(StickPointer::at);
    let start = start.unwrap_or((norm(100, PICTURE.0), norm(1000, PICTURE.1)));
    let mut asked = StickPointer::new(PICTURE, start);
    let mut queue = InputQueue::new(&nightjar_core::control::HostCapabilities::default());
    let mut waiting: VecDeque<(u64, f32)> = VecDeque::new();
    let mut taken = Vec::new();
    let mut last = 0;
    let end = from + 400_000;
    rig.run(from, end, |rig, now| {
        if rig.ticked {
            plan.update_mouse_at(rig.at(now), Some(&mut asked), &mut queue);
            let x = f32::from(asked.at().0) / 65535.0 * (PICTURE.0 - 1) as f32;
            waiting.push_back((now, x));
        }
        while let Some((at, _)) = waiting.pop_front_if(|(_, x)| rig.pointer.0 >= *x - 1.5) {
            taken.push(now - at);
            last = now;
        }
    });
    assert!(
        taken.len() > 60 && last > from + 200_000,
        "it kept up: {taken:?}"
    );
    taken.sort_unstable();
    (taken[taken.len() / 2], taken[taken.len() - 1])
}

/// The figure the owner asked for: from the stick to the pointer's place on this device. The PC's
/// report decides it with relative moves; a stick that moves the pointer itself is there within a
/// pass of the loop, however far away the PC is.
#[test]
fn a_stick_moves_the_pointer_here_at_once_however_far_the_pc_is() {
    for round_trip in [1_000, 10_000, 40_000] {
        let before = delays(round_trip / 2, false);
        let after = delays(round_trip / 2, true);
        eprintln!(
            "@@ round trip {} ms: before {:.1} ms (longest {:.1}), after {:.1} ms (longest {:.1})",
            round_trip / 1000,
            before.0 as f64 / 1000.0,
            before.1 as f64 / 1000.0,
            after.0 as f64 / 1000.0,
            after.1 as f64 / 1000.0,
        );
        assert!(after.1 <= PASS + STEP, "{after:?} at {round_trip}");
        assert!(before.0 >= round_trip + TICK, "{before:?} at {round_trip}");
    }
}

/// How long the stick sends relative moves before the pointer is its own: what a push after
/// switching the controller mouse on, or after a game, feels like.
#[test]
fn a_stick_has_the_pointer_within_a_fifth_of_a_second() {
    for round_trip in [2_000, 40_000] {
        for stick in [0.4, 0.6, 1.0] {
            let mut rig = Rig::new(round_trip / 2, held(stick), (100, 1000));
            let mut since = None;
            rig.run(0, 1_000_000, |rig, now| {
                since = since.or(rig.points.then_some(now));
            });
            eprintln!("@@ stick {stick}, round trip {round_trip} us: the pointer after {since:?}");
            assert!(since.is_some_and(|at| at <= 280_000), "{since:?}");
        }
    }
}

/// The PC reports every place the stick sent, long after the pointer left it: none of them pulls
/// the pointer back, and no motion of the pointer's own goes to the PC as the mouse's.
#[test]
fn neither_the_pcs_reports_nor_the_compositors_pull_the_pointer_back() {
    for round_trip in [1_000, 10_000, 40_000, 120_000] {
        let (mut rig, from) = Rig::pointing(round_trip / 2, 20_000, (100, 1000));
        rig.followed = 0;
        let mut last = rig.pointer.0;
        let mut back = 0;
        rig.run(from, from + 500_000, |rig, _| {
            back += usize::from(rig.pointer.0 < last);
            last = rig.pointer.0;
        });
        assert!(last > 200.0, "it moved: {last}");
        assert_eq!((back, rig.followed, rig.strays), (0, 0, 0));
        // Let go: the PC's cursor and the pointer are at the same place.
        rig.deflect((0, 0));
        rig.run(from + 500_000, from + 1_500_000, |_, _| ());
        assert!((rig.pc.cursor.0 as f32 - rig.pointer.0).abs() <= 1.0);
        assert_eq!((rig.followed, rig.strays, rig.points), (0, 0, true));
    }
}

/// Pushes all over a desktop, with rests between: the stick gets the pointer in the first ones and
/// keeps it, and the PC's cursor ends where the pointer is.
#[test]
fn on_a_desktop_the_stick_keeps_the_pointer() {
    let ways: [(f64, f64); 9] = [
        (0.9, 0.2),
        (-0.5, 0.6),
        (0.3, -0.3),
        (-1.0, 0.0),
        (0.0, 0.7),
        (0.6, 0.6),
        (-0.4, -0.9),
        (1.0, 0.1),
        (-0.2, 0.4),
    ];
    for round_trip in [2_000, 40_000, 120_000] {
        let mut rig = Rig::new(round_trip / 2, 0, (1500, 900));
        let (mut now, mut lost, mut had) = (0, 0, false);
        for (i, (x, y)) in ways.iter().cycle().take(27).enumerate() {
            let push = 150_000 + i as u64 * 53_000 % 500_000;
            let rest = 60_000 + i as u64 * 97_000 % 700_000;
            for (to, long) in [((held(*x), held(*y)), push), ((0, 0), rest)] {
                rig.deflect(to);
                rig.run(now, now + long, |rig, _| {
                    lost += usize::from(had && !rig.points);
                    had = rig.points;
                });
                now += long;
            }
        }
        rig.run(now, now + 500_000, |_, _| ());
        assert_eq!((lost, rig.followed, had), (0, 0, true), "at {round_trip}");
        let off = (rig.pc.cursor.0 as f32 - rig.pointer.0).abs();
        assert!(off <= 1.0, "{off} px apart at {round_trip}");
    }
}

/// Someone at the PC, or a game, puts its cursor elsewhere while the stick is held: the pointer
/// goes there once and on from there.
#[test]
fn a_move_the_pc_makes_itself_is_followed_once() {
    let (mut rig, from) = Rig::pointing(20_000, 20_000, (100, 1000));
    let from = from + 500_000;
    rig.run(from - 500_000, from, |_, _| ());
    assert_eq!(rig.followed, 0);
    rig.pc.cursor = (2500, 300);
    // The stick's next position moves the PC's cursor on before the next picture is captured, so
    // this one is captured at once.
    rig.pc.next_capture = from;
    let mut away = 0;
    rig.run(from, from + 500_000, |rig, now| {
        away += usize::from(now > from + 60_000 && rig.pointer.0 < 2490.0);
    });
    assert_eq!((rig.followed, away), (1, 0), "not back and forth");
    assert!(rig.pointer.0 > 2510.0 && (rig.pointer.1 - 300.0).abs() <= 1.0);
    assert!((rig.pc.cursor.1 - 300).abs() <= 1, "nor does the PC's stay");
}

/// A game that shows its cursor and puts it back with every picture, under a held stick: it gets
/// relative moves alone, at the pace it always got, so its view turns by what the stick asks for.
#[test]
fn a_game_that_puts_its_visible_cursor_back_turns_as_the_stick_asks() {
    for stick in [0.2, 0.4, 0.6, 1.0] {
        for fps in [30, 60, 120] {
            for round_trip in [2_000, 40_000] {
                // Captured at the display's pace, or picture by picture with the game.
                for capture in [1_000_000 / 120, 1_000_000 / fps] {
                    for phase in [0, 5] {
                        let mut rig = Rig::new(round_trip / 2, held(stick), CENTRE);
                        rig.pc.capture = capture;
                        rig.pc.next_capture = capture * phase / 7;
                        let period = 1_000_000 / fps;
                        rig.pc.game = Some(Game {
                            period,
                            next: period / 2,
                            turned: 0.0,
                        });
                        let mut had = false;
                        rig.run(0, 1_500_000, |rig, _| had |= rig.points);
                        let turned = rig.pc.game.map_or(0.0, |game| game.turned);
                        // `mouse_stick_curve` at the pace of 1080 lines.
                        let asked = 1280.0 * stick.powi(3) * 1.5;
                        let what = format!(
                            "stick {stick} at {fps} fps, round trip {round_trip}, captured \
                             every {capture} from {phase}: turned {turned:.0} of {asked:.0}"
                        );
                        assert!(!had && rig.positions == 0, "{what}");
                        assert!((turned / asked - 1.0).abs() < 0.12, "{what}");
                    }
                }
            }
        }
    }
}

/// Such a game starts while the stick moves the pointer of a desktop. It is noticed as soon as the
/// PC captured its cursor where the game put it. Where every picture is captured after the stick's
/// next position, the reports are a desktop's until the stick rests, and it is noticed then. From
/// there on its view turns by what the stick asks for.
#[test]
fn a_game_that_starts_under_the_stick_is_noticed() {
    let mut never_captured = Vec::new();
    for stick in [0.4, 0.6, 1.0] {
        for fps in [30, 60, 120] {
            for round_trip in [2_000, 40_000] {
                let (mut rig, from) = Rig::pointing(round_trip / 2, held(stick), CENTRE);
                let starts = from + 400_000;
                rig.pc.game = Some(Game {
                    period: 1_000_000 / fps,
                    next: starts,
                    turned: 0.0,
                });
                rig.pc.cursor = CENTRE;
                let (mut captured, mut last) = (None, 0);
                let mut now = from + 1_700_000;
                rig.run(from, now, |rig, now| {
                    if now >= starts && rig.pc.captured == CENTRE {
                        captured = captured.or(Some(now));
                    }
                    last = if rig.points { now } else { last };
                });
                let what = format!("stick {stick} at {fps} fps, round trip {round_trip}");
                if let Some(captured) = captured {
                    let after = last.saturating_sub(captured);
                    eprintln!(
                        "@@ {what}: captured after {} us, noticed {after} us later",
                        captured - starts
                    );
                    assert!(after <= round_trip / 2 + 2 * PASS, "{what}: {after}");
                } else {
                    never_captured.push(what.clone());
                    rig.deflect((0, 0));
                    rig.run(now, now + 500_000, |_, _| ());
                    now += 500_000;
                    rig.deflect((held(stick), 0));
                }
                assert!(!rig.points, "{what}");
                let before = rig.pc.game.as_ref().map_or(0.0, |game| game.turned);
                rig.run(now, now + 1_000_000, |_, _| ());
                assert!(!rig.points, "{what}");
                let turned = rig.pc.game.as_ref().map_or(0.0, |game| game.turned) - before;
                let asked = 1280.0 * stick.powi(3);
                assert!((turned / asked - 1.0).abs() < 0.12, "{what}: {turned}");
            }
        }
    }
    eprintln!("@@ noticed when the stick rests: {never_captured:?}");
    assert!(never_captured.len() < 9, "{never_captured:?}");
}

/// Two warps before the compositor tells of the first: SDL's own reports inside the calls and
/// both late ones are dropped. With one remembered warp the first late one went to the PC as the
/// mouse's, at a place the pointer had left.
#[test]
fn every_motion_a_warp_makes_is_dropped() {
    let shared = test_shared(false);
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let event = |x: f32, ms: u64| {
        let mut event = motion_event(SDL_MouseID(0), x, 500.0, 40.0, 0.0);
        // SAFETY: a complete motion event.
        unsafe { route_with_now(&shared, &mut event, || at(ms)) }
    };
    let warps = shared.pending_warps.clone();
    assert!(!warps.warp(100.0, 500.0, at(0), || event(100.0, 0)));
    assert!(!warps.warp(140.0, 500.0, at(8), || event(140.0, 8)));
    assert!(!event(100.0, 10), "the compositor's for the first");
    assert!(!event(140.0, 18), "and for the second");
    assert!(warps.is_empty());
    assert!(event(141.0, 19), "the mouse's own motion goes on");
    // A warp nothing tells of is forgotten.
    warps.warp(300.0, 500.0, at(20), || ());
    assert!(warps.expected(at(100)));
    assert!(!warps.expected(at(271)));
}

/// The mouse and the stick share one pointer: each goes on from where the other left it.
#[test]
fn the_stick_goes_on_from_where_the_mouse_put_the_pointer() {
    let shared = test_shared(false);
    *lock(&shared.stick) = Some(StickPointer::new((1920, 1080), (0, 0)));
    shared.pointer_sent((960, 540, 1920, 1080));
    let mut pads = Gamepads::default();
    pads.push_test_mouse_pad((i16::MAX, 0), (0, 0));
    let mut queue = InputQueue::new(&nightjar_core::control::HostCapabilities::default());
    // Not while a game holds the PC's cursor: relative then, and the pointer stays.
    let now = Instant::now();
    shared.with_stick(false, |stick| {
        assert!(stick.is_none());
        pads.update_mouse_at(now, stick, &mut queue);
    });
    assert_eq!(lock(&shared.sent_positions).len(), 1, "the mouse's");
    let later = now + crate::controller_mouse::TICK_PERIOD;
    shared.with_stick(true, |stick| pads.update_mouse_at(later, stick, &mut queue));
    let sent: Vec<_> = lock(&shared.sent_positions).iter().copied().collect();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].1, sent[0].1);
    assert!((1..400).contains(&(sent[1].0 - sent[0].0)), "{sent:?}");
}
