//! What every dialog is made of: its title, its buttons at the foot, and the line that says what it
//! waits for. A question reads the same wherever it is asked.

use super::*;
use egui::Shape;

/// egui gives a modal's area the dialog role. Use its visible title as the accessible
/// name, leaving the instructions and any pairing PIN as separate readable content.
pub(super) fn name_dialog(title: Response) -> Response {
    title
        .ctx
        .accesskit_node_builder(title.layer_id.id, |dialog| {
            dialog.set_modal();
            dialog.push_labelled_by(title.id.accesskit_id());
        });
    title
}

/// What a dialog is about, at its top. A long name takes another line.
pub(in crate::ui) fn dialog_title(ui: &mut Ui, title: impl Into<String>) -> Response {
    let words = RichText::new(title)
        .font(bold(text::TITLE))
        .color(ON_SURFACE);
    let title = name_dialog(ui.add(egui::Label::new(words).wrap()));
    ui.add_space(space::XS);
    title
}

/// Makes a dialog `width` wide. A small window or a folded phone still keeps it clear of both edges.
pub(in crate::ui) fn fit_width(ui: &mut Ui, width: f32) {
    let room = ui.ctx().content_rect().width() - 2.0 * (DIALOG_MARGIN + space::M);
    dialog_width(ui, width.min(room.max(160.0)));
}

/// A dialog's buttons, the same on every dialog: at its foot, aligned right, the one primary
/// action at the right edge and the other choices left of it, Cancel leftmost (Android's order).
/// Add them primary first: the layout runs right to left. Longer translations take another row
/// instead of pushing Cancel off the dialog. Escape or B cancels any dialog.
pub(in crate::ui) fn dialog_buttons(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.add_space(space::L);
    // As tall as a button: a row with no height of its own would centre them in what's left below.
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), Size::CONTROL.height),
        Layout::right_to_left(Align::Center).with_main_wrap(true),
        |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(space::S);
            add(ui);
        },
    );
}

/// While the PC is asked, a turning ring and "Asking the PC…" at the left of a dialog's buttons
/// (added after them, in their right-to-left row); it goes without moving them once the answer is in.
pub(super) fn asking_line(ui: &mut Ui, waiting: bool) {
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        if waiting {
            waiting_line(ui, tr("Asking the PC…"));
        }
    });
}

const RING: f32 = 8.0;
const RING_LINE: f32 = 2.0;
const RING_GAP: f32 = space::S;
/// How often the ring moves. It never asks for the very next frame: an LG TV has nothing else that
/// holds the launcher back, and the ring turns over the start of a stream.
const RING_FRAME: std::time::Duration = std::time::Duration::from_nanos(1_000_000_000 / 60);

/// How wide [`waiting_line`] is with `words`.
pub(super) fn waiting_width(ui: &Ui, words: &str) -> f32 {
    2.0 * RING + RING_GAP + chrome::measure(ui, words, regular(text::BODY))
}

/// The turning ring and what is waited for, in a row that centres its parts.
pub(super) fn waiting_line(ui: &mut Ui, words: &str) {
    ui.spacing_mut().item_spacing.x = RING_GAP;
    waiting_ring(ui, RING);
    let words = RichText::new(words)
        .font(regular(text::BODY))
        .color(ON_SURFACE_VARIANT);
    ui.add(egui::Label::new(words).truncate());
}

/// [`waiting_line`] in a row of its own, which may wrap.
pub(in crate::ui) fn waiting_row(ui: &mut Ui, words: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = RING_GAP;
        ui.vertical(|ui| {
            ui.add_space(2.0);
            waiting_ring(ui, RING);
        });
        let words = RichText::new(words)
            .font(regular(text::BODY))
            .color(ON_SURFACE_VARIANT);
        ui.add(egui::Label::new(words).wrap());
    });
}

/// Something is under way: a short ruby arc turning on its track. With reduced motion it stands
/// still and asks for no other frame.
pub(in crate::ui) fn waiting_ring(ui: &mut Ui, radius: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(radius * 2.0), Sense::hover());
    let mut out = Vec::new();
    ring_shapes(&mut out, ui.ctx(), rect.center(), radius);
    ui.painter().extend(out);
}

/// [`waiting_ring`]'s shapes around `center`.
pub(in crate::ui) fn ring_shapes(
    out: &mut Vec<Shape>,
    ctx: &egui::Context,
    center: Pos2,
    radius: f32,
) {
    const TURNS_PER_SECOND: f64 = 0.8;
    const POINTS: usize = 16;
    let r = radius - RING_LINE / 2.0;
    let track = Stroke::new(RING_LINE, shade::TINT_TRACK_FILL.get());
    out.push(Shape::circle_stroke(center, r, track));
    let start = if spring::motion(ctx) {
        ctx.request_repaint_after(RING_FRAME);
        (ctx.input(|i| i.time) * TURNS_PER_SECOND).fract() as f32
    } else {
        0.0
    };
    let arc: Vec<Pos2> = (0..=POINTS)
        .map(|n| {
            let turn = start + 0.28 * n as f32 / POINTS as f32;
            center + r * Vec2::angled(turn * std::f32::consts::TAU)
        })
        .collect();
    out.push(Shape::line(arc, Stroke::new(RING_LINE, *ACCENT_TEXT)));
}

/// A dialog's one-line text field: full width, with room around its text.
pub(in crate::ui) fn dialog_field(ui: &mut Ui, edit: egui::TextEdit<'_>) -> Response {
    ui.add(
        edit.desired_width(f32::INFINITY)
            .margin(Margin::symmetric(12, 10)),
    )
}

/// One choice in a dialog: its name with `control` at the right, as in a settings row, and what it
/// means under both.
pub(super) fn choice_row(
    ui: &mut Ui,
    name: &'static str,
    note: &str,
    control: impl FnOnce(&mut Ui) -> Response,
) -> Response {
    let sharing = Sharing::of(ui, tr(name), false);
    let words = |ui: &Ui, width: f32| vec![WordLine::name(ui, tr(name), width)];
    let response = words_and_control(ui, &sharing, words, control);
    ui.label(
        RichText::new(note)
            .font(regular(text::CAPTION))
            .color(ON_SURFACE_VARIANT),
    );
    response
}

/// Text with a name in it that can be any length: two rows at most, so what follows stays in the window.
pub(super) fn two_rows(ui: &mut Ui, shown: String, font_id: egui::FontId) -> Response {
    let mut job = egui::text::LayoutJob::single_section(
        shown,
        egui::TextFormat {
            font_id,
            color: ui.visuals().text_color(),
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: ui.available_width(),
        max_rows: 2,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    ui.label(job)
}
