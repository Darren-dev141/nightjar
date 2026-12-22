//! The first run's scan: rings around the nightjar out over the page, a ruby one running outwards
//! while the network is searched, and a green dot on them for each PC found. It alone may ask for
//! frames while the page rests, at most thirty a second and only while it searches: it stands still
//! under reduced motion, in high contrast and once the search has stopped or found a PC.

use egui::{Color32, Context, Pos2, Shape, Stroke, Vec2, vec2};

use crate::theme::{MOON, NIGHT, OK, OUTLINE_VARIANT, high_contrast};
use crate::ui::{design_tokens as t, spring};

/// How many rings leave the bird, each fainter than the one inside it.
const RINGS: usize = 10;
const RING_WIDTH: f32 = 1.25;
/// The ruby ring's way from the bird to the last ring, in seconds, and its width.
const SWEEP_SECONDS: f64 = 4.2;
const SWEEP_WIDTH: f32 = 1.75;
const SWEEP_STRENGTH: f32 = 0.75;
/// How far out the ruby ring stands without motion.
const SWEEP_REST: f32 = 0.5;
const FRAME_SECONDS: f32 = 1.0 / 30.0;
/// The bird's width in steps between two rings, and the side of the square it is drawn on.
const BIRD: f32 = 1.68;
const BIRD_GRID: f32 = 64.0;
/// A found PC's dot, and the ring it cuts out of the line it stands on.
const DOT: f32 = 6.0;
const DOT_GAP: f32 = 4.0;
/// Where the dots stand: which ring, and the turn from the end side.
const DOTS: [(f32, f32); 3] = [(1.0, 0.528), (2.0, 0.902), (2.0, 0.36)];

/// What the scan does this frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Scan {
    /// The search runs: the ruby ring moves and asks for its next frame.
    Running,
    /// No search runs, or it has found this many PCs: everything stands.
    Still { found: usize },
}

/// Where the scan is and how large: `step` is the first ring's radius and the way to each next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub(super) center: Pos2,
    pub(super) step: f32,
}

/// How much of a ring shows, `along` its way out (0 at the bird, 1 at the last ring).
fn strength(along: f32) -> f32 {
    (1.0 - along.clamp(0.0, 1.0)).powf(1.3)
}

pub(super) fn paint(ctx: &Context, out: &mut Vec<Shape>, place: Place, scan: Scan) {
    let Place { center, step } = place;
    if step <= 0.0 {
        return;
    }
    let ring = |radius: f32, width: f32, ink: Color32| {
        Shape::circle_stroke(center, radius, Stroke::new(width, ink))
    };
    for n in 0..RINGS {
        let ink = OUTLINE_VARIANT.gamma_multiply(strength(n as f32 / RINGS as f32));
        out.push(ring((n + 1) as f32 * step, RING_WIDTH, ink));
    }
    match scan {
        Scan::Running => {
            let moving = spring::motion(ctx) && !high_contrast();
            let along = if moving {
                (ctx.input(|i| i.time) / SWEEP_SECONDS).fract() as f32
            } else {
                SWEEP_REST
            };
            // It leaves the bird's own ring, so nothing ruby crosses the bird.
            let radius = step * (1.0 + along * (RINGS - 1) as f32);
            let came_in = (along / 0.08).min(1.0);
            let ink = MOON.gamma_multiply(SWEEP_STRENGTH * came_in * strength(along));
            out.push(ring(radius, SWEEP_WIDTH, ink));
            if moving {
                ctx.request_repaint_after(std::time::Duration::from_secs_f32(FRAME_SECONDS));
            }
        }
        Scan::Still { found } => {
            for (reach, turn) in DOTS.into_iter().take(found) {
                let at = center + step * reach * Vec2::angled(turn * std::f32::consts::TAU);
                out.push(Shape::circle_filled(at, DOT + DOT_GAP, *NIGHT));
                out.push(Shape::circle_filled(at, DOT, *OK));
            }
        }
    }
    bird(out, center, step * BIRD);
}

/// The brand's folded nightjar, `side` wide around `center`.
fn bird(out: &mut Vec<Shape>, center: Pos2, side: f32) {
    let scale = side / BIRD_GRID;
    let origin = center - Vec2::splat(side / 2.0);
    // Its first face is the whole outline, which the triangles after it fill.
    for (color, face) in t::NIGHTJAR.iter().filter(|(_, face)| face.len() == 3) {
        let corners = face.iter().map(|&(x, y)| origin + scale * vec2(x, y));
        out.push(Shape::convex_polygon(
            corners.collect(),
            *color,
            // Closes the hairline between two faces.
            Stroke::new(0.4, *color),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Look, own_look};
    use egui::{Rect, pos2};

    const PLACE: Place = Place {
        center: pos2(400.0, 300.0),
        step: 40.0,
    };

    /// One frame of the scan at `time`: its shapes, and how soon it asked for the next frame.
    fn frame(ctx: &Context, time: f64, scan: Scan) -> (Vec<Shape>, std::time::Duration) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            time: Some(time),
            ..Default::default()
        };
        let mut shapes = Vec::new();
        let mut output = ctx.run_ui(input, |ui| paint(ui.ctx(), &mut shapes, PLACE, scan));
        output.textures_delta.clear();
        (
            shapes,
            output.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        )
    }

    fn circles(shapes: &[Shape]) -> Vec<(f32, Color32)> {
        shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Circle(c) if c.fill == Color32::TRANSPARENT => {
                    Some((c.radius, c.stroke.color))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn only_the_ruby_ring_moves_and_only_while_the_search_runs() {
        own_look(Look::Night);
        let ctx = Context::default();
        // A new context asks for its second frame at once, whatever is in the first.
        frame(&ctx, 0.0, Scan::Still { found: 0 });
        frame(&ctx, 0.5, Scan::Still { found: 0 });
        let (first, delay) = frame(&ctx, 1.0, Scan::Running);
        assert!(delay >= std::time::Duration::from_secs_f32(FRAME_SECONDS));
        let (second, _) = frame(&ctx, 1.4, Scan::Running);
        let (a, b) = (circles(&first), circles(&second));
        assert_eq!(a.len(), RINGS + 1);
        assert_eq!(a[..RINGS], b[..RINGS], "the grey rings stand");
        assert!(b[RINGS].0 > a[RINGS].0 + 10.0, "the ruby one runs outwards");
        frame(&ctx, 2.0, Scan::Still { found: 0 });
        let (still, delay) = frame(&ctx, 2.4, Scan::Still { found: 0 });
        assert_eq!(circles(&still).len(), RINGS);
        assert_eq!(delay, std::time::Duration::MAX, "it rests with the search");
    }

    #[test]
    fn each_found_pc_is_a_green_dot_on_a_ring() {
        own_look(Look::Night);
        let ctx = Context::default();
        for found in 0..=DOTS.len() {
            let (shapes, _) = frame(&ctx, 1.0, Scan::Still { found });
            let dots: Vec<Pos2> = shapes
                .iter()
                .filter_map(|shape| match shape {
                    Shape::Circle(c) if c.fill == *OK => Some(c.center),
                    _ => None,
                })
                .collect();
            assert_eq!(dots.len(), found);
            for dot in dots {
                let rings = (dot - PLACE.center).length() / PLACE.step;
                assert!((rings - rings.round()).abs() < 1e-3, "{rings}");
            }
        }
    }

    #[test]
    fn rings_get_fainter_towards_the_edge() {
        assert!((0..RINGS).all(|n| strength(n as f32) >= strength((n + 1) as f32)));
        assert_eq!(strength(1.0), 0.0);
    }
}
