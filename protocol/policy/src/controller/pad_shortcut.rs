//! Controller combos that send a saved keyboard shortcut to the PC during a stream: Select held
//! first, then one more button (nightjar#381). One [`Gate`] follows one physical controller.
//!
//! The PC cannot be told to forget a Select it has seen, so Select waits while a combo is assigned:
//! the combo's button fires the shortcut once, any other button passes Select on at once and before
//! itself, and so does a pulled trigger ([`Gate::pass_on`]). [`HOLD_MS`] alone passes it as a real
//! hold, and a shorter press goes out as a tap. However it was passed on, the PC sees it for at
//! least [`TAP_MS`]. Once a combo fired, both of its buttons stay hidden until both are up.
//!
//! The gate only says what the PC may see of the held buttons ([`Gate::visible`]). Every report of
//! the controller goes through that, a stick's or a second controller's in the same slot too, so a
//! button held back cannot reach the PC with someone else's report. With no combo assigned the
//! callers do not ask it at all.
//!
//! Masks are in the caller's bit space ([`Layout`]), and name the buttons by their place on the
//! controller, as the quit combos do: a remapped or swapped button still counts as itself.

use crate::gamepad_constants::button;
use crate::input_glyphs::{Face, Style};

/// How long Select waits alone before the PC gets it as a held button.
pub const HOLD_MS: u64 = 250;
/// How long the PC sees a Select that had waited at least: long enough for a game that reads its
/// buttons once a frame.
pub const TAP_MS: u64 = 50;

/// Whether a trigger (0 to 255) was pulled between two reports. It counts from a tenth of its way,
/// before the games' own thresholds, so that Select is there when the trigger is.
pub fn trigger_pulled(before: u8, now: u8) -> bool {
    const PULLED: u8 = 26;
    before < PULLED && now >= PULLED
}

/// The button held after Select. Y is left out: Select+Y starts the Select+LB+RB+Y menu and quit
/// combos. None of the others is part of a menu or quit combo with Select.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Combo {
    X,
    B,
    A,
    Up,
    Down,
    Left,
    Right,
}

impl Combo {
    /// In the order the pickers list them; a combo's place here is its bit in an assigned mask.
    pub const ALL: [Self; 7] = [
        Self::X,
        Self::B,
        Self::A,
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// This combo's bit in the mask of assigned combos.
    pub fn bit(self) -> u8 {
        1 << self.index()
    }

    /// Its name in the settings. Never reuse one for another combo.
    pub fn key(self) -> &'static str {
        match self {
            Self::X => "select_x",
            Self::B => "select_b",
            Self::A => "select_a",
            Self::Up => "select_up",
            Self::Down => "select_down",
            Self::Left => "select_left",
            Self::Right => "select_right",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|combo| combo.key() == key)
    }

    /// The label of the second button on a controller of `style`; None for a D-pad direction, which
    /// each app says in the user's language.
    pub fn face(self, style: Style) -> Option<&'static str> {
        Some(style.face(match self {
            Self::X => Face::West,
            Self::B => Face::East,
            Self::A => Face::South,
            Self::Up | Self::Down | Self::Left | Self::Right => return None,
        }))
    }

    /// "Select+X" as a controller of `style` labels it. `direction` is the D-pad direction's name in
    /// the user's language, for the combos without a [`Self::face`].
    pub fn label(self, style: Style, direction: &str) -> String {
        style.chord(&[style.select(), self.face(style).unwrap_or(direction)])
    }
}

/// Where Select and the combos' buttons sit in a caller's masks.
#[derive(Debug, PartialEq, Eq)]
pub struct Layout {
    pub select: u32,
    /// In [`Combo::ALL`]'s order.
    pub partners: [u32; 7],
}

/// Moonlight button flags (Android).
pub static MOONLIGHT: Layout = Layout {
    select: button::BACK,
    partners: [
        button::X,
        button::B,
        button::A,
        button::UP,
        button::DOWN,
        button::LEFT,
        button::RIGHT,
    ],
};

/// `1 << SDL_GamepadButton` (desktop).
pub static SDL: Layout = Layout {
    select: 1 << 4,
    partners: [1 << 2, 1 << 1, 1, 1 << 11, 1 << 12, 1 << 13, 1 << 14],
};

impl Layout {
    fn combo(&self, mask: u32, assigned: u8) -> Option<Combo> {
        Combo::ALL
            .into_iter()
            .find(|c| self.partners[c.index()] == mask && assigned & c.bit() != 0)
    }

    /// What stays hidden once `combo` fired. A thumb rolling off a D-pad direction touches its
    /// neighbours, so the whole D-pad stays hidden with it.
    fn swallowed(&self, combo: Combo) -> u32 {
        self.select
            | match combo {
                Combo::X | Combo::B | Combo::A => self.partners[combo.index()],
                _ => self.partners[Combo::Up.index()..]
                    .iter()
                    .fold(0, |m, b| m | b),
            }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    /// Every held button is the PC's.
    #[default]
    Open,
    /// Select is down alone since then, and the PC does not know.
    Waiting(u64),
    /// Select waited and was passed on then, still held. Every held button is the PC's.
    Passed(u64),
    /// Select was let go: the PC sees it held from then, when it was passed on, for [`TAP_MS`].
    Tap(u64),
    /// A combo fired: these buttons are hidden until all of them are up.
    Fired(u32),
}

/// What one change of the held buttons did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// Held buttons the PC has to be sent before the current [`Gate::visible`] ones, so that Select
    /// arrives before the button that passed it on.
    pub before: Option<u32>,
    /// The combo that is complete now.
    pub fired: Option<Combo>,
}

/// One physical controller's Select, from its press until the PC or a shortcut has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gate {
    layout: &'static Layout,
    held: u32,
    /// Buttons kept from the PC when the gate was turned off, each until it is let go.
    hidden: u32,
    state: State,
}

impl Gate {
    pub fn new(layout: &'static Layout) -> Self {
        Self {
            layout,
            held: 0,
            hidden: 0,
            state: State::Open,
        }
    }

    /// A gate for a controller that already holds `held`, which the PC has.
    pub fn holding(layout: &'static Layout, held: u32) -> Self {
        Self {
            held,
            ..Self::new(layout)
        }
    }

    /// Nothing is held back, tapped or hidden: with no combo assigned, the gate can be left out.
    pub fn idle(&self) -> bool {
        self.state == State::Open && self.hidden == 0
    }

    /// What the PC may see of `held`.
    pub fn visible(&self, held: u32) -> u32 {
        let held = held & !self.hidden;
        match self.state {
            State::Open | State::Passed(_) => held,
            State::Waiting(_) => held & !self.layout.select,
            State::Tap(_) => held | self.layout.select,
            State::Fired(mask) => held & !mask,
        }
    }

    /// The controller holds `held` now, at `now_ms`, with the combos of the `assigned` bits in use.
    pub fn step(&mut self, held: u32, assigned: u8, now_ms: u64) -> Step {
        let select = self.layout.select;
        let mut out = Step::default();
        // A timer that ran late: the PC gets what was due before this change.
        if self.tick(now_ms) && held != self.held {
            out.before = Some(self.visible(self.held));
        }
        let before = std::mem::replace(&mut self.held, held);
        let (pressed, released) = (held & !before, before & !held);
        self.hidden &= held;
        match self.state {
            State::Passed(since) if released & select != 0 => {
                // Let go right after it was passed on: a game would miss so short a press.
                self.state = if now_ms < since + TAP_MS {
                    State::Tap(since)
                } else {
                    State::Open
                };
            }
            State::Waiting(_) if released & select != 0 => {
                self.state = State::Tap(now_ms);
                if pressed != 0 {
                    // Let go and another button pressed in one report: the tap comes first.
                    out.before = Some(self.visible(before & held));
                }
            }
            State::Waiting(_) if pressed != 0 => {
                if let Some(combo) = self.layout.combo(pressed, assigned) {
                    self.fire(combo, &mut out);
                } else {
                    self.state = State::Passed(now_ms);
                    out.before = Some(self.visible(before & held));
                }
            }
            State::Tap(_) if pressed & select != 0 => {
                // Pressed again within the tap: the PC sees the first one end.
                self.state = State::Open;
                out.before = Some(self.visible(held & !pressed));
                self.press(held, pressed, assigned, now_ms, &mut out);
            }
            State::Fired(mask) if held & mask == 0 => self.state = State::Open,
            State::Open => self.press(held, pressed, assigned, now_ms, &mut out),
            _ => {}
        }
        out
    }

    /// Select joining an otherwise untouched controller waits; over a held button it is the PC's at
    /// once (that button first, then Select, is not a combo).
    fn press(&mut self, held: u32, pressed: u32, assigned: u8, now_ms: u64, out: &mut Step) {
        let select = self.layout.select;
        if assigned == 0 || pressed & select == 0 {
            return;
        }
        let others = held & !select & !self.hidden;
        if others == 0 {
            self.state = State::Waiting(now_ms);
        } else if pressed == select | others
            && let Some(combo) = self.layout.combo(others, assigned)
        {
            // Both in one report: neither was first.
            self.fire(combo, out);
        }
    }

    fn fire(&mut self, combo: Combo, out: &mut Step) {
        self.state = State::Fired(self.layout.swallowed(combo));
        out.fired = Some(combo);
    }

    /// Something without a place in the masks was pressed, such as a trigger ([`trigger_pulled`]):
    /// a waiting Select goes on to the PC. True when it did: the caller sends [`Self::visible`]
    /// before what was pressed.
    pub fn pass_on(&mut self, now_ms: u64) -> bool {
        let waiting = matches!(self.state, State::Waiting(_));
        if waiting {
            self.state = State::Passed(now_ms);
        }
        waiting
    }

    /// Lets a waiting Select through or ends its tap once that is due. True when [`Self::visible`]
    /// changed and the PC has to hear of it.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        let due = self.due_in(now_ms) == Some(0);
        if due {
            self.state = match self.state {
                State::Waiting(_) => State::Passed(now_ms),
                _ => State::Open,
            };
        }
        due
    }

    /// Milliseconds until [`Self::tick`] has something to do; None while nothing waits.
    pub fn due_in(&self, now_ms: u64) -> Option<u64> {
        let due = match self.state {
            State::Waiting(since) => since + HOLD_MS,
            State::Tap(since) => since + TAP_MS,
            State::Open | State::Passed(_) | State::Fired(_) => return None,
        };
        Some(due.saturating_sub(now_ms))
    }

    /// The controller is not the game's now (the Control Center, controller mouse, no focus) and
    /// holds `held`. A Select still waiting and a fired combo's buttons stay hidden until they are
    /// let go, so none of them turns up on the PC afterwards. The caller sends the state after it.
    pub fn off(&mut self, held: u32) {
        match self.state {
            State::Waiting(_) => self.hidden |= self.layout.select,
            State::Fired(mask) => self.hidden |= mask,
            State::Open | State::Passed(_) | State::Tap(_) => {}
        }
        self.state = State::Open;
        self.held = held;
        self.hidden &= held;
    }

    /// The gate as five ints for a caller that keeps it across JNI (Android).
    pub fn pack(&self) -> [u32; 5] {
        let (kind, value) = match self.state {
            State::Open => (0, 0),
            State::Waiting(since) => (1, since),
            State::Tap(since) => (2, since),
            State::Fired(mask) => (3, u64::from(mask)),
            State::Passed(since) => (4, since),
        };
        [
            self.held,
            self.hidden,
            kind,
            value as u32,
            (value >> 32) as u32,
        ]
    }

    /// The gate [`Self::pack`] gave.
    pub fn unpack(layout: &'static Layout, raw: [u32; 5]) -> Self {
        let value = u64::from(raw[3]) | u64::from(raw[4]) << 32;
        Self {
            layout,
            held: raw[0],
            hidden: raw[1],
            state: match raw[2] {
                1 => State::Waiting(value),
                2 => State::Tap(value),
                3 => State::Fired(value as u32),
                4 => State::Passed(value),
                _ => State::Open,
            },
        }
    }
}

#[cfg(test)]
#[path = "pad_shortcut_tests.rs"]
mod tests;
