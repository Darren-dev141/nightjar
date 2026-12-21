//! iOS keeps the PC's focus separate from the user's choice to show the keyboard.

use super::*;
use nightjar_policy::touch_modes::{TouchMode, VideoViewport};
use rubylight_protocol::text_input::{FieldRect, is_newer};

/// How soon after a tap a field has the focus because of that tap. A program that
/// starts takes longer until its own field has it, as a browser's address bar.
const ASKED: Duration = Duration::from_millis(500);

/// How long a field that had the focus before a tap must keep it after the tap to have
/// been its target. The PC says nothing new about such a field, and a tap elsewhere lowers it.
const SETTLED: Duration = Duration::from_millis(350);

/// A tap's longest time, and the farthest its finger moves, in parts of the window.
const TAP: (Duration, f32) = (Duration::from_millis(400), 0.02);

#[derive(Default)]
pub(super) struct IosFocus {
    serial: Option<u32>,
    host: Option<Props>,
    search: bool,
    rect: Option<FieldRect>,
    /// A tap inside the current editor, retained while typing even after ASKED expires.
    caret: Option<f32>,
    finger: Option<Finger>,
    tap: Option<(Instant, Target)>,
}

struct Finger {
    id: u64,
    start: (f32, f32),
    since: Instant,
    target: Target,
}

#[derive(Clone, Copy)]
enum Target {
    Picture(f32, f32),
    Letterbox,
    // A trackpad finger says nothing about the position of the PC pointer.
    Relative,
}

impl Target {
    fn hits(self, rect: FieldRect) -> bool {
        match self {
            Self::Picture(x, y) => {
                let unit = f32::from(FieldRect::MAX);
                (f32::from(rect.left)..=f32::from(rect.right)).contains(&(x * unit))
                    && (f32::from(rect.top)..=f32::from(rect.bottom)).contains(&(y * unit))
            }
            Self::Relative => true,
            Self::Letterbox => false,
        }
    }
}

impl TextField {
    pub fn notice_ios(&mut self, notice: &TextInputNotice, duo: bool, rects: bool) {
        if self
            .ios
            .serial
            .is_some_and(|last| !is_newer(notice.serial, last))
        {
            return;
        }
        self.ios.serial = Some(notice.serial);
        if notice.kind == NoticeKind::Lower {
            // Keep Duo's Start search workaround only for a search that was actually open.
            if duo && self.ios.search && self.focused.is_some() {
                // A Lower can beat finger-up. Keep the geometry during the hold
                // for both outside dismissal and a stable picture.
                self.lowered = self.focused.map(|p| (p, Instant::now()));
            } else {
                self.lowered = None;
                self.ios.rect = None;
                self.ios.caret = None;
            }
            self.focused = None;
            self.ios.host = None;
            self.ios.search = false;
            self.away = false;
            return;
        }

        let rect = notice.rect.filter(|r| rects && r.is_valid());
        if self.ios.rect != rect || notice.kind == NoticeKind::Raise {
            self.ios.caret = None;
        }
        self.ios.host = Some(props(notice));
        self.ios.search = notice.input_type == InputType::Search;
        self.ios.rect = rect;
        let following = self.focused.is_some() || (self.ios.search && self.held(false).is_some());
        self.lowered = None;
        if following {
            self.focused = self.ios.host;
        } else if let Some((_, target)) = self.ios.tap.filter(|(at, _)| at.elapsed() < ASKED) {
            self.ask_for(target);
        } else if !duo && !rects && !(self.away && notice.kind == NoticeKind::Update) {
            // Older iPhones and hosts without rectangles retain their original notice policy.
            self.focused = self.ios.host;
            self.away = false;
        }
    }

    fn ask_for(&mut self, target: Target) {
        if matches!(target, Target::Letterbox)
            || self.ios.rect.is_some_and(|rect| !target.hits(rect))
        {
            // No Lower is guaranteed (e.g. closing a window). Keep this tap for an
            // incoming Update that may identify a different field under the finger.
            let tap = self.ios.tap;
            self.put_away();
            self.ios.tap = tap;
        } else if let Some(host) = self.ios.host {
            self.ios.tap = None;
            self.focused = Some(host);
            self.away = false;
            self.ios.caret = match target {
                Target::Picture(_, y) => Some(y),
                _ => None,
            };
        }
    }

    /// The start point uses the very same (already unflipped) viewport as host input.
    /// Wait for release so a drag or pinch cannot dismiss or raise the keyboard.
    pub fn finger(
        &mut self,
        kind: SDL_EventType,
        id: u64,
        point: (f32, f32),
        vp: VideoViewport,
        mode: TouchMode,
    ) {
        let (x, y) = point;
        if kind == SDL_EVENT_FINGER_DOWN {
            self.ios.tap = None;
            if self.ios.finger.take().is_some() || mode == TouchMode::Off {
                return;
            }
            let target = match mode {
                TouchMode::Direct | TouchMode::MultiTouch => {
                    if x < vp.x || x > vp.x + vp.w || y < vp.y || y > vp.y + vp.h {
                        Target::Letterbox
                    } else {
                        let (u, v) = vp.to_video_norm(x, y);
                        Target::Picture(u, v)
                    }
                }
                _ => Target::Relative,
            };
            self.ios.finger = Some(Finger {
                id,
                start: point,
                since: Instant::now(),
                target,
            });
            return;
        }
        let Some(finger) = &self.ios.finger else {
            return;
        };
        if finger.id != id
            || kind == SDL_EVENT_FINGER_CANCELED
            || finger.since.elapsed() >= TAP.0
            || (x - finger.start.0).abs().max((y - finger.start.1).abs()) >= TAP.1
        {
            self.ios.finger = None;
        } else if kind == SDL_EVENT_FINGER_UP {
            let target = finger.target;
            self.ios.finger = None;
            self.ios.tap = Some((Instant::now(), target));
            if self.ios.rect.is_some() && !matches!(target, Target::Relative) {
                self.ask_for(target);
            }
        }
    }

    /// Without a location, give the PC time to lower an already focused field.
    fn settle(&mut self) {
        if self.focused.is_none()
            && let Some((at, target)) = self.ios.tap
            && at.elapsed() >= SETTLED
            && (self.ios.rect.is_none() || matches!(target, Target::Relative))
        {
            self.ios.tap = None;
            if at.elapsed() < ASKED && self.ios.host.is_some() {
                self.ask_for(target);
            }
        }
    }

    pub fn cancel_tap(&mut self) {
        self.ios.finger = None;
        self.ios.tap = None;
    }

    pub(super) fn dismiss_ios(&mut self) {
        self.cancel_tap();
        self.ios.caret = None;
        if self.ios.host.is_none() {
            self.ios.rect = None;
        }
    }

    pub(super) fn sync_ios(&mut self, active: bool, hardware: bool) {
        if self.lowered.is_some() && self.held(false).is_none() {
            self.lowered = None;
            self.ios.rect = None;
            self.ios.caret = None;
        }
        // Return calls SDL_StopTextInput inside UIKit. Forget SDL ownership before
        // comparing props or retrying a failed open, even if the PC keeps focus.
        if self.active() && !active {
            self.started = None;
            self.put_away();
        } else if hardware && self.ios.host.is_some() {
            self.put_away();
        } else {
            self.settle();
        }
    }

    pub fn pan_target(&self, height: f32) -> Option<KeyboardPan> {
        (self.active() && (self.is_focused() || self.held(false).is_some()) && height > 0.0)
            .then_some(KeyboardPan {
                height,
                rect: self.ios.rect,
                caret: self.ios.caret,
            })
    }
}

/// A docked keyboard's height in points, and the target in unrotated stream coordinates.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct KeyboardPan {
    height: f32,
    rect: Option<FieldRect>,
    caret: Option<f32>,
}

impl KeyboardPan {
    /// Translate the final picture in render pixels, leaving the user's zoom and pan untouched.
    pub(crate) fn apply(
        self,
        dst: &mut SDL_FRect,
        height: i32,
        density: f32,
        safe_top: f32,
        flip: bool,
    ) {
        let visible = height as f32 - self.height * density;
        let top_limit = safe_top * density;
        if visible <= top_limit || dst.h <= 0.0 {
            return;
        }
        let y = |v: f32| dst.y + dst.h * if flip { 1.0 - v } else { v };
        let offset = |bottom: f32| (bottom + 8.0 * density - visible).max(0.0);
        let shift = if let Some(rect) = self.rect {
            let a = y(f32::from(rect.top) / f32::from(FieldRect::MAX));
            let b = y(rect.bottom_fraction());
            let shift = offset(a.max(b));
            let room = (a.min(b) - top_limit).max(0.0);
            if shift > room
                && let Some(tap) = self.caret
            {
                // In a tall editor the bottom edge can be far below the insertion point.
                offset(y(tap))
            } else {
                shift.min(room)
            }
        } else {
            self.caret.map_or(0.0, |tap| offset(y(tap)))
        };
        dst.y -= shift;
    }
}

#[cfg(test)]
mod tests;
