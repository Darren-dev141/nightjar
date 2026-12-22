//! Fingers on the PC keyboard. egui's pointer is the first finger only and clicks when it lifts,
//! which loses every letter typed while another finger is still down. Here each finger presses the
//! key it lands on and lets go of that key when it lifts, as on a real keyboard: keys can be held
//! together, and the PC repeats one that stays down.

use egui::{Context, Event, PointerButton, Pos2, Rect, TouchId, TouchPhase, pos2};

use super::{
    KeyDef, MOD_EXTENDED, ModifierState, PcKeyEvent, PcKeyboardState, VK_LALT, VK_LCTRL, VK_LSHIFT,
    VK_LWIN,
};

/// A modifier held this long was meant to be held, not latched for the next key.
const HOLD: f64 = 0.4;

/// The header's corner around the close button, which itself is too small for a finger.
const CLOSE_CORNER: egui::Vec2 = egui::vec2(47.0, 40.0);

/// A key a finger holds down.
#[derive(Clone, Copy, Debug)]
struct Held {
    finger: TouchId,
    vk: u16,
    extended: bool,
    modifier: bool,
    since: f64,
    /// A modifier: another key was pressed with it.
    used: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Fingers {
    /// The fingers that landed in this pass, until a key takes them.
    landed: Vec<(TouchId, Pos2)>,
    /// Those of them that lifted in the same pass.
    lifted: Vec<TouchId>,
    held: Vec<Held>,
    /// The finger on the close button's corner.
    closing: Option<TouchId>,
    /// egui's pointer is a finger, so its clicks are none of the keyboard's.
    pointer: bool,
    /// The keyboard was opened by touch, so its keys have a finger's height.
    tall: bool,
}

impl PcKeyboardState {
    /// Says whether a finger opened the keyboard: call it before the first [`super::draw`] after
    /// that, as the keys keep their size while it is open.
    pub fn opened_by_finger(&mut self, finger: bool) {
        self.fingers.tall = finger;
    }

    /// Whether egui's clicks on the keys are a finger's, which [`Self::press_by_finger`] sends.
    pub(super) fn pointer_is_finger(&self) -> bool {
        self.fingers.pointer
    }

    /// A key's height: a finger needs more than a mouse.
    pub(super) fn key_height(&self, height: f32, screen: f32) -> f32 {
        if self.fingers.tall {
            height.max((screen * 0.07).min(56.0).round())
        } else {
            height
        }
    }

    /// Takes this pass's touches, before the keys are laid out.
    pub(super) fn follow_fingers(&mut self, ctx: &Context, out: &mut Vec<PcKeyEvent>) {
        self.fingers.landed.clear();
        self.fingers.lifted.clear();
        let corner = self.last_rect.map(|r| {
            Rect::from_min_max(
                pos2(r.right(), r.top()) - egui::vec2(CLOSE_CORNER.x, 0.0),
                pos2(r.right(), r.top() + CLOSE_CORNER.y),
            )
        });
        let (mut lifts, mut pressed) = (Vec::new(), false);
        let now = ctx.input(|i| {
            for event in &i.events {
                match *event {
                    Event::Touch {
                        id,
                        phase: TouchPhase::Start,
                        pos,
                        ..
                    } => {
                        if corner.is_some_and(|c| c.contains(pos)) {
                            self.fingers.closing = Some(id);
                        } else {
                            self.fingers.landed.push((id, pos));
                        }
                    }
                    Event::Touch {
                        id,
                        phase: phase @ (TouchPhase::End | TouchPhase::Cancel),
                        ..
                    } => {
                        if self.fingers.closing == Some(id) {
                            self.fingers.closing = None;
                            self.closed_by_user |= phase == TouchPhase::End;
                        } else if self.fingers.landed.iter().any(|&(f, _)| f == id) {
                            self.fingers.lifted.push(id);
                        } else {
                            lifts.push(id);
                        }
                    }
                    Event::PointerButton {
                        button: PointerButton::Primary,
                        pressed: true,
                        ..
                    } => pressed = true,
                    _ => {}
                }
            }
            i.time
        });
        if !self.fingers.landed.is_empty() || !self.fingers.held.is_empty() {
            self.fingers.pointer = true;
        } else if pressed {
            // A mouse or a pen: those send no touches.
            self.fingers.pointer = false;
        }
        for finger in lifts {
            self.lift(finger, now, out);
        }
        if self.closed_by_user {
            self.close(out);
        }
    }

    /// Presses `key`, drawn in `rect`, with a finger that landed on it. Returns whether a finger
    /// holds it, for its look.
    pub(super) fn press_by_finger(
        &mut self,
        rect: Rect,
        key: &KeyDef,
        now: f64,
        out: &mut Vec<PcKeyEvent>,
    ) -> bool {
        let landed = self
            .fingers
            .landed
            .iter()
            .position(|&(_, pos)| rect.contains(pos));
        if let Some(index) = landed {
            let (finger, _) = self.fingers.landed.swap_remove(index);
            // A second finger on a key that is down changes nothing.
            if !self.fingers.held.iter().any(|h| h.vk == key.vk) {
                self.press(finger, key, now, out);
            }
            if self.fingers.lifted.contains(&finger) {
                self.lift(finger, now, out);
                return true;
            }
        }
        self.fingers.held.iter().any(|h| h.vk == key.vk)
    }

    fn press(&mut self, finger: TouchId, key: &KeyDef, now: f64, out: &mut Vec<PcKeyEvent>) {
        if key.is_mod {
            self.toggle_modifier(key.vk, out);
        } else {
            out.push(self.key_event(key.vk, key.extended, true));
            for held in &mut self.fingers.held {
                held.used |= held.modifier;
            }
            // A latched modifier was for this key alone, and the next letter may come before this
            // one lifts. One that a finger holds stays.
            for vk in [VK_LSHIFT, VK_LCTRL, VK_LALT, VK_LWIN] {
                if !self.fingers.held.iter().any(|h| h.vk == vk) {
                    self.unlatch(vk, out);
                }
            }
        }
        self.fingers.held.push(Held {
            finger,
            vk: key.vk,
            extended: key.extended,
            modifier: key.is_mod,
            since: now,
            used: false,
        });
    }

    fn lift(&mut self, finger: TouchId, now: f64, out: &mut Vec<PcKeyEvent>) {
        let Some(index) = self.fingers.held.iter().position(|h| h.finger == finger) else {
            return;
        };
        let held = self.fingers.held.swap_remove(index);
        if !held.modifier {
            out.push(self.key_event(held.vk, held.extended, false));
        } else if held.used || now - held.since >= HOLD {
            self.unlatch(held.vk, out);
        }
    }

    /// Lets go of every key a finger holds. Its modifiers are the caller's.
    pub(super) fn lift_all(&mut self, out: &mut Vec<PcKeyEvent>) {
        for held in std::mem::take(&mut self.fingers.held) {
            if !held.modifier {
                out.push(self.key_event(held.vk, held.extended, false));
            }
        }
        self.fingers.landed.clear();
        self.fingers.closing = None;
    }

    /// Releases a modifier latched for one key; a locked one stays.
    fn unlatch(&mut self, vk: u16, out: &mut Vec<PcKeyEvent>) {
        if self.modifier_state(vk) != ModifierState::Sticky {
            return;
        }
        if let Some(slot) = self.modifier_slot(vk) {
            *slot = ModifierState::Off;
        }
        out.push(self.key_event(vk, false, false));
    }

    fn key_event(&self, vk: u16, extended: bool, down: bool) -> PcKeyEvent {
        PcKeyEvent {
            vk,
            down,
            modifiers: self.modifiers() | if extended { MOD_EXTENDED } else { 0 },
            flags: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{VK_BACKSPACE, draw};
    use super::*;
    use egui::{TouchDeviceId, vec2};

    const SHIFT: u16 = VK_LSHIFT;
    const A: u16 = 0x41;
    const B: u16 = 0x42;

    /// The keyboard on a touch screen, one egui pass at a time.
    struct Screen {
        ctx: Context,
        kb: PcKeyboardState,
        time: f64,
    }

    impl Screen {
        fn new() -> Self {
            crate::theme::own_palette();
            let ctx = Context::default();
            crate::theme::apply(&ctx);
            let mut kb = PcKeyboardState::default();
            kb.open(false);
            kb.opened_by_finger(true);
            let mut screen = Self { ctx, kb, time: 1.0 };
            // egui lays a new area out unseen in its first pass, to learn its size; the keyboard is
            // in its place from the second on.
            for _ in 0..2 {
                assert!(screen.pass(Vec::new()).is_empty());
            }
            screen
        }

        /// The keys that went down (`true`) and up in a pass with `events`.
        fn pass(&mut self, events: Vec<Event>) -> Vec<(u16, bool, u8)> {
            self.time += 0.01;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 960.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let mut sent = Vec::new();
            let kb = &mut self.kb;
            let mut out = self.ctx.run_ui(input, |ui| sent.extend(draw(ui.ctx(), kb)));
            out.textures_delta.clear();
            sent.iter().map(|e| (e.vk, e.down, e.modifiers)).collect()
        }

        /// Where a key is: the first place on a grid over the panel that presses it.
        fn find(&mut self, vk: u16) -> Pos2 {
            let panel = self.kb.last_rect.expect("drawn");
            let mut y = panel.top() + 46.0;
            while y < panel.bottom() {
                let mut x = panel.left() + 14.0;
                while x < panel.right() {
                    let mut probe = Screen {
                        ctx: self.ctx.clone(),
                        kb: self.kb.clone(),
                        time: self.time,
                    };
                    let sent = probe.pass(vec![touch(99, TouchPhase::Start, pos2(x, y))]);
                    probe.pass(vec![touch(99, TouchPhase::End, pos2(x, y))]);
                    self.time = probe.time;
                    if sent.first().is_some_and(|&(key, ..)| key == vk) {
                        return pos2(x, y);
                    }
                    x += 20.0;
                }
                y += 12.0;
            }
            panic!("no key {vk:#x}");
        }
    }

    fn touch(finger: u64, phase: TouchPhase, pos: Pos2) -> Event {
        Event::Touch {
            device_id: TouchDeviceId(1),
            id: TouchId(finger),
            phase,
            pos,
            force: None,
        }
    }

    fn click(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn letters_typed_with_overlapping_fingers_all_arrive_once() {
        let mut s = Screen::new();
        let (a, b) = (s.find(A), s.find(B));
        // SDL's virtual mouse comes with the first finger, as in the app.
        let down = s.pass(vec![
            Event::PointerMoved(a),
            click(a, true),
            touch(1, TouchPhase::Start, a),
        ]);
        assert_eq!(down, [(A, true, 0)]);
        assert_eq!(s.pass(vec![touch(2, TouchPhase::Start, b)]), [(B, true, 0)]);
        let up = s.pass(vec![click(a, false), touch(1, TouchPhase::End, a)]);
        assert_eq!(up, [(A, false, 0)], "and the virtual mouse's click is none");
        assert_eq!(s.pass(vec![touch(2, TouchPhase::End, b)]), [(B, false, 0)]);
        assert!(s.pass(Vec::new()).is_empty());
    }

    #[test]
    fn a_tap_within_one_pass_is_a_press_and_a_release() {
        let mut s = Screen::new();
        let a = s.find(A);
        let sent = s.pass(vec![
            touch(1, TouchPhase::Start, a),
            touch(1, TouchPhase::End, a),
        ]);
        assert_eq!(sent, [(A, true, 0), (A, false, 0)]);
        assert!(s.pass(Vec::new()).is_empty());
    }

    #[test]
    fn a_tapped_shift_is_for_one_letter_and_a_held_one_for_all() {
        let mut s = Screen::new();
        let (shift, a, b) = (s.find(SHIFT), s.find(A), s.find(B));
        let tap = |s: &mut Screen, finger, at| {
            let mut sent = s.pass(vec![touch(finger, TouchPhase::Start, at)]);
            sent.extend(s.pass(vec![touch(finger, TouchPhase::End, at)]));
            sent
        };
        assert_eq!(tap(&mut s, 1, shift), [(SHIFT, true, 1)]);
        assert_eq!(s.kb.shift, ModifierState::Sticky);
        assert_eq!(
            tap(&mut s, 2, a),
            [(A, true, 1), (SHIFT, false, 0), (A, false, 0)]
        );
        assert_eq!(tap(&mut s, 2, b), [(B, true, 0), (B, false, 0)]);

        // Held while two letters are typed.
        assert_eq!(
            s.pass(vec![touch(1, TouchPhase::Start, shift)]),
            [(SHIFT, true, 1)]
        );
        assert_eq!(tap(&mut s, 2, a), [(A, true, 1), (A, false, 1)]);
        assert_eq!(tap(&mut s, 2, b), [(B, true, 1), (B, false, 1)]);
        assert_eq!(
            s.pass(vec![touch(1, TouchPhase::End, shift)]),
            [(SHIFT, false, 0)]
        );

        // Two taps lock it, a third lets go.
        tap(&mut s, 1, shift);
        tap(&mut s, 1, shift);
        assert_eq!(s.kb.shift, ModifierState::Locked);
        assert_eq!(tap(&mut s, 2, a), [(A, true, 1), (A, false, 1)]);
        assert_eq!(tap(&mut s, 1, shift), [(SHIFT, false, 0)]);

        // Held alone, as to sprint in a game, it does not stay behind.
        s.pass(vec![touch(1, TouchPhase::Start, shift)]);
        s.time += 1.0;
        assert_eq!(
            s.pass(vec![touch(1, TouchPhase::End, shift)]),
            [(SHIFT, false, 0)]
        );
    }

    #[test]
    fn nothing_stays_down_when_the_keyboard_goes() {
        let mut s = Screen::new();
        let (shift, a) = (s.find(SHIFT), s.find(A));
        s.pass(vec![
            touch(1, TouchPhase::Start, shift),
            touch(2, TouchPhase::Start, a),
        ]);
        let mut out = Vec::new();
        s.kb.close(&mut out);
        let up: Vec<_> = out.iter().map(|e| (e.vk, e.down)).collect();
        assert_eq!(up, [(A, false), (SHIFT, false)]);
        s.kb.open(false);
        let late = s.pass(vec![
            touch(1, TouchPhase::End, shift),
            touch(2, TouchPhase::Cancel, a),
        ]);
        assert!(late.is_empty(), "{late:?}");
    }

    #[test]
    fn a_finger_the_system_takes_lets_go_of_its_key() {
        let mut s = Screen::new();
        let key = s.find(VK_BACKSPACE);
        s.pass(vec![touch(1, TouchPhase::Start, key)]);
        assert_eq!(
            s.pass(vec![touch(1, TouchPhase::Cancel, key)]),
            [(VK_BACKSPACE, false, 0)]
        );
    }

    #[test]
    fn the_corner_closes_it_and_a_touch_elsewhere_types_nothing() {
        let mut s = Screen::new();
        let panel = s.kb.last_rect.unwrap();
        let beside = panel.center_top() - vec2(0.0, 40.0);
        assert!(
            s.pass(vec![
                touch(1, TouchPhase::Start, beside),
                touch(1, TouchPhase::End, beside),
            ])
            .is_empty()
        );
        assert!(s.kb.visible);
        let corner = panel.right_top() + vec2(-3.0, 3.0);
        s.pass(vec![touch(1, TouchPhase::Start, corner)]);
        assert!(s.kb.visible, "not before the finger lifts");
        s.pass(vec![touch(1, TouchPhase::End, corner)]);
        assert!(!s.kb.visible);
        assert!(s.kb.take_closed_by_user());
    }

    #[test]
    fn a_mouse_still_clicks_after_a_finger_typed() {
        let mut s = Screen::new();
        let a = s.find(A);
        s.pass(vec![touch(1, TouchPhase::Start, a)]);
        s.pass(vec![touch(1, TouchPhase::End, a)]);
        s.pass(vec![Event::PointerMoved(a)]);
        s.pass(vec![click(a, true)]);
        assert_eq!(s.pass(vec![click(a, false)]), [(A, true, 0), (A, false, 0)]);
    }

    #[test]
    fn a_finger_gets_taller_keys() {
        let mut kb = PcKeyboardState::default();
        assert_eq!(kb.key_height(45.0, 800.0), 45.0);
        kb.opened_by_finger(true);
        assert_eq!(kb.key_height(45.0, 800.0), 56.0);
        assert_eq!(kb.key_height(32.0, 600.0), 42.0);
    }
}
