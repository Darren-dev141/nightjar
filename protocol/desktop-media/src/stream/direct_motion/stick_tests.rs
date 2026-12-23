//! The controller mouse in absolute input, without a window: the ticks, the input queue, the
//! input filter, the warps and automatic mouse mode are the stream's own; the clock, the PC, the
//! compositor and the loop around them are made up.

use super::sc26_warp_echo_tests::{TestInput, motion_event, test_shared};
use super::*;
use crate::stream::mouse_mode::{AutoMouse, host_state};
use nightjar_core::input::packets::magic;
use nightjar_policy::cursor_mode::{Mode, controller_follow_tolerance, echo_tolerance};
use rubylight_protocol::cursor_shape::{CursorPosition, CursorState};
use std::time::{Duration, Instant};

const PICTURE: (u32, u32) = (3840, 2160);
/// Microseconds: a 120 Hz loop, the controller mouse's 250 Hz, a compositor that tells of a warp
/// after the next one was made.
const PASS: u64 = 8_333;
const TICK: u64 = 4_000;
const COMPOSITOR: u64 = 10_000;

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

/// A PC with a 4K desktop. Its control loop reads the cursor for the state it sends before it
/// applies the input that woke it (rust/host/stream/src/stream/control/event_loop.rs).
struct Pc {
    cursor: (i32, i32),
    /// Input and states on their way: when they arrive.
    input: VecDeque<(u64, Vec<u8>)>,
    states: VecDeque<(u64, CursorState)>,
    one_way: u64,
    sent: Option<(i32, i32)>,
    seq: u32,
}

impl Pc {
    fn report(&mut self, now: u64) {
        if self.sent == Some(self.cursor) {
            return;
        }
        self.sent = Some(self.cursor);
        self.seq += 1;
        let state = shown(self.cursor, self.seq);
        self.states.push_back((now + self.one_way, state));
    }

    fn apply(&mut self, data: &[u8]) {
        let at = |i: usize| i32::from(i16::from_be_bytes([data[i], data[i + 1]]));
        let kind = u32::from_le_bytes(data[4..8].try_into().expect("four bytes"));
        let to = if kind == magic::MOUSE_MOVE_ABS {
            let scale = |at: i32, of: i32, extent: u32| at * (extent as i32 - 1) / (of - 1);
            (
                scale(at(8), at(14), PICTURE.0),
                scale(at(10), at(16), PICTURE.1),
            )
        } else if matches!(kind, magic::MOUSE_MOVE_REL | magic::MOUSE_MOVE_REL_LEGACY) {
            (self.cursor.0 + at(8), self.cursor.1 + at(10))
        } else {
            return;
        };
        self.cursor = (
            to.0.clamp(0, PICTURE.0 as i32 - 1),
            to.1.clamp(0, PICTURE.1 as i32 - 1),
        );
    }

    fn run(&mut self, now: u64) {
        while let Some((_, data)) = self.input.pop_front_if(|(at, _)| *at <= now) {
            self.report(now);
            self.apply(&data);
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
    /// The device's pointer, in stream pixels, and where SDL last heard it is.
    pointer: (f32, f32),
    sdl: (f32, f32),
    /// The compositor's own reports of warps, on their way.
    echoes: VecDeque<(u64, (f32, f32))>,
    /// Pointer motion that got past the filter, though no mouse moved.
    strays: usize,
    /// How often the pointer went where the PC put its cursor.
    followed: usize,
}

impl Rig {
    /// A stick held to the right at `deflection`, with the pointer and the PC's cursor at `start`;
    /// `local`: the stick moves the pointer here, as it does now.
    fn new(one_way: u64, deflection: i16, start: (i32, i32), local: bool) -> Self {
        let mut pads = Gamepads::default();
        pads.push_test_mouse_pad((deflection, 0), (0, 0));
        pads.set_mouse_lines(PICTURE.1 as i32);
        let mut auto = AutoMouse::new(PICTURE, None);
        let state = shown(start, 0);
        auto.policy.on_state(0, host_state(&state), None, (0, 0));
        assert_eq!(auto.policy.decision().mode, Mode::Absolute);
        assert!(auto.stick_may_point(0));
        let shared = test_shared(false);
        if local {
            let at = (state.x_norm, state.y_norm);
            *lock(&shared.stick) = Some(StickPointer::new(PICTURE, at));
        }
        Self {
            base: Instant::now(),
            shared,
            auto,
            pads,
            pc: Pc {
                cursor: start,
                input: VecDeque::new(),
                states: VecDeque::new(),
                one_way,
                sent: Some(start),
                seq: 0,
            },
            pointer: (start.0 as f32, start.1 as f32),
            sdl: (start.0 as f32, start.1 as f32),
            echoes: VecDeque::new(),
            strays: 0,
            followed: 0,
        }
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

    /// `Streaming::follow_states`.
    fn states(&mut self, now: u64) {
        for at in std::mem::take(&mut *lock(&self.shared.sent_positions)) {
            self.auto.policy.note_sent(at.0, at.1);
        }
        let echo = echo_tolerance(PICTURE, 1.0);
        while let Some((_, state)) = self.pc.states.pop_front_if(|(at, _)| *at <= now) {
            let (ms, state) = (now / 1000, host_state(&state));
            let stick = lock(&self.shared.stick).as_ref().map(StickPointer::at);
            let follow = match stick {
                Some(at) => self.auto.policy.on_stick_state(ms, state, at, echo, true),
                None => {
                    let local = (
                        norm(self.sdl.0 as i32, PICTURE.0),
                        norm(self.sdl.1 as i32, PICTURE.1),
                    );
                    self.auto.policy.on_controller_mouse_state(
                        ms,
                        state,
                        Some(local),
                        echo,
                        controller_follow_tolerance(PICTURE),
                    )
                }
            };
            self.auto.note_recentring(ms, true);
            if let Some(to) = follow {
                self.followed += 1;
                self.warp(pixels(to), now);
                if let Some(stick) = lock(&self.shared.stick).as_mut() {
                    stick.place(to);
                }
            }
        }
    }

    /// One tick, from the loop or from the controller thread while it waits in the present.
    fn tick(&mut self, now: u64) {
        let at = self.at(now);
        let (shared, pads) = (&self.shared, &mut self.pads);
        shared.input.with_input(|q| {
            shared.with_stick(true, |stick| pads.update_mouse_at(at, stick, q));
        });
        for packet in self
            .shared
            .input
            .drain_packets(at + Duration::from_millis(1))
        {
            let arrives = now + 1_000 + self.pc.one_way;
            self.pc.input.push_back((arrives, packet.data));
        }
    }

    /// `Streaming::follow_stick`.
    fn follow_stick(&mut self, now: u64) {
        let moved = lock(&self.shared.stick)
            .as_mut()
            .and_then(StickPointer::take_moved);
        if let Some(to) = moved {
            self.warp(pixels(to), now);
        }
    }

    /// Runs until `end`, telling `watch` of every step's time.
    fn run(&mut self, from: u64, end: u64, mut watch: impl FnMut(&mut Self, u64)) {
        for now in (from..end).step_by(1) {
            let due = now % PASS == 0;
            if self.echoes.front().is_some_and(|(at, _)| *at <= now) {
                let (_, to) = self.echoes.pop_front().expect("checked");
                self.motion(to, now);
            }
            self.pc.run(now);
            if due {
                self.states(now);
                self.follow_stick(now);
            }
            if now % TICK == 0 {
                self.tick(now);
                watch(self, now);
            }
        }
    }
}

fn pixels(at: (u16, u16)) -> (f32, f32) {
    let axis = |at: u16, extent: u32| f32::from(at) / 65535.0 * (extent - 1) as f32;
    (axis(at.0, PICTURE.0).round(), axis(at.1, PICTURE.1).round())
}

/// How long the pointer takes to be where each tick of a held stick wants it, in microseconds:
/// the middle one and the longest.
fn delays(one_way: u64, local: bool) -> (u64, u64) {
    let mut rig = Rig::new(one_way, i16::MAX, (100, 1000), local);
    // What the stick asks for, tick by tick, and when the pointer got there.
    let mut plan = Gamepads::default();
    plan.push_test_mouse_pad((i16::MAX, 0), (0, 0));
    plan.set_mouse_lines(PICTURE.1 as i32);
    let mut asked = StickPointer::new(PICTURE, (norm(100, PICTURE.0), norm(1000, PICTURE.1)));
    let mut queue = InputQueue::new(&nightjar_core::control::HostCapabilities::default());
    let mut waiting: VecDeque<(u64, f32)> = VecDeque::new();
    let mut taken = Vec::new();
    let mut last = 0;
    let end = 400_000;
    for now in (0..end).step_by(TICK as usize) {
        plan.update_mouse_at(rig.at(now), Some(&mut asked), &mut queue);
        waiting.push_back((now, pixels(asked.at()).0));
        // Step by step, so the pointer's arrival is seen when it happens.
        for step in now..now + TICK {
            rig.run(step, step + 1, |_, _| ());
            while let Some((at, _)) = waiting.pop_front_if(|(_, x)| rig.pointer.0 >= *x - 1.5) {
                taken.push(step - at);
                last = step;
            }
        }
    }
    assert!(taken.len() > 60 && last > end / 2, "it kept up: {taken:?}");
    taken.sort_unstable();
    (taken[taken.len() / 2], taken[taken.len() - 1])
}

/// The figure the owner asked for: from the stick to the pointer's place on this device. The PC's
/// echo decides it with relative moves; a stick that moves the pointer itself is there within a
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
        assert!(after.1 <= PASS + 1, "{after:?} at {round_trip}");
        assert!(before.0 >= round_trip + TICK, "{before:?} at {round_trip}");
    }
}

/// The PC reports every place the stick sent, long after the pointer left it: none of them pulls
/// the pointer back, and no motion of the pointer's own goes to the PC as the mouse's.
#[test]
fn neither_the_pcs_reports_nor_the_compositors_pull_the_pointer_back() {
    for round_trip in [1_000, 10_000, 40_000] {
        let mut rig = Rig::new(round_trip / 2, 20_000, (100, 1000), true);
        let mut last = 0.0;
        let mut back = 0;
        rig.run(0, 500_000, |rig, _| {
            back += usize::from(rig.pointer.0 < last);
            last = rig.pointer.0;
        });
        assert!(last > 200.0, "it moved: {last}");
        assert_eq!((back, rig.followed, rig.strays), (0, 0, 0));
        // Let go: the PC's cursor and the pointer are at the same place.
        rig.pads = Gamepads::default();
        rig.run(500_000, 700_000, |_, _| ());
        assert!((rig.pc.cursor.0 as f32 - rig.pointer.0).abs() <= 1.0);
        assert_eq!((rig.followed, rig.strays), (0, 0));
    }
}

/// Someone at the PC, or a game, puts its cursor elsewhere while the stick is held: the pointer
/// goes there once and on from there.
#[test]
fn a_move_the_pc_makes_itself_is_followed_once() {
    let mut rig = Rig::new(20_000, 20_000, (100, 1000), true);
    rig.run(0, 200_000, |_, _| ());
    assert_eq!(rig.followed, 0);
    rig.pc.cursor = (2500, 300);
    // The stick's next position moves the PC's cursor on before the state is read again, so the
    // PC says so at once, as it does for a move of its own.
    rig.pc.report(200_000);
    rig.run(200_000, 500_000, |_, _| ());
    assert_eq!(rig.followed, 1, "not back and forth");
    assert!(rig.pointer.0 > 2500.0 && rig.pointer.1 == 300.0);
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
