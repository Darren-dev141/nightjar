//! The way of a key or tap in Work to the PC, also while the window on the screen has no input there.
//!
//! [`InputGap`] keeps it meanwhile, as on computers, and says when to ask for the input again. What
//! is different here: one window at a time is on the screen, its picture stays for a moment after the
//! next list, and Java knows nothing of all this but whether to ask and what to tell the person.

use std::collections::BTreeMap;
use std::time::Instant;

use nightjar_core::work_input::{PEN_BUTTON_TIP, PenSample};
use nightjar_policy::workstation::Role;
use nightjar_policy::workstation::windows::{
    Error, InputGap, LocalInput, LostInput, PointerAction, SurfaceKey, ViewSize, WindowController,
    WindowId,
};
use serde::{Deserialize, Serialize};

use super::{WorkSessionState, lock};

/// No window is so small, so a tap on it never waits.
const NO_PICTURE: ViewSize = ViewSize {
    width: 0,
    height: 0,
};

const fn is_modifier(code: u32) -> bool {
    matches!(code, 0xE0..=0xE7)
}

/// What the person reads about keys and taps that didn't reach the PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypingNote {
    /// Some are lost. The next ones arrive.
    Lost,
    /// None arrives before the person taps the window.
    Tap,
}

#[derive(Default)]
pub(super) struct Typing {
    gap: InputGap,
    /// The PC refused or ended the input of this window, or its picture.
    blocked: Option<SurfaceKey>,
    /// The last window on the screen, and its size then. What is typed is meant for it.
    seen: Option<(SurfaceKey, ViewSize)>,
    /// The keys that are down here, each with the window that was on the screen when it went down.
    down: BTreeMap<u32, Option<WindowId>>,
    pen_down: bool,
}

fn size(controller: &WindowController, key: SurfaceKey) -> Option<ViewSize> {
    let mut surfaces = controller.snapshot()?.surfaces.iter();
    let bounds = surfaces.find(|surface| surface.key == key)?.bounds;
    Some(ViewSize {
        width: bounds.width,
        height: bounds.height,
    })
}

impl WorkSessionState {
    fn in_use(&self) -> Option<SurfaceKey> {
        lock(&self.controller).focused()
    }

    /// Whoever only watches has nothing to lose, and hears of nothing.
    fn may_type(&self) -> Result<(), String> {
        let may = self.role == Role::Control;
        may.then_some(())
            .ok_or_else(|| "a viewer has no input".to_owned())
    }

    fn waits_for_input(&self) -> bool {
        self.channels.is_some() && self.routes.input.is_none() && self.may_type().is_ok()
    }

    fn is_on_screen(&self, surface: Option<SurfaceKey>) -> bool {
        self.video.is_none()
            || surface.is_some_and(|key| self.presented_surfaces.contains_key(&key))
    }

    pub(super) fn send_key(&mut self, code: u32, down: bool) -> Result<(), String> {
        self.may_type()?;
        let now = Instant::now();
        let seen = self.typing.seen.map(|(key, _)| key);
        let window = seen.or_else(|| self.in_use()).map(|key| key.window);
        if down {
            let before = self.typing.down.get(&code).copied();
            // A key that is held down goes on once its window has the input again, but in no other.
            if before.is_some_and(|before| before != window || self.waits_for_input()) {
                return Ok(());
            }
            self.typing.down.insert(code, window);
            if !is_modifier(code) {
                self.press_modifiers(now);
            }
        } else {
            self.typing.down.remove(&code);
        }
        self.send_local(LocalInput::Key { code, down }, now)
    }

    pub(super) fn send_pointer(
        &mut self,
        mut surface: SurfaceKey,
        view: ViewSize,
        (x, y): (f32, f32),
        action: PointerAction,
    ) -> Result<(), String> {
        self.may_type()?;
        let now = Instant::now();
        let taps = matches!(action, PointerAction::Down(_));
        // The picture on the screen can be from before the last list, or a tap from before that.
        let last = self.typing.seen.filter(|&(shown, _)| shown == surface);
        let seen = last.map_or(NO_PICTURE, |(_, so_large)| so_large);
        if self.waits_for_input() {
            // The person will see another window in a moment, and what is typed until then is lost.
            let Some(in_use) = self.in_use().filter(|key| key.window == surface.window) else {
                return Ok(());
            };
            if taps {
                self.choose_window(now);
            }
            surface = in_use;
        }
        if taps {
            self.press_modifiers(now);
        }
        let input = LocalInput::Pointer {
            surface,
            seen,
            view,
            x,
            y,
            action,
        };
        self.send_local(input, now)
    }

    /// A pen that touches the screen while the window has no input waits as a click. Without it, what
    /// is typed next would go to the place before. Returns false if it doesn't wait.
    pub(super) fn keep_pen(&mut self, surface: SurfaceKey, sample: &PenSample) -> bool {
        let touches = sample.buttons & PEN_BUTTON_TIP != 0;
        let lands = !std::mem::replace(&mut self.typing.pen_down, touches) && touches;
        let in_use = self.in_use().filter(|key| key.window == surface.window);
        let Some(in_use) = in_use.filter(|_| self.waits_for_input()) else {
            return false;
        };
        let view = size(&lock(&self.controller), in_use);
        if let Some(view) = view.filter(|_| lands) {
            let at = (sample.x as f32, sample.y as f32);
            for action in [PointerAction::Down(1), PointerAction::Up(1)] {
                let _ = self.send_pointer(surface, view, at, action);
            }
        }
        true
    }

    pub(super) fn pen_left(&mut self) {
        self.typing.pen_down = false;
    }

    /// Presses the Shift, Ctrl, Alt and Windows keys that are down here but not there. That waits for
    /// the next key or tap: an Alt alone opens a menu.
    fn press_modifiers(&mut self, now: Instant) {
        let waits = self.waits_for_input();
        let controller = lock(&self.controller);
        let typing = &self.typing;
        let there = |code| {
            if waits {
                typing.gap.holds_key(code)
            } else {
                controller.holds_key(code)
            }
        };
        let mut missing: Vec<u32> = typing.down.keys().copied().collect();
        missing.retain(|&code| is_modifier(code) && !there(code));
        drop(controller);
        for code in missing {
            let _ = self.send_local(LocalInput::Key { code, down: true }, now);
        }
    }

    fn send_local(&mut self, input: LocalInput, now: Instant) -> Result<(), String> {
        if !self.waits_for_input() {
            return self.send_now(input, now);
        }
        let controller = lock(&self.controller);
        let in_use = controller.focused().map(|key| key.window);
        let sees_it = (self.typing.seen).is_none_or(|(seen, _)| Some(seen.window) == in_use);
        if sees_it {
            self.typing.gap.keep(&controller, input, now);
        } else {
            self.typing.gap.failed(input, now);
        }
        Ok(())
    }

    fn send_now(&mut self, input: LocalInput, now: Instant) -> Result<(), String> {
        let (target, release) = match input {
            LocalInput::Key { down, .. } => (self.in_use(), !down),
            LocalInput::Pointer {
                surface, action, ..
            } => (Some(surface), matches!(action, PointerAction::Up(_))),
        };
        // A release goes to where its press went, whatever is on the screen by now.
        let sent = if release || self.is_on_screen(target) {
            let queued = lock(&self.controller).queue_local(input);
            match queued {
                Ok(id) => self.dispatch_input_id(id),
                // Its press never got there.
                Err(Error::InvalidAction) if release => return Ok(()),
                Err(err) => Err(format!("input refused: {err:?}")),
            }
        } else {
            Err("the window has not confirmed a rendered frame".to_owned())
        };
        if sent.is_ok() {
            let controller = lock(&self.controller);
            self.typing.gap.sent(&controller, input, now);
        } else {
            self.typing.gap.failed(input, now);
        }
        sent
    }

    /// The PC gave the window its input. What waited goes there first. Returns false if it came too
    /// late and is given back.
    pub(super) fn input_arrived(&mut self, now: Instant) -> bool {
        let wanted = self.is_on_screen(self.in_use()) && {
            let controller = lock(&self.controller);
            self.typing.gap.settle(&controller, now)
        };
        if !wanted {
            self.stop_input();
            return false;
        }
        self.typing.blocked = None;
        let waited = {
            let controller = lock(&self.controller);
            self.typing.gap.arrived(&controller)
        };
        for input in waited {
            let _ = self.send_now(input, now);
        }
        true
    }

    /// Gives the input back. The PC takes no new list before that.
    pub(super) fn stop_input(&mut self) {
        if let Some(route) = self.routes.input.take()
            && let Some(channels) = self.channels.as_mut()
        {
            let mut controller = lock(&self.controller);
            let _ = controller.emergency_release();
            let _ = channels.stop(&mut controller, &route);
        }
    }

    pub(super) fn input_ended(&mut self, now: Instant) {
        self.typing.blocked = self.in_use();
        if let Some(surface) = self.typing.blocked {
            self.typing.gap.ended(surface.window, now);
        }
    }

    pub(super) fn input_refused(&mut self, now: Instant) {
        self.typing.blocked = self.in_use();
        if let Some(surface) = self.typing.blocked {
            self.typing.gap.refused(surface.window, now);
        }
    }

    /// Without its picture the PC refuses a window's input in any case.
    pub(super) fn picture_ended(&mut self, surface: SurfaceKey, now: Instant) {
        if self.in_use() == Some(surface) {
            self.typing.blocked = Some(surface);
            self.typing.gap.picture_ended(surface.window, now);
        }
    }

    pub(super) fn picture_shown(&mut self, surface: SurfaceKey) {
        let so_large = size(&lock(&self.controller), surface);
        self.typing.seen = so_large.map(|so_large| (surface, so_large));
    }

    /// A new list. The window on the screen is the one in use, also when the PC has another one in
    /// front: that one comes to the screen with a list of its own.
    pub(super) fn windows_listed(&mut self) {
        self.typing.blocked = None;
        if self.video_workspace {
            return;
        }
        let mut controller = lock(&self.controller);
        let shown = controller.snapshot().and_then(|list| {
            let mut keys = list.surfaces.iter().map(|surface| surface.key);
            keys.find(|&key| self.front.shows(key))
        });
        if let Some(shown) = shown {
            let _ = controller.focus_surface(shown);
        }
    }

    /// The person tapped the window or came back to it.
    pub(super) fn choose_window(&mut self, now: Instant) {
        self.typing.blocked = None;
        if let Some(surface) = self.in_use() {
            self.typing.gap.chosen(surface.window, now);
        }
    }

    /// The person left Work, or the connection is gone.
    pub(super) fn leave_typing(&mut self, now: Instant) {
        self.typing.gap.left(now);
        self.typing.blocked = None;
        self.typing.down.clear();
        self.typing.pen_down = false;
    }

    /// Gives up what can't arrive any more. Returns whether Java has to wait before it asks for the
    /// input, and what the person has to hear.
    pub(super) fn settle_typing(&mut self, now: Instant) -> (bool, Option<TypingNote>) {
        let in_use = self.in_use();
        let may_ask = self.is_on_screen(in_use) && !self.front_ended;
        let controller = lock(&self.controller);
        let typing = &mut self.typing;
        let goes_on = typing.gap.settle(&controller, now);
        typing.blocked = typing.blocked.filter(|&blocked| Some(blocked) == in_use);
        typing
            .blocked
            .take_if(|blocked| may_ask && typing.gap.asks_again(blocked.window, now));
        let note = typing.gap.lost(in_use.map(|key| key.window), now);
        let note = note.map(|lost| match lost {
            LostInput::Some => TypingNote::Lost,
            LostInput::UntilClick => TypingNote::Tap,
        });
        (!goes_on || typing.blocked.is_some(), note)
    }
}

#[cfg(test)]
mod tests;
