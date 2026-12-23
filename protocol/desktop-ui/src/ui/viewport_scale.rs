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

/// The stream overlay's zoom in percent: when the Control Center is visible and its own size is
/// chosen (non-zero), that size applies without scaling the stream or launcher; otherwise it
/// follows `ui_zoom` (and Auto).
pub fn overlay_zoom_percent(
    menu_visible: bool,
    ui_zoom: u32,
    control_center_scale: u32,
    height_points: Option<f32>,
    os_scale: f32,
) -> u32 {
    if menu_visible && control_center_scale != 0 {
        crate::config::nearest_control_center_scale(control_center_scale)
    } else {
        zoom_percent(ui_zoom, height_points, os_scale)
    }
}

/// The highest unscaled screen, in points, that is a handheld's: a Steam Deck's 800 lines on 7 inches,
/// where smaller text than the interface's would be too small.
const HANDHELD_HEIGHT: f32 = 800.0;

/// What the performance overlay's size follows in a stream: `interface` is Interface scale as it shows
/// here in percent ([`zoom_percent`], [`fitted`]), never the Control Center's own size.
pub fn overlay_size_on(interface: f32, height_points: Option<f32>, os_scale: f32) -> SizeOn {
    let small = os_scale <= 1.01 && height_points.is_some_and(|height| height <= HANDHELD_HEIGHT);
    let viewed = if cfg!(target_os = "tvos") {
        Viewed::Couch
    } else if cfg!(target_os = "ios") {
        Viewed::Hand
    } else if small {
        Viewed::Handheld
    } else {
        Viewed::Desk
    };
    SizeOn {
        interface,
        screen: auto_percent(height_points, os_scale) as f32,
        pixels_per_point: os_scale,
        viewed,
    }
}

/// The same for a page of the launcher, which draws at Interface scale itself: `tv` in the TV's app.
pub fn overlay_size_here(ctx: &egui::Context, tv: bool) -> SizeOn {
    let interface = ctx.zoom_factor() * 100.0;
    let on = overlay_size_on(
        interface,
        None,
        ctx.native_pixels_per_point().unwrap_or(1.0),
    );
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

    /// The performance overlay's Automatic on the screens people have, as text height in pixels.
    #[test]
    fn the_overlays_automatic_size_on_each_screen() {
        for (what, zoom, height, os_scale, before, now) in [
            ("1080p", 0, 1080.0, 1.0, 12.0, 10.2),
            ("1440p", 0, 1440.0, 1.0, 12.0, 10.2),
            ("4K at 100 %", 0, 2160.0, 1.0, 24.0, 18.0),
            ("4K at 150 %", 0, 1440.0, 1.5, 18.0, 15.3),
            ("4K at 200 %", 0, 1080.0, 2.0, 24.0, 18.0),
            ("4K at 200 %, 85 %", 85, 1080.0, 2.0, 20.4, 15.3),
            ("a Steam Deck", 0, 800.0, 1.0, 12.0, 12.0),
        ] {
            let interface = zoom_percent(zoom, Some(height), os_scale) as f32;
            let on = overlay_size_on(interface, Some(height), os_scale);
            let px = |size| on.zoom_percent(size) / 100.0 * 12.0 * os_scale;
            assert!(
                (px(100) - before).abs() < 0.01,
                "{what}: {} before",
                px(100)
            );
            assert!((px(0) - now).abs() < 0.01, "{what}: {} now", px(0));
        }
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

    #[test]
    fn control_center_scale_applies_only_while_menu_is_open() {
        assert_eq!(
            overlay_zoom_percent(false, 0, 75, Some(1080.0), 1.0),
            100,
            "closed menu follows launcher Auto"
        );
        assert_eq!(
            overlay_zoom_percent(false, 130, 75, Some(1080.0), 1.0),
            130,
            "closed menu follows launcher ui_zoom"
        );
        assert_eq!(
            overlay_zoom_percent(true, 130, 0, Some(1080.0), 1.0),
            130,
            "Auto Control Center follows ui_zoom"
        );
        assert_eq!(
            overlay_zoom_percent(true, 0, 0, Some(2160.0), 1.0),
            200,
            "Auto Control Center follows Auto 4K"
        );
        assert_eq!(
            overlay_zoom_percent(true, 130, 75, Some(1080.0), 1.0),
            75,
            "explicit 75 % overrides ui_zoom"
        );
        assert_eq!(
            overlay_zoom_percent(true, 0, 145, Some(2160.0), 1.0),
            150,
            "hand-written step snaps to nearest Control Center step"
        );
    }
}
