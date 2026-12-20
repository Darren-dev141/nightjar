//! Compact, auto-hiding opaque stream toolbar for Nightjar 8.0 Workstation Mode.
//!
//! Draws strictly on neutral opaque surfaces with fine hairline dividers and ruby accents
//! (**zero stream-time blur**). Remains reachable by keyboard, pointer, and controller at all
//! times, including an always-usable local input release action.

use egui::{
    Align, Align2, Area, Color32, Context, Frame, Id, Key, Label, Layout, Margin, Order, RichText,
    Sense, Shape, Stroke, StrokeKind, Ui, vec2,
};

use crate::strings::{tr, trf};
use crate::theme::{
    self, ACCENT_TEXT, ERROR, ERROR_CONTAINER, MOON, ON_ERROR_CONTAINER, ON_MOON, ON_SURFACE,
    ON_SURFACE_VARIANT, OUTLINE, OUTLINE_VARIANT, SURFACE_HIGH, SURFACE_LOW, SURFACE_LOWEST, WARN,
    high_contrast, regular, semibold, space, text,
};
use crate::ui::Icon;
use crate::ui::design_tokens as t;
use crate::ui::widgets::{Size, Tone, button_with, focus_ring};

use super::dialogs::{WorkDialog, WorkDialogState};
use super::model::{
    PresentationMode, WorkDisplayEntry, WorkHostState, WorkIntent, WorkMember, WorkRole,
    WorkSessionPhase, WorkTab,
};

pub const TOOLBAR_AREA_ID: &str = "work-stream-toolbar";
pub const TOOLBAR_REVEAL_ID: &str = "work-toolbar-reveal";
pub const TOOLBAR_RELEASE_INPUT_ID: &str = "work-toolbar-release-input";
pub const TOOLBAR_MODE_DESKTOP_ID: &str = "work-toolbar-mode-desktop";
pub const TOOLBAR_MODE_APPS_ID: &str = "work-toolbar-mode-apps";
pub const TOOLBAR_MIC_MUTE_ID: &str = "work-toolbar-mic-mute";
pub const TOOLBAR_FILES_ID: &str = "work-toolbar-files";
pub const TOOLBAR_CLIPBOARD_ID: &str = "work-toolbar-clipboard";
pub const TOOLBAR_VIEWERS_ID: &str = "work-toolbar-viewers";
pub const TOOLBAR_HANDOFF_ID: &str = "work-toolbar-handoff";
pub const TOOLBAR_HANDOFF_MODAL_ID: &str = "work-toolbar-handoff-modal";
pub const TOOLBAR_HANDOFF_CANCEL_ID: &str = "work-toolbar-handoff-cancel";
pub const TOOLBAR_HANDOFF_CONFIRM_ID: &str = "work-toolbar-handoff-confirm";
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
    pub desktop_presentation: bool,
    pub multi_app: bool,
    pub presentation: PresentationMode,
    pub active_display_id: Option<u64>,
    pub displays: Vec<WorkDisplayEntry>,
    pub viewers: Vec<WorkMember>,
    pub running_apps: Vec<String>,
    pub input_release_shortcut: String,
    pub sharing_active: bool,
    pub recording_active: bool,
    pub playback_active: bool,
    pub mic_active: bool,
    pub mic_muted: bool,
    pub clipboard_active: bool,
    pub active_transfers: usize,
    pub agent_hud: Option<rubylight_native_api::mcp_ipc::AgentHudSnapshot>,
    pub agent_feed_open: bool,
}

impl Default for WorkToolbarState {
    fn default() -> Self {
        Self {
            generation: 0,
            revision: 0,
            role: WorkRole::None,
            can_control: false,
            can_handoff: false,
            desktop_presentation: false,
            multi_app: false,
            presentation: PresentationMode::Desktop,
            active_display_id: None,
            displays: Vec::new(),
            viewers: Vec::new(),
            running_apps: Vec::new(),
            input_release_shortcut: "Ctrl+Alt+Shift+R".to_owned(),
            sharing_active: false,
            recording_active: false,
            playback_active: false,
            mic_active: false,
            mic_muted: false,
            clipboard_active: false,
            active_transfers: 0,
            agent_hud: None,
            agent_feed_open: false,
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
        let clipboard_active = (work.grants.can_clipboard_read()
            && work.device_settings.clipboard_read_enabled)
            || (work.grants.can_clipboard_write() && work.device_settings.clipboard_write_enabled);
        Self {
            generation: work.generation,
            revision: work.revision,
            role,
            can_control: work.grants.can_control() && role == WorkRole::Control,
            can_handoff: work.grants.can_control()
                && role != WorkRole::Viewer
                && work.phase == WorkSessionPhase::Active,
            desktop_presentation: work.capabilities.desktop_presentation,
            multi_app: work.capabilities.multi_app,
            presentation: work.presentation,
            active_display_id: work.active_display_id,
            displays: work.displays.clone(),
            viewers: work.viewers.clone(),
            running_apps: work.running_app_names(),
            input_release_shortcut: work.input_release_shortcut.clone(),
            sharing_active: work.sharing_active || !work.viewers.is_empty(),
            recording_active: work.any_recording_active(),
            playback_active: work.playback_attached(),
            mic_active: work.microphone_attached(),
            mic_muted: work.device_settings.mic_muted,
            clipboard_active,
            active_transfers: work.active_transfer_count(),
            agent_hud: None,
            agent_feed_open: false,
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
    last_area_rect: Option<egui::Rect>,
    last_agent_banner_rect: Option<egui::Rect>,
    agent_feed_open: bool,
    last_agent_action: Option<crate::ui::stream_hud::AgentBannerAction>,
    dialog: WorkDialogState,
    handoff_confirm_open: bool,
    focus_handoff_cancel: bool,
}

impl Default for WorkToolbar {
    fn default() -> Self {
        Self {
            pinned: false,
            auto_hide_delay_secs: DEFAULT_AUTO_HIDE_SECS,
            last_activity_secs: None,
            viewers_open: false,
            focus_first: false,
            last_area_rect: None,
            last_agent_banner_rect: None,
            agent_feed_open: false,
            last_agent_action: None,
            dialog: WorkDialogState::default(),
            handoff_confirm_open: false,
            focus_handoff_cancel: false,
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
        if self.pinned || self.viewers_open || self.dialog.is_open() || self.handoff_confirm_open {
            return true;
        }
        self.last_activity_secs
            .is_some_and(|last| (now_secs - last) < self.auto_hide_delay_secs)
    }

    pub fn has_open_dialog(&self) -> bool {
        self.dialog.is_open() || self.handoff_confirm_open
    }

    pub fn active_dialog(&self) -> Option<&WorkDialog> {
        self.dialog.active()
    }

    pub fn close_dialog(&mut self) {
        self.dialog.close();
        self.handoff_confirm_open = false;
        self.focus_handoff_cancel = false;
    }

    /// Opens a confirmation dialog explicitly (used by coordinator tests and callers).
    pub fn open_dialog(&mut self, dialog: WorkDialog) {
        self.handoff_confirm_open = false;
        self.focus_handoff_cancel = false;
        self.dialog.open(dialog);
    }

    /// Resets transient confirmation dialogs and popovers when an attachment is invalidated (B2).
    pub fn reset_for_attachment(&mut self) {
        self.dialog.close();
        self.handoff_confirm_open = false;
        self.focus_handoff_cancel = false;
        self.viewers_open = false;
        self.focus_first = false;
        self.last_area_rect = None;
        self.last_agent_banner_rect = None;
        self.agent_feed_open = false;
        self.last_agent_action = None;
    }

    /// Consumes the latest action clicked on the non-auto-hiding AI agent HUD banner.
    pub fn take_agent_action(&mut self) -> Option<crate::ui::stream_hud::AgentBannerAction> {
        self.last_agent_action.take()
    }

    /// Returns whether the AI agent banner's last-5 actions mini-feed is currently expanded.
    pub fn agent_feed_open(&self) -> bool {
        self.agent_feed_open
    }

    /// Returns the exact egui logical point rect of the rendered toolbar / popover area from
    /// the last frame, if drawn (H3).
    pub fn last_area_rect(&self) -> Option<egui::Rect> {
        self.last_area_rect
    }

    /// Top-edge auto-reveal hotzone height in egui logical points (H3).
    pub const fn top_edge_hotzone_pts() -> f32 {
        TOP_EDGE_HOTZONE_PX
    }

    /// Deterministic hit-test in egui logical points (H3): returns true if `pos` targets an
    /// open confirmation modal, the last rendered toolbar/popover rect (collapsed or expanded),
    /// the clickable AI agent badge/feed (never the 2 px perimeter border), or the scaled
    /// top-edge reveal hotzone. Never relies on previous-frame egui pointer state!
    pub fn hit_test_point(&self, pos: egui::Pos2) -> bool {
        if self.dialog.is_open() || self.handoff_confirm_open {
            return true;
        }
        if pos.y <= TOP_EDGE_HOTZONE_PX {
            return true;
        }
        self.last_area_rect.is_some_and(|rect| rect.contains(pos))
            || self
                .last_agent_banner_rect
                .is_some_and(|rect| rect.contains(pos))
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
            && !self.handoff_confirm_open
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
        self.last_area_rect = Some(area_resp.response.rect);

        if area_resp.response.hovered() {
            self.last_activity_secs = Some(now);
        }

        // Non-auto-hiding AI agent safety HUD sits OUTSIDE `show_expanded` so auto-hide never
        // suppresses the perimeter border, pinned badge, or Pause/Take over controls.
        let mut feed_open = self.agent_feed_open || state.agent_feed_open;
        if let Some(hud) = state.agent_hud.as_ref().filter(|h| {
            h.active
                || h.paused
                || matches!(
                    h.state,
                    rubylight_native_api::mcp_ipc::AgentState::AwaitingApproval
                        | rubylight_native_api::mcp_ipc::AgentState::Killed
                )
        }) {
            let y_offset = (area_resp.response.rect.bottom() + 8.0).max(12.0);
            let (action, rect) =
                crate::ui::stream_hud::agent_banner_with_rect(ctx, hud, &mut feed_open, y_offset);
            self.last_agent_banner_rect = rect;
            self.agent_feed_open = feed_open;
            if let Some(action) = action {
                self.last_agent_action = Some(action);
            }
        } else {
            self.last_agent_banner_rect = None;
        }

        // Lifecycle confirmation dialogs render above everything with Cancel focused by default.
        self.dialog.show(ctx, &mut intents);
        if !self.dialog.is_open() && self.handoff_confirm_open {
            self.show_handoff_confirm(ctx, state, &mut intents);
        }

        intents
    }

    fn show_handoff_confirm(
        &mut self,
        ctx: &Context,
        state: &WorkToolbarState,
        intents: &mut Vec<WorkIntent>,
    ) {
        if !state.can_handoff {
            self.handoff_confirm_open = false;
            self.focus_handoff_cancel = false;
            return;
        }
        let focus_cancel = std::mem::take(&mut self.focus_handoff_cancel);
        let screen = ctx.content_rect();
        let margin = crate::ui::DIALOG_MARGIN;
        let inner_width = (screen.width() - 2.0 * (margin + space::M)).clamp(240.0, 480.0);
        let (title, body, confirm_label) = if state.role == WorkRole::Control {
            (
                tr("Hand off control"),
                tr(
                    "Release control of this workstation? Another permitted device can then resume control. Your apps keep running on the PC.",
                ),
                tr("Hand off control"),
            )
        } else {
            (
                tr("Continue here"),
                tr(
                    "Take control of this workstation on this device? Input from the previous controller will stop.",
                ),
                tr("Continue here"),
            )
        };
        let mut cancelled = false;
        let mut confirmed = false;

        let modal = egui::Modal::new(Id::unique(TOOLBAR_HANDOFF_MODAL_ID))
            .backdrop_color(t::COLOR_PAGE_DIM)
            .frame(Frame::new().inner_margin(Margin::ZERO))
            .show(ctx, |ui| {
                let place = ui.painter().add(Shape::Noop);
                let rect = Frame::new()
                    .inner_margin(Margin::same(margin as i8))
                    .show(ui, |ui| {
                        ui.set_width(inner_width);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = space::S;
                            let (area, _) = ui.allocate_exact_size(
                                egui::Vec2::splat(text::TITLE),
                                Sense::hover(),
                            );
                            crate::ui::icons::paint(ui.painter(), Icon::Link, area, *ACCENT_TEXT);
                            ui.add(
                                Label::new(
                                    RichText::new(title)
                                        .font(theme::bold(text::TITLE))
                                        .color(*ON_SURFACE),
                                )
                                .wrap(),
                            );
                        });
                        ui.add_space(space::S);
                        ui.add(
                            Label::new(
                                RichText::new(body)
                                    .font(regular(text::BODY))
                                    .color(*ON_SURFACE),
                            )
                            .wrap(),
                        );
                        ui.add_space(space::L);
                        ui.separator();
                        ui.add_space(space::M);
                        let size = Size {
                            height: t::SIZE_TOUCH_MIN,
                            radius: theme::radius::CONTROL,
                            ..Size::CONTROL
                        };
                        ui.allocate_ui_with_layout(
                            vec2(ui.available_width(), size.height),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = space::S;
                                let confirm = button_with(
                                    ui,
                                    Some(Id::unique(TOOLBAR_HANDOFF_CONFIRM_ID)),
                                    None,
                                    confirm_label,
                                    None,
                                    Tone::Primary,
                                    size,
                                );
                                confirmed = confirm.clicked();
                                let cancel = button_with(
                                    ui,
                                    Some(Id::unique(TOOLBAR_HANDOFF_CANCEL_ID)),
                                    None,
                                    tr("Cancel"),
                                    None,
                                    Tone::Quiet,
                                    size,
                                );
                                cancelled = cancel.clicked();
                                if focus_cancel {
                                    cancel.request_focus();
                                    cancel.scroll_to_me(None);
                                }
                            },
                        );
                    })
                    .response
                    .rect;
                let (fill, rim, stroke_w) = if high_contrast() {
                    (*SURFACE_LOWEST, *OUTLINE, 2.0)
                } else {
                    (*SURFACE_LOW, *OUTLINE_VARIANT, 1.0)
                };
                ui.painter().set(
                    place,
                    Shape::Vec(vec![
                        Shape::rect_filled(rect, t::RADIUS_PANEL, fill),
                        Shape::rect_stroke(
                            rect,
                            t::RADIUS_PANEL,
                            Stroke::new(stroke_w, rim),
                            StrokeKind::Inside,
                        ),
                    ]),
                );
            });

        if confirmed {
            self.handoff_confirm_open = false;
            intents.push(WorkIntent::Handoff);
        } else if cancelled || modal.should_close() {
            self.handoff_confirm_open = false;
        }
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

                // 2. Presentation mode & display switcher (role + capability gated).
                let controller_active = state.can_control && state.role == WorkRole::Control;
                let desktop_selected = matches!(state.presentation, PresentationMode::Desktop);
                let can_desktop = controller_active && state.desktop_presentation;
                let desktop_btn = compact_button_enabled(
                    ui,
                    Id::unique(TOOLBAR_MODE_DESKTOP_ID),
                    Some(Icon::Monitor),
                    tr("Desktop"),
                    if desktop_selected {
                        Tone::Selected
                    } else {
                        Tone::Quiet
                    },
                    can_desktop || desktop_selected,
                );
                if desktop_btn.clicked() && can_desktop && !desktop_selected {
                    self.last_activity_secs = Some(now);
                    let non_self: Vec<&WorkMember> =
                        state.viewers.iter().filter(|v| !v.is_self).collect();
                    if !non_self.is_empty() {
                        self.dialog.open(WorkDialog::ConfirmDesktopSharing {
                            expected_generation: state.generation,
                            expected_revision: state.revision,
                            target: PresentationMode::Desktop,
                            viewer_visit_ids: non_self.iter().map(|v| v.visit_id).collect(),
                            viewer_count: non_self.len(),
                            viewer_names: non_self.iter().map(|v| v.device.clone()).collect(),
                        });
                    } else {
                        intents.push(WorkIntent::SwitchPresentation(PresentationMode::Desktop));
                    }
                }

                let apps_selected = matches!(state.presentation, PresentationMode::AppWindows);
                let can_apps = controller_active && state.multi_app;
                let apps_btn = compact_button_enabled(
                    ui,
                    Id::unique(TOOLBAR_MODE_APPS_ID),
                    Some(Icon::App),
                    tr("App windows"),
                    if apps_selected {
                        Tone::Selected
                    } else {
                        Tone::Quiet
                    },
                    can_apps || apps_selected,
                );
                if apps_btn.clicked() && can_apps && !apps_selected {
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
                            trf("Display {}", &[&(idx + 1).to_string()])
                        } else {
                            disp.label.clone()
                        };
                        let btn = compact_button_enabled(
                            ui,
                            Id::unique(("work-toolbar-display", disp.id)),
                            None,
                            &label,
                            if active { Tone::Selected } else { Tone::Quiet },
                            can_desktop || active,
                        );
                        if btn.clicked() && can_desktop {
                            self.last_activity_secs = Some(now);
                            let target = PresentationMode::SingleMonitor {
                                display_id: disp.id,
                            };
                            let non_self: Vec<&WorkMember> =
                                state.viewers.iter().filter(|v| !v.is_self).collect();
                            if !non_self.is_empty()
                                && matches!(state.presentation, PresentationMode::AppWindows)
                            {
                                self.dialog.open(WorkDialog::ConfirmDesktopSharing {
                                    expected_generation: state.generation,
                                    expected_revision: state.revision,
                                    target,
                                    viewer_visit_ids: non_self.iter().map(|v| v.visit_id).collect(),
                                    viewer_count: non_self.len(),
                                    viewer_names: non_self
                                        .iter()
                                        .map(|v| v.device.clone())
                                        .collect(),
                                });
                            } else {
                                intents.push(WorkIntent::SelectActiveDisplay {
                                    display_id: disp.id,
                                });
                            }
                        }
                    }
                }

                bar_divider(ui);

                // 3. Live audio, mic, sharing, recording & quick access (Files / Clipboard).
                if state.sharing_active {
                    status_pill(ui, *MOON, *ON_MOON, tr("Sharing"));
                }
                if state.recording_active {
                    status_pill(ui, *ERROR_CONTAINER, *ON_ERROR_CONTAINER, tr("Recording"));
                }
                if state.playback_active {
                    status_pill(ui, *SURFACE_HIGH, *ON_SURFACE, tr("Audio"));
                }
                if state.mic_active && state.can_control {
                    let mic_label = if state.mic_muted {
                        tr("Unmute mic")
                    } else {
                        tr("Mute mic")
                    };
                    let mic_btn = compact_button(
                        ui,
                        Id::unique(TOOLBAR_MIC_MUTE_ID),
                        Some(Icon::Mic),
                        mic_label,
                        if state.mic_muted {
                            Tone::Selected
                        } else {
                            Tone::Quiet
                        },
                    );
                    if mic_btn.clicked() {
                        self.last_activity_secs = Some(now);
                        intents.push(WorkIntent::ToggleMicrophoneMute);
                    }
                }

                let files_label = if state.active_transfers > 0 {
                    trf("Files ({})", &[&state.active_transfers.to_string()])
                } else {
                    tr("Files").to_owned()
                };
                let files_btn = compact_button(
                    ui,
                    Id::unique(TOOLBAR_FILES_ID),
                    Some(Icon::Folder),
                    &files_label,
                    if state.active_transfers > 0 {
                        Tone::Selected
                    } else {
                        Tone::Quiet
                    },
                );
                if files_btn.clicked() {
                    self.last_activity_secs = Some(now);
                    intents.push(WorkIntent::OpenWorkTab(WorkTab::Files));
                }

                let clip_btn = compact_button(
                    ui,
                    Id::unique(TOOLBAR_CLIPBOARD_ID),
                    Some(Icon::Link),
                    if state.clipboard_active {
                        tr("Clipboard · On")
                    } else {
                        tr("Clipboard")
                    },
                    if state.clipboard_active {
                        Tone::Selected
                    } else {
                        Tone::Quiet
                    },
                );
                if clip_btn.clicked() {
                    self.last_activity_secs = Some(now);
                    intents.push(WorkIntent::OpenWorkTab(WorkTab::Devices));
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
                        if state.role == WorkRole::Control {
                            tr("Hand off control")
                        } else {
                            tr("Continue here")
                        },
                        Tone::Quiet,
                    );
                    if handoff.clicked() {
                        self.last_activity_secs = Some(now);
                        self.handoff_confirm_open = true;
                        self.focus_handoff_cancel = true;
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
                        RichText::new(tr(&viewer.since_label))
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
            Id::unique(TOOLBAR_MIC_MUTE_ID),
            Id::unique(TOOLBAR_FILES_ID),
            Id::unique(TOOLBAR_CLIPBOARD_ID),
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
    compact_button_enabled(ui, id, icon, label, tone, true)
}

fn compact_button_enabled(
    ui: &mut Ui,
    id: Id,
    icon: Option<Icon>,
    label: &str,
    tone: Tone,
    enabled: bool,
) -> egui::Response {
    // V2: enforce full 48dp minimum interactive hit target while preserving compact horizontal silhouette.
    let size = Size {
        height: t::SIZE_TOUCH_MIN,
        pad: 10.0,
        radius: theme::radius::CONTROL,
        font: text::LABEL,
    };
    ui.add_enabled(enabled, |ui: &mut Ui| {
        button_with(ui, Some(id), icon, label, None, tone, size)
    })
}

fn status_pill(ui: &mut Ui, bg: Color32, fg: Color32, text_label: &str) {
    let fill = if high_contrast() { *SURFACE_LOWEST } else { bg };
    let ink = if high_contrast() {
        *ON_SURFACE
    } else {
        super::contrast_safe_ink(fill, fg)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(text_label.to_owned(), semibold(text::CAPTION), ink);
    let size = vec2(galley.size().x + 16.0, 26.0);
    let (id, rect) = ui.allocate_space(size);
    let resp = ui.interact(rect, id, Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text_label));
    ui.painter().rect_filled(rect, 13.0, fill);
    ui.painter().rect_stroke(
        rect,
        13.0,
        Stroke::new(
            if high_contrast() { 1.5 } else { 1.0 },
            if high_contrast() {
                *OUTLINE
            } else {
                *OUTLINE_VARIANT
            },
        ),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, ink);
    focus_ring(ui, rect, &resp, 13);
}

fn status_dot(ui: &mut Ui, color: Color32, accessible_label: &str) {
    let (rect, resp) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, accessible_label));
    ui.painter().circle_filled(rect.center(), 4.5, color);
}

#[cfg(test)]
mod agent_hud_tests {
    use super::*;
    use rubylight_native_api::mcp_ipc::{
        AgentActionEntry, AgentActionOutcome, AgentHudSnapshot, AgentState, DEFAULT_PANIC_HOTKEY,
    };

    #[test]
    fn agent_banner_stays_visible_when_toolbar_auto_hides_and_hit_tests_only_badge() {
        let ctx = Context::default();
        theme::own_look(theme::Look::Night);
        theme::apply(&ctx);
        theme::set_over_video(&ctx, true);

        let mut toolbar = WorkToolbar::default();
        toolbar.reveal(0.0);
        let state = WorkToolbarState {
            agent_hud: Some(AgentHudSnapshot {
                enabled: true,
                active: true,
                paused: false,
                state: AgentState::Active,
                takeover_hotkey: DEFAULT_PANIC_HOTKEY.to_owned(),
                cooldown_remaining_ms: 0,
                recent_actions: vec![AgentActionEntry {
                    timestamp_ms: 1000,
                    tool: "mouse_click".to_owned(),
                    summary: "left click".to_owned(),
                    outcome: AgentActionOutcome::Allowed,
                }],
            }),
            ..WorkToolbarState::default()
        };

        // Run past DEFAULT_AUTO_HIDE_SECS without focus on the toolbar so it collapses.
        let mut out_shapes = Vec::new();
        for time in [0.0, 10.0, 10.1] {
            if time == 10.0 {
                ctx.memory_mut(|m| m.surrender_focus(Id::unique(TOOLBAR_RELEASE_INPUT_ID)));
            }
            let mut out = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(1280.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let _ = toolbar.show(ui.ctx(), &state);
                },
            );
            out.textures_delta.clear();
            out_shapes = out.shapes;
        }
        assert!(
            !toolbar.is_expanded(10.1),
            "toolbar must collapse after auto-hide timeout"
        );
        let badge_rect = toolbar
            .last_agent_banner_rect
            .expect("agent badge must remain rendered while collapsed");
        assert!(
            toolbar.hit_test_point(badge_rect.center()),
            "clickable badge must hit-test true"
        );
        assert!(
            !toolbar.hit_test_point(egui::pos2(1.0, 360.0)),
            "2 px perimeter border must NOT intercept stream pointer input"
        );

        let mut saw_blur = false;
        let mut saw_label = false;
        fn walk(shape: &Shape, saw_blur: &mut bool, saw_label: &mut bool) {
            match shape {
                Shape::Vec(v) => v.iter().for_each(|s| walk(s, saw_blur, saw_label)),
                Shape::Rect(r) if r.blur_width > 0.0 => *saw_blur = true,
                Shape::Text(t) if t.galley.text().contains("AI AGENT ACTIVE") => *saw_label = true,
                _ => {}
            }
        }
        out_shapes
            .iter()
            .for_each(|c| walk(&c.shape, &mut saw_blur, &mut saw_label));
        assert!(saw_label, "AI AGENT ACTIVE badge must stay visible");
        assert!(!saw_blur, "Work toolbar agent HUD must be zero-blur");

        // Clicking Pause through WorkToolbar records PauseAgent on take_agent_action().
        let pause_pos = ctx
            .read_response(Id::unique("agent-banner-pause"))
            .unwrap()
            .rect
            .center();
        for events in [
            vec![
                egui::Event::PointerMoved(pause_pos),
                egui::Event::PointerButton {
                    pos: pause_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
            vec![egui::Event::PointerButton {
                pos: pause_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        ] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    time: Some(10.2),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(1280.0, 720.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = toolbar.show(ui.ctx(), &state);
                },
            );
            out.textures_delta.clear();
        }
        assert_eq!(
            toolbar.take_agent_action(),
            Some(crate::ui::stream_hud::AgentBannerAction::PauseAgent)
        );
        theme::own_palette();
    }
}
