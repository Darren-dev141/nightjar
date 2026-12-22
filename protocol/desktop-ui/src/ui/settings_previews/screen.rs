//! Video scaling and position: the video, wider than the screen, on the screen. The circle stays round
//! until Stretch squeezes it, and what Fill cuts off is dashed. A click shows the screen's safe area.

use super::*;

const SCREEN: f32 = 16.0 / 9.0;
/// The video's shape, wider than the screen so Fit has bars to show.
const VIDEO: f32 = 2.4;
/// How wide Fill makes the video, in screen widths, and how tall Fit leaves it, in screen heights.
pub(super) const FILL_W: f32 = VIDEO / SCREEN;
pub(super) const FIT_H: f32 = SCREEN / VIDEO;
/// The video at its own size, smaller than the screen.
const OWN: f32 = 0.6;
/// The circle's radius, as a part of the video's height.
const CIRCLE: f32 = 0.3;

/// The video's width in screen widths, its height in screen heights, how far its middle sits from
/// the screen's (in screen heights, up is negative), and the circle's two radii in screen heights.
pub(super) fn pose(scaling: VideoScaling, top: bool) -> Pose {
    let (w, h, squeeze) = match scaling {
        VideoScaling::Fit => (1.0, FIT_H, 1.0),
        VideoScaling::Fill => (FILL_W, 1.0, 1.0),
        VideoScaling::Stretch => (1.0, 1.0, 1.0 / FILL_W),
        VideoScaling::Native => (OWN, OWN * FIT_H, 1.0),
    };
    // Only a video with room above it can sit at the top.
    let up = if top && h < 1.0 {
        -(1.0 - h) / 2.0
    } else {
        0.0
    };
    let mut pose = [0.0; POSE];
    pose[..5].copy_from_slice(&[w, h, up, CIRCLE * h * squeeze, CIRCLE * h]);
    pose
}

pub(super) fn paint_interactive(
    pose: &Pose,
    rect: Rect,
    ink: &Ink,
    interaction: Interaction,
    out: &mut Vec<Shape>,
) {
    let room = rect.shrink2(vec2(14.0, 14.0));
    // Room at the sides for what Fill cuts off.
    let width = (room.width() / (FILL_W + 0.02)).min(room.height() * SCREEN);
    let screen = Rect::from_center_size(room.center(), vec2(width, width / SCREEN));
    let middle = screen.center() + vec2(0.0, pose[2] * screen.height());
    let video = Rect::from_center_size(
        middle,
        vec2(pose[0] * screen.width(), pose[1] * screen.height()),
    );
    let seen = video.intersect(screen);

    let cut = Stroke::new(1.5, ink.get);
    if video.left() < screen.left() - 1.0 {
        let corners = [
            pos2(screen.left(), video.top()),
            video.left_top(),
            video.left_bottom(),
            pos2(screen.left(), video.bottom()),
        ];
        out.extend(Shape::dashed_line(&corners, cut, 4.0, 4.0));
    }
    if video.right() > screen.right() + 1.0 {
        let corners = [
            pos2(screen.right(), video.top()),
            video.right_top(),
            video.right_bottom(),
            pos2(screen.right(), video.bottom()),
        ];
        out.extend(Shape::dashed_line(&corners, cut, 4.0, 4.0));
    }

    if seen.is_positive() {
        let round = CornerRadius::same(2);
        if !ink.high {
            out.push(Shape::rect_filled(seen, round, ink.wash));
        }
        out.push(Shape::rect_stroke(
            seen,
            round,
            Stroke::new(2.0, ink.get),
            StrokeKind::Inside,
        ));
        out.push(Shape::ellipse_stroke(
            middle,
            vec2(pose[3], pose[4]) * screen.height(),
            Stroke::new(2.0, ink.get),
        ));
    }
    if interaction.guide {
        let safe = screen.shrink2(vec2(screen.width() * 0.06, screen.height() * 0.07));
        out.extend(Shape::dashed_line(
            &[
                safe.left_top(),
                safe.right_top(),
                safe.right_bottom(),
                safe.left_bottom(),
                safe.left_top(),
            ],
            Stroke::new(1.0, ink.reference),
            3.0,
            3.0,
        ));
    }
    out.push(Shape::rect_stroke(
        screen,
        CornerRadius::same(4),
        Stroke::new(2.0, ink.reference),
        StrokeKind::Outside,
    ));
}
