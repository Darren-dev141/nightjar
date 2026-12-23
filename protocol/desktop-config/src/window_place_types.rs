//! The window's saved place between launches: the display it was on, its bounds, and its
//! windowed position and size, stored in `window.json`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    /// The display's name and its bounds then: two displays of one model share a name.
    pub display: String,
    pub display_bounds: Rect,
    /// The windowed position, relative to the display's top left corner, and size. No size
    /// (0x0) when the window was never seen windowed: only the display is known.
    pub window: Rect,
    pub maximized: bool,
}

/// The window as it is at exit, for [`record`]: `window` is its position on the desktop and size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub fullscreen: bool,
    pub maximized: bool,
    pub window: Rect,
}

/// The place to save at exit for a window `seen` on `display`. A fullscreen or maximized window
/// keeps the windowed place saved before (`previous`), or none, and records only its display, so
/// a window that is never left windowed still opens on its display.
pub fn record(previous: Option<&Placement>, display: String, bounds: Rect, seen: Seen) -> Placement {
    let mut placement = previous.cloned().unwrap_or_default();
    if placement.display != display || placement.display_bounds != bounds {
        placement.window = Rect { x: 0, y: 0, w: placement.window.w, h: placement.window.h };
    }
    placement.display = display;
    placement.display_bounds = bounds;
    if !seen.fullscreen {
        placement.maximized = seen.maximized;
    }
    if !seen.fullscreen && !seen.maximized {
        let w = seen.window;
        placement.window = Rect { x: w.x - bounds.x, y: w.y - bounds.y, w: w.w, h: w.h };
    }
    placement
}

/// The area two rectangles share, 0 when they don't touch.
fn shared_area(a: Rect, b: Rect) -> i64 {
    let shared = |a: i32, a_len: i32, b: i32, b_len: i32| {
        let end = (i64::from(a) + i64::from(a_len)).min(i64::from(b) + i64::from(b_len));
        (end - i64::from(a.max(b))).max(0)
    };
    shared(a.x, a.w, b.x, b.w) * shared(a.y, a.h, b.y, b.h)
}

/// Which of `displays` is the saved one: by name and bounds, else by name and place; None when it is
/// gone.
pub fn saved_display(saved: &Placement, displays: &[(String, Rect)]) -> Option<usize> {
    displays
        .iter()
        .position(|(name, bounds)| *name == saved.display && *bounds == saved.display_bounds)
        // A taskbar, Dock or menu bar shown or hidden since changes the usable bounds: of two displays
        // of one model, the one where the saved display was.
        .or_else(|| {
            displays
                .iter()
                .enumerate()
                .filter(|(_, (name, _))| *name == saved.display)
                .min_by_key(|(_, (_, bounds))| std::cmp::Reverse(shared_area(*bounds, saved.display_bounds)))
                .map(|(index, _)| index)
        })
}

/// Where the window opens: on the saved display ([`saved_display`]); None when
/// it is gone, so the window opens on the primary display. The window is moved and shrunk to fit
/// the display's usable area if that changed. `frame` is the window's border sizes (top, left,
/// bottom, right): positions are the client area's, and the title bar stays on the display too.
/// A place with no windowed size keeps the window's size at creation (`created`), centred.
pub fn restore(
    saved: &Placement,
    displays: &[(String, Rect)],
    frame: (i32, i32, i32, i32),
    created: (i32, i32),
) -> Option<Rect> {
    let (_, usable) = &displays[saved_display(saved, displays)?];
    let area = room(*usable, frame);
    if saved.window.w <= 0 || saved.window.h <= 0 {
        let w = created.0.clamp(1, area.w);
        let h = created.1.clamp(1, area.h);
        return Some(Rect { x: area.x + (area.w - w) / 2, y: area.y + (area.h - h) / 2, w, h });
    }
    let w = saved.window.w.clamp(1, area.w);
    let h = saved.window.h.clamp(1, area.h);
    let x = (usable.x + saved.window.x).clamp(area.x, area.x + area.w - w);
    let y = (usable.y + saved.window.y).clamp(area.y, area.y + area.h - h);
    Some(Rect { x, y, w, h })
}

/// Where the client area of a window with this `frame` (as in [`restore`]) may lie on a display.
fn room(usable: Rect, (top, left, bottom, right): (i32, i32, i32, i32)) -> Rect {
    Rect {
        x: usable.x + left,
        y: usable.y + top,
        w: (usable.w - left - right).max(1),
        h: (usable.h - top - bottom).max(1),
    }
}

/// Where a window that wants to be at `wanted` opens so that all of it is on the display, its title bar
/// too: moved in, and smaller in its own shape when there is no room. `frame` as in [`restore`].
pub fn whole(wanted: Rect, usable: Rect, frame: (i32, i32, i32, i32)) -> Rect {
    let area = room(usable, frame);
    let part = |room: i32, size: i32| f64::from(room) / f64::from(size.max(1));
    let scale = part(area.w, wanted.w).min(part(area.h, wanted.h)).min(1.0);
    let w = ((f64::from(wanted.w) * scale).round() as i32).clamp(1, area.w);
    let h = ((f64::from(wanted.h) * scale).round() as i32).clamp(1, area.h);
    Rect {
        x: wanted.x.clamp(area.x, area.x + area.w - w),
        y: wanted.y.clamp(area.y, area.y + area.h - h),
        w,
        h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placement(display: &str, bounds: Rect, window: Rect) -> Placement {
        Placement { display: display.into(), display_bounds: bounds, window, maximized: false }
    }

    const LEFT: Rect = Rect { x: 0, y: 0, w: 1920, h: 1040 };
    const RIGHT: Rect = Rect { x: 1920, y: 0, w: 2560, h: 1400 };
    const NO_FRAME: (i32, i32, i32, i32) = (0, 0, 0, 0);
    const CREATED: (i32, i32) = (1280, 800);

    #[test]
    fn the_window_returns_to_its_display() {
        let displays = vec![("DELL U2720Q".to_owned(), LEFT), ("LG ULTRAGEAR".to_owned(), RIGHT)];
        let saved = placement("LG ULTRAGEAR", RIGHT, Rect { x: 100, y: 50, w: 1280, h: 800 });
        assert_eq!(restore(&saved, &displays, NO_FRAME, CREATED), Some(Rect { x: 2020, y: 50, w: 1280, h: 800 }));
    }

    #[test]
    fn a_gone_display_falls_back_to_the_primary() {
        let displays = vec![("DELL U2720Q".to_owned(), LEFT)];
        let saved = placement("LG ULTRAGEAR", RIGHT, Rect { x: 100, y: 50, w: 1280, h: 800 });
        assert_eq!(restore(&saved, &displays, NO_FRAME, CREATED), None);
    }

    #[test]
    fn twins_are_told_apart_by_bounds_and_a_moved_display_is_still_found() {
        let twins = vec![("DELL".to_owned(), LEFT), ("DELL".to_owned(), RIGHT)];
        let saved = placement("DELL", RIGHT, Rect { x: 0, y: 0, w: 1280, h: 800 });
        assert_eq!(restore(&saved, &twins, NO_FRAME, CREATED).unwrap().x, 1920);
        let moved = Rect { x: -2560, ..RIGHT };
        let displays = vec![("DELL U2720Q".to_owned(), LEFT), ("LG".to_owned(), moved)];
        let saved = placement("LG", RIGHT, Rect { x: 10, y: 10, w: 1280, h: 800 });
        assert_eq!(restore(&saved, &displays, NO_FRAME, CREATED), Some(Rect { x: -2550, y: 10, w: 1280, h: 800 }));
    }

    #[test]
    fn twins_are_told_apart_when_a_taskbar_or_menu_bar_changed_the_bounds() {
        let twins = vec![("DELL".to_owned(), LEFT), ("DELL".to_owned(), RIGHT)];
        // Closed fullscreen, with the menu bar and Dock hidden: the whole display was usable.
        let saved = placement("DELL", Rect { h: 1440, ..RIGHT }, Rect::default());
        assert_eq!(restore(&saved, &twins, NO_FRAME, CREATED), Some(Rect { x: 1920 + 640, y: 300, w: 1280, h: 800 }));
        // Neither twin is where the saved one was: the first, as for any other display.
        let saved = placement("DELL", Rect { x: -2560, ..RIGHT }, Rect::default());
        assert_eq!(restore(&saved, &twins, NO_FRAME, CREATED).unwrap().x, 320);
    }

    #[test]
    fn the_window_is_created_on_the_display_it_is_then_moved_to() {
        let window = Rect { x: 100, y: 50, w: 1280, h: 800 };
        let displays = vec![("DELL".to_owned(), LEFT), ("TV".to_owned(), RIGHT)];
        for (saved, index) in [("DELL", Some(0)), ("TV", Some(1)), ("gone", None)] {
            for bounds in [LEFT, RIGHT] {
                let saved = placement(saved, bounds, window);
                assert_eq!(saved_display(&saved, &displays), index);
                let place = restore(&saved, &displays, NO_FRAME, CREATED);
                assert_eq!(place.map(|place| usize::from(place.x >= RIGHT.x)), index, "the same display");
            }
        }
    }

    #[test]
    fn a_window_that_no_longer_fits_is_shrunk_and_kept_on_screen() {
        let small = Rect { x: 0, y: 0, w: 1280, h: 680 };
        let displays = vec![("TV".to_owned(), small)];
        let saved = placement("TV", LEFT, Rect { x: 1500, y: 900, w: 1600, h: 900 });
        assert_eq!(restore(&saved, &displays, NO_FRAME, CREATED), Some(Rect { x: 0, y: 0, w: 1280, h: 680 }));
        let saved = placement("TV", small, Rect { x: 1000, y: -40, w: 800, h: 600 });
        assert_eq!(restore(&saved, &displays, NO_FRAME, CREATED), Some(Rect { x: 480, y: 0, w: 800, h: 600 }));
        // A 31 px title bar and 8 px borders stay on the display as well.
        assert_eq!(restore(&saved, &displays, (31, 8, 8, 8), CREATED), Some(Rect { x: 472, y: 31, w: 800, h: 600 }));
        let saved = placement("TV", small, Rect { x: 0, y: 0, w: 1280, h: 680 });
        assert_eq!(restore(&saved, &displays, (31, 8, 8, 8), CREATED), Some(Rect { x: 8, y: 31, w: 1264, h: 641 }));
    }

    #[test]
    fn a_window_opens_whole_and_with_its_title_bar_in_reach() {
        // The PC's whole desktop starts in the corner of its screen; here the title bar needs room above it.
        let desktop = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        let large = Rect { x: 0, y: 0, w: 2880, h: 1680 };
        assert_eq!(whole(desktop, large, (78, 20, 20, 20)), Rect { x: 20, y: 78, ..desktop });
        // On a screen of the same size, with a taskbar: smaller, in the same shape.
        assert_eq!(whole(desktop, LEFT, (31, 8, 8, 8)), Rect { x: 8, y: 31, w: 1780, h: 1001 });
        // A window from the PC's second screen, on a device with one.
        let beside = Rect { x: 2200, y: 300, w: 800, h: 600 };
        assert_eq!(whole(beside, LEFT, NO_FRAME), Rect { x: 1120, ..beside });
        let fits = Rect { x: 2020, y: 50, w: 1280, h: 800 };
        assert_eq!(whole(fits, RIGHT, (31, 8, 8, 8)), fits);
    }

    #[test]
    fn a_window_never_left_windowed_still_returns_to_its_display() {
        let fullscreen = Seen { fullscreen: true, maximized: false, window: RIGHT };
        let saved = record(None, "LG".into(), RIGHT, fullscreen);
        assert_eq!(saved.display, "LG");
        assert_eq!(saved.window, Rect::default(), "no windowed size is known");
        let displays = vec![("DELL U2720Q".to_owned(), LEFT), ("LG".to_owned(), RIGHT)];
        assert_eq!(
            restore(&saved, &displays, NO_FRAME, CREATED),
            Some(Rect { x: 1920 + 640, y: 300, w: 1280, h: 800 }),
            "the size at creation, centred on the saved display"
        );
        let zoomed = Seen { fullscreen: false, maximized: true, window: RIGHT };
        let saved = record(None, "LG".into(), RIGHT, zoomed);
        assert!(saved.maximized);
        assert_eq!(restore(&saved, &displays, NO_FRAME, CREATED).unwrap().x, 2560);
    }

    #[test]
    fn a_fullscreen_window_keeps_its_windowed_place_and_takes_its_new_display() {
        let windowed = Seen { fullscreen: false, maximized: false, window: Rect { x: 2020, y: 50, w: 1280, h: 800 } };
        let saved = record(None, "LG".into(), RIGHT, windowed);
        assert_eq!(saved.window, Rect { x: 100, y: 50, w: 1280, h: 800 });
        let fullscreen = Seen { fullscreen: true, maximized: false, window: RIGHT };
        assert_eq!(record(Some(&saved), "LG".into(), RIGHT, fullscreen), saved);
        let moved = record(Some(&saved), "DELL".into(), LEFT, Seen { window: LEFT, ..fullscreen });
        assert_eq!((moved.display.as_str(), moved.window), ("DELL", Rect { x: 0, y: 0, w: 1280, h: 800 }));
    }

    #[test]
    fn the_file_round_trips() {
        let saved = Placement { maximized: true, ..placement("LG", RIGHT, Rect { x: 1, y: 2, w: 3, h: 4 }) };
        let json = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<Placement>(&json).unwrap(), saved);
    }
}
