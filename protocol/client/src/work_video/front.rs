//! The one window of Work that a device with a single picture shows. The host streams every
//! open window, and Android has one decoder and one place for them.

use nightjar_policy::workstation::windows::{Rect, SurfaceKey, WindowController, WindowId};
use std::time::{Duration, Instant};

/// A window that opens stays this long before it takes the screen. The splash screen of a
/// program that starts quickly is gone by then.
const SETTLE: Duration = Duration::from_millis(500);
/// How long to wait for a layout before asking for it again, and how often to ask at all.
const ASK_AGAIN: Duration = Duration::from_secs(1);
const ASKS: u8 = 5;

/// Remembers in which order the windows came to the front. The last one is shown, and when it
/// closes, the one before it is.
#[derive(Default)]
pub struct Front {
    /// As the host listed them.
    open: Vec<(WindowId, Rect)>,
    order: Vec<WindowId>,
    next: Option<Next>,
    /// The host stopped the window in front.
    ended: bool,
    /// One opened that no layout has yet.
    find: bool,
}

/// The window that comes to the front with the first layout after `from`: its picture has to
/// begin with a keyframe.
struct Next {
    window: WindowId,
    from: Instant,
    ask: Instant,
    asks: u8,
}

impl Next {
    fn at(window: WindowId, from: Instant) -> Self {
        Self {
            window,
            from,
            ask: from,
            asks: ASKS,
        }
    }
}

impl Front {
    /// Show the window that the host lists after this one, or after the last one the first.
    pub fn choose_next(&mut self, now: Instant) {
        let current = self.next.as_ref().map(|next| next.window);
        let current = current.or(self.order.last().copied());
        let Some(at) = (self.open.iter()).position(|(window, _)| Some(*window) == current) else {
            return;
        };
        let window = self.open[(at + 1) % self.open.len()].0;
        let shown = self.order.last() == Some(&window);
        self.next = (!shown).then(|| Next::at(window, now));
    }

    /// A window opened. The host doesn't say so, and only the next layout has it.
    pub fn find_new(&mut self) {
        self.find = true;
    }

    /// The host stopped this window. It is gone from the next layout or comes back there.
    pub fn ended(&mut self, window: SurfaceKey) {
        self.ended |= self.shows(window);
    }

    /// Whether to ask for a layout now because another window is to be shown or has
    /// opened. True counts as a request.
    pub fn ask(&mut self, now: Instant) -> bool {
        if std::mem::take(&mut self.find) {
            return true;
        }
        let Some(next) = self.next.as_mut().filter(|next| now >= next.ask) else {
            return false;
        };
        if next.asks == 0 {
            self.next = None;
            return false;
        }
        next.asks -= 1;
        next.ask = now + ASK_AGAIN;
        true
    }

    /// The host sent a new layout. A window that wasn't there before comes to the front once it
    /// has stayed for a moment, or at once if the one in front is gone or was stopped. A
    /// dialog stops the window that it belongs to.
    pub fn accepted(&mut self, controller: &WindowController, now: Instant) {
        let open: Vec<_> = controller
            .snapshot()
            .into_iter()
            .flat_map(|layout| layout.surfaces.iter())
            .map(|surface| (surface.key.window, surface.bounds))
            .collect();
        let became = self.recognize(&open);
        let now_called = |window: WindowId| {
            let known = became.iter().find(|(old, _)| *old == window);
            known.map(|(_, new)| *new)
        };
        let front_stays = !std::mem::take(&mut self.ended)
            && (self.order.last()).is_some_and(|w| now_called(*w).is_some());
        self.order = self.order.iter().filter_map(|w| now_called(*w)).collect();
        self.next = self.next.take().and_then(|next| {
            let window = now_called(next.window)?;
            Some(Next { window, ..next })
        });
        let fresh: Vec<_> = (open.iter().map(|(window, _)| *window))
            .filter(|window| became.iter().all(|(_, new)| new != window))
            .collect();
        self.open = open;
        if front_stays {
            let below = self.order.len() - 1;
            self.order.splice(below..below, fresh.iter().copied());
        } else {
            self.order.extend(&fresh);
        }
        if let Some(next) = self.next.take_if(|next| now >= next.from) {
            self.order.retain(|window| *window != next.window);
            self.order.push(next.window);
        } else if front_stays && let Some(newest) = fresh.last() {
            self.next = Some(Next::at(*newest, now + SETTLE));
        }
    }

    /// Which window is which in the new layout, as pairs of old and new. Hosts up to 8.1 give
    /// every window a new number with each layout. There a window is the one in the same place.
    fn recognize(&self, open: &[(WindowId, Rect)]) -> Vec<(WindowId, WindowId)> {
        let old = |window| self.open.iter().any(|(w, _)| *w == window);
        let new = |window| open.iter().any(|(w, _)| *w == window);
        let mut renamed: Vec<_> = open.iter().filter(|(w, _)| !old(*w)).collect();
        let mut pairs = Vec::new();
        for (window, place) in &self.open {
            if new(*window) {
                pairs.push((*window, *window));
            } else if let Some(at) = renamed.iter().position(|(_, p)| p == place) {
                pairs.push((*window, renamed.remove(at).0));
            }
        }
        pairs
    }

    /// Whether this window's pictures are for the screen.
    pub fn shows(&self, window: SurfaceKey) -> bool {
        self.order
            .last()
            .is_none_or(|front| *front == window.window)
    }

    /// Which of the open windows is shown, counted from 1, and how many there are.
    pub fn position(&self) -> Option<(usize, usize)> {
        let front = self.order.last()?;
        let at = self.open.iter().position(|(window, _)| window == front)?;
        Some((at + 1, self.open.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{accept_tracks, track_in};
    use super::*;
    use crate::work_consent::fixtures::attached_windows;
    use nightjar_policy::workstation::{FrameStamp, Role};

    struct Desk {
        controller: WindowController,
        stamp: FrameStamp,
        front: Front,
        layouts: u64,
        now: Instant,
    }

    impl Desk {
        fn new() -> Self {
            let (controller, stamp) = attached_windows(7, Role::Control, 11);
            Self {
                controller,
                stamp,
                front: Front::default(),
                layouts: 0,
                now: Instant::now(),
            }
        }

        /// The host lists these windows, each at its own place. Returns which one is shown.
        fn lists(&mut self, windows: &[(u64, i32)]) -> u64 {
            self.layouts += 1;
            let tracks: Vec<_> = windows
                .iter()
                .map(|(window, x)| rubylight_wire::work_video::Track {
                    x: *x,
                    ..track_in(self.layouts, *window)
                })
                .collect();
            let _video = accept_tracks(&mut self.controller, self.stamp, self.layouts, &tracks);
            self.front.accepted(&self.controller, self.now);
            self.shown()
        }

        fn shown(&self) -> u64 {
            let layout = self.controller.snapshot().unwrap();
            let on: Vec<_> = (layout.surfaces.iter())
                .filter(|surface| self.front.shows(surface.key))
                .collect();
            assert_eq!(on.len(), 1);
            on[0].key.window.raw()
        }

        /// The host stops this window.
        fn ends(&mut self, window: u64) {
            let layout = self.controller.snapshot().unwrap();
            let mut keys = layout.surfaces.iter().map(|surface| surface.key);
            let key = keys.find(|key| key.window.raw() == window).unwrap();
            self.front.ended(key);
        }

        fn after(&mut self, ms: u64) -> bool {
            self.now += Duration::from_millis(ms);
            self.front.ask(self.now)
        }
    }

    const A: (u64, i32) = (10, 0);
    const B: (u64, i32) = (20, 100);
    const DIALOG: (u64, i32) = (11, 50);

    #[test]
    fn a_dialog_comes_to_the_front_and_gives_it_back() {
        let mut desk = Desk::new();
        assert_eq!(desk.lists(&[A, B]), 20);
        assert_eq!(desk.lists(&[A, DIALOG, B]), 20, "it only just opened");
        assert!(!desk.after(499));
        assert!(desk.after(1));
        assert_eq!(desk.lists(&[A, DIALOG, B]), 11);
        assert!(!desk.after(60_000), "nothing more to ask for");
        assert_eq!(desk.lists(&[A, B]), 20);
        assert_eq!(desk.lists(&[A]), 10);
    }

    #[test]
    fn a_dialog_that_stops_its_window_is_shown_at_once() {
        let mut desk = Desk::new();
        assert_eq!(desk.lists(&[A]), 10);
        desk.ends(A.0);
        assert_eq!(desk.lists(&[A, DIALOG]), 11);
        assert!(!desk.after(60_000));
        // Closing it brings its window back, and the next new one waits again.
        desk.ends(DIALOG.0);
        assert_eq!(desk.lists(&[A]), 10);
        assert_eq!(desk.lists(&[A, B]), 10);
        // The end of a window that isn't on the screen is no reason to hurry.
        assert!(desk.after(500));
        assert_eq!(desk.lists(&[A, B]), 20);
        desk.ends(A.0);
        assert_eq!(desk.lists(&[A, B, DIALOG]), 20);
        assert!(desk.after(500));
    }

    #[test]
    fn a_window_that_opened_is_asked_for_once_and_comes_to_the_front() {
        let mut desk = Desk::new();
        assert_eq!(desk.lists(&[A]), 10);
        assert!(!desk.after(60_000));
        desk.front.find_new();
        assert!(desk.after(0) && !desk.after(60_000));
        assert_eq!(desk.lists(&[A, B]), 10);
        assert!(desk.after(500));
        assert_eq!(desk.lists(&[A, B]), 20);
        // A layout that was on its way already doesn't have it.
        desk.front.find_new();
        assert_eq!(desk.lists(&[A, B]), 20);
        assert!(desk.after(0));
    }

    #[test]
    fn a_splash_screen_never_takes_the_screen() {
        let mut desk = Desk::new();
        assert_eq!(desk.lists(&[A]), 10);
        assert_eq!(desk.lists(&[A, DIALOG]), 10);
        desk.now += Duration::from_millis(300);
        assert_eq!(desk.lists(&[A]), 10);
        assert!(!desk.after(60_000));
    }

    #[test]
    fn a_new_window_takes_the_place_of_the_one_that_closed_with_it() {
        let mut desk = Desk::new();
        assert_eq!(desk.lists(&[A, DIALOG]), 11);
        assert_eq!(desk.lists(&[A, B]), 20);
        assert!(!desk.after(60_000));
    }

    #[test]
    fn the_player_goes_through_all_windows_and_a_new_one_does_not_interfere() {
        let mut desk = Desk::new();
        assert_eq!(desk.lists(&[A, DIALOG, B]), 20);
        assert_eq!(desk.front.position(), Some((3, 3)));
        for (shown, at) in [(10, 1), (11, 2), (20, 3)] {
            desk.front.choose_next(desk.now);
            assert!(desk.front.ask(desk.now) && !desk.front.ask(desk.now));
            assert_eq!(desk.lists(&[A, DIALOG, B]), shown);
            assert_eq!(desk.front.position(), Some((at, 3)));
        }
        // Two presses before the host answers, and a window that opens meanwhile.
        desk.front.choose_next(desk.now);
        desk.front.choose_next(desk.now);
        assert_eq!(desk.lists(&[A, DIALOG, B, (30, 300)]), 11);
        assert!(!desk.after(60_000));
        // All the way round is no change.
        for _ in 0..4 {
            desk.front.choose_next(desk.now);
        }
        assert!(!desk.after(0));
    }

    #[test]
    fn a_host_that_numbers_the_windows_anew_changes_nothing() {
        let mut desk = Desk::new();
        assert_eq!(desk.lists(&[(1, 0), (2, 100)]), 2);
        assert_eq!(desk.lists(&[(3, 0), (4, 100)]), 4);
        desk.front.choose_next(desk.now);
        assert_eq!(desk.lists(&[(5, 0), (6, 100)]), 5);
        assert_eq!(desk.lists(&[(7, 0), (8, 50), (9, 100)]), 7);
        assert!(desk.after(500));
        assert_eq!(desk.lists(&[(12, 0), (13, 50), (14, 100)]), 13);
        assert_eq!(desk.lists(&[(15, 0), (16, 100)]), 15);
        // Two windows of the same size, one on the other.
        let mut desk = Desk::new();
        assert_eq!(desk.lists(&[(1, 0), (2, 0)]), 2);
        assert_eq!(desk.lists(&[(3, 0), (4, 0)]), 4);
        desk.front.choose_next(desk.now);
        assert_eq!(desk.lists(&[(5, 0), (6, 0)]), 5);
    }

    #[test]
    fn a_layout_that_never_comes_is_asked_for_five_times() {
        let mut desk = Desk::new();
        assert_eq!(desk.lists(&[A, B]), 20);
        desk.front.choose_next(desk.now);
        let asks = (0..600).filter(|_| desk.after(100)).count();
        assert_eq!(asks, usize::from(ASKS));
        assert_eq!(desk.lists(&[A, B]), 20);
    }
}
