//! Small pictures for the settings whose effect is easier to see than to read
//! (`client/design/README.md`, Settings): Frame pacing, HDR, Upscaling and Video scaling. Flat lines
//! and fills in the page's own colours: ruby for what the player gets, neutral for what it is measured
//! against. They move to a new value on a short spring, play only under the pointer, stand still under
//! reduced motion and are lines alone in high contrast. The words come translated from the caller.

use super::*;
use crate::config::{FramePacing, Upscaling, VideoScaling};
use egui::{Mesh, Shape};

mod edge;
mod pacing;
mod screen;
mod strip;
mod tone;

fn target_split_for(
    picture: Picture,
    dragging: bool,
    hovered: bool,
    pointer_x: Option<f32>,
    pinned_split: Option<f32>,
) -> f32 {
    if dragging {
        pointer_x.or(pinned_split).unwrap_or(picture.rest_split())
    } else if let Some(pinned) = pinned_split {
        pinned
    } else if picture.has_split() {
        if hovered {
            pointer_x.unwrap_or(picture.rest_split())
        } else {
            picture.rest_split()
        }
    } else {
        pointer_x.unwrap_or(picture.rest_split())
    }
}

fn preview_uses_live_clock(
    picture: Picture,
    motion_on: bool,
    paused: bool,
    hovered: bool,
    dragging: bool,
) -> bool {
    picture.has_animation() && motion_on && !paused && (hovered || dragging)
}

#[cfg(test)]
mod preview_polish_tests {
    use super::*;

    #[test]
    fn pinned_split_overrides_hover_and_static_previews_skip_live_clock() {
        let tone = Picture::Tone { hdr: true };
        let edge = Picture::Edge {
            upscaling: Upscaling::Fsr1,
            sharpness: 0.5,
        };
        let pacing = Picture::Pacing(FramePacing::Balanced, true);
        let screen = Picture::Screen {
            scaling: VideoScaling::Fit,
            top: false,
        };

        // Pinned split wins over hover when not actively dragging; dragging still follows pointer.
        assert_eq!(
            target_split_for(tone, false, true, Some(0.8), Some(0.25)),
            0.25
        );
        assert_eq!(
            target_split_for(edge, false, true, Some(0.8), Some(0.30)),
            0.30
        );
        assert_eq!(
            target_split_for(tone, true, true, Some(0.8), Some(0.25)),
            0.8
        );
        assert_eq!(target_split_for(tone, false, true, Some(0.8), None), 0.8);

        // Only Frame pacing moves: the others ask for no frames while the pointer rests on them.
        assert!(!preview_uses_live_clock(tone, true, false, true, false));
        assert!(!preview_uses_live_clock(edge, true, false, true, true));
        assert!(preview_uses_live_clock(pacing, true, false, true, false));
        assert!(!preview_uses_live_clock(screen, true, false, true, false));
        assert!(!preview_uses_live_clock(pacing, true, true, true, false));
        assert!(!preview_uses_live_clock(pacing, false, false, true, false));
    }
}

#[cfg(test)]
mod tests;

pub(in crate::ui) use strip::{recommended_hdr_picture, recommended_pacing_picture};

/// The numbers a picture is drawn from; a change of value springs each to its new place.
pub(in crate::ui) type Pose = [f32; POSE];
pub(in crate::ui) const POSE: usize = 16;

/// The picture's widest width, and the least its words keep beside it.
const PICTURE_W: f32 = 460.0;
const WORDS_MIN: f32 = 164.0;

/// Where a comparison is split at rest.
const DEFAULT_SPLIT: f32 = 0.48;

/// What the pointer does to a picture.
#[derive(Clone, Copy, Debug)]
pub(in crate::ui) struct Interaction {
    /// Continuous motion clock in seconds (`0.0` at idle rest or under Reduced Motion).
    pub phase: f32,
    /// Horizontal split or timeline scrub position in `0.0..=1.0`.
    pub split: f32,
    /// Pointer is actively hovering or scrubbing inside the viewport.
    pub active: bool,
    /// Pointer is actively dragging inside the viewport.
    pub dragging: bool,
    /// User clicked to pause live playback on Pacing.
    pub paused: bool,
    /// User toggled alignment/safe-guide overlay on Screen.
    pub guide: bool,
}

impl Default for Interaction {
    fn default() -> Self {
        Self {
            phase: 0.0,
            split: DEFAULT_SPLIT,
            active: false,
            dragging: false,
            paused: false,
            guide: false,
        }
    }
}

/// Per-card transient interaction state stored in egui's temp memory.
#[derive(Clone, Copy, Debug)]
struct StageState {
    phase: f32,
    last_time: f64,
    pinned_split: Option<f32>,
    paused: bool,
    guide: bool,
}

impl Default for StageState {
    fn default() -> Self {
        Self {
            phase: 0.0,
            last_time: 0.0,
            pinned_split: None,
            paused: false,
            guide: false,
        }
    }
}

/// What a card draws, for the value chosen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::ui) enum Picture {
    /// Frames arriving and frames shown, against the screen's refreshes (`vsync` decides whether
    /// `FramePacing::Latency` presents immediately between refreshes or waits for the next refresh).
    Pacing(FramePacing, bool),
    /// VRR: frames shown evenly as the game draws them.
    PacingVrr,
    /// What the screen shows of each brightness: the highlights cut off without HDR, whole with it.
    Tone { hdr: bool },
    /// An edge on the stream's pixels, as soft as the upscaler leaves it; `sharpness` is 0 to 1.
    Edge {
        upscaling: Upscaling,
        sharpness: f32,
    },
    /// The picture inside a screen of another shape; `top` sits it at the screen's top.
    Screen { scaling: VideoScaling, top: bool },
}

impl Picture {
    /// Where the picture's numbers rest for this value.
    pub(in crate::ui) fn pose(self) -> Pose {
        match self {
            Picture::Pacing(choice, vsync) => pacing::pose(choice, vsync),
            Picture::PacingVrr => pacing::pose_vrr(),
            Picture::Tone { hdr } => tone::pose(hdr),
            Picture::Edge {
                upscaling,
                sharpness,
            } => edge::pose(upscaling, sharpness),
            Picture::Screen { scaling, top } => screen::pose(scaling, top),
        }
    }

    /// How many of the pose's numbers the picture reads: only those have springs.
    fn numbers(self) -> usize {
        match self {
            Picture::Pacing(_, _) | Picture::PacingVrr => 2 * pacing::FRAMES,
            Picture::Tone { .. } => 1,
            Picture::Edge { .. } => 2,
            Picture::Screen { .. } => 5,
        }
    }

    /// Whether the picture tells its value from the others. Ultra low latency parts from Low latency
    /// only where the display is behind or a turn is held, which these frames don't show: its row has
    /// no card, only words.
    pub(in crate::ui) fn tells_the_value(self) -> bool {
        !matches!(self, Picture::Pacing(choice, _) if choice.never_holds())
    }

    /// Whether the pointer moves a comparison across this picture.
    fn has_split(self) -> bool {
        matches!(self, Picture::Tone { .. } | Picture::Edge { .. })
    }

    /// Whether frames run through this picture while the pointer is on it.
    fn has_animation(self) -> bool {
        matches!(self, Picture::Pacing(..) | Picture::PacingVrr)
    }

    /// Where the comparison or the reading stands until the pointer moves it: HDR is read among the
    /// highlights, where the two curves part.
    fn rest_split(self) -> f32 {
        if matches!(self, Picture::Tone { .. }) {
            0.82
        } else {
            DEFAULT_SPLIT
        }
    }

    /// Canonical rest frame of the picture at `pose`, inside `rect`.
    #[cfg(test)]
    pub(in crate::ui) fn paint(self, pose: &Pose, rect: Rect, ink: &Ink, out: &mut Vec<Shape>) {
        let rest = Interaction {
            split: self.rest_split(),
            ..Interaction::default()
        };
        self.paint_interactive(pose, rect, ink, rest, out);
    }

    /// Live interactive frame of the picture at `pose`, inside `rect`.
    pub(in crate::ui) fn paint_interactive(
        self,
        pose: &Pose,
        rect: Rect,
        ink: &Ink,
        interaction: Interaction,
        out: &mut Vec<Shape>,
    ) {
        match self {
            Picture::Pacing(..) => {
                pacing::paint_interactive(pose, rect, ink, false, interaction, out)
            }
            Picture::PacingVrr => {
                pacing::paint_interactive(pose, rect, ink, true, interaction, out)
            }
            Picture::Tone { .. } => tone::paint_interactive(pose, rect, ink, interaction, out),
            Picture::Edge { .. } => edge::paint_interactive(pose, rect, ink, interaction, out),
            Picture::Screen { .. } => screen::paint_interactive(pose, rect, ink, interaction, out),
        }
    }
}

/// The colours a picture is drawn in, for the look in use. The controller studio's plot shares them.
#[derive(Clone, Copy, Debug)]
pub(in crate::ui) struct Ink {
    /// What the player gets: ruby.
    pub get: Color32,
    /// Translucent accent wash inside a shape or under a line. Clear in high contrast.
    pub wash: Color32,
    /// The reference: neutral outline / label colour.
    pub reference: Color32,
    /// The reference's quiet lines: a grid, the refreshes.
    pub quiet: Color32,
    /// High contrast: lines only, in the label colours (no meshes or translucent fills).
    pub high: bool,
}

impl Ink {
    pub(in crate::ui) fn now() -> Self {
        let high = high_contrast();
        let accent = if high { *ACCENT_TEXT } else { *MOON };
        Ink {
            get: accent,
            wash: if high {
                Color32::TRANSPARENT
            } else {
                accent.gamma_multiply(0.22)
            },
            reference: *OUTLINE,
            quiet: if high {
                *OUTLINE_VARIANT
            } else {
                OUTLINE.gamma_multiply(0.34)
            },
            high,
        }
    }

    /// A shape of what the player gets: filled, or outlined where nothing is filled.
    pub(super) fn block(&self, rect: Rect, round: u8, out: &mut Vec<Shape>) {
        let round = CornerRadius::same(round);
        out.push(if self.high {
            Shape::rect_stroke(rect, round, Stroke::new(1.5, self.get), StrokeKind::Inside)
        } else {
            Shape::rect_filled(rect, round, self.get)
        });
    }
}

/// The colour between two, premultiplied as they are blended.
pub(super) fn mix_color(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

/// Adds a rectangle that runs from one colour to another, start to end.
pub(super) fn push_hgrad(mesh: &mut Mesh, rect: Rect, left: Color32, right: Color32) {
    if !rect.is_positive() {
        return;
    }
    let first = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), left);
    mesh.colored_vertex(rect.right_top(), right);
    mesh.colored_vertex(rect.right_bottom(), right);
    mesh.colored_vertex(rect.left_bottom(), left);
    mesh.add_triangle(first, first + 1, first + 2);
    mesh.add_triangle(first, first + 2, first + 3);
}

/// Appends a single coloured triangle clipped against the vertical band `[x_min, x_max]` using
/// stack buffers (zero heap allocations).
pub(super) fn push_tri_clipped_x(
    mesh: &mut Mesh,
    tri: [(Pos2, Color32); 3],
    x_min: f32,
    x_max: f32,
) {
    if x_max <= x_min + 0.01 {
        return;
    }
    let min_x = tri[0].0.x.min(tri[1].0.x).min(tri[2].0.x);
    let max_x = tri[0].0.x.max(tri[1].0.x).max(tri[2].0.x);
    if max_x <= x_min || min_x >= x_max {
        return;
    }
    if min_x >= x_min && max_x <= x_max {
        let first = mesh.vertices.len() as u32;
        mesh.colored_vertex(tri[0].0, tri[0].1);
        mesh.colored_vertex(tri[1].0, tri[1].1);
        mesh.colored_vertex(tri[2].0, tri[2].1);
        mesh.add_triangle(first, first + 1, first + 2);
        return;
    }

    #[inline]
    fn clip_plane(
        input: &[(Pos2, Color32)],
        plane_x: f32,
        keep_ge: bool,
        out: &mut [(Pos2, Color32); 5],
    ) -> usize {
        let n = input.len();
        if n == 0 {
            return 0;
        }
        let mut count = 0usize;
        for i in 0..n {
            let a = input[i];
            let b = input[if i + 1 == n { 0 } else { i + 1 }];
            let a_in = if keep_ge {
                a.0.x >= plane_x
            } else {
                a.0.x <= plane_x
            };
            let b_in = if keep_ge {
                b.0.x >= plane_x
            } else {
                b.0.x <= plane_x
            };
            if a_in {
                out[count] = a;
                count += 1;
            }
            if a_in != b_in {
                let dx = b.0.x - a.0.x;
                let t = if dx.abs() < 1e-6 {
                    0.0
                } else {
                    ((plane_x - a.0.x) / dx).clamp(0.0, 1.0)
                };
                let p = pos2(plane_x, a.0.y + (b.0.y - a.0.y) * t);
                let c = mix_color(a.1, b.1, t);
                out[count] = (p, c);
                count += 1;
            }
        }
        count
    }

    let mut stage1 = [(Pos2::ZERO, Color32::TRANSPARENT); 5];
    let n1 = if min_x < x_min {
        clip_plane(&tri, x_min, true, &mut stage1)
    } else {
        stage1[..3].copy_from_slice(&tri);
        3
    };
    if n1 < 3 {
        return;
    }
    let mut stage2 = [(Pos2::ZERO, Color32::TRANSPARENT); 5];
    let (poly, n2): (&[(Pos2, Color32)], usize) = if max_x > x_max {
        let count = clip_plane(&stage1[..n1], x_max, false, &mut stage2);
        (&stage2[..count], count)
    } else {
        (&stage1[..n1], n1)
    };
    if n2 < 3 {
        return;
    }
    let first = mesh.vertices.len() as u32;
    for &(p, c) in poly {
        mesh.colored_vertex(p, c);
    }
    for i in 1..(n2 as u32 - 1) {
        mesh.add_triangle(first, first + i, first + i + 1);
    }
}

/// The knob of a picture that is compared or read at one place, and the line it moves: neutral, as a
/// slider's thumb, so the ruby stays with what the player gets.
pub(super) fn paint_handle(
    knob: Pos2,
    line: egui::Rangef,
    interaction: Interaction,
    ink: &Ink,
    out: &mut Vec<Shape>,
) {
    const R: f32 = 9.0;
    let ink_line = if ink.high {
        ink.reference
    } else {
        *ON_SURFACE_VARIANT
    };
    out.push(Shape::line_segment(
        [pos2(knob.x, line.min), pos2(knob.x, line.max)],
        Stroke::new(1.5, ink_line),
    ));
    let (fill, mark) = if ink.high {
        (*SURFACE_LOWEST, ink.reference)
    } else {
        (knob_fill(interaction.active), *ON_SURFACE)
    };
    out.push(Shape::Circle(egui::epaint::CircleShape {
        center: knob,
        radius: R,
        fill,
        stroke: Stroke::new(1.5, ink_line),
    }));
    for dir in [-1.0_f32, 1.0] {
        let (base, tip) = (knob.x + dir * 1.8, knob.x + dir * 4.4);
        out.push(Shape::line(
            vec![
                pos2(base, knob.y - 2.6),
                pos2(tip, knob.y),
                pos2(base, knob.y + 2.6),
            ],
            Stroke::new(1.4, mark),
        ));
    }
}

/// The knob is a control: its fill lifts a step under the pointer.
fn knob_fill(active: bool) -> Color32 {
    if active {
        shade::TINT_SELECTED_FILL.get()
    } else {
        shade::TINT_CONTROL_FILL.get()
    }
}

/// A mark of a picture, as the card's legend shows it beside its meaning.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::ui) enum Mark {
    /// Ruby pill: a frame shown, the picture as enlarged.
    Bar,
    /// Ruby curve: what you see.
    Line,
    /// Ruby frame: the video.
    Box,
    /// Neutral dot: a frame arriving.
    Dot,
    /// Neutral tick: a refresh.
    Tick,
    /// Neutral dashed ramp: what the game draws.
    Dashed,
    /// Neutral grid: the stream's pixels.
    Grid,
    /// Neutral outline: the screen.
    Outline,
}

impl Mark {
    /// The mark at legend size, in `rect`.
    fn paint(self, rect: Rect, ink: &Ink, out: &mut Vec<Shape>) {
        let c = rect.center();
        match self {
            Mark::Bar => {
                let pill = Rect::from_center_size(c, vec2(rect.width(), 8.0));
                ink.block(pill, 3, out);
            }
            Mark::Line => {
                let pts = [
                    pos2(rect.left(), c.y + 3.0),
                    pos2(c.x - 1.5, c.y - 1.0),
                    pos2(rect.right(), c.y - 3.0),
                ];
                out.push(Shape::line(pts.to_vec(), Stroke::new(2.0, ink.get)));
            }
            Mark::Box => {
                let frame = Rect::from_center_size(c, vec2(rect.width(), 11.0));
                if !ink.high {
                    out.push(Shape::rect_filled(frame, CornerRadius::same(2), ink.wash));
                }
                out.push(Shape::rect_stroke(
                    frame,
                    CornerRadius::same(2),
                    Stroke::new(1.5, ink.get),
                    StrokeKind::Inside,
                ));
                out.push(Shape::circle_stroke(c, 2.4, Stroke::new(1.1, ink.get)));
            }
            Mark::Dot => out.push(Shape::circle_filled(c, 3.0, ink.reference)),
            Mark::Tick => {
                out.push(Shape::line_segment(
                    [pos2(c.x, rect.top() + 1.0), pos2(c.x, rect.bottom() - 1.0)],
                    Stroke::new(1.5, ink.reference),
                ));
            }
            Mark::Dashed => out.extend(Shape::dashed_line(
                &[pos2(rect.left(), c.y), pos2(rect.right(), c.y)],
                Stroke::new(1.5, ink.reference),
                4.0,
                3.0,
            )),
            Mark::Grid => {
                let cell = Rect::from_center_size(c, Vec2::splat(12.0));
                out.push(Shape::rect_stroke(
                    cell,
                    CornerRadius::same(2),
                    Stroke::new(1.1, ink.reference),
                    StrokeKind::Inside,
                ));
                out.push(Shape::line_segment(
                    [pos2(c.x, cell.top()), pos2(c.x, cell.bottom())],
                    Stroke::new(1.0, ink.reference),
                ));
                out.push(Shape::line_segment(
                    [pos2(cell.left(), c.y), pos2(cell.right(), c.y)],
                    Stroke::new(1.0, ink.reference),
                ));
            }
            Mark::Outline => out.push(Shape::rect_stroke(
                Rect::from_center_size(c, vec2(rect.width(), 11.0)),
                CornerRadius::same(3),
                Stroke::new(1.5, ink.reference),
                StrokeKind::Inside,
            )),
        }
    }
}

/// A row's preview card. The words are in the player's language already.
#[derive(Clone, Copy)]
pub(in crate::ui) struct Card<'a> {
    /// Names the card's springs: one per row.
    pub id: Id,
    /// The setting's name, for a screen reader.
    pub title: &'a str,
    /// The chosen value's name.
    pub caption: &'a str,
    /// What the picture's marks mean, what the player gets first.
    pub legend: &'a [(Mark, &'a str)],
    pub picture: Picture,
}

/// A card's height: the picture's.
pub(in crate::ui) const CARD_H: f32 = 136.0;

/// The card under a row: the picture on a recessed field, the value's name and the legend beside it, on
/// the row's own surface. It takes no keyboard focus from the row's control; a pointer or finger moves
/// the comparison, scrubs the frames or shows the guides.
pub(in crate::ui) fn card(ui: &mut Ui, card: &Card<'_>) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), CARD_H), Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Image,
            true,
            format!("{}: {}", card.title, card.caption),
        )
    });
    // The springs step whether or not the card is on screen: one scrolled into view is at its value.
    let mut pose = card.picture.pose();
    for (at, value) in pose.iter_mut().enumerate().take(card.picture.numbers()) {
        *value = spring::animate(ui.ctx(), card.id.with(at), *value, spring::FOCUS);
    }
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let width = (rect.width() - space::L - WORDS_MIN).clamp(112.0, PICTURE_W);
    let picture = Rect::from_min_size(rect.min, vec2(width, rect.height()));

    let stage_id = card.id.with("picture");
    let stage = ui.interact(picture, stage_id, Sense::click_and_drag());
    let stage_cursor = match card.picture {
        Picture::Tone { .. } | Picture::Edge { .. } => egui::CursorIcon::ResizeHorizontal,
        Picture::Pacing(_, _) | Picture::PacingVrr => {
            if stage.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            }
        }
        Picture::Screen { .. } => egui::CursorIcon::PointingHand,
    };
    let stage = stage.on_hover_cursor(stage_cursor);

    let motion_on = spring::motion(ui.ctx());
    let now = ui.ctx().input(|i| i.time);
    let pointer_x = stage
        .interact_pointer_pos()
        .or_else(|| stage.hover_pos())
        .map(|p| ((p.x - picture.left()) / picture.width().max(1.0)).clamp(0.08, 0.92));

    let state_id = card.id.with("stage-state");
    let mut state = ui
        .ctx()
        .data(|d| d.get_temp::<StageState>(state_id))
        .unwrap_or_default();
    let hovered = stage.hovered();
    let dragging = stage.dragged();

    if stage.clicked() {
        match card.picture {
            Picture::Pacing(_, _) | Picture::PacingVrr => state.paused = !state.paused,
            Picture::Screen { .. } => state.guide = !state.guide,
            Picture::Tone { .. } | Picture::Edge { .. } => {
                // Click toggles between pinning at the clicked spot and returning to live hover-glide.
                if state.pinned_split.is_some() {
                    state.pinned_split = None;
                } else {
                    state.pinned_split = pointer_x;
                }
            }
        }
    }

    if dragging && let Some(nx) = pointer_x {
        state.pinned_split = Some(nx);
    }

    // Target split/scrub position: dragged position immediately, pinned split takes priority over
    // hover whenever not dragging, else hover-glide on Tone/Edge or rest.
    let target_split = target_split_for(
        card.picture,
        dragging,
        hovered,
        pointer_x,
        state.pinned_split,
    );
    let split = if dragging || !motion_on {
        target_split
    } else {
        spring::animate(
            ui.ctx(),
            card.id.with("split-spring"),
            target_split,
            spring::FOCUS,
        )
    };

    // Frames are asked for only while the pointer is on a picture that moves.
    let live_clock =
        preview_uses_live_clock(card.picture, motion_on, state.paused, hovered, dragging);
    if live_clock {
        let dt = if state.last_time > 0.0 {
            ((now - state.last_time) as f32).clamp(0.0, 0.05)
        } else {
            1.0 / 60.0
        };
        state.phase = (state.phase + dt) % 600.0;
        state.last_time = now;
        ui.ctx().request_repaint();
    } else {
        state.last_time = 0.0;
        if !motion_on {
            state.phase = 0.0;
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(state_id, state));

    let interaction = Interaction {
        phase: if motion_on { state.phase } else { 0.0 },
        split,
        active: hovered || dragging,
        dragging,
        paused: state.paused,
        guide: state.guide,
    };

    let ink = Ink::now();
    let round = CornerRadius::same(radius::CONTROL);
    ui.painter().rect(
        picture,
        round,
        *NIGHT,
        if ink.high {
            Stroke::new(2.0, *OUTLINE_VARIANT)
        } else {
            Stroke::NONE
        },
        StrokeKind::Inside,
    );
    let mut drawn = Vec::new();
    card.picture
        .paint_interactive(&pose, picture.shrink(2.0), &ink, interaction, &mut drawn);
    ui.painter()
        .with_clip_rect(picture.shrink(1.0).intersect(ui.clip_rect()))
        .extend(drawn);

    words(ui, card, rect.with_min_x(picture.right() + space::L), &ink);
    response
}

/// The value's name and the legend, centred beside the picture.
fn words(ui: &Ui, card: &Card<'_>, rect: Rect, ink: &Ink) {
    const SWATCH: Vec2 = vec2(20.0, 14.0);
    const LINE_GAP: f32 = 6.0;
    let painter = ui.painter();
    let name = painter.layout(
        card.caption.to_owned(),
        semibold(text::LABEL),
        *ON_SURFACE,
        rect.width(),
    );
    let room = (rect.width() - SWATCH.x - space::S).max(40.0);
    let lines: Vec<_> = card
        .legend
        .iter()
        .map(|(mark, meaning)| {
            (
                *mark,
                painter.layout(
                    (*meaning).to_owned(),
                    regular(text::CAPTION),
                    *ON_SURFACE_VARIANT,
                    room,
                ),
            )
        })
        .collect();
    let tall = name.size().y
        + lines
            .iter()
            .map(|(_, g)| LINE_GAP + g.size().y.max(SWATCH.y))
            .sum::<f32>();
    let mut y = (rect.center().y - tall / 2.0).max(rect.top());
    painter.galley(pos2(rect.left(), y), name.clone(), *ON_SURFACE);
    y += name.size().y + LINE_GAP;
    let mut marks = Vec::new();
    for (mark, meaning) in lines {
        let first = meaning
            .rows
            .first()
            .map_or(meaning.size().y, |row| row.height());
        let line = first.max(SWATCH.y);
        mark.paint(
            Rect::from_center_size(pos2(rect.left() + SWATCH.x / 2.0, y + line / 2.0), SWATCH),
            ink,
            &mut marks,
        );
        painter.galley(
            pos2(rect.left() + SWATCH.x + space::S, y + (line - first) / 2.0),
            meaning.clone(),
            *ON_SURFACE_VARIANT,
        );
        y += meaning.size().y.max(SWATCH.y) + LINE_GAP;
    }
    painter.extend(marks);
}
