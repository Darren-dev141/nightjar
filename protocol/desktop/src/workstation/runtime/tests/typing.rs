//! What the person types and clicks while the window in use has no input on the PC.

use super::*;
use std::sync::mpsc::{Receiver, Sender, channel};

/// What reaches the PC, each with its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Got {
    /// Nightjar asks for the window's input.
    Asked(u64),
    Key(u64, u16, bool),
    Mouse(u64, u32, Mouse),
    Wheel(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mouse {
    Down,
    Move,
    Up,
}

/// SDL numbers its keys as the PC does.
const A: u16 = 0x04;
const B: u16 = 0x05;
const C: u16 = 0x06;
const SHIFT: u16 = 0xE1;

enum Tell {
    EndInput,
    /// Refuse so many requests for an input.
    Refuse(u32),
}

/// Work with a PC that shows these windows, list by list. Window 20 is in use and has its input.
struct Work {
    rt: WorkSessionRuntime<FakeWindowBackend>,
    sink: NoopVideoSink,
    shift: bool,
    got: Receiver<Got>,
    tell: Sender<Tell>,
    pc: std::thread::JoinHandle<()>,
}

fn run_pc(
    mut transport: ServerTransport,
    (token, generation): (&str, u64),
    lists: Vec<Vec<Track>>,
    told: &Receiver<Tell>,
    got: &Sender<Got>,
) {
    let mut lists = (0x11..).zip(lists);
    let (mut input, mut inputs, mut refuse) = (None, 0xa0, 0);
    loop {
        match told.try_recv() {
            Ok(Tell::EndInput) => {
                let route = transport.route(Service::Input).cloned().unwrap();
                transport.stop(&route).unwrap();
                input = None;
            }
            Ok(Tell::Refuse(times)) => refuse = times,
            Err(_) => {}
        }
        let raw = match transport.receive_if_ready() {
            Ok(Some(raw)) => raw,
            Ok(None) => {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            Err(_) => return,
        };
        if is_input_bind(&raw) {
            let window = u64::from_le_bytes(raw[40..48].try_into().unwrap());
            inputs += 1;
            let _ = transport.respond(|srv, raw, send| -> Result<(), WireError> {
                let bind = srv.receive(token, generation, raw)?;
                if refuse > 0 {
                    refuse -= 1;
                    return Err(WireError::Denied);
                }
                let (channel, reply) = bind.input([inputs; 16])?;
                input = Some((window, channel));
                send_reply(send, &reply)
            });
            let _ = got.send(Got::Asked(window));
        } else if raw.starts_with(b"RWBN") {
            let (id, tracks) = lists.next().expect("a list too many");
            let keys = answer_video_bind(&mut transport, token, generation, [id; 16], &tracks);
            send_first_pictures(&mut transport, generation, &tracks, &keys);
        } else if raw.starts_with(b"RWST") {
            input = None;
        } else if let Some((window, channel)) = input.as_mut() {
            let (window, (_, event)) = (*window, channel.open(&raw).unwrap());
            let _ = got.send(match event {
                WireInputEvent::Key { code, down } => Got::Key(window, code, down),
                WireInputEvent::Move { x, .. } => Got::Mouse(window, x, Mouse::Move),
                WireInputEvent::Button { x, down, .. } => {
                    Got::Mouse(window, x, if down { Mouse::Down } else { Mouse::Up })
                }
                WireInputEvent::Wheel { .. } => Got::Wheel(window),
                _ => continue,
            });
        }
    }
}

impl Work {
    fn with(lists: &[&[u64]]) -> Self {
        let lists = (1..).zip(lists);
        Self::of(lists.map(|(list, windows)| tracks_of(windows, list)))
    }

    fn of(lists: impl Iterator<Item = Vec<Track>>) -> Self {
        let lists = lists.collect();
        let (server, ticket, record, client_id) = loopback_pc();
        let attachment = (ticket.attachment_token.clone(), ticket.generation);
        let ((tell, told), (sends, got)) = (channel(), channel());
        let pc = std::thread::spawn(move || {
            let (token, generation) = (attachment.0.as_str(), attachment.1);
            let transport = accept(server, token, generation);
            run_pc(transport, (token, generation), lists, &told, &sends);
        });
        let mut work = Self {
            rt: connect(ticket, &record, &client_id).unwrap(),
            sink: NoopVideoSink::default(),
            shift: false,
            got,
            tell,
            pc,
        };
        work.opens(20);
        work.goes_to(20);
        work.has_input(20);
        work.got(&[Got::Asked(20)]);
        work
    }

    #[track_caller]
    fn window(&self, window: u64) -> SurfaceKey {
        let windows = self.rt.windows().surface_keys();
        let this = |key: &SurfaceKey| key.window == WindowId::new(window);
        windows.into_iter().find(this).expect("no such window")
    }

    fn polls(&mut self) {
        poll_a_while(&mut self.rt, &mut self.sink);
    }

    #[track_caller]
    fn until(&mut self, there: impl Fn(&WorkSessionRuntime<FakeWindowBackend>) -> bool) {
        poll_while(&mut self.rt, &mut self.sink, |rt| !there(rt));
        assert!(there(&self.rt));
    }

    #[track_caller]
    fn gets_a_picture(&mut self, window: u64) {
        let has = |rt: &WorkSessionRuntime<_>, key: SurfaceKey| {
            key.window == WindowId::new(window) && had_a_picture(rt, key)
        };
        self.until(|rt| {
            rt.windows()
                .surface_keys()
                .into_iter()
                .any(|key| has(rt, key))
        });
    }

    /// The window has its first picture and shows. The system decides about the focus.
    #[track_caller]
    fn opens(&mut self, window: u64) {
        self.gets_a_picture(window);
        self.draws(window);
        self.until(|rt| !rt.windows().waits_for_a_new_window());
    }

    #[track_caller]
    fn draws(&mut self, window: u64) {
        let window = self.window(window);
        draw(&mut self.rt, window);
    }

    fn goes_to(&mut self, window: u64) {
        self.rt.handle_window_focus(self.window(window));
    }

    #[track_caller]
    fn has_input(&mut self, window: u64) {
        let there = |key: SurfaceKey| key.window == WindowId::new(window);
        self.until(|rt| rt.input_surface().is_some_and(there));
    }

    /// Nightjar asks for the next list, as when a program opens a window. That takes the input away.
    #[track_caller]
    fn next_list(&mut self) {
        self.rt.request_video_renegotiation();
        assert!(!self.rt.has_input_route());
    }

    fn key(&mut self, key: u16, down: bool) {
        self.sends(key, down, false);
    }

    /// A key that stays down comes again and again.
    fn repeats(&mut self, key: u16) {
        self.sends(key, true, true);
    }

    fn sends(&mut self, key: u16, down: bool, repeat: bool) {
        if key == SHIFT {
            self.shift = down;
        }
        let shift = if self.shift {
            SDL_KMOD_LSHIFT
        } else {
            SDL_KMOD_NONE
        };
        let key = SDL_Scancode(key.into());
        let _ = self
            .rt
            .handle_sdl_key(key, shift, down, repeat, &mut self.sink);
    }

    fn types(&mut self, keys: &[u16]) {
        for &key in keys {
            self.key(key, true);
            self.key(key, false);
        }
    }

    fn mouse(&mut self, window: u64, x: u32, action: Mouse) {
        let action = match action {
            Mouse::Down => PointerAction::Down(1),
            Mouse::Move => PointerAction::Move,
            Mouse::Up => PointerAction::Up(1),
        };
        let window = self.window(window);
        self.rt.handle_sdl_pointer(window, x as f32, 10.0, action);
    }

    fn hears(&self) -> Option<LostInput> {
        self.rt.lost_input(Instant::now())
    }

    /// Exactly this has reached the PC since the last time, in this order.
    #[track_caller]
    fn got(&self, expected: &[Got]) {
        let next = || self.got.recv_timeout(Duration::from_secs(3)).ok();
        let got: Vec<Got> = expected.iter().map_while(|_| next()).collect();
        assert_eq!(got, expected);
        assert_eq!(self.got.try_iter().next(), None);
    }

    /// Leaves Work. Nothing more may have reached the PC.
    #[track_caller]
    fn end(mut self) {
        self.polls();
        drop(self.rt);
        self.pc.join().unwrap();
        assert_eq!(self.got.try_iter().next(), None);
    }
}

fn typed(window: u64, keys: &[u16]) -> Vec<Got> {
    let both = |&key: &u16| [true, false].map(|down| Got::Key(window, key, down));
    keys.iter().flat_map(both).collect()
}

/// Every new list takes the input away, for half a second or more.
#[test]
fn what_is_typed_and_clicked_while_a_new_list_comes_arrives_in_order() {
    let mut work = Work::with(&[&[10, 20], &[10, 20]]);
    work.types(&[A]);
    work.got(&typed(20, &[A]));

    work.next_list();
    work.types(&[B]);
    // The mouse moves first. Then a click into another field, and a letter that is meant for it.
    for action in [Mouse::Move, Mouse::Down, Mouse::Up] {
        work.mouse(20, 300, action);
    }
    work.key(C, true);
    // Held down, it goes on once the window has its input again. Nothing piles up until then.
    work.repeats(C);
    work.has_input(20);
    work.repeats(C);
    work.key(C, false);
    let click = [Mouse::Down, Mouse::Up].map(|action| Got::Mouse(20, 300, action));
    let behind = [true, true, false].map(|down| Got::Key(20, C, down));
    let before = typed(20, &[B]);
    work.got(&[&[Got::Asked(20)], &before[..], &click, &behind].concat());
    assert_eq!(work.hears(), None);
    work.end();
}

/// The PC ends the input over a release whose press it never got.
#[test]
fn a_key_whose_press_was_lost_never_comes_up_on_the_pc() {
    let mut work = Work::with(&[&[10, 20], &[10, 20]]);
    // The PC lets go of this one when the gap begins.
    work.key(A, true);
    work.got(&[Got::Key(20, A, true)]);
    work.tell.send(Tell::Refuse(2)).unwrap();
    work.next_list();
    work.key(B, true);
    let lost = Some(LostInput::UntilClick);
    work.until(|rt| rt.lost_input(Instant::now()) == lost);
    work.got(&[Got::Asked(20), Got::Asked(20)]);

    work.mouse(20, 300, Mouse::Down);
    work.has_input(20);
    assert_eq!(work.hears(), None);
    work.key(A, false);
    work.key(B, false);
    work.types(&[C]);
    let click = [Got::Asked(20), Got::Mouse(20, 300, Mouse::Down)];
    work.got(&[&click[..], &typed(20, &[C])].concat());
    work.end();
}

#[test]
fn an_input_that_the_pc_ended_comes_back_with_the_next_key_but_not_again_and_again() {
    let mut work = Work::with(&[&[10, 20]]);
    work.tell.send(Tell::EndInput).unwrap();
    work.until(|rt| !rt.has_input_route());
    // Nobody types. The PC may have a new window in front, and asking would put this one before it.
    let over = Instant::now() + Duration::from_millis(600);
    while Instant::now() < over {
        work.polls();
    }
    work.got(&[]);
    work.types(&[A]);
    work.has_input(20);
    work.got(&[&[Got::Asked(20)], &typed(20, &[A])[..]].concat());

    work.tell.send(Tell::EndInput).unwrap();
    work.until(|rt| !rt.has_input_route());
    work.types(&[B]);
    assert_eq!(work.hears(), Some(LostInput::UntilClick));
    work.mouse(20, 300, Mouse::Down);
    work.types(&[C]);
    assert_eq!(work.hears(), None);
    work.has_input(20);
    let click = [Got::Asked(20), Got::Mouse(20, 300, Mouse::Down)];
    work.got(&[&click[..], &typed(20, &[C])].concat());
    work.end();
}

/// A dialog over the window in use ends its input and its picture. Nothing was lost, and the window
/// needs no click afterwards, also when that happens twice in a row.
#[test]
fn a_dialog_over_the_window_in_use_is_neither_a_loss_nor_a_fault() {
    const LISTS: [&[u64]; 3] = [&[10, 20]; 3];
    let mut work = Work::with(&LISTS);
    for _ in 0..2 {
        work.types(&[A]);
        work.got(&typed(20, &[A]));
        work.tell.send(Tell::EndInput).unwrap();
        work.until(|rt| !rt.has_input_route());
        work.rt.note_ended_window(work.window(20), Instant::now());
        let later = Instant::now() + Duration::from_secs(1);
        assert_eq!(work.rt.lost_input(later), None);
        work.next_list();
        work.has_input(20);
        work.got(&[Got::Asked(20)]);
    }
    work.end();
}

/// The PC may not have taken the last letters, except when the window only changed its size.
#[test]
fn whoever_types_while_the_window_changes_hears_of_it_unless_it_has_another_size() {
    // Nightjar can ask for the next list before it hears that the input ended.
    for ends_first in [true, false] {
        for (width, note) in [(1280, Some(LostInput::Some)), (1000, None)] {
            let mut lists = [1, 2].map(|list| tracks_of(&[10, 20], list));
            for window in &mut lists[1] {
                window.width = width;
            }
            let mut work = Work::of(lists.into_iter());
            work.types(&[A, B, C]);
            work.got(&typed(20, &[A, B, C]));
            if ends_first {
                work.tell.send(Tell::EndInput).unwrap();
                work.until(|rt| !rt.has_input_route());
            }
            work.rt.note_ended_window(work.window(20), Instant::now());
            assert_eq!(work.hears(), None);
            work.next_list();
            work.has_input(20);
            work.got(&[Got::Asked(20)]);
            assert_eq!(work.hears(), note, "{ends_first} {width}");
            work.end();
        }
    }
}

/// The window is black meanwhile and shows no note.
#[test]
fn a_note_goes_on_where_it_stopped_when_the_person_comes_back_to_work() {
    let mut work = Work::with(&[&[10, 20], &[10, 20]]);
    work.tell.send(Tell::EndInput).unwrap();
    work.until(|rt| !rt.has_input_route());
    // This one waits for the input.
    work.types(&[A]);
    let _ = work.rt.handle_release_input(&mut work.sink);
    let left = Instant::now();
    for _ in 0..10 {
        work.polls();
        assert_eq!(work.hears(), None);
    }
    work.goes_to(20);
    work.has_input(20);
    work.got(&[Got::Asked(20)]);
    assert_eq!(work.hears(), Some(LostInput::Some));
    let later = left + Duration::from_secs(6);
    assert_eq!(work.rt.lost_input(later), Some(LostInput::Some));
    work.end();
}

/// A click that waited too long is lost, and letters after it could go into the field before. Only
/// the next click brings the input back, also if the PC's answer was on its way.
#[test]
fn after_a_lost_click_only_the_next_one_brings_the_input_back() {
    const LISTS: [&[u64]; 3] = [&[10, 20]; 3];
    let mut work = Work::with(&LISTS);
    for (list, asked) in [(2, false), (3, true)] {
        work.next_list();
        work.mouse(20, 300, Mouse::Down);
        if asked {
            work.until(|rt| rt.pending_input_surface.is_some());
        }
        let late = Instant::now() + Duration::from_secs(3);
        assert!(!work.rt.gap.settle(&work.rt.controller, late));
        let window = window_key(20, list);
        work.until(|rt| had_a_picture(rt, window) && rt.pending_input_surface.is_none());
        work.polls();
        assert!(!work.rt.has_input_route());
        work.types(&[A]);
        assert_eq!(work.hears(), Some(LostInput::UntilClick));
        work.got(if asked { &[Got::Asked(20)] } else { &[] });

        for action in [Mouse::Down, Mouse::Up] {
            work.mouse(20, 300, action);
        }
        work.has_input(20);
        let click = [Mouse::Down, Mouse::Up].map(|action| Got::Mouse(20, 300, action));
        work.got(&[&[Got::Asked(20)], &click[..]].concat());
    }
    work.end();
}

/// The PC changed the window's size, and the picture before still shows. What was clicked on can be
/// anywhere now, and the letters after it could go into another field.
#[test]
fn a_click_on_the_picture_before_a_change_of_size_is_lost_with_what_follows() {
    let mut lists = [1, 2].map(|list| tracks_of(&[10, 20], list));
    for window in &mut lists[1] {
        window.width = 1000;
    }
    let mut work = Work::of(lists.into_iter());
    // The list is there, and the PC is busy.
    work.tell.send(Tell::Refuse(1)).unwrap();
    work.next_list();
    let changed = Some(window_key(20, 2));
    work.until(|rt| rt.input_blocked_surface == changed);
    work.mouse(20, 300, Mouse::Down);
    work.types(&[A]);
    let lost = Some(LostInput::UntilClick);
    work.until(|rt| rt.lost_input(Instant::now()) == lost);
    work.polls();
    work.got(&[Got::Asked(20), Got::Asked(20)]);

    work.draws(20);
    work.mouse(20, 300, Mouse::Down);
    work.types(&[A]);
    work.has_input(20);
    let click = [Got::Asked(20), Got::Mouse(20, 300, Mouse::Down)];
    work.got(&[&click[..], &typed(20, &[A])].concat());
    work.end();
}

#[test]
fn letters_for_the_window_before_never_reach_a_new_one_and_the_person_hears_of_it() {
    let mut work = Work::with(&[&[10, 20], &[10, 20, 30]]);
    work.next_list();
    work.types(&[A]);
    work.opens(30);
    work.types(&[B]);
    assert_eq!(work.hears(), None);
    work.goes_to(30);
    assert_eq!(work.hears(), Some(LostInput::Some));
    work.types(&[C]);
    work.has_input(30);
    work.got(&[&[Got::Asked(30)], &typed(30, &[C])[..]].concat());
    work.end();
}

/// The PC doesn't say which window it has in front. A second window of a program can open behind the
/// first one, and the person goes on typing where they are.
#[test]
fn whoever_types_on_beside_a_new_window_does_not_wait_for_it() {
    let mut work = Work::with(&[&[10, 20], &[10, 20, 30]]);
    work.next_list();
    work.gets_a_picture(30);
    work.types(&[A]);
    work.polls();
    assert_eq!(work.rt.pending_input_surface, None, "it doesn't show yet");
    let on_the_screen = Instant::now();
    work.opens(30);
    assert!(work.rt.new_window_opened >= Some(on_the_screen));
    work.types(&[B]);
    work.polls();
    assert_eq!(
        work.rt.pending_input_surface, None,
        "the focus can still move"
    );
    work.rt.new_window_opened = Some(Instant::now() - NEW_FOCUS_SOON);
    // Nobody types on with these: the Shift may be meant for the new window, and the B is only held.
    work.types(&[SHIFT]);
    work.repeats(B);
    let _ = work.rt.poll_channels_or_teardown(&mut work.sink);
    assert_eq!(work.rt.pending_input_surface, None);
    work.types(&[C]);
    let _ = work.rt.poll_channels_or_teardown(&mut work.sink);
    assert_eq!(work.rt.pending_input_surface, Some(work.window(20)));
    work.has_input(20);
    work.got(&[&[Got::Asked(20)], &typed(20, &[A, B, SHIFT, C])[..]].concat());
    work.end();
}

/// An Enter that opened a dialog and is still held would answer it at once.
#[test]
fn a_key_held_in_the_window_before_does_not_go_on_in_a_new_one() {
    let mut work = Work::with(&[&[10, 20], &[10, 20, 30]]);
    work.key(A, true);
    work.got(&[Got::Key(20, A, true)]);
    work.next_list();
    work.opens(30);
    work.goes_to(30);
    work.has_input(30);
    work.repeats(A);
    work.key(A, false);
    work.types(&[B]);
    work.got(&[&[Got::Asked(30)], &typed(30, &[B])[..]].concat());
    work.end();
}

/// What the person does, and what comes of it on the PC.
type Way<'a> = (&'a dyn Fn(&mut Work), &'a [Got]);

#[test]
fn a_shift_that_stays_down_through_a_gap_goes_down_again_with_what_follows() {
    const LISTS: [&[u64]; 5] = [&[10, 20]; 5];
    let mut work = Work::with(&LISTS);
    work.rt.set_capabilities(WorkstationCapabilities {
        wheel_input: true,
        ..Default::default()
    });
    let (down, up) = (Got::Key(20, SHIFT, true), Got::Key(20, SHIFT, false));
    work.key(SHIFT, true);
    work.types(&[A]);
    work.got(&[&[down], &typed(20, &[A])[..]].concat());
    // A letter in the gap. Then a letter, a click and the wheel after one.
    work.next_list();
    work.types(&[B]);
    work.has_input(20);
    work.got(&[&[Got::Asked(20), down], &typed(20, &[B])[..]].concat());
    let click = |work: &mut Work| work.mouse(20, 300, Mouse::Down);
    let wheel = |work: &mut Work| {
        let window = work.window(20);
        let turned = work
            .rt
            .handle_sdl_wheel(window, 300.0, 10.0, 0.0, 1.0, false);
        assert_eq!(turned, 1);
    };
    let ways: [Way<'_>; 3] = [
        (&|work| work.types(&[C]), &typed(20, &[C])),
        (&click, &[Got::Mouse(20, 300, Mouse::Down)]),
        (&wheel, &[Got::Wheel(20)]),
    ];
    for (way, came) in ways {
        work.next_list();
        work.has_input(20);
        work.polls();
        work.got(&[Got::Asked(20)]);
        way(&mut work);
        work.got(&[&[down], came].concat());
    }
    work.key(SHIFT, false);
    work.got(&[up]);
    work.end();
}

#[test]
fn nothing_is_kept_after_release_input_or_for_a_viewer() {
    // Coming back asks for a list too, since pictures were missed.
    let mut work = Work::with(&[&[10, 20], &[10, 20], &[10, 20]]);
    let _ = work.rt.handle_release_input(&mut work.sink);
    work.types(&[A]);
    // The window is black by now. The click that wakes it up can't be aimed at anything.
    work.mouse(20, 300, Mouse::Down);
    work.has_input(20);
    work.mouse(20, 300, Mouse::Up);
    work.got(&[Got::Asked(20)]);

    work.rt.endpoint.role = Role::Viewer;
    work.next_list();
    work.types(&[B]);
    work.rt.endpoint.role = Role::Control;
    work.has_input(20);
    work.got(&[Got::Asked(20)]);
    assert_eq!(work.hears(), None);
    work.end();
}
