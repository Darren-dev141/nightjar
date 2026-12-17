//! Compact, auto-hiding opaque stream toolbar for Nightjar 8.0 Workstation Mode.
//!
//! Draws strictly on neutral opaque surfaces with fine hairline dividers and ruby accents
//! (**zero stream-time blur**). Remains reachable by keyboard, pointer, and controller at all
//! times, including an always-usable local input release action.

use egui::{
    Align2, Area, Color32, Context, Frame, Id, Key, Margin, Order, RichText, Sense, Shape, Stroke,
    StrokeKind, Ui, vec2,
};

use crate::strings::{tr, trf};
use crate::theme::{
    self, ERROR, MOON, ON_MOON, ON_SURFACE, ON_SURFACE_VARIANT, OUTLINE, OUTLINE_VARIANT,
    SURFACE_LOW, SURFACE_LOWEST, WARN, high_contrast, regular, semibold, space, text,
};
use crate::ui::Icon;
use crate::ui::design_tokens as t;
use crate::ui::widgets::{Size, Tone, button_with, focus_ring};

use super::dialogs::{WorkDialog, WorkDialogState};
use super::model::{
    PresentationMode, WorkDisplayEntry, WorkHostState, WorkIntent, WorkMember, WorkRole,
};

pub const TOOLBAR_AREA_ID: &str = "work-stream-toolbar";
pub const TOOLBAR_REVEAL_ID: &str = "work-toolbar-reveal";
pub const TOOLBAR_RELEASE_INPUT_ID: &str = "work-toolbar-release-input";
pub const TOOLBAR_MODE_DESKTOP_ID: &str = "work-toolbar-mode-desktop";
pub const TOOLBAR_MODE_APPS_ID: &str = "work-toolbar-mode-apps";
pub const TOOLBAR_VIEWERS_ID: &str = "work-toolbar-viewers";
pub const TOOLBAR_HANDOFF_ID: &str = "work-toolbar-handoff";
pub const TOOLBAR_DISCONNECT_ID: &str = "work-toolbar-disconnect";
pub const TOOLBAR_RESTART_ID: &str = "work-toolbar-restart";
pub const TOOLBAR_END_ID: &str = "work-toolbar-end";
pub const TOOLBAR_PIN_ID: &str = "work-toolbar-pin";

const TOP_EDGE_HOTZONE_PX: f32 = 14.0;
const DEFAULT_AUTO_HIDE_SECS: f64 = 3.5;

/// Live snapshot consumed by [`WorkToolbar`] during an active workstation stream.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkToolbarState {
    pub generation: u64,
    pub revision: u64,
    pub role: WorkRole,
    pub can_control: bool,
    pub can_handoff: bool,
    pub presentation: PresentationMode,
    pub active_display_id: Option<u64>,
    pub displays: Vec<WorkDisplayEntry>,
    pub viewers: Vec<WorkMember>,
    pub running_apps: Vec<String>,
    pub input_release_shortcut: String,
    pub sharing_active: bool,
    pub recording_active: bool,
}

impl Default for WorkToolbarState {
    fn default() -> Self {
        Self {
            generation: 0,
            revision: 0,
            role: WorkRole::None,
            can_control: false,
            can_handoff: false,
            presentation: PresentationMode::Desktop,
            active_display_id: None,
            displays: Vec::new(),
            viewers: Vec::new(),
            running_apps: Vec::new(),
            input_release_shortcut: "Ctrl+Alt+Shift+G".to_owned(),
            sharing_active: false,
            recording_active: false,
        }
    }
}

impl From<&WorkHostState> for WorkToolbarState {
    fn from(work: &WorkHostState) -> Self {
        let role = if work.self_is_controller() {
            WorkRole::Control
        } else if work.self_is_viewer() {
            WorkRole::Viewer
        } else {
            WorkRole::None
        };
        Self {
            generation: work.generation,
            revision: work.revision,
            role,
            can_control: work.grants.can_control(),
            can_handoff: work.grants.can_control()
                && (work.another_device_controls() || work.self_is_controller()),
            presentation: work.presentation,
            active_display_id: work.active_display_id,
            displays: work.displays.clone(),
            viewers: work.viewers.clone(),
            running_apps: work.running_app_names(),
            input_release_shortcut: work.input_release_shortcut.clone(),
            sharing_active: work.sharing_active || !work.viewers.is_empty(),
            recording_active: work.any_recording_active(),
        }
    }
}

/// Auto-hiding opaque Work toolbar with integrated lifecycle confirmation dialogs.
#[derive(Clone, Debug)]
pub struct WorkToolbar {
    pub pinned: bool,
    pub auto_hide_delay_secs: f64,
    last_activity_secs: Option<f64>,
    viewers_open: bool,
    focus_first: bool,
    dialog: WorkDialogState,
}

impl Default for WorkToolbar {
    fn default() -> Self {
        Self {
            pinned: false,
            auto_hide_delay_secs: DEFAULT_AUTO_HIDE_SECS,
            last_activity_secs: None,
            viewers_open: false,
            focus_first: false,
            dialog: WorkDialogState::default(),
        }
    }
}

impl WorkToolbar {
    /// Explicitly reveals the full toolbar (e.g. from keyboard/controller shortcut) and focuses
    /// the always-usable input release control on the next frame.
    pub fn reveal(&mut self, now_secs: f64) {
        self.last_activity_secs = Some(now_secs);
        self.focus_first = true;
    }

    /// Toggles pinned visibility (disables auto-hide while pinned).
    pub fn toggle_pin(&mut self) {
        self.pinned = !self.pinned;
    }

    /// Returns whether the expanded toolbar is currently visible at `now_secs`.
    pub fn is_expanded(&self, now_secs: f64) -> bool {
        if self.pinned || self.viewers_open || self.dialog.is_open() {
            return true;
        }
        self.last_activity_secs
            .is_some_and(|last| (now_secs - last) < self.auto_hide_delay_secs)
    }

    pub fn has_open_dialog(&self) -> bool {
        self.dialog.is_open()
    }

    pub fn active_dialog(&self) -> Option<&WorkDialog> {
        self.dialog.active()
    }

    pub fn close_dialog(&mut self) {
        self.dialog.close();
    }

    /// Draws the opaque Work toolbar (and any open lifecycle confirmation dialog) and returns all
    /// [`WorkIntent`]s triggered on this frame.
    pub fn show(&mut self, ctx: &Context, state: &WorkToolbarState) -> Vec<WorkIntent> {
        let mut intents = Vec::new();
        let now = ctx.input(|i| i.time);

        // Pointer approaching the top edge wakes the auto-hiding toolbar.
        if let Some(pointer) = ctx.input(|i| i.pointer.hover_pos())
            && pointer.y <= TOP_EDGE_HOTZONE_PX
        {
            self.last_activity_secs = Some(now);
        }

        // Keyboard focus anywhere inside the toolbar keeps it open while navigating.
        let toolbar_focused = self.any_toolbar_control_focused(ctx, state);
        if toolbar_focused {
            self.last_activity_secs = Some(now);
        }

        // Escape collapses viewer strip or auto-hides the unpinned toolbar (when no modal is open).
        if !self.dialog.is_open()
            && ctx.input(|i| i.key_pressed(Key::Escape))
            && (self.viewers_open || (toolbar_focused && !self.pinned))
        {
            if self.viewers_open {
                self.viewers_open = false;
            } else {
                self.last_activity_secs = None;
            }
        }

        let expanded = self.is_expanded(now);
        let focus_first = std::mem::take(&mut self.focus_first);

        let area_resp = Area::new(Id::unique(TOOLBAR_AREA_ID))
            .order(Order::Foreground)
            .fade_in(false)
            .anchor(Align2::CENTER_TOP, vec2(0.0, 8.0))
            .show(ctx, |ui| {
                if expanded {
                    self.show_expanded(ui, state, now, focus_first, &mut intents);
                } else {
                    self.show_collapsed_handle(ui, state, now, &mut intents);
                }
            });

        if area_resp.response.hovered() {
            self.last_activity_secs = Some(now);
        }

        // Lifecycle confirmation dialogs render above everything with Cancel focused by default.
        self.dialog.show(ctx, &mut intents);

        intents
    }

    fn show_collapsed_handle(
        &mut self,
        ui: &mut Ui,
        state: &WorkToolbarState,
        now: f64,
        intents: &mut Vec<WorkIntent>,
    ) {
        opaque_bar_surface(ui, Margin::symmetric(10, 5), 16.0, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                if state.recording_active {
                    status_dot(ui, *ERROR, tr("Recording active"));
                } else if state.sharing_active {
                    status_dot(ui, *MOON, tr("Sharing active"));
                }
                let reveal = compact_button(
                    ui,
                    Id::unique(TOOLBAR_REVEAL_ID),
                    Some(Icon::Down),
                    tr("Work toolbar"),
                    Tone::Quiet,
                );
                if reveal.clicked() {
                    self.reveal(now);
                }
                // Always-usable local input release stays one action away even when collapsed.
                let release_label = if state.input_release_shortcut.is_empty() {
                    tr("Release input").to_owned()
                } else {
                    trf("Release input ({})", &[&state.input_release_shortcut])
                };
                let release = compact_button(
                    ui,
                    Id::unique(TOOLBAR_RELEASE_INPUT_ID),
                    Some(Icon::Keyboard),
                    &release_label,
                    Tone::Primary,
                );
                if release.clicked() {
                    intents.push(WorkIntent::ReleaseInput);
                }
            });
        });
    }

    fn show_expanded(
        &mut self,
        ui: &mut Ui,
        state: &WorkToolbarState,
        now: f64,
        focus_first: bool,
        intents: &mut Vec<WorkIntent>,
    ) {
        let max_w = (ui.ctx().content_rect().width() - 24.0).max(320.0);
        ui.set_max_width(max_w);
        opaque_bar_surface(ui, Margin::symmetric(12, 8), 14.0, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::S, space::XS);

                // 1. Always-usable local input release (first stop for keyboard & controller).
                let release_label = if state.input_release_shortcut.is_empty() {
                    tr("Release input").to_owned()
                } else {
                    trf("Release input ({})", &[&state.input_release_shortcut])
                };
                let release = compact_button(
                    ui,
                    Id::unique(TOOLBAR_RELEASE_INPUT_ID),
                    Some(Icon::Keyboard),
                    &release_label,
                    Tone::Primary,
                );
                if focus_first {
                    release.request_focus();
                }
                if release.clicked() {
                    self.last_activity_secs = Some(now);
                    intents.push(WorkIntent::ReleaseInput);
                }

                bar_divider(ui);

                // 2. Presentation mode & display switcher.
                let desktop_selected = matches!(state.presentation, PresentationMode::Desktop);
                let desktop_btn = compact_button(
                    ui,
                    Id::unique(TOOLBAR_MODE_DESKTOP_ID),
                    Some(Icon::Monitor),
                    tr("Desktop"),
                    if desktop_selected {
                        Tone::Selected
                    } else {
                        Tone::Quiet
                    },
                );
                if desktop_btn.clicked() && !desktop_selected {
                    self.last_activity_secs = Some(now);
                    intents.push(WorkIntent::SwitchPresentation(PresentationMode::Desktop));
                }

                let apps_selected = matches!(state.presentation, PresentationMode::AppWindows);
                let apps_btn = compact_button(
                    ui,
                    Id::unique(TOOLBAR_MODE_APPS_ID),
                    Some(Icon::App),
                    tr("App windows"),
                    if apps_selected {
                        Tone::Selected
                    } else {
                        Tone::Quiet
                    },
                );
                if apps_btn.clicked() && !apps_selected {
                    self.last_activity_secs = Some(now);
                    intents.push(WorkIntent::SwitchPresentation(PresentationMode::AppWindows));
                }

                if state.displays.len() > 1 {
                    for (idx, disp) in state.displays.iter().enumerate() {
                        let active = state.active_display_id == Some(disp.id)
                            || matches!(
                                state.presentation,
                                PresentationMode::SingleMonitor { display_id }
                                    if display_id == disp.id
                            );
                        let label = if disp.label.is_empty() {
                            format!("{} {}", tr("Display"), idx + 1)
                        } else {
                            disp.label.clone()
                        };
                        let btn = compact_button(
                            ui,
                            Id::unique(("work-toolbar-display", disp.id)),
                            None,
                            &label,
                            if active { Tone::Selected } else { Tone::Quiet },
                        );
                        if btn.clicked() {
                            self.last_activity_secs = Some(now);
                            intents.push(WorkIntent::SelectActiveDisplay {
                                display_id: disp.id,
                            });
                        }
                    }
                }

                bar_divider(ui);

                // 3. Live sharing, recording & audience indicators.
                if state.sharing_active {
                    status_pill(ui, *MOON, *ON_MOON, tr("Sharing"));
                }
                if state.recording_active {
                    status_pill(ui, *ERROR, *ON_MOON, tr("Recording"));
                }
                let audience_label = if state.viewers.is_empty() {
                    tr("Audience (0)").to_owned()
                } else {
                    trf("Audience ({})", &[&state.viewers.len().to_string()])
                };
                let viewers_btn = compact_button(
                    ui,
                    Id::unique(TOOLBAR_VIEWERS_ID),
                    Some(Icon::Eye),
                    &audience_label,
                    if self.viewers_open {
                        Tone::Selected
                    } else {
                        Tone::Quiet
                    },
                );
                if viewers_btn.clicked() {
                    self.last_activity_secs = Some(now);
                    self.viewers_open = !self.viewers_open;
                }

                bar_divider(ui);

                // 4. Handoff, Disconnect (work stays running), Restart, End.
                if state.can_handoff {
                    let handoff = compact_button(
                        ui,
                        Id::unique(TOOLBAR_HANDOFF_ID),
                        Some(Icon::Link),
                        tr("Continue here"),
                        Tone::Quiet,
                    );
                    if handoff.clicked() {
                        self.last_activity_secs = Some(now);
                        intents.push(WorkIntent::Handoff);
                    }
                }

                let disconnect = compact_button(
                    ui,
                    Id::unique(TOOLBAR_DISCONNECT_ID),
                    Some(Icon::Unlink),
                    tr("Disconnect"),
                    Tone::Quiet,
                )
                .on_hover_text(tr(
                    "Disconnects this device. Your workstation keeps running on the PC.",
                ));
                if disconnect.clicked() {
                    self.last_activity_secs = Some(now);
                    intents.push(WorkIntent::Disconnect);
                }

                if state.can_control {
                    let restart = compact_button(
                        ui,
                        Id::unique(TOOLBAR_RESTART_ID),
                        Some(Icon::Refresh),
                        tr("Restart workstation"),
                        Tone::Quiet,
                    )
                    .on_hover_text(tr(
                        "Restarts workstation applications only. Never reboots the PC.",
                    ));
                    if restart.clicked() {
                        self.last_activity_secs = Some(now);
                        self.dialog.open(WorkDialog::RestartWorkstation {
                            expected_generation: state.generation,
                            expected_revision: state.revision,
                            affected_apps: state.running_apps.clone(),
                        });
                    }

                    let end = compact_button(
                        ui,
                        Id::unique(TOOLBAR_END_ID),
                        Some(Icon::Power),
                        tr("End workstation"),
                        Tone::Danger,
                    )
                    .on_hover_text(tr(
                        "Signs out the workstation session. Unsaved documents will be lost.",
                    ));
                    if end.clicked() {
                        self.last_activity_secs = Some(now);
                        self.dialog.open(WorkDialog::EndWorkstation {
                            expected_generation: state.generation,
                            expected_revision: state.revision,
                            running_apps: state.running_apps.clone(),
                        });
                    }
                }

                let pin_label = if self.pinned {
                    tr("Auto-hide")
                } else {
                    tr("Pin")
                };
                let pin = compact_button(
                    ui,
                    Id::unique(TOOLBAR_PIN_ID),
                    None,
                    pin_label,
                    if self.pinned {
                        Tone::Selected
                    } else {
                        Tone::Quiet
                    },
                );
                if pin.clicked() {
                    self.last_activity_secs = Some(now);
                    self.pinned = !self.pinned;
                }
            });

            // Brief inline reassurance beside Disconnect so work continuity is always explicit.
            ui.add_space(space::XS);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = space::M;
                ui.label(
                    RichText::new(tr("Disconnect leaves work running on the PC."))
                        .font(regular(text::CAPTION))
                        .color(*ON_SURFACE_VARIANT),
                );
                if state.role == WorkRole::Viewer {
                    ui.label(
                        RichText::new(tr("Viewer mode · read-only presentation"))
                            .font(semibold(text::CAPTION))
                            .color(*WARN),
                    );
                }
            });

            if self.viewers_open {
                ui.add_space(space::S);
                ui.separator();
                ui.add_space(space::S);
                self.show_viewer_management(ui, state, now, intents);
            }
        });
    }

    fn show_viewer_management(
        &mut self,
        ui: &mut Ui,
        state: &WorkToolbarState,
        now: f64,
        intents: &mut Vec<WorkIntent>,
    ) {
        ui.label(
            RichText::new(tr("Current audience"))
                .font(semibold(text::LABEL))
                .color(*ON_SURFACE),
        );
        ui.add_space(space::XS);
        if state.viewers.is_empty() {
            ui.label(
                RichText::new(tr("No paired viewers are currently watching."))
                    .font(regular(text::CAPTION))
                    .color(*ON_SURFACE_VARIANT),
            );
            return;
        }
        for viewer in &state.viewers {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                ui.label(
                    RichText::new(&viewer.device)
                        .font(semibold(text::LABEL))
                        .color(*ON_SURFACE),
                );
                if !viewer.since_label.is_empty() {
                    ui.label(
                        RichText::new(&viewer.since_label)
                            .font(regular(text::CAPTION))
                            .color(*ON_SURFACE_VARIANT),
                    );
                }
                if state.can_control && !viewer.is_self && viewer.visit_id != 0 {
                    let remove = compact_button(
                        ui,
                        Id::unique(("work-toolbar-remove-viewer", viewer.visit_id)),
                        Some(Icon::Close),
                        tr("Remove"),
                        Tone::Danger,
                    );
                    if remove.clicked() {
                        self.last_activity_secs = Some(now);
                        intents.push(WorkIntent::RemoveViewer {
                            visit_id: viewer.visit_id,
                        });
                    }
                }
            });
        }
    }

    fn any_toolbar_control_focused(&self, ctx: &Context, state: &WorkToolbarState) -> bool {
        let Some(focused) = ctx.memory(|m| m.focused()) else {
            return false;
        };
        let fixed = [
            Id::unique(TOOLBAR_REVEAL_ID),
            Id::unique(TOOLBAR_RELEASE_INPUT_ID),
            Id::unique(TOOLBAR_MODE_DESKTOP_ID),
            Id::unique(TOOLBAR_MODE_APPS_ID),
            Id::unique(TOOLBAR_VIEWERS_ID),
            Id::unique(TOOLBAR_HANDOFF_ID),
            Id::unique(TOOLBAR_DISCONNECT_ID),
            Id::unique(TOOLBAR_RESTART_ID),
            Id::unique(TOOLBAR_END_ID),
            Id::unique(TOOLBAR_PIN_ID),
        ];
        if fixed.contains(&focused) {
            return true;
        }
        if state
            .displays
            .iter()
            .any(|d| Id::unique(("work-toolbar-display", d.id)) == focused)
        {
            return true;
        }
        state
            .viewers
            .iter()
            .any(|v| Id::unique(("work-toolbar-remove-viewer", v.visit_id)) == focused)
    }
}

fn opaque_bar_surface(ui: &mut Ui, margin: Margin, radius: f32, add: impl FnOnce(&mut Ui)) {
    let place = ui.painter().add(Shape::Noop);
    let rect = Frame::new()
        .inner_margin(margin)
        .show(ui, add)
        .response
        .rect;
    // Opaque neutral surface with hairline border; zero stream-time blur.
    let (fill, rim, stroke_w) = if high_contrast() {
        (*SURFACE_LOWEST, *OUTLINE, 2.0)
    } else {
        (*SURFACE_LOW, *OUTLINE_VARIANT, 1.0)
    };
    ui.painter().set(
        place,
        Shape::Vec(vec![
            Shape::rect_filled(rect, radius, fill),
            Shape::rect_stroke(rect, radius, Stroke::new(stroke_w, rim), StrokeKind::Inside),
        ]),
    );
}

fn bar_divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, 24.0), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        Stroke::new(1.0, *OUTLINE_VARIANT),
    );
}

fn compact_button(
    ui: &mut Ui,
    id: Id,
    icon: Option<Icon>,
    label: &str,
    tone: Tone,
) -> egui::Response {
    let size = Size {
        height: 36.0_f32.max(t::SIZE_TOUCH_MIN * 0.75),
        pad: 12.0,
        radius: theme::radius::CONTROL,
        font: text::LABEL,
    };
    button_with(ui, Some(id), icon, label, None, tone, size)
}

fn status_pill(ui: &mut Ui, bg: Color32, fg: Color32, text_label: &str) {
    let galley = ui
        .painter()
        .layout_no_wrap(text_label.to_owned(), semibold(text::CAPTION), fg);
    let size = vec2(galley.size().x + 16.0, 26.0);
    let (id, rect) = ui.allocate_space(size);
    let resp = ui.interact(rect, id, Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text_label));
    let fill = if high_contrast() { *SURFACE_LOWEST } else { bg };
    let ink = if high_contrast() { *ON_SURFACE } else { fg };
    ui.painter().rect_filled(rect, 13.0, fill);
    if high_contrast() {
        ui.painter()
            .rect_stroke(rect, 13.0, Stroke::new(1.5, *OUTLINE), StrokeKind::Inside);
    }
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, ink);
    focus_ring(ui, rect, &resp, 13);
}

fn status_dot(ui: &mut Ui, color: Color32, accessible_label: &str) {
    let (rect, resp) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, accessible_label));
    ui.painter().circle_filled(rect.center(), 4.5, color);
}
