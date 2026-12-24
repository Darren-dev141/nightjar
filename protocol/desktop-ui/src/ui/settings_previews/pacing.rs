//! Frame pacing and VRR: the frames as they arrive, the screen's refreshes, and how long each frame is
//! shown. Uneven bars are what an uneven stream looks like. Under the pointer a line runs through them
//! at the stream's pace, a drag scrubs it, and a click holds it.

use super::*;

/// The refreshes the picture is wide: Smoothest's held-back last frame still fits.
const DISPLAY_SPAN: f32 = 19.4;
pub(super) const FRAMES: usize = 8;
/// The refreshes a frame is due: the screen refreshes twice for each.
const DUE: f32 = 2.0;

/// When each frame arrives, in refreshes: the third late, the fourth right behind it.
pub(super) const ARRIVES: [f32; FRAMES] = [0.6, 2.7, 5.35, 5.8, 8.7, 10.6, 12.8, 14.5];

/// When each frame is shown, in refreshes, then whether it is shown at all (1) or a newer one
/// took its turn (0).
pub(super) fn pose(choice: FramePacing, vsync: bool) -> Pose {
    let mut shown = [0.0; FRAMES];
    let mut kept = [1.0; FRAMES];
    let refresh = |frame: usize| ARRIVES[frame].ceil();
    for frame in 0..FRAMES {
        let before = frame.checked_sub(1).map(|earlier| shown[earlier]);
        shown[frame] = match choice {
            // At once when V-Sync is off; at the next refresh (newest frame) while V-Sync is on.
            FramePacing::Ultra | FramePacing::Latency if !vsync => ARRIVES[frame] + 0.1,
            FramePacing::Ultra | FramePacing::Latency => {
                if frame + 1 < FRAMES && refresh(frame + 1) == refresh(frame) {
                    kept[frame] = 0.0;
                }
                refresh(frame)
            }
            // At the next refresh, and only the newest: a frame with a newer one behind it by then is passed over.
            FramePacing::Balanced => {
                if frame + 1 < FRAMES && refresh(frame + 1) == refresh(frame) {
                    kept[frame] = 0.0;
                }
                refresh(frame)
            }
            // No sooner after the one before than a frame lasts.
            FramePacing::CapFps => {
                before.map_or(refresh(frame), |earlier| refresh(frame).max(earlier + DUE))
            }
            // A frame held back, so each takes its whole turn.
            FramePacing::Smoothness => before.map_or(refresh(frame) + DUE, |earlier| earlier + DUE),
        };
    }
    let mut pose = [0.0; POSE];
    pose[..FRAMES].copy_from_slice(&shown);
    pose[FRAMES..2 * FRAMES].copy_from_slice(&kept);
    pose
}

/// VRR: frames shown evenly as the game draws them, a little after.
pub(super) fn pose_vrr() -> Pose {
    let mut pose = [0.0; POSE];
    for frame in 0..FRAMES {
        pose[frame] = DUE * frame as f32 + 1.9;
        pose[FRAMES + frame] = 1.0;
    }
    pose
}

/// The frame on screen at `time`.
fn on_screen(shown: &[f32], kept: &[f32], time: f32) -> Option<usize> {
    (0..FRAMES).rfind(|&frame| kept[frame] > 0.5 && shown[frame] <= time)
}

pub(super) fn paint_interactive(
    pose: &Pose,
    rect: Rect,
    ink: &Ink,
    vrr: bool,
    interaction: Interaction,
    out: &mut Vec<Shape>,
) {
    /// Between two bars, so frames that follow each other read as two.
    const GAP: f32 = 3.0;
    const DOT: f32 = 3.0;
    const BAR_H: f32 = 34.0;
    let (shown, kept) = (&pose[..FRAMES], &pose[FRAMES..2 * FRAMES]);
    let inner = rect.shrink2(vec2(14.0, 20.0));
    let x = |refresh: f32| inner.left() + refresh / DISPLAY_SPAN * inner.width();
    let dots_y = inner.top() + DOT;
    let bar = egui::Rangef::new(inner.bottom() - BAR_H, inner.bottom());

    // The screen's refreshes, over and under the bars. With VRR the screen follows the frames.
    let refreshes: Vec<f32> = if vrr {
        shown.to_vec()
    } else {
        (0..=DISPLAY_SPAN.floor() as usize)
            .map(|refresh| refresh as f32)
            .collect()
    };
    for refresh in refreshes {
        let at = x(refresh).round() + 0.5;
        for (from, to) in [
            (bar.min - 9.0, bar.min - 3.0),
            (bar.max + 3.0, bar.max + 9.0),
        ] {
            out.push(Shape::line_segment(
                [pos2(at, from), pos2(at, to)],
                Stroke::new(1.0, ink.reference),
            ));
        }
    }

    let time = if interaction.dragging {
        Some(interaction.split * DISPLAY_SPAN)
    } else if interaction.phase > 0.0 && interaction.active {
        Some((interaction.phase * 3.2) % DISPLAY_SPAN)
    } else {
        None
    };
    let current = time.and_then(|time| on_screen(shown, kept, time));

    for frame in 0..FRAMES {
        let here = kept[frame].clamp(0.0, 1.0);
        let arrives = pos2(x(ARRIVES[frame]), dots_y);
        if here <= 0.5 {
            // Passed over for the frame right behind it.
            out.push(Shape::circle_stroke(
                arrives,
                DOT,
                Stroke::new(1.2, ink.reference),
            ));
        } else {
            out.push(Shape::circle_filled(arrives, DOT, ink.reference));
        }
        if here <= 0.02 {
            continue;
        }
        out.push(Shape::line_segment(
            [
                arrives + vec2(0.0, DOT + 3.0),
                pos2(x(shown[frame]) + 2.0, bar.min - 12.0),
            ],
            Stroke::new(1.0, ink.quiet),
        ));
        let until = (frame + 1..FRAMES)
            .find(|&next| kept[next] > 0.5)
            .map_or(shown[frame] + DUE, |next| shown[next]);
        let left = x(shown[frame]);
        let right = (x(until) - GAP).max(left + 4.0);
        let half = BAR_H / 2.0 * here;
        let pill = Rect::from_min_max(
            pos2(left, bar.center() - half),
            pos2(right, bar.center() + half),
        );
        ink.block(pill, 4, out);
        if current == Some(frame) {
            out.push(Shape::rect_stroke(
                pill,
                CornerRadius::same(4),
                Stroke::new(2.0, *ON_SURFACE),
                StrokeKind::Inside,
            ));
        }
    }

    if let Some(time) = time {
        let at = x(time);
        out.push(Shape::line_segment(
            [pos2(at, inner.top() - 6.0), pos2(at, inner.bottom() + 6.0)],
            Stroke::new(1.5, *ON_SURFACE),
        ));
    }
    if interaction.paused {
        let at = Rect::from_center_size(
            pos2(rect.right() - 16.0, rect.top() + 14.0),
            Vec2::splat(16.0),
        );
        out.extend(icons::shapes(Icon::Play, at, *ON_SURFACE_VARIANT));
    }
}
