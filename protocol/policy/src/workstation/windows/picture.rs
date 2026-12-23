//! Where a window's picture is: in the frame the PC sends, and in the window here.
//!
//! The PC puts a window into its frame in the window's own shape and fills the rest with black
//! (`content` in `rust/windows/abi/src/shaders/color.hlsl`, the same since 8.1.0). What is drawn
//! here and where a click goes both come from [`ViewSize::place`], so they can't differ.

use super::{ViewLayout, ViewSize};

impl ViewSize {
    /// Where something of this `size` goes in here: as large as fits in its own shape, and in the
    /// middle. A shape less than a pixel off fills everything, as on the PC. `None` without an area.
    pub fn place(self, size: ViewSize) -> Option<ViewLayout> {
        if self.width == 0 || self.height == 0 || size.width == 0 || size.height == 0 {
            return None;
        }
        let (width, height) = (self.width as f32, self.height as f32);
        let (w, h) = (size.width as f32, size.height as f32);
        let scale = (width / w).min(height / h);
        let (w, h) = (w * scale, h * scale);
        let (w, h) = if (w - width).abs() < 1.0 && (h - height).abs() < 1.0 {
            (width, height)
        } else {
            (w, h)
        };
        Some(ViewLayout {
            content_x: (width - w) / 2.0,
            content_y: (height - h) / 2.0,
            content_width: w,
            content_height: h,
        })
    }

    /// The part of this frame to draw for a window of that size: the window without the PC's bars.
    /// `None` is the whole frame. `drawn` is how many pixels it gets, width first. Pixel for pixel or
    /// smaller, the part is exactly the window's pixels, so text stays sharp. Larger, it is less by up
    /// to a pixel: the outermost pixels drawn hit the middle of the outermost ones here, or smooth
    /// scaling would mix a dark line from the bars into the edge.
    pub fn part(self, window: ViewSize, drawn: (f32, f32)) -> Option<ViewLayout> {
        let place = self.place(window)?;
        let bars = place.bars(self);
        // A side with bars has at least half a pixel of them. Less is a rounding error.
        let inside = |bar: f32, length: f32, drawn: f32| {
            let first = (bar - 0.5).ceil();
            let last = (bar + length - 0.5).ceil() - 1.0;
            let pixels = last - first + 1.0;
            if drawn <= pixels || pixels < 2.0 {
                return (first, pixels);
            }
            let length = (last - first) * drawn / (drawn - 1.0);
            (first + 0.5 - length / (2.0 * drawn), length)
        };
        let (mut part, mut whole) = (place, true);
        if bars.left > 0.25 {
            (part.content_x, part.content_width) =
                inside(place.content_x, place.content_width, drawn.0);
            whole = false;
        }
        if bars.top > 0.25 {
            (part.content_y, part.content_height) =
                inside(place.content_y, place.content_height, drawn.1);
            whole = false;
        }
        (!whole).then_some(part)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{key, surface};
    use super::super::{Rect, Surface, SurfaceKind};
    use super::*;

    const fn size(width: u32, height: u32) -> ViewSize {
        ViewSize { width, height }
    }

    fn layout(x: f32, y: f32, w: f32, h: f32) -> ViewLayout {
        ViewLayout {
            content_x: x,
            content_y: y,
            content_width: w,
            content_height: h,
        }
    }

    fn window(size: ViewSize) -> Surface {
        let mut window = surface(key(1, 1), SurfaceKind::Application, None);
        window.bounds = Rect {
            x: 0,
            y: 0,
            width: size.width,
            height: size.height,
        };
        window
    }

    /// The figures come from the PC's own tests of its bars, before it rounds them to even pixels.
    #[test]
    fn a_window_is_found_where_the_pc_put_it() {
        for (window, frame, place) in [
            (
                size(5120, 1440),
                size(2560, 1600),
                layout(0.0, 440.0, 2560.0, 720.0),
            ),
            (
                size(1920, 1080),
                size(1968, 2184),
                layout(0.0, 538.5, 1968.0, 1107.0),
            ),
            (
                size(1440, 1080),
                size(1920, 1080),
                layout(240.0, 0.0, 1440.0, 1080.0),
            ),
            (
                size(3840, 2160),
                size(1920, 1080),
                layout(0.0, 0.0, 1920.0, 1080.0),
            ),
            (
                size(1921, 1080),
                size(1920, 1080),
                layout(0.0, 0.0, 1920.0, 1080.0),
            ),
        ] {
            assert_eq!(frame.place(window), Some(place), "{window:?} in {frame:?}");
        }
        assert_eq!(size(1920, 1080).place(size(0, 5)), None);
        assert_eq!(size(0, 1080).place(size(5, 5)), None);
    }

    #[test]
    fn only_bars_are_cut_off_and_never_drawn_from() {
        let frame = size(1280, 720);
        for same in [size(1280, 720), size(1920, 1080), size(1281, 720)] {
            let part = frame.part(same, (1280.0, 720.0));
            assert_eq!(part, None, "{same:?} fills the frame");
        }
        for (window, first, last) in [
            (size(800, 600), 160.5, 1119.5),
            // Bars of 130.6 pixels: the PC draws from pixel 131 to 1148.
            (size(624, 441), 131.5, 1148.5),
        ] {
            for drawn in [100.0, 333.3, 624.0, 1018.0, 1019.5, 3000.0] {
                let part = frame.part(window, (drawn, 700.0)).unwrap();
                assert_eq!((part.content_y, part.content_height), (0.0, 720.0));
                let from = |pixel: f32| part.content_x + part.content_width * pixel / drawn;
                let (start, end) = (from(0.0), from(drawn));
                assert!(
                    start > first - 0.51 && end < last + 0.51,
                    "{window:?} drawn {drawn} wide: {start} to {end}, a renderer may round that"
                );
                let outermost = (from(0.5), from(drawn - 0.5));
                assert!(
                    outermost.0 > first - 0.01 && outermost.1 < last + 0.01,
                    "{window:?} drawn {drawn} wide: {outermost:?}"
                );
                assert!(start < first + 1.0 && end > last - 1.0);
            }
        }
    }

    /// The desktop is as wide as the frame, and so is each maximised window.
    #[test]
    fn a_window_drawn_pixel_for_pixel_is_taken_so() {
        for (window, part) in [
            (size(1280, 640), layout(0.0, 40.0, 1280.0, 640.0)),
            (size(1280, 300), layout(0.0, 210.0, 1280.0, 300.0)),
            (size(400, 720), layout(440.0, 0.0, 400.0, 720.0)),
        ] {
            let drawn = (window.width as f32, window.height as f32);
            assert_eq!(size(1280, 720).part(window, drawn), Some(part));
        }
    }

    /// Follows points of the window through the PC's frame into the window here, and clicks there.
    #[test]
    fn a_click_reaches_what_is_drawn_under_it() {
        for pc in [
            size(800, 600),
            size(624, 441),
            size(1600, 200),
            size(200, 1000),
            size(1280, 720),
            size(3440, 1440),
        ] {
            for frame in [size(1280, 720), size(1920, 1080), size(2560, 1600)] {
                for view in [pc, size(1000, 1000), size(1536, 864), size(411, 900)] {
                    let sent = frame.place(pc).unwrap();
                    let shown = view.place(pc).unwrap();
                    let drawn = (shown.content_width, shown.content_height);
                    let part = frame.part(pc, drawn).unwrap_or(layout(
                        0.0,
                        0.0,
                        frame.width as f32,
                        frame.height as f32,
                    ));
                    let window = window(pc);
                    for (x, y) in [
                        (0.02, 0.02),
                        (0.98, 0.02),
                        (0.02, 0.98),
                        (0.98, 0.98),
                        (0.5, 0.5),
                        (0.3, 0.7),
                    ] {
                        let in_frame = (
                            sent.content_x + x * sent.content_width,
                            sent.content_y + y * sent.content_height,
                        );
                        let here = (
                            shown.content_x
                                + (in_frame.0 - part.content_x) / part.content_width
                                    * shown.content_width,
                            shown.content_y
                                + (in_frame.1 - part.content_y) / part.content_height
                                    * shown.content_height,
                        );
                        let hit = window.map_pointer(view, here.0, here.1).unwrap();
                        let hit = hit.unwrap_or_else(|| {
                            panic!("{pc:?} in {frame:?} in {view:?}: {x}, {y} is in the bars")
                        });
                        // One pixel of the frame, or one of the window where that is larger.
                        let near = 1.0 + (pc.width as f32 / sent.content_width).max(1.0);
                        assert!(
                            (hit.physical_x as f32 - x * pc.width as f32).abs() <= near
                                && (hit.physical_y as f32 - y * pc.height as f32).abs() <= near,
                            "{pc:?} in {frame:?} in {view:?}: {x}, {y} became {hit:?}"
                        );
                    }
                }
            }
        }
    }
}
