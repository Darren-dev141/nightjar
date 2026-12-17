//! Work Displays sub-view: virtual monitor layout diagram, Match client monitors, per-display
//! scale/rotation/primary controls, saved layout switcher, and single-monitor screen switcher.

use egui::{Align2, Id, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::strings::{tr, trf};
use crate::theme::{
    self, MOON, ON_MOON, ON_SURFACE, ON_SURFACE_VARIANT, OUTLINE, OUTLINE_VARIANT, SURFACE_HIGH,
    SURFACE_LOW, SURFACE_LOWEST, high_contrast, regular, semibold, space, text,
};
use crate::ui::Icon;
use crate::ui::widgets::Tone;

use super::model::{DisplayOrientation, WorkDisplayEntry, WorkHostState, WorkIntent};
use super::{WorkUiState, badge, section_heading, work_button, work_card};

pub const MATCH_CLIENT_ID: &str = "work-displays-match-client";
pub const APPLY_DISPLAYS_ID: &str = "work-displays-apply";

const SCALE_STEPS: [u16; 5] = [100, 125, 150, 175, 200];

pub fn show(
    state: &mut WorkUiState,
    ui: &mut Ui,
    work: &WorkHostState,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    let can_control = work.grants.can_control();

    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("Virtual monitor layout"),
            Some(tr(
                "Match this device’s monitors or customize virtual workstation screens without touching the PC’s physical display.",
            )),
        );
        ui.add_space(space::S);
        draw_layout_canvas(ui, &state.display_draft, work.active_display_id);
        ui.add_space(space::M);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
            let match_btn = work_button(
                ui,
                Id::unique(MATCH_CLIENT_ID),
                Some(Icon::Monitor),
                tr("Match client monitors"),
                Tone::Primary,
                can_control,
                tv,
            );
            if match_btn.clicked() && can_control {
                intents.push(WorkIntent::MatchClientMonitors);
            }

            let apply_btn = work_button(
                ui,
                Id::unique(APPLY_DISPLAYS_ID),
                Some(Icon::Check),
                tr("Apply display layout"),
                Tone::Quiet,
                can_control && !state.display_draft.is_empty(),
                tv,
            );
            if apply_btn.clicked() && can_control && !state.display_draft.is_empty() {
                intents.push(WorkIntent::ApplyDisplays {
                    expected_revision: work.revision,
                    displays: state.display_draft.clone(),
                });
            }
        });
    });

    ui.add_space(space::M);
    show_single_monitor_switcher(ui, work, tv, intents);

    ui.add_space(space::M);
    show_saved_layouts_card(ui, work, can_control, tv, intents);

    ui.add_space(space::M);
    show_per_display_controls(state, ui, can_control, tv);
}

fn draw_layout_canvas(ui: &mut Ui, displays: &[WorkDisplayEntry], active_id: Option<u64>) {
    let canvas_h = 152.0;
    let width = ui.available_width().max(220.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, canvas_h), Sense::hover());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Image,
            true,
            trf(
                "Virtual display layout with {} monitors",
                &[&displays.len().to_string()],
            ),
        )
    });

    let bg = if high_contrast() {
        *SURFACE_LOWEST
    } else {
        *SURFACE_LOW
    };
    ui.painter()
        .rect_filled(rect, f32::from(theme::radius::CONTROL), bg);
    ui.painter().rect_stroke(
        rect,
        f32::from(theme::radius::CONTROL),
        Stroke::new(1.0, *OUTLINE_VARIANT),
        StrokeKind::Inside,
    );

    if displays.is_empty() {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            tr("No virtual displays configured"),
            regular(text::LABEL),
            *ON_SURFACE_VARIANT,
        );
        return;
    }

    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    for d in displays {
        let (w, h) = effective_dims(d);
        min_x = min_x.min(i64::from(d.x));
        min_y = min_y.min(i64::from(d.y));
        max_x = max_x.max(i64::from(d.x) + i64::from(w));
        max_y = max_y.max(i64::from(d.y) + i64::from(h));
    }
    let span_x = (max_x - min_x).max(1) as f32;
    let span_y = (max_y - min_y).max(1) as f32;
    let inner = rect.shrink2(vec2(space::L, space::M));
    let scale = (inner.width() / span_x).min(inner.height() / span_y);
    let total_w = span_x * scale;
    let total_h = span_y * scale;
    let origin = pos2(
        inner.center().x - total_w / 2.0,
        inner.center().y - total_h / 2.0,
    );

    for (index, d) in displays.iter().enumerate() {
        let (w, h) = effective_dims(d);
        let tile = Rect::from_min_size(
            pos2(
                origin.x + (i64::from(d.x) - min_x) as f32 * scale,
                origin.y + (i64::from(d.y) - min_y) as f32 * scale,
            ),
            vec2((w as f32 * scale).max(48.0), (h as f32 * scale).max(32.0)),
        )
        .shrink(2.0);
        let highlighted = d.primary || active_id == Some(d.id);
        let tile_fill = if high_contrast() {
            *SURFACE_LOWEST
        } else {
            *SURFACE_HIGH
        };
        let tile_rim = if highlighted {
            if high_contrast() { *OUTLINE } else { *MOON }
        } else {
            *OUTLINE_VARIANT
        };
        ui.painter().rect_filled(tile, 6.0, tile_fill);
        ui.painter().rect_stroke(
            tile,
            6.0,
            Stroke::new(if highlighted { 2.0 } else { 1.0 }, tile_rim),
            StrokeKind::Inside,
        );
        let title = if d.label.is_empty() {
            format!("{}", index + 1)
        } else {
            d.label.clone()
        };
        let subtitle = format!("{}×{} · {}%", d.width, d.height, d.scale_pct);
        ui.painter().text(
            pos2(tile.center().x, tile.center().y - 7.0),
            Align2::CENTER_CENTER,
            title,
            semibold(text::CAPTION),
            *ON_SURFACE,
        );
        ui.painter().text(
            pos2(tile.center().x, tile.center().y + 7.0),
            Align2::CENTER_CENTER,
            subtitle,
            regular(text::CAPTION - 1.0),
            *ON_SURFACE_VARIANT,
        );
    }
}

fn effective_dims(d: &WorkDisplayEntry) -> (u32, u32) {
    match d.orientation {
        DisplayOrientation::Portrait | DisplayOrientation::PortraitFlipped => (d.height, d.width),
        DisplayOrientation::Landscape | DisplayOrientation::LandscapeFlipped => (d.width, d.height),
    }
}

fn show_single_monitor_switcher(
    ui: &mut Ui,
    work: &WorkHostState,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("Single-monitor screen switcher"),
            Some(tr(
                "Jump between extra virtual screens when working from one physical monitor.",
            )),
        );
        ui.add_space(space::S);
        if work.displays.is_empty() {
            ui.label(
                RichText::new(tr("No virtual displays available."))
                    .font(regular(text::LABEL))
                    .color(*ON_SURFACE_VARIANT),
            );
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
            for (idx, disp) in work.displays.iter().enumerate() {
                let active = work.active_display_id == Some(disp.id);
                let label = if disp.label.is_empty() {
                    format!("{} {}", tr("Display"), idx + 1)
                } else {
                    disp.label.clone()
                };
                let btn = work_button(
                    ui,
                    Id::unique(("work-displays-switch", disp.id)),
                    Some(Icon::Monitor),
                    &label,
                    if active { Tone::Selected } else { Tone::Quiet },
                    true,
                    tv,
                );
                if btn.clicked() {
                    intents.push(WorkIntent::SelectActiveDisplay {
                        display_id: disp.id,
                    });
                }
            }
        });
    });
}

fn show_saved_layouts_card(
    ui: &mut Ui,
    work: &WorkHostState,
    can_control: bool,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("Saved display layouts"),
            Some(tr(
                "Switch between remembered monitor arrangements for this device.",
            )),
        );
        ui.add_space(space::S);
        if work.saved_layouts.is_empty() {
            ui.label(
                RichText::new(tr("No saved display layouts yet."))
                    .font(regular(text::LABEL))
                    .color(*ON_SURFACE_VARIANT),
            );
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
            for layout in &work.saved_layouts {
                let text_label = format!("{} ({})", layout.name, layout.display_count);
                let btn = work_button(
                    ui,
                    Id::unique(("work-displays-layout", layout.id.as_str())),
                    None,
                    &text_label,
                    if layout.active {
                        Tone::Selected
                    } else {
                        Tone::Quiet
                    },
                    can_control,
                    tv,
                );
                if btn.clicked() && can_control {
                    intents.push(WorkIntent::ApplySavedLayout {
                        layout_id: layout.id.clone(),
                    });
                }
            }
        });
    });
}

fn show_per_display_controls(state: &mut WorkUiState, ui: &mut Ui, can_control: bool, tv: bool) {
    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("Per-display scale, rotation, and primary"),
            Some(tr(
                "Adjust individual monitors, then choose Apply display layout above.",
            )),
        );
        ui.add_space(space::S);
        if state.display_draft.is_empty() {
            ui.label(
                RichText::new(tr("No displays to configure."))
                    .font(regular(text::LABEL))
                    .color(*ON_SURFACE_VARIANT),
            );
            return;
        }

        let mut make_primary: Option<u64> = None;
        for idx in 0..state.display_draft.len() {
            if idx > 0 {
                ui.add_space(space::S);
                ui.separator();
                ui.add_space(space::S);
            }
            let disp = &mut state.display_draft[idx];
            let title = if disp.label.is_empty() {
                format!("{} {}", tr("Display"), idx + 1)
            } else {
                disp.label.clone()
            };
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
                ui.label(
                    RichText::new(&title)
                        .font(semibold(text::CARD_TITLE))
                        .color(*ON_SURFACE),
                );
                if disp.primary {
                    badge(ui, tr("Primary"), *MOON, *ON_MOON);
                }
                ui.label(
                    RichText::new(format!(
                        "{}×{} @ {} Hz · {}% · {}",
                        disp.width,
                        disp.height,
                        disp.refresh_hz,
                        disp.scale_pct,
                        tr(disp.orientation.label())
                    ))
                    .font(regular(text::CAPTION))
                    .color(*ON_SURFACE_VARIANT),
                );
            });
            ui.add_space(space::XS);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
                let scale_btn = work_button(
                    ui,
                    Id::unique(("work-display-scale", disp.id)),
                    None,
                    &format!("{}: {}%", tr("Scale"), disp.scale_pct),
                    Tone::Quiet,
                    can_control,
                    tv,
                );
                if scale_btn.clicked() && can_control {
                    let next_idx = SCALE_STEPS
                        .iter()
                        .position(|&s| s == disp.scale_pct)
                        .map_or(0, |pos| (pos + 1) % SCALE_STEPS.len());
                    disp.scale_pct = SCALE_STEPS[next_idx];
                }

                let rot_btn = work_button(
                    ui,
                    Id::unique(("work-display-rotate", disp.id)),
                    Some(Icon::Refresh),
                    &format!("{}: {}", tr("Rotation"), tr(disp.orientation.label())),
                    Tone::Quiet,
                    can_control,
                    tv,
                );
                if rot_btn.clicked() && can_control {
                    disp.orientation = disp.orientation.next();
                }

                if !disp.primary {
                    let primary_btn = work_button(
                        ui,
                        Id::unique(("work-display-primary", disp.id)),
                        Some(Icon::Star),
                        tr("Set primary"),
                        Tone::Quiet,
                        can_control,
                        tv,
                    );
                    if primary_btn.clicked() && can_control {
                        make_primary = Some(disp.id);
                    }
                }
            });
        }

        if let Some(target_id) = make_primary {
            for disp in &mut state.display_draft {
                disp.primary = disp.id == target_id;
            }
        }
    });
}
