//! The magnifier's frame over the stream: its border, close button and the corner that changes its
//! size (`docs/designs/38-magnifier.md`), as Android's `MagnifierView` draws them. A dark line stands
//! beside every light one, so they show on any picture.

use egui::{Color32, CornerRadius, Painter, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

const DARK: Color32 = Color32::from_black_alpha(0x80);
const LIGHT: Color32 = Color32::from_rgba_premultiplied(0xF2, 0xF2, 0xF2, 0xF2);
const LINE: f32 = 1.5;

/// Draws the frame of the lens at `lens`, whose close button's target is `close`.
pub fn draw(painter: &Painter, lens: Rect, close: Rect) {
    let square = CornerRadius::ZERO;
    painter.rect_stroke(
        lens.shrink(LINE),
        square,
        Stroke::new(LINE, DARK),
        StrokeKind::Inside,
    );
    painter.rect_stroke(lens, square, Stroke::new(LINE, LIGHT), StrokeKind::Inside);

    let center = close.center();
    painter.circle_filled(center, 14.0, Color32::from_black_alpha(0xB3));
    let arm = 5.0;
    let light = Stroke::new(2.0, LIGHT);
    for down in [arm, -arm] {
        painter.line_segment([center - vec2(arm, down), center + vec2(arm, down)], light);
    }

    // The handle is the corner itself, a little inside the frame.
    let corner = lens.max - vec2(6.0, 6.0);
    let leg = 14.0;
    for stroke in [Stroke::new(5.0, DARK), Stroke::new(3.0, LIGHT)] {
        painter.add(Shape::line(
            vec![
                pos2(corner.x - leg, corner.y),
                corner,
                pos2(corner.x, corner.y - leg),
            ],
            stroke,
        ));
    }
}
