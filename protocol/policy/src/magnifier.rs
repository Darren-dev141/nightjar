//! The magnifier: a small window over the stream that shows one part of the picture enlarged
//! (nightjar #309, `docs/designs/38-magnifier.md`). Where it stands, what it shows, and which
//! fingers are its own. Drawing it is the renderers' part: [`Draw`] is all they need.
//!
//! Lengths are in the caller's pixels, x to the right and y down, in one coordinate space for the
//! picture, the screen and the pointers.

/// The smallest and largest enlargement, relative to the picture as it stands on the screen.
pub const MIN_ZOOM: f32 = 1.25;
pub const MAX_ZOOM: f32 = 6.0;
/// The zoom one step of the mouse wheel multiplies by.
pub const WHEEL_STEP: f32 = 1.15;
/// The close button and the corner handle, in dp.
pub const TARGET_DP: f32 = 48.0;
/// The shortest side of the lens, in dp: both targets and something to hold.
pub const MIN_SIDE_DP: f32 = 112.0;
/// The most of the visible picture's side the lens covers.
pub const MAX_COVER: f32 = 0.7;

/// Fingers closer together than this, in dp, say nothing about a pinch.
const MIN_SPAN_DP: f32 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// The left and top edges are inside, the right and bottom ones outside, as pixels are.
    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    fn usable(&self) -> bool {
        [self.x, self.y, self.w, self.h]
            .into_iter()
            .all(f32::is_finite)
            && self.w > 0.0
            && self.h > 0.0
    }

    /// What both cover, if anything.
    pub fn intersection(&self, other: &Rect) -> Option<Rect> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let both = Rect::new(
            x,
            y,
            self.right().min(other.right()) - x,
            self.bottom().min(other.bottom()) - y,
        );
        both.usable().then_some(both)
    }
}

/// What a device keeps for the next stream.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Saved {
    /// The spot in the picture the lens stays with, 0 to 1 from its left and top.
    pub spot: (f32, f32),
    /// Width and height as fractions of the visible picture's shorter side.
    pub size: (f32, f32),
    pub zoom: f32,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            // Off the centre, where most games have what the player looks at.
            spot: (0.85, 0.2),
            size: (0.45, 0.4),
            zoom: 2.0,
        }
    }
}

impl Saved {
    /// The values with anything unusable replaced by the default and the rest brought into range.
    pub fn checked(self) -> Self {
        let default = Self::default();
        let within = |value: f32, default: f32, low: f32, high: f32| {
            if value.is_finite() {
                value.clamp(low, high)
            } else {
                default
            }
        };
        Self {
            spot: (
                within(self.spot.0, default.spot.0, 0.0, 1.0),
                within(self.spot.1, default.spot.1, 0.0, 1.0),
            ),
            // The placement limits the size to the screen it meets; a wide picture's lens may be
            // wider than the shorter side.
            size: (
                within(self.size.0, default.size.0, 0.05, 4.0),
                within(self.size.1, default.size.1, 0.05, 4.0),
            ),
            zoom: within(self.zoom, default.zoom, MIN_ZOOM, MAX_ZOOM),
        }
    }
}

/// Where the stream is on the screen now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The whole picture as it is drawn: past the screen with Fill, 1:1 or pinch zoom.
    pub picture: Rect,
    /// The part of the screen the stream may use.
    pub screen: Rect,
    /// Pixels per dp.
    pub density: f32,
}

/// Where the lens stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub lens: Rect,
    pub close: Rect,
    /// The corner that changes the size.
    pub handle: Rect,
    /// The point the picture is enlarged about: it looks the same in the lens as without it.
    pub spot: (f32, f32),
    pub zoom: f32,
}

impl Placement {
    /// The part of the picture the lens shows.
    pub fn source(&self) -> Rect {
        Rect::new(
            self.spot.0 + (self.lens.x - self.spot.0) / self.zoom,
            self.spot.1 + (self.lens.y - self.spot.1) / self.zoom,
            self.lens.w / self.zoom,
            self.lens.h / self.zoom,
        )
    }

    /// The lens for a renderer whose output covers `surface` on the screen.
    pub fn draw(&self, surface: Rect) -> Option<Draw> {
        surface.usable().then(|| Draw {
            lens: Rect::new(
                (self.lens.x - surface.x) / surface.w,
                (self.lens.y - surface.y) / surface.h,
                self.lens.w / surface.w,
                self.lens.h / surface.h,
            ),
            spot: (
                (self.spot.0 - surface.x) / surface.w,
                (self.spot.1 - surface.y) / surface.h,
            ),
            zoom: self.zoom,
        })
    }
}

/// What a renderer draws: the picture once more, enlarged by `zoom` about `spot` and cut to `lens`,
/// both as fractions of its output.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draw {
    pub lens: Rect,
    pub spot: (f32, f32),
    pub zoom: f32,
}

/// What lifting a pointer did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lift {
    /// The pointer was never the lens's: it goes to the stream.
    Elsewhere,
    /// The lens had it.
    Own,
    /// The lens had it, and its close button closed the lens.
    Closed,
}

#[derive(Clone, Copy, Debug)]
struct Pointer {
    id: i64,
    at: (f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {
    /// Nothing, or what is left of a gesture that is over until every pointer lifts.
    Idle,
    Close,
    /// The lens's corner when the press began, and where the press was.
    Move {
        corner: (f32, f32),
        from: (f32, f32),
    },
    Resize {
        lens: Rect,
        from: (f32, f32),
    },
    /// The distance between the two fingers at the last step.
    Pinch {
        span: f32,
    },
}

/// The lens of one stream. It keeps its pointers after it closed, until they lift, so the rest of
/// a gesture that closed it does not turn up in the game.
#[derive(Clone, Debug)]
pub struct Magnifier {
    saved: Saved,
    view: Option<View>,
    open: bool,
    pointers: Vec<Pointer>,
    gesture: Gesture,
}

impl Magnifier {
    /// Closed, with what the last stream left.
    pub fn new(saved: Saved) -> Self {
        Self {
            saved: saved.checked(),
            view: None,
            open: false,
            pointers: Vec::new(),
            gesture: Gesture::Idle,
        }
    }

    pub fn saved(&self) -> Saved {
        self.saved
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens or closes the lens. Pointers it has stay its own.
    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        self.gesture = Gesture::Idle;
    }

    /// The picture or the screen changed. A gesture under way ends there: its distances were
    /// measured in the old view.
    pub fn set_view(&mut self, view: View) {
        if self.view != Some(view) {
            self.view = Some(view);
            self.gesture = Gesture::Idle;
        }
    }

    fn visible(&self) -> Option<(View, Rect)> {
        let view = self.view?;
        if !(view.picture.usable() && view.screen.usable() && view.density > 0.0) {
            return None;
        }
        Some((view, view.picture.intersection(&view.screen)?))
    }

    /// Where the lens is. None while it is closed, or where the visible picture has no room for it.
    pub fn placement(&self) -> Option<Placement> {
        if !self.open {
            return None;
        }
        let (view, visible) = self.visible()?;
        let (w, h) = lens_size(&view, &visible, self.saved.size)?;
        let across = |spot: f32, picture: (f32, f32), visible: (f32, f32), lens: f32| {
            let at = picture.0 + spot * picture.1;
            let t = ((at - visible.0) / visible.1).clamp(0.0, 1.0);
            (
                visible.0 + t * (visible.1 - lens),
                visible.0 + t * visible.1,
            )
        };
        let (picture, spot) = (view.picture, self.saved.spot);
        let (x, spot_x) = across(spot.0, (picture.x, picture.w), (visible.x, visible.w), w);
        let (y, spot_y) = across(spot.1, (picture.y, picture.h), (visible.y, visible.h), h);
        let lens = Rect::new(x, y, w, h);
        let target = TARGET_DP * view.density;
        Some(Placement {
            lens,
            close: Rect::new(lens.right() - target, lens.y, target, target),
            handle: Rect::new(
                lens.right() - target,
                lens.bottom() - target,
                target,
                target,
            ),
            spot: (spot_x, spot_y),
            zoom: self.saved.zoom,
        })
    }

    /// A finger or a mouse button went down. True when it is the lens's, which it stays until it
    /// lifts, wherever it goes.
    pub fn down(&mut self, id: i64, at: (f32, f32)) -> bool {
        self.pointers.retain(|pointer| pointer.id != id);
        let Some(placement) = self
            .placement()
            .filter(|placement| placement.lens.contains(at))
        else {
            return false;
        };
        self.pointers.push(Pointer { id, at });
        self.gesture = match self.pointers.len() {
            1 if placement.close.contains(at) => Gesture::Close,
            1 if placement.handle.contains(at) => Gesture::Resize {
                lens: placement.lens,
                from: at,
            },
            1 => Gesture::Move {
                corner: (placement.lens.x, placement.lens.y),
                from: at,
            },
            2 => Gesture::Pinch { span: self.span() },
            _ => self.gesture,
        };
        true
    }

    /// A pointer moved. True when it is the lens's.
    pub fn moved(&mut self, id: i64, at: (f32, f32)) -> bool {
        let Some(pointer) = self.pointers.iter_mut().find(|pointer| pointer.id == id) else {
            return false;
        };
        if !(at.0.is_finite() && at.1.is_finite()) {
            return true;
        }
        pointer.at = at;
        match self.gesture {
            Gesture::Idle | Gesture::Close => {}
            Gesture::Move { corner, from } => {
                self.place_corner((corner.0 + at.0 - from.0, corner.1 + at.1 - from.1));
            }
            Gesture::Resize { lens, from } => {
                self.resize(lens, (lens.w + at.0 - from.0, lens.h + at.1 - from.1));
            }
            Gesture::Pinch { span } => {
                let now = self.span();
                let least = MIN_SPAN_DP * self.view.map_or(1.0, |view| view.density);
                self.zoom_by(now.max(least) / span.max(least));
                self.gesture = Gesture::Pinch { span: now };
            }
        }
        true
    }

    /// A pointer lifted at `at`.
    pub fn up(&mut self, id: i64, at: (f32, f32)) -> Lift {
        let Some(index) = self.pointers.iter().position(|pointer| pointer.id == id) else {
            return Lift::Elsewhere;
        };
        self.pointers.remove(index);
        let closes = self.gesture == Gesture::Close
            && self
                .placement()
                .is_some_and(|placement| placement.close.contains(at));
        // What remains of a pinch does not turn into a move: the lens would jump as fingers lift.
        self.gesture = Gesture::Idle;
        if closes {
            self.open = false;
            return Lift::Closed;
        }
        Lift::Own
    }

    /// The system took the gesture away: every pointer is gone, and what they did stays.
    pub fn cancel(&mut self) {
        self.pointers.clear();
        self.gesture = Gesture::Idle;
    }

    /// Whether the lens still has a pointer, open or not.
    pub fn holds_pointers(&self) -> bool {
        !self.pointers.is_empty()
    }

    /// The wheel turned at `at`, in steps, away from the player to enlarge. True when it was over
    /// the lens, which then keeps it from the stream.
    pub fn wheel(&mut self, at: (f32, f32), steps: f32) -> bool {
        let over = self
            .placement()
            .is_some_and(|placement| placement.lens.contains(at));
        if over && steps.is_finite() {
            self.zoom_by(WHEEL_STEP.powf(steps));
        }
        over
    }

    fn zoom_by(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.saved.zoom = (self.saved.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        }
    }

    fn span(&self) -> f32 {
        match self.pointers[..] {
            [a, b, ..] => (a.at.0 - b.at.0).hypot(a.at.1 - b.at.1),
            _ => 0.0,
        }
    }

    /// Moves the spot so that the lens's top left corner comes to `corner`, or as near as the
    /// visible picture lets it.
    fn place_corner(&mut self, corner: (f32, f32)) {
        let Some((view, visible)) = self.visible() else {
            return;
        };
        let Some((w, h)) = lens_size(&view, &visible, self.saved.size) else {
            return;
        };
        let across = |corner: f32, visible: (f32, f32), lens: f32, picture: (f32, f32)| {
            // Never zero: the lens covers at most MAX_COVER of the side.
            let t = ((corner - visible.0) / (visible.1 - lens)).clamp(0.0, 1.0);
            ((visible.0 + t * visible.1 - picture.0) / picture.1).clamp(0.0, 1.0)
        };
        let picture = view.picture;
        self.saved.spot = (
            across(corner.0, (visible.x, visible.w), w, (picture.x, picture.w)),
            across(corner.1, (visible.y, visible.h), h, (picture.y, picture.h)),
        );
    }

    /// Gives the lens a new size and leaves its top left corner where `lens` has it.
    fn resize(&mut self, lens: Rect, size: (f32, f32)) {
        let Some((view, visible)) = self.visible() else {
            return;
        };
        let shorter = visible.w.min(visible.h);
        // Not past the visible picture's edge, where the lens would have to move to make room.
        let room = (visible.right() - lens.x, visible.bottom() - lens.y);
        let wanted = (size.0.min(room.0) / shorter, size.1.min(room.1) / shorter);
        let Some((w, h)) = lens_size(&view, &visible, wanted) else {
            return;
        };
        self.saved.size = (w / shorter, h / shorter);
        self.place_corner((lens.x, lens.y));
    }
}

/// The lens's size for `size`, fractions of the visible picture's shorter side. None where the
/// smallest lens is too much of the picture.
fn lens_size(view: &View, visible: &Rect, size: (f32, f32)) -> Option<(f32, f32)> {
    let least = MIN_SIDE_DP * view.density;
    let most = (visible.w * MAX_COVER, visible.h * MAX_COVER);
    if most.0 < least || most.1 < least {
        return None;
    }
    let shorter = visible.w.min(visible.h);
    Some((
        (size.0 * shorter).clamp(least, most.0),
        (size.1 * shorter).clamp(least, most.1),
    ))
}

#[cfg(test)]
mod tests;
