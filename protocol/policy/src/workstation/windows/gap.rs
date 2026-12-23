//! What the person types and clicks while the window in use has no input on the PC.
//!
//! A new list of windows takes the input away for about half a second, and a new window gets its own
//! after a moment. The PC refuses it while a program is busy, and ends it when another window comes
//! to its front. The person types on meanwhile. What waits here reaches the window it was meant for,
//! in order, or the person is told. Nothing may end up in another window or field later.

use super::{
    Error, InputId, PointerAction, Surface, SurfaceKey, ViewSize, WindowController, WindowId,
};
use std::time::{Duration, Instant};

/// A program is busy only for a moment, and the PC's windows settle that fast.
const ASKS_AGAIN: Duration = Duration::from_millis(500);
/// A busy PC needs this long for a new list. After that a click could hit something else.
const WAITS: Duration = Duration::from_secs(3);
/// An input that the PC ends again so soon comes back with a click only.
const ENDS_AGAIN: Duration = Duration::from_secs(10);
/// The PC doesn't say what it ended an input over. Its answer takes no longer than this.
const ANSWERS: Duration = Duration::from_millis(200);
/// While a program starts, the PC stands still for a moment, and only then refuses what was typed.
const STANDS_STILL: Duration = Duration::from_secs(1);
/// So many letters in a row are text. Fewer can open something from a menu or answer a message.
const TEXT: u32 = 3;
const TELLS: Duration = Duration::from_secs(6);
/// More than anybody types while it waits.
const MOST: usize = 256;
/// Ctrl, Alt and the Windows key. AltGr writes letters.
const SHORTCUTS: [u32; 5] = [0xE0, 0xE2, 0xE3, 0xE4, 0xE7];

/// A key for the window in use by its USB code, or the pointer in a view of a window. Without
/// `Debug`, so that nothing typed gets into a log.
#[derive(Clone, Copy, PartialEq)]
pub enum LocalInput {
    Key {
        code: u32,
        down: bool,
    },
    Pointer {
        surface: SurfaceKey,
        /// The window's size on the PC in the picture that the person sees. When the window changes
        /// its size, the picture before stays until the first new one comes.
        seen: ViewSize,
        view: ViewSize,
        x: f32,
        y: f32,
        action: PointerAction,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Press {
    Key,
    /// What is typed after it is meant for the place of the click.
    Click,
}

impl LocalInput {
    /// Whether the person would miss it. Shift, Ctrl, Alt and the Windows key do nothing alone.
    fn press(&self) -> Option<Press> {
        match *self {
            Self::Key { code, down: true } if !(0xE0..=0xE7).contains(&code) => Some(Press::Key),
            Self::Pointer {
                action: PointerAction::Down(_),
                ..
            } => Some(Press::Click),
            _ => None,
        }
    }

    /// Whether this key writes or deletes a character, on its own or with Shift.
    fn is_letter(&self) -> bool {
        matches!(
            self,
            Self::Key {
                code: 0x04..=0x27 | 0x2A | 0x2C..=0x38 | 0x54..=0x57 | 0x59..=0x64 | 0x87 | 0x89,
                down: true,
            }
        )
    }

    /// Whether this is a click on a picture of another size than the window has now. Everything in
    /// it can be elsewhere.
    fn is_misplaced(&self, now: Option<ViewSize>) -> bool {
        let clicks = self.press() == Some(Press::Click);
        matches!(self, Self::Pointer { seen, .. } if clicks && Some(*seen) != now)
    }

    fn is_move(&self) -> bool {
        matches!(self, Self::Pointer { action, .. } if *action == PointerAction::Move)
    }
}

/// What to tell the person about keys and clicks that didn't reach the PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LostInput {
    /// The next ones arrive.
    Some,
    /// Nothing arrives until the person clicks into the window.
    UntilClick,
}

/// What brings an input back that the PC refused or ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Back {
    /// Nightjar asks once more by itself.
    At(Instant),
    /// It asks for the next key, but not before. While nobody types, the PC may have a new window in
    /// front, and asking would put this one before it.
    Typed(Instant),
    Asked,
    Click,
}

struct Loss {
    from: Instant,
    /// Only a guess, and of no use in another window.
    only_in: Option<WindowId>,
    /// A dialog that the person opened makes the guess wrong. Text opens none.
    text: bool,
}

#[derive(Default)]
pub struct InputGap {
    back: Option<(WindowId, Back)>,
    /// The last window whose input ended, and the last one whose picture did.
    ended: Option<(WindowId, Instant)>,
    changed: Option<(WindowId, Instant)>,
    /// Meant for this window.
    window: Option<WindowId>,
    waiting: Vec<LocalInput>,
    /// When the first key or click of it was pressed.
    since: Option<Instant>,
    /// When the last letter and the last click went to the PC.
    typed: Option<Instant>,
    clicked: Option<Instant>,
    /// How many letters went there since the last other key or click.
    letters: u32,
    loss: Option<Loss>,
}

fn size(surface: &Surface) -> ViewSize {
    ViewSize {
        width: surface.bounds.width,
        height: surface.bounds.height,
    }
}

impl InputGap {
    /// The PC refused the input. After a second time only a click brings it back: a PC with 8.1.0 or
    /// older ends the window's picture each time.
    pub fn refused(&mut self, window: WindowId, now: Instant) {
        self.ended = None;
        if self.back.is_some_and(|(before, _)| before == window) {
            self.wait_for_a_click(window, now);
        } else {
            self.back = Some((window, Back::At(now + ASKS_AGAIN)));
        }
    }

    /// The PC ended a running input by itself. What was just sent can be lost with it.
    pub fn ended(&mut self, window: WindowId, now: Instant) {
        let lately = |at, span| now.saturating_duration_since(at) < span;
        let typed = self.typed.take();
        let text = std::mem::take(&mut self.letters) >= TEXT
            && typed.is_some_and(|at| lately(at, STANDS_STILL));
        let typed = typed.is_some_and(|at| lately(at, ANSWERS));
        let clicked = self.clicked.take().is_some_and(|at| lately(at, ANSWERS));
        let this = |span| move |(which, at)| which == window && lately(at, span);
        let changed = self.changed.is_some_and(this(ASKS_AGAIN));
        if (text || typed && !changed) && self.lost(Some(window), now).is_none() {
            self.loss = Some(Loss {
                from: now + ASKS_AGAIN,
                only_in: Some(window),
                text,
            });
        }
        if changed {
            return;
        }
        let again = self.ended.replace((window, now));
        let again = again.is_some_and(this(ENDS_AGAIN));
        if again || clicked {
            self.wait_for_a_click(window, now);
        } else {
            self.back = Some((window, Back::Typed(now + ASKS_AGAIN)));
        }
    }

    /// The window's picture ended too, so the window changed on the PC, as when a dialog opens over
    /// it. Both come back with the next list, and at most text was lost.
    pub fn picture_ended(&mut self, window: WindowId, now: Instant) {
        self.changed = Some((window, now));
        let with_it = |&mut (before, at): &mut (WindowId, Instant)| {
            before == window && now.saturating_duration_since(at) < ASKS_AGAIN
        };
        if self.ended.take_if(with_it).is_some() {
            self.back = None;
            self.loss
                .take_if(|loss| loss.only_in == Some(window) && !loss.text);
        }
    }

    /// Whether to ask for this window's input again now. That counts as asked.
    pub fn asks_again(&mut self, window: WindowId, now: Instant) -> bool {
        let typed = self.since.is_some();
        let Some((_, back)) = self.back.as_mut().filter(|(which, _)| *which == window) else {
            return false;
        };
        let due = match *back {
            Back::At(at) => now >= at,
            Back::Typed(at) => typed && now >= at,
            Back::Asked | Back::Click => false,
        };
        if due {
            *back = Back::Asked;
        }
        due
    }

    fn waits_for_a_click(&self, window: WindowId) -> bool {
        self.back == Some((window, Back::Click))
    }

    fn wait_for_a_click(&mut self, window: WindowId, now: Instant) {
        self.drop_waiting(now);
        self.back = Some((window, Back::Click));
    }

    /// The person clicked into this window or went to it.
    pub fn chosen(&mut self, window: WindowId, now: Instant) {
        if self.waits_for_a_click(window) {
            self.loss = None;
        }
        if self.window.is_some_and(|before| before != window) {
            self.drop_waiting(now);
        }
        self.back = None;
        self.ended = None;
    }

    /// The person left Work or took the keyboard back.
    pub fn left(&mut self, now: Instant) {
        self.drop_waiting(now);
        *self = Self {
            loss: self.loss.take(),
            ..Self::default()
        };
    }

    /// Keeps this for the window in use until that has its input.
    pub fn keep(&mut self, controller: &WindowController, input: LocalInput, now: Instant) {
        let Some(surface) = controller.in_use() else {
            return;
        };
        if matches!(input, LocalInput::Pointer { surface: over, .. } if over != surface.key) {
            return;
        }
        let window = surface.key.window;
        let press = input.press();
        let clicks = press == Some(Press::Click);
        if self.window.is_some_and(|before| before != window) || self.waiting.len() == MOST {
            self.drop_waiting(now);
        }
        if self.waits_for_a_click(window) {
            if !clicks {
                self.failed(input, now);
                return;
            }
            self.back = None;
        }
        if matches!(input, LocalInput::Pointer { .. }) && !clicks {
            // Without its click neither a drag nor a release means anything.
            let click = Some(Press::Click);
            if !self.waiting.iter().any(|input| input.press() == click) {
                return;
            }
            if input.is_move()
                && let Some(last) = self.waiting.last_mut().filter(|last| last.is_move())
            {
                *last = input;
                return;
            }
        }
        self.window = Some(window);
        if press.is_some() {
            self.since.get_or_insert(now);
        }
        self.waiting.push(input);
    }

    /// Whether what waits ends with this key down.
    pub fn holds_key(&self, code: u32) -> bool {
        let last = self.waiting.iter().rev().find_map(|input| match *input {
            LocalInput::Key { code: c, down } if c == code => Some(down),
            _ => None,
        });
        last == Some(true)
    }

    /// Gives up what can't go to the window in use any more. Returns whether that one may have its
    /// input without a click.
    pub fn settle(&mut self, controller: &WindowController, now: Instant) -> bool {
        let in_use = controller.in_use();
        let window = in_use.map(|surface| surface.key.window);
        let late = |at: Instant, span| now.saturating_duration_since(at) >= span;
        if self.since.is_some_and(|at| late(at, WAITS))
            || self.window.is_some() && self.window != window
            || self
                .waiting
                .iter()
                .any(|input| input.is_misplaced(in_use.map(size)))
        {
            self.drop_waiting(now);
        }
        let goes_on = window.is_none_or(|window| !self.waits_for_a_click(window));
        if goes_on {
            self.loss.take_if(|loss| late(loss.from, TELLS));
        }
        goes_on
    }

    /// The window in use has its input. What waited for it goes there first.
    pub fn arrived(&mut self, controller: &WindowController) -> Vec<LocalInput> {
        self.back = None;
        self.window = None;
        self.since = None;
        let mut waited = std::mem::take(&mut self.waiting);
        for input in &mut waited {
            // The list since the click has given the window another key.
            if let LocalInput::Pointer { surface, .. } = input
                && let Some(in_use) = controller.focused()
            {
                *surface = in_use;
            }
        }
        waited
    }

    /// This went to the PC. Everybody sees that a shortcut did nothing, so only letters count.
    pub fn sent(&mut self, controller: &WindowController, input: LocalInput, now: Instant) {
        let shortcut = SHORTCUTS.iter().any(|&code| controller.holds_key(code));
        let press = input.press();
        match press {
            Some(Press::Click) => self.clicked = Some(now),
            Some(Press::Key) if !shortcut => self.typed = Some(now),
            _ => {}
        }
        if shortcut || press.is_some() && !input.is_letter() {
            self.letters = 0;
        } else if press.is_some() {
            self.letters += 1;
        }
    }

    /// This couldn't even be sent.
    pub fn failed(&mut self, input: LocalInput, now: Instant) {
        if input.press() == Some(Press::Key) {
            self.lose(now);
        }
    }

    fn lose(&mut self, now: Instant) {
        self.loss = Some(Loss {
            from: now,
            only_in: None,
            text: false,
        });
    }

    fn drop_waiting(&mut self, now: Instant) {
        let lost = self.waiting.iter().filter_map(LocalInput::press).max();
        self.waiting.clear();
        self.since = None;
        let window = self.window.take();
        if lost.is_some() {
            self.lose(now);
        }
        if let Some(window) = window
            && lost == Some(Press::Click)
            && self.back.is_none_or(|(other, _)| other == window)
        {
            self.back = Some((window, Back::Click));
        }
    }

    /// What the person has to hear in this window now.
    pub fn lost(&self, window: Option<WindowId>, now: Instant) -> Option<LostInput> {
        let loss = self.loss.as_ref()?;
        let told = now.checked_duration_since(loss.from)?;
        if loss.only_in.is_some() && loss.only_in != window {
            None
        } else if window.is_some_and(|window| self.waits_for_a_click(window)) {
            Some(LostInput::UntilClick)
        } else {
            (told < TELLS).then_some(LostInput::Some)
        }
    }
}

impl WindowController {
    fn in_use(&self) -> Option<&Surface> {
        self.surface(self.focused?).ok()
    }

    pub fn queue_local(&mut self, input: LocalInput) -> Result<InputId, Error> {
        match input {
            LocalInput::Key { code, down } => self.queue_key(code, down),
            LocalInput::Pointer {
                surface,
                view,
                x,
                y,
                action,
                ..
            } => self.queue_pointer(surface, view, x, y, action),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{attached, frame, key, snapshot, surface};
    use super::*;
    use crate::workstation::{
        Role,
        windows::{Incarnation, SurfaceKind},
    };

    const VIEW: ViewSize = ViewSize {
        width: 1920,
        height: 1080,
    };

    /// Work with one window in use, so large and with its picture, as the PC's `list`th list has it.
    fn listed(window: u64, list: u64, width: u32) -> WindowController {
        let (mut controller, request) = attached(Role::Control, 10);
        let mut only = surface(key(window, list), SurfaceKind::Application, None);
        only.bounds.width = width;
        controller
            .apply_snapshot(snapshot(request, 10, 1, vec![only], Some(only.key)))
            .unwrap();
        controller
            .accept_surface_frame(frame(request, 10, only.key, 1))
            .unwrap();
        controller
    }

    fn work(window: u64, width: u32) -> WindowController {
        listed(window, 1, width)
    }

    const fn letter(code: u32, down: bool) -> LocalInput {
        LocalInput::Key { code, down }
    }

    const fn mouse(x: f32, action: PointerAction) -> LocalInput {
        mouse_in(1, x, action)
    }

    const fn mouse_in(list: u64, x: f32, action: PointerAction) -> LocalInput {
        LocalInput::Pointer {
            surface: SurfaceKey::new(WINDOW, Incarnation::new(list)),
            seen: VIEW,
            view: VIEW,
            x,
            y: 5.0,
            action,
        }
    }

    /// A click on a picture of the window when it was so wide.
    const fn click_on(width: u32) -> LocalInput {
        LocalInput::Pointer {
            surface: SurfaceKey::new(WINDOW, Incarnation::new(1)),
            seen: ViewSize {
                width,
                height: VIEW.height,
            },
            view: VIEW,
            x: 5.0,
            y: 5.0,
            action: PointerAction::Down(1),
        }
    }

    const A: LocalInput = letter(0x04, true);
    const CLICK: LocalInput = click_on(VIEW.width);
    const WINDOW: WindowId = WindowId::new(7);

    fn after(at: Instant, millis: u64) -> Instant {
        at + Duration::from_millis(millis)
    }

    #[test]
    fn what_is_typed_in_a_gap_arrives_in_order_with_the_last_place_of_a_drag() {
        use PointerAction::{Move, Up};
        let (before, mut gap, now) = (work(7, 1920), InputGap::default(), Instant::now());
        let elsewhere = LocalInput::Pointer {
            surface: key(8, 1),
            seen: VIEW,
            view: VIEW,
            x: 5.0,
            y: 5.0,
            action: PointerAction::Down(1),
        };
        // A move and a release without their click mean nothing.
        for input in [mouse(1.0, Move), mouse(1.0, Up(1)), elsewhere] {
            gap.keep(&before, input, now);
        }
        let (press, release) = (A, letter(0x04, false));
        let drag = [CLICK, mouse(6.0, Move), mouse(9.0, Move), mouse(9.0, Up(1))];
        for input in [press, release].into_iter().chain(drag).chain([press]) {
            gap.keep(&before, input, now);
        }
        assert!(gap.holds_key(0x04) && !gap.holds_key(0x05));
        // The next list has the same window.
        let work = listed(7, 2, 1920);
        assert!(gap.settle(&work, after(now, 2900)));
        let there = gap.arrived(&work);
        let drag = [PointerAction::Down(1), Move, Up(1)];
        let [down, moved, up] = drag.map(|action| {
            let x = if action == PointerAction::Down(1) {
                5.0
            } else {
                9.0
            };
            mouse_in(2, x, action)
        });
        assert!(there == [press, release, down, moved, up, press]);
        assert!(gap.arrived(&work).is_empty() && !gap.holds_key(0x04));
        assert_eq!(gap.lost(Some(WINDOW), after(now, 2900)), None);
    }

    /// What happens to the letters that wait, and after how many milliseconds.
    type Way<'a> = (&'a dyn Fn(&mut InputGap), u64);

    #[test]
    fn letters_never_reach_another_window_or_a_late_one_and_the_person_hears_of_it() {
        let now = Instant::now();
        let ways: [Way<'_>; 4] = [
            // Another window is in use with the next list, or the person goes to one.
            (&|gap| assert!(gap.settle(&work(8, 1920), now)), 0),
            (&|gap| gap.chosen(WindowId::new(8), now), 0),
            (&|gap| gap.left(now), 0),
            (
                &|gap| assert!(gap.settle(&work(7, 1920), after(now, 3000))),
                3000,
            ),
        ];
        for (way, late) in ways {
            let mut gap = InputGap::default();
            gap.keep(&work(7, 1920), A, now);
            way(&mut gap);
            assert!(gap.arrived(&work(7, 1920)).is_empty());
            for window in [WINDOW, WindowId::new(8)] {
                assert_eq!(
                    gap.lost(Some(window), after(now, late)),
                    Some(LostInput::Some)
                );
            }
            assert_eq!(gap.lost(Some(WINDOW), after(now, late + 6000)), None);
        }
        // A Shift or a release alone is no loss.
        let mut gap = InputGap::default();
        for input in [letter(0xE1, true), letter(0x04, false)] {
            gap.keep(&work(7, 1920), input, now);
        }
        gap.left(now);
        assert_eq!(gap.lost(Some(WINDOW), now), None);
    }

    /// It could have been meant for another field, so what follows waits for a new click.
    #[test]
    fn after_a_lost_click_nothing_arrives_until_the_next_one() {
        let now = Instant::now();
        let late = after(now, 3000);
        // It waited too long, or the window has another size with the next list. That list can also
        // be there already, while the old picture still shows.
        for (before, width, at) in [(1920, 1920, late), (1920, 1000, now), (1000, 1000, now)] {
            let (before, work) = (work(7, before), work(7, width));
            let mut gap = InputGap::default();
            gap.keep(&before, CLICK, now);
            gap.keep(&before, A, now);
            assert!(!gap.settle(&work, at), "asks without a click");
            assert!(gap.arrived(&work).is_empty());

            let mut gap = InputGap::default();
            gap.keep(&before, CLICK, now);
            assert!(!gap.settle(&work, at));
            gap.keep(&work, A, after(at, 7000));
            let hears = |gap: &InputGap, at| gap.lost(Some(WINDOW), at);
            assert_eq!(
                hears(&gap, after(at, 60_000)),
                Some(LostInput::UntilClick),
                "for as long as it lasts"
            );
            gap.chosen(WINDOW, after(at, 60_000));
            assert!(gap.settle(&work, after(at, 60_000)), "as after Alt+Tab");
            gap.keep(&work, click_on(width), after(at, 60_000));
            gap.keep(&work, A, after(at, 60_000));
            assert_eq!(hears(&gap, after(at, 60_000)), None);
            assert!(gap.settle(&work, after(at, 60_100)));
            assert!(gap.arrived(&work) == [click_on(width), A]);
        }
    }

    #[test]
    fn an_input_that_the_pc_ended_comes_back_with_the_next_key_but_not_again_and_again() {
        let (work, mut gap, now) = (work(7, 1920), InputGap::default(), Instant::now());
        gap.ended(WINDOW, now);
        assert!(!gap.asks_again(WINDOW, after(now, 5000)), "nobody typed");
        gap.keep(&work, A, after(now, 100));
        assert!(!gap.asks_again(WINDOW, after(now, 499)));
        assert!(!gap.asks_again(WindowId::new(8), after(now, 500)));
        assert!(gap.asks_again(WINDOW, after(now, 500)));
        assert!(!gap.asks_again(WINDOW, after(now, 500)), "asked twice");
        assert!(gap.arrived(&work) == [A]);

        // Ten seconds later it counts as the first time again.
        for (at, comes_back) in [(10_000, true), (15_000, false)] {
            gap.ended(WINDOW, after(now, at));
            gap.keep(&work, A, after(now, at));
            assert_eq!(gap.asks_again(WINDOW, after(now, at + 500)), comes_back);
            assert_eq!(gap.settle(&work, after(now, at + 500)), comes_back);
            assert_eq!(!gap.arrived(&work).is_empty(), comes_back);
        }
    }

    #[test]
    fn a_refused_input_is_asked_for_once_more_and_keeps_what_waits_until_then() {
        let (work, mut gap, now) = (work(7, 1920), InputGap::default(), Instant::now());
        // It came in between, so the next refusal is a first one again.
        for at in [0, 1000] {
            gap.keep(&work, A, after(now, at));
            gap.refused(WINDOW, after(now, at));
            assert!(gap.asks_again(WINDOW, after(now, at + 500)));
            assert!(gap.arrived(&work) == [A]);
        }
        let now = after(now, 2000);
        gap.keep(&work, A, now);
        gap.refused(WINDOW, now);
        assert!(gap.asks_again(WINDOW, after(now, 500)));
        gap.refused(WINDOW, after(now, 600));
        assert!(!gap.asks_again(WINDOW, after(now, 9000)));
        assert!(!gap.settle(&work, after(now, 600)));
        let hears = gap.lost(Some(WINDOW), after(now, 600));
        assert_eq!(hears, Some(LostInput::UntilClick));
        assert!(gap.arrived(&work).is_empty());
    }

    /// The PC doesn't say over what it ended the input. A letter it got just before may be lost.
    #[test]
    fn a_letter_or_a_click_right_before_the_end_counts_as_lost() {
        let now = Instant::now();
        let (told, end) = (after(now, 700), after(now, 199));
        let ended = |input, ctrl: bool, end| {
            let (mut work, mut gap) = (work(7, 1920), InputGap::default());
            if ctrl {
                let id = work.queue_key(0xE0, true).unwrap();
                work.dispatch(id).unwrap();
            }
            gap.sent(&work, input, now);
            gap.ended(WINDOW, end);
            (gap, work)
        };
        let (gap, _) = ended(A, false, end);
        assert_eq!(gap.lost(Some(WINDOW), told), Some(LostInput::Some));
        assert_eq!(gap.lost(Some(WindowId::new(8)), told), None, "a guess");
        for (ctrl, end) in [(true, end), (false, after(now, 200))] {
            let (gap, _) = ended(A, ctrl, end);
            assert_eq!(gap.lost(Some(WINDOW), told), None);
        }
        let (mut gap, work) = ended(CLICK, false, end);
        assert!(!gap.settle(&work, told), "types into the field before");

        // A dialog opened over the window, which ends its picture too, before or after it.
        for input in [A, CLICK] {
            let (mut gap, work) = ended(input, false, end);
            gap.picture_ended(WINDOW, after(now, 400));
            assert_eq!(gap.lost(Some(WINDOW), told), None);
            assert!(gap.settle(&work, told));

            let mut gap = InputGap::default();
            gap.sent(&work, input, now);
            gap.picture_ended(WINDOW, now);
            gap.ended(WINDOW, end);
            assert_eq!(gap.lost(Some(WINDOW), told), None);
            assert!(gap.settle(&work, told));
        }
        // A refusal ends the picture on older PCs, and still counts.
        let (mut gap, work) = ended(A, false, end);
        for _ in 0..2 {
            gap.refused(WINDOW, end);
        }
        gap.picture_ended(WINDOW, after(now, 400));
        assert!(!gap.settle(&work, told));
    }

    /// A program that starts holds the PC up, so its end comes long after the last letter.
    #[test]
    fn text_counts_as_lost_longer_than_a_single_key_and_also_under_a_dialog() {
        const CTRL: u32 = 0xE0;
        const ALT: u32 = 0xE2;
        const ENTER: u32 = 0x28;
        let now = Instant::now();
        // The keys go down in this order. Ctrl stays down, Alt comes up at once.
        let sent = |codes: &[u32], click: bool| {
            let (mut work, mut gap) = (work(7, 1920), InputGap::default());
            for &code in codes {
                let ups: &[bool] = if code == CTRL {
                    &[true]
                } else {
                    &[true, false]
                };
                for &down in ups {
                    let id = work.queue_key(code, down).unwrap();
                    work.dispatch(id).unwrap();
                    gap.sent(&work, letter(code, down), now);
                }
            }
            if click {
                gap.sent(&work, CLICK, now);
            }
            gap
        };
        let hears = |gap: &InputGap, end| gap.lost(Some(WINDOW), after(now, end + 500));
        let some = Some(LostInput::Some);
        for (codes, click, end, note) in [
            (&[0x04, 0x05, 0x06][..], false, 600, some),
            (&[0x04, 0x05, 0x06], false, 999, some),
            (&[0x04, 0x05, 0x06], false, 1000, None),
            (&[0x04, 0x05, 0x06], true, 600, None),
            (&[0x04, 0x05, 0x06, ENTER], false, 600, None),
            (&[0x04, 0x05, 0x06, CTRL, 0x06], false, 600, None),
            // An N answers a message, and Alt, F, O opens a file.
            (&[0x11], false, 600, None),
            (&[0x04, 0x05, 0x06, ALT, 0x09, 0x12], false, 600, None),
        ] {
            let mut gap = sent(codes, click);
            gap.ended(WINDOW, after(now, end));
            assert_eq!(hears(&gap, end), note, "{codes:x?} {click} {end}");
            assert_eq!(
                gap.lost(Some(WindowId::new(8)), after(now, end + 500)),
                None
            );

            // A dialog came, which ends the picture too, after or before the input.
            gap.picture_ended(WINDOW, after(now, end + 100));
            assert_eq!(hears(&gap, end), note, "{codes:x?} {click} {end}");
            let mut gap = sent(codes, click);
            gap.picture_ended(WINDOW, after(now, end - 100));
            gap.ended(WINDOW, after(now, end));
            assert_eq!(hears(&gap, end), note, "{codes:x?} {click} {end}");
        }
    }
}
