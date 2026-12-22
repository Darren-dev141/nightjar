//! HDR: what the screen shows of every brightness the game draws, as a curve and as the shades
//! themselves. Without HDR the brightest part goes flat; with it both are the same. The pointer reads
//! one brightness off both.

use super::*;

/// Where the ramp goes flat without HDR, as a part of the whole, and how wide the bend into it is.
pub(super) const CLIP: f32 = 0.56;
const KNEE: f32 = 0.07;
/// With HDR the curve reaches the top before it would bend.
pub(super) const WHOLE: f32 = 1.0 + KNEE;

pub(super) fn pose(hdr: bool) -> Pose {
    let mut pose = [0.0; POSE];
    pose[0] = if hdr { WHOLE } else { CLIP };
    pose
}

/// What the screen shows of brightness `x` when it goes flat at `clip`.
pub(super) fn shown(x: f32, clip: f32) -> f32 {
    if x <= clip - KNEE {
        x
    } else if x >= clip + KNEE {
        clip
    } else {
        let t = (x - (clip - KNEE)) / (2.0 * KNEE);
        clip - KNEE + 2.0 * KNEE * (t - t * t / 2.0)
    }
}

/// The shade of a brightness: from the night canvas to white.
fn grey(level: f32) -> Color32 {
    mix_color(
        design_tokens::COLOR_CANVAS,
        design_tokens::COLOR_ON_MOON,
        level,
    )
}

/// The shades from dark to bright, as `shown` changes them.
fn ramp(rect: Rect, shown: impl Fn(f32) -> f32, out: &mut Vec<Shape>) {
    const STEPS: usize = 24;
    let mut mesh = Mesh::default();
    for step in 0..STEPS {
        let at = |step: usize| step as f32 / STEPS as f32;
        let (from, to) = (at(step), at(step + 1));
        push_hgrad(
            &mut mesh,
            Rect::from_x_y_ranges(
                rect.left() + from * rect.width()..=rect.left() + to * rect.width(),
                rect.y_range(),
            ),
            grey(shown(from)),
            grey(shown(to)),
        );
    }
    out.push(Shape::mesh(mesh));
}

pub(super) fn paint_interactive(
    pose: &Pose,
    rect: Rect,
    ink: &Ink,
    interaction: Interaction,
    out: &mut Vec<Shape>,
) {
    const STEPS: usize = 40;
    /// One line of shades, and the gap over it.
    const RAMP: f32 = 12.0;
    const GAP: f32 = 3.0;
    let clip = pose[0].clamp(0.2, WHOLE);
    let inner = rect.shrink2(vec2(18.0, 14.0));
    let ramps = inner.with_min_y(inner.bottom() - 2.0 * RAMP - GAP);
    let plot = inner.with_max_y(ramps.top() - 10.0);
    let at = |x: f32, y: f32| {
        pos2(
            plot.left() + x * plot.width(),
            plot.bottom() - y * plot.height(),
        )
    };

    out.push(Shape::line_segment(
        [plot.left_bottom(), plot.right_bottom()],
        Stroke::new(1.0, ink.quiet),
    ));
    let curve: Vec<Pos2> = (0..=STEPS)
        .map(|step| step as f32 / STEPS as f32)
        .map(|x| at(x, shown(x, clip)))
        .collect();
    out.push(Shape::line(curve, Stroke::new(2.5, ink.get)));
    // Over the curve: where both are the same, both are seen.
    out.extend(Shape::dashed_line(
        &[at(0.0, 0.0), at(1.0, 1.0)],
        Stroke::new(1.5, ink.reference),
        5.0,
        5.0,
    ));
    if !ink.high {
        // What the game draws, then what you see of it.
        ramp(ramps.with_max_y(ramps.top() + RAMP), |x| x, out);
        ramp(
            ramps.with_min_y(ramps.bottom() - RAMP),
            |x| shown(x, clip),
            out,
        );
    }

    let x = interaction.split.clamp(0.0, 1.0);
    let (drawn, seen) = (at(x, x), at(x, shown(x, clip)));
    paint_handle(
        pos2(drawn.x, ramps.center().y),
        egui::Rangef::new(drawn.y, ramps.bottom()),
        interaction,
        ink,
        out,
    );
    if seen.y - drawn.y > 2.0 {
        out.push(Shape::circle_filled(drawn, 3.5, ink.reference));
    }
    out.push(Shape::circle_filled(seen, 4.5, ink.get));
}
