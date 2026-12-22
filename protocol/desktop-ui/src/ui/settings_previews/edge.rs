//! Upscaling and sharpness: a thin shape over the stream's pixels, enlarged. Before the handle it is as
//! soft as a plain enlargement leaves it, after it as sharp as the setting makes it, with the bright
//! edges too much sharpness adds.

use super::*;

/// The grid's rows: the stream's pixels as the picture enlarges them.
const ROWS: f32 = 5.0;
/// How wide the edge's blend is, in stream pixels, as enlarged plainly and as sharp as it gets.
pub(super) const SOFT: f32 = 1.5;
pub(super) const CRISP: f32 = 0.12;
/// The sharpness from which a halo starts to show.
const HALO_FROM: f32 = 0.7;

/// The blend's width in stream pixels, then how strong the halo is (0 to 1).
pub(super) fn pose(upscaling: Upscaling, sharpness: f32) -> Pose {
    let sharpness = sharpness.clamp(0.0, 1.0);
    let mut pose = [0.0; POSE];
    (pose[0], pose[1]) = if upscaling.is_shader() {
        (
            1.1 + (CRISP - 1.1) * sharpness,
            ((sharpness - HALO_FROM) / (1.0 - HALO_FROM)).max(0.0),
        )
    } else if upscaling == Upscaling::Bilinear {
        (SOFT, 0.0)
    } else {
        // The vendor's own enhancement: sharp, with no strength of ours to set.
        (0.3, 0.0)
    };
    pose
}

/// The part of a picture between two places across it.
#[derive(Clone, Copy)]
struct Part {
    from: f32,
    to: f32,
}

/// Lines and bands along the shape: a stripe that rises to the end.
struct Stripe {
    center: Pos2,
    along: Vec2,
    across: Vec2,
    far: f32,
    /// Half as wide as the stripe.
    half: f32,
}

impl Stripe {
    fn new(rect: Rect, cell: f32) -> Self {
        let along = vec2(0.84, -0.54).normalized();
        Self {
            center: rect.center(),
            along,
            across: vec2(-along.y, along.x),
            far: rect.width() + rect.height(),
            half: cell * 0.9,
        }
    }

    fn at(&self, run: f32, off: f32) -> Pos2 {
        self.center + self.along * run * self.far + self.across * off
    }

    /// A band from `off` to `to` across, one colour running into the other, inside `part`.
    fn band(&self, mesh: &mut Mesh, part: Part, off: (f32, Color32), to: (f32, Color32)) {
        let [a, b, c, d] = [(-1.0, off), (1.0, off), (1.0, to), (-1.0, to)]
            .map(|(run, (off, color))| (self.at(run, off), color));
        push_tri_clipped_x(mesh, [a, b, c], part.from, part.to);
        push_tri_clipped_x(mesh, [a, c, d], part.from, part.to);
    }

    /// The line at `off`, inside `part`.
    fn line(&self, part: Part, off: f32) -> [Pos2; 2] {
        let (a, b) = (self.at(-1.0, off), self.at(1.0, off));
        let on = |x: f32| {
            let t = ((x - a.x) / (b.x - a.x)).clamp(0.0, 1.0);
            a + (b - a) * t
        };
        [on(part.from), on(part.to)]
    }

    /// The stripe with edges `blend` wide and a bright rim of strength `halo`.
    fn paint(&self, part: Part, blend: f32, halo: f32, ink: &Ink, out: &mut Vec<Shape>) {
        if ink.high {
            // Two lines where the edge is soft, one where it is sharp.
            for side in [-1.0, 1.0] {
                for edge in [-blend / 2.0, blend / 2.0] {
                    let line = self.line(part, side * self.half + edge);
                    out.push(Shape::line_segment(line, Stroke::new(2.0, ink.get)));
                }
            }
            return;
        }
        let mut mesh = Mesh::default();
        let (clear, solid) = (Color32::TRANSPARENT, ink.get);
        let (outer, inner) = (self.half + blend / 2.0, (self.half - blend / 2.0).max(0.0));
        self.band(&mut mesh, part, (-inner, solid), (inner, solid));
        for side in [-1.0, 1.0] {
            self.band(
                &mut mesh,
                part,
                (side * outer, clear),
                (side * inner, solid),
            );
            if halo > 0.01 {
                let bright = ON_SURFACE.gamma_multiply(0.8 * halo);
                self.band(
                    &mut mesh,
                    part,
                    (side * outer, bright),
                    (side * (outer + 2.5), bright),
                );
            }
        }
        out.push(Shape::mesh(mesh));
    }
}

pub(super) fn paint_interactive(
    pose: &Pose,
    rect: Rect,
    ink: &Ink,
    interaction: Interaction,
    out: &mut Vec<Shape>,
) {
    let cell_h = rect.height() / ROWS;
    let columns = (rect.width() / cell_h).round().max(1.0);
    let cell_w = rect.width() / columns;
    for column in 1..columns as usize {
        let x = (rect.left() + column as f32 * cell_w).round() + 0.5;
        out.push(Shape::line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(1.0, ink.quiet),
        ));
    }
    for row in 1..ROWS as usize {
        let y = (rect.top() + row as f32 * cell_h).round() + 0.5;
        out.push(Shape::line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(1.0, ink.quiet),
        ));
    }

    let split = (rect.left() + interaction.split * rect.width())
        .clamp(rect.left() + 14.0, rect.right() - 14.0);
    let stripe = Stripe::new(rect, cell_h);
    let before = Part {
        from: rect.left(),
        to: split,
    };
    let after = Part {
        from: split,
        to: rect.right(),
    };
    stripe.paint(before, SOFT * cell_h, 0.0, ink, out);
    stripe.paint(
        after,
        pose[0].max(0.02) * cell_h,
        pose[1].clamp(0.0, 1.0),
        ink,
        out,
    );
    // At the foot, clear of the shape it compares.
    paint_handle(
        pos2(split, rect.bottom() - 18.0),
        rect.y_range(),
        interaction,
        ink,
        out,
    );
}
