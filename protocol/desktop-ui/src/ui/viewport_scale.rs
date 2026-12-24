//! The launcher's size on the desktop (Nightjar #146): the Interface size setting's Auto (its
//! default, stored as 0) through `nightjar_policy::viewport_scale`, the rule Android shares. A
//! screen its system left unscaled and taller than 1600 points (a 4K monitor or TV at 100 %, a
//! Steam Deck docked to one) fits the interface to its height, so it reads as on 1080p; any size
//! the user chose applies exactly as before.

use egui::Vec2;
use nightjar_policy::overlay::{SizeOn, Viewed};
use nightjar_policy::viewport_scale::{FormFactor, Viewport, scale};

/// Up to this size every window is offered each step, whatever is left of it. Auto ends here too.
const ANY_WINDOW: u32 = 250;
/// The points a larger step must leave of the window: a 1280x720 window at 150 %, the smallest the
/// layout tests hold every page to. A window that is too small for a step never opens at it, so
/// a controller or a finger, which have no Ctrl+0, always find the way back.
const LARGE_STEP_ROOM: Vec2 = Vec2::new(853.0, 480.0);

/// Whether the Interface size setting offers `step` in a window of this many points at 100 %
/// (nightjar#442): the steps over [`ANY_WINDOW`] only where the pages still fit.
pub fn offers(step: u32, window: Option<Vec2>) -> bool {
    step <= ANY_WINDOW
        || window.is_some_and(|size| {
            let room = size * 100.0 / step as f32;
            room.x >= LARGE_STEP_ROOM.x && room.y >= LARGE_STEP_ROOM.y
        })
}

/// The size `percent` shows at in this window: itself, or the largest step the window is offered. The
/// setting stays, for when the window fills the TV again. `window` is asked only for a large step.
pub fn fitted(percent: u32, window: impl FnOnce() -> Option<Vec2>) -> u32 {
    if percent <= ANY_WINDOW {
        return percent;
    }
    let window = window();
    crate::config::UI_ZOOM_STEPS
        .into_iter()
        .rfind(|step| *step <= percent && offers(*step, window))
        .unwrap_or(ANY_WINDOW)
}

/// The interface size a TV's 1920×1080 plane gets: Nightjar's TV rule (as on Android TV), rounded to
/// an Interface size step. The webOS app starts at it; on Apple TV it is Auto's size.
pub fn tv_percent() -> u32 {
    let viewport = Viewport {
        width_dp: 1920.0,
        height_dp: 1080.0,
        dpi: 0.0,
        form: FormFactor::Tv,
        user_scale_pct: 100,
        tv_compact: false,
    };
    let percent = (scale(&viewport).ui * 100.0).round() as u32;
    crate::config::UI_ZOOM_STEPS
        .iter()
        .copied()
        .min_by_key(|step| step.abs_diff(percent))
        .unwrap_or(150)
}

/// Auto's size in percent for a monitor `height_points` tall (the OS scale divided out) at the
/// OS scale `os_scale`. A system that already scales its screen keeps 100 %, and so does a screen
/// whose size is not known. An Apple TV is a TV at couch distance whatever its scale: the TV size.
pub fn auto_percent(height_points: Option<f32>, os_scale: f32) -> u32 {
    if cfg!(target_os = "tvos") {
        return tv_percent();
    }
    let Some(height) = height_points.filter(|h| h.is_finite() && *h > 0.0) else {
        return 100;
    };
    if os_scale > 1.01 {
        return 100;
    }
    let viewport = Viewport {
        // Only the height decides on the desktop; a 16:9 width keeps the layout's other numbers sane.
        width_dp: height * 16.0 / 9.0,
        height_dp: height,
        dpi: 0.0,
        form: FormFactor::Desktop,
        user_scale_pct: 100,
        tv_compact: false,
    };
    ((scale(&viewport).ui * 100.0).round() as u32).min(ANY_WINDOW)
}

/// The launcher's zoom in percent for the Interface size setting `ui_zoom` (0 is Auto): Auto
/// follows the screen, any other size is that step exactly.
pub fn zoom_percent(ui_zoom: u32, height_points: Option<f32>, os_scale: f32) -> u32 {
    if ui_zoom == 0 {
        auto_percent(height_points, os_scale)
    } else {
        crate::config::nearest_zoom(ui_zoom)
    }
}

/// The highest unscaled screen, in points, that is a handheld's: a Steam Deck's 800 lines on 7 inches,
/// where smaller text than the interface's would be too small. With a touch screen a scaled one counts
/// too: Windows gives a 7-inch 1080p handheld 720 points at 150 %.
const HANDHELD_HEIGHT: f32 = 800.0;
/// The largest one in inches. A 15-inch touch laptop has 720 points at 150 % as well.
const HANDHELD_INCHES: f32 = 10.5;

/// The screen a stream is on, for the sizes of what stands over it.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    /// Its height, the system's scale divided out.
    pub height_points: Option<f32>,
    pub os_scale: f32,
    /// The pixels Nightjar draws in one point: fewer than `os_scale` where the system enlarges a
    /// smaller fullscreen picture to the whole screen.
    pub pixels_per_point: f32,
    /// Its diagonal, where the system knows it.
    pub inches: Option<f32>,
    pub touch: bool,
    /// SteamOS's Game Mode: a handheld, or one that is docked to a TV.
    pub game_mode: bool,
}

impl Screen {
    /// A desk's screen, drawn in all of its pixels.
    pub fn new(height_points: Option<f32>, os_scale: f32) -> Self {
        Self {
            height_points,
            os_scale,
            pixels_per_point: os_scale,
            inches: None,
            touch: false,
            game_mode: false,
        }
    }

    fn viewed(&self) -> Viewed {
        let small = (self.touch || self.os_scale <= 1.01)
            && self.height_points.is_some_and(|h| h <= HANDHELD_HEIGHT)
            && self.inches.is_none_or(|inches| inches <= HANDHELD_INCHES);
        if cfg!(target_os = "tvos") {
            Viewed::Couch
        } else if cfg!(target_os = "ios") {
            Viewed::Hand
        } else if small || self.game_mode {
            Viewed::Handheld
        } else {
            Viewed::Desk
        }
    }
}

/// What the sizes of the performance overlay and the Control Center follow in a stream: `interface` is
/// Interface scale as it shows here in percent ([`zoom_percent`], [`fitted`]).
pub fn overlay_size_on(interface: f32, screen: &Screen) -> SizeOn {
    use crate::strings::Lang;
    SizeOn {
        interface,
        screen: auto_percent(screen.height_points, screen.os_scale) as f32,
        pixels_per_point: screen.pixels_per_point,
        viewed: screen.viewed(),
        many_strokes: matches!(
            crate::strings::current(),
            Lang::Ja | Lang::Ko | Lang::ZhHans | Lang::ZhHant
        ),
    }
}

/// The same for a page of the launcher, which draws at Interface scale itself: `tv` in the TV's app.
pub fn overlay_size_here(ctx: &egui::Context, tv: bool) -> SizeOn {
    let screen = Screen::new(None, ctx.native_pixels_per_point().unwrap_or(1.0));
    let on = overlay_size_on(ctx.zoom_factor() * 100.0, &screen);
    if tv {
        return SizeOn {
            screen: tv_percent() as f32,
            viewed: Viewed::Couch,
            ..on
        };
    }
    on
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desk(height_points: f32, os_scale: f32) -> Screen {
        Screen::new(Some(height_points), os_scale)
    }

    /// The performance overlay's Automatic on the screens people have, as text height in the pixels
    /// that are drawn.
    #[test]
    fn the_overlays_automatic_size_on_each_screen() {
        let game_mode = |height| Screen {
            game_mode: true,
            touch: true,
            ..desk(height, 1.0)
        };
        for (what, zoom, screen, before, now) in [
            ("1080p", 0, desk(1080.0, 1.0), 12.0, 10.2),
            ("1440p", 0, desk(1440.0, 1.0), 12.0, 10.2),
            ("4K at 100 %", 0, desk(2160.0, 1.0), 24.0, 18.0),
            ("4K at 150 %", 0, desk(1440.0, 1.5), 18.0, 15.3),
            ("4K at 200 %", 0, desk(1080.0, 2.0), 24.0, 18.0),
            ("4K at 200 %, 85 %", 85, desk(1080.0, 2.0), 20.4, 15.3),
            ("a Steam Deck", 0, game_mode(800.0), 12.0, 12.0),
            ("its desktop", 0, desk(800.0, 1.0), 12.0, 12.0),
            ("Game Mode, 1080 lines", 0, game_mode(1080.0), 12.0, 12.0),
            ("Game Mode, 1200 lines", 0, game_mode(1200.0), 12.0, 12.0),
            ("a Deck docked to 4K", 0, game_mode(2160.0), 24.0, 24.0),
        ] {
            let interface = zoom_percent(zoom, screen.height_points, screen.os_scale) as f32;
            let on = overlay_size_on(interface, &screen);
            let px = |size| on.zoom_percent(size) / 100.0 * 12.0 * screen.pixels_per_point;
            assert!(
                (px(100) - before).abs() < 0.01,
                "{what}: {} before",
                px(100)
            );
            assert!((px(0) - now).abs() < 0.01, "{what}: {} now", px(0));
        }
    }

    /// A 4K desktop at 200 % with the interface at 85 %, whose fullscreen stream is drawn in all of the
    /// screen's pixels or in 1920x1080 that the system enlarges: the words are about as high on the
    /// screen both ways, where they were twice as high in the second (40.8 pixels of the screen's).
    #[test]
    fn a_picture_the_system_enlarges_does_not_enlarge_what_is_over_it() {
        use nightjar_policy::overlay::Center;
        for (what, enlarged, overlay, center) in [
            ("3840x2160", 1.0, 15.3, 16.32),
            ("2560x1440", 1.5, 17.34, 16.32),
            // Nine drawn pixels are the least that can be read.
            ("1920x1080", 2.0, 18.0, 18.0),
        ] {
            let screen = Screen {
                pixels_per_point: 2.0 / enlarged,
                ..desk(1080.0, 2.0)
            };
            let interface = zoom_percent(85, screen.height_points, screen.os_scale) as f32;
            assert_eq!(zoom_percent(0, screen.height_points, screen.os_scale), 100);
            let on = overlay_size_on(interface, &screen);
            // In the screen's own pixels.
            let px = |zoom: f32| zoom / 100.0 * 12.0 * screen.pixels_per_point * enlarged;
            let shown = (px(on.zoom_percent(0)), px(Center::on(&on, 0, false).zoom));
            assert!((shown.0 - overlay).abs() < 0.01, "{what}: {shown:?}");
            assert!((shown.1 - center).abs() < 0.01, "{what}: {shown:?}");
        }
    }

    /// A 7-inch 1080p handheld and a 15-inch touch laptop both have 720 points at 150 %.
    #[test]
    fn a_touch_laptop_is_no_handheld() {
        let viewed = |inches, touch| {
            let screen = Screen {
                inches,
                touch,
                ..desk(720.0, 1.5)
            };
            overlay_size_on(100.0, &screen).viewed
        };
        assert_eq!(viewed(Some(7.0), true), Viewed::Handheld);
        assert_eq!(viewed(Some(15.6), true), Viewed::Desk);
        assert_eq!(viewed(None, true), Viewed::Handheld, "rather too large");
        assert_eq!(viewed(Some(7.0), false), Viewed::Desk);
        let old = Screen {
            inches: Some(15.6),
            ..desk(768.0, 1.0)
        };
        assert_eq!(overlay_size_on(100.0, &old).viewed, Viewed::Desk);
    }

    /// Words of many strokes keep 12 pixels in the Control Center, as before, where letters get 9.6.
    #[test]
    fn chinese_japanese_and_korean_keep_the_control_center_readable() {
        use crate::strings::{self, Lang};
        use nightjar_policy::overlay::Center;
        let zoom = |interface, screen: &Screen, scale| {
            Center::on(&overlay_size_on(interface, screen), scale, false).zoom
        };
        let (small, large) = (desk(1080.0, 1.0), desk(1080.0, 2.0));
        for lang in Lang::all() {
            strings::set(lang);
            let many = matches!(lang, Lang::Ja | Lang::Ko | Lang::ZhHans | Lang::ZhHant);
            let usual = if many { 100.0 } else { 80.0 };
            assert_eq!(zoom(100.0, &small, 0), usual, "{lang:?}");
            assert_eq!(zoom(100.0, &large, 0), 80.0, "{lang:?}: 19 pixels");
            assert_eq!(zoom(100.0, &small, 75), 75.0, "{lang:?}: chosen");
            let less = if many { 85.0 } else { 75.0 };
            assert_eq!(zoom(85.0, &small, 0), less, "{lang:?}: as the interface");
        }
        strings::set(Lang::En);
    }

    #[test]
    fn the_default_size_is_unchanged_on_ordinary_screens() {
        assert_eq!(zoom_percent(0, Some(1080.0), 1.0), 100, "1080p");
        assert_eq!(
            zoom_percent(0, Some(800.0), 1.0),
            100,
            "a Deck's own 1280x800 panel"
        );
        assert_eq!(
            zoom_percent(0, Some(1440.0), 1.0),
            100,
            "1440p unscaled keeps today's size"
        );
        assert_eq!(zoom_percent(0, Some(1600.0), 1.0), 100, "2560x1600");
        assert_eq!(zoom_percent(0, None, 1.0), 100, "an unknown screen");
    }

    #[test]
    fn the_default_size_fits_an_unscaled_4k_screen() {
        assert_eq!(
            zoom_percent(0, Some(2160.0), 1.0),
            200,
            "4K at 100 %, a docked Deck on a TV"
        );
        assert_eq!(
            zoom_percent(0, Some(1440.0), 1.5),
            100,
            "4K at 150 %: the OS already scales"
        );
        assert_eq!(zoom_percent(0, Some(1080.0), 2.0), 100, "4K at 200 %");
        assert_eq!(
            zoom_percent(0, Some(1728.0), 1.25),
            100,
            "4K at 125 %: the OS scales too"
        );
        assert_eq!(
            zoom_percent(0, Some(4320.0), 1.0),
            250,
            "8K: Auto's largest size"
        );
    }

    #[test]
    fn a_size_the_user_chose_is_exact() {
        // Each of the setting's steps applies as it is, where the window has the room (`fitted`).
        for step in crate::config::UI_ZOOM_STEPS {
            assert_eq!(zoom_percent(step, Some(1080.0), 1.0), step);
            assert_eq!(
                zoom_percent(step, Some(2160.0), 1.0),
                step,
                "{step} % even on 4K"
            );
        }
        assert_eq!(
            zoom_percent(125, Some(2160.0), 1.0),
            130,
            "a hand-written size snaps to its step, as before"
        );
        assert_eq!(
            zoom_percent(100, Some(2160.0), 1.0),
            100,
            "a chosen 100 % is not Auto"
        );
        assert_eq!(zoom_percent(85, Some(800.0), 1.0), 85);
    }

    /// nightjar#442: on a 4K TV, where Auto is 200 %, 250 % was the end. The larger steps stop where
    /// the pages would no longer fit, in width as in height, and give way in a small window.
    #[test]
    fn sizes_over_250_percent_need_a_window_large_enough_for_them() {
        let shown = |percent, w, h| fitted(percent, || Some(Vec2::new(w, h)));
        for (w, h, what, three, four) in [
            (3840.0, 2160.0, "4K at 100 %", 300, 400),
            (
                3840.0,
                2088.0,
                "the same, maximised over a task bar",
                300,
                400,
            ),
            (2560.0, 1440.0, "1440p, or 4K at 150 %", 300, 300),
            (1920.0, 1080.0, "1080p, an LG or Apple TV", 250, 250),
            (
                1280.0,
                800.0,
                "a Deck, or a window on a 4K screen",
                250,
                250,
            ),
            (1080.0, 1920.0, "1080p upright", 250, 250),
            (1440.0, 2560.0, "1440p upright", 250, 250),
            (2160.0, 3840.0, "4K upright", 250, 250),
        ] {
            assert_eq!(shown(300, w, h), three, "300 %: {what}");
            assert_eq!(shown(400, w, h), four, "400 %: {what}");
            assert_eq!(offers(300, Some(Vec2::new(w, h))), three == 300, "{what}");
            assert_eq!(offers(400, Some(Vec2::new(w, h))), four == 400, "{what}");
            assert_eq!(shown(250, w, h), 250, "{what}");
        }
        assert_eq!(fitted(400, || None), 250, "a window of unknown size");
        assert_eq!(fitted(250, || panic!("asked for the window")), 250);
    }

    /// The Control Center's size, in percent of a point at the system's scale, on the screens people
    /// have: at Auto as it was before and now, and with a finger.
    #[test]
    fn the_control_centers_automatic_size_on_each_screen() {
        use nightjar_policy::overlay::Center;
        let touch = |height, os_scale, inches| Screen {
            touch: true,
            inches: Some(inches),
            ..desk(height, os_scale)
        };
        let game_mode = |height| Screen {
            game_mode: true,
            ..desk(height, 1.0)
        };
        for (what, zoom, screen, before, now) in [
            ("1080p", 0, desk(1080.0, 1.0), 100.0, 80.0),
            ("1440p", 0, desk(1440.0, 1.0), 100.0, 80.0),
            ("4K at 100 %", 0, desk(2160.0, 1.0), 200.0, 160.0),
            ("4K at 200 %", 0, desk(1080.0, 2.0), 100.0, 80.0),
            ("4K at 200 %, 85 %", 85, desk(1080.0, 2.0), 85.0, 68.0),
            ("a touch laptop", 0, touch(720.0, 1.5, 15.6), 100.0, 80.0),
            ("a Steam Deck", 0, touch(800.0, 1.0, 7.4), 100.0, 100.0),
            ("a scaled handheld", 0, touch(720.0, 1.5, 7.0), 100.0, 100.0),
            ("Game Mode, 1080 lines", 0, game_mode(1080.0), 100.0, 100.0),
            ("Game Mode, 1200 lines", 0, game_mode(1200.0), 100.0, 100.0),
            ("a Deck docked to 4K", 0, game_mode(2160.0), 200.0, 200.0),
        ] {
            let interface = zoom_percent(zoom, screen.height_points, screen.os_scale) as f32;
            let on = overlay_size_on(interface, &screen);
            assert_eq!(interface, before, "{what}: before");
            let mouse = Center::on(&on, 0, false);
            assert_eq!(mouse.zoom, now, "{what}");
            assert_eq!(mouse.close, now < before, "{what}");
            let finger = Center::on(&on, 0, true);
            assert_eq!((finger.zoom, finger.close), (before, false), "{what}");
        }
    }
}
