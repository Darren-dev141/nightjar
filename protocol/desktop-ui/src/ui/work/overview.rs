//! Work Overview sub-view: PC readiness summary, controller & viewer roster, auth/approval
//! notices, explicit Start/Resume/Watch/Continue here actions, recent workspaces, and the live
//! `WorkspacePanel`.
//!
//! Viewing or restoring this tab never auto-starts a stream.

use egui::{Id, Label, Margin, RichText, Ui, vec2};
use nightjar_policy::workstation::panel::{State as PanelState, WorkspaceUi};
use rubylight_native_api::workspace::Template;

use crate::hosts::Host;
use crate::strings::{tr, trf};
use crate::theme::{
    ACCENT_TEXT, ERROR, MOON, OK, ON_MOON, ON_SURFACE, ON_SURFACE_VARIANT, SURFACE_HIGH, WARN,
    bold, regular, semibold, space, text,
};
use crate::ui::Icon;
use crate::ui::design_tokens as t;
use crate::ui::widgets::Tone;

use super::dialogs::WorkDialog;
use super::model::{WorkHostState, WorkIntent, WorkSessionPhase};
use super::{WorkUiState, badge, section_heading, work_button, work_card};

pub const ACTION_START_ID: &str = "work-action-start";
pub const ACTION_RESUME_ID: &str = "work-action-resume";
pub const ACTION_WATCH_ID: &str = "work-action-watch";
pub const ACTION_HANDOFF_ID: &str = "work-action-handoff";
pub const ACTION_DISCONNECT_ID: &str = "work-action-disconnect";
pub const ACTION_RESTART_ID: &str = "work-action-restart";
pub const ACTION_END_ID: &str = "work-action-end";
pub const ACTION_REFRESH_ID: &str = "work-action-refresh";
pub const INVITE_INPUT_ID: &str = "work-overview-invite-input";
pub const INVITE_SUBMIT_ID: &str = "work-overview-invite-submit";

pub fn show(
    state: &mut WorkUiState,
    ui: &mut Ui,
    pc: &Host,
    work: &WorkHostState,
    workspace_panel: &mut crate::workspaces::WorkspacePanel,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    show_readiness_and_actions(state, ui, work, tv, intents);
    ui.add_space(space::M);
    show_members_card(state, ui, work, tv, intents);
    ui.add_space(space::M);
    show_recent_workspaces_card(ui, work, tv, intents);

    // Integrate the controller-bound WorkspacePanel cleanly when attached.
    let connection = pc
        .native
        .workspace
        .as_deref()
        .map(|session| session as &dyn WorkspaceUi);
    if connection.is_some() {
        ui.add_space(space::M);
        workspace_panel.show_on_page(ui, connection, |ui, panel_state| {
            if matches!(panel_state, PanelState::Ready | PanelState::Saving) {
                badge(ui, tr("Workspaces synced"), *OK, *ON_MOON);
                ui.add_space(space::S);
            }
        });
    } else {
        workspace_panel.show_bound(ui, None);
    }
}

fn show_readiness_and_actions(
    state: &mut WorkUiState,
    ui: &mut Ui,
    work: &WorkHostState,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    work_card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
            let (phase_label, phase_bg, phase_fg) = phase_badge(work.phase);
            badge(ui, tr(phase_label), phase_bg, phase_fg);
            if work.readiness.isolation_verified {
                badge(ui, tr("Isolation verified"), *OK, *ON_MOON);
            } else {
                badge(ui, tr("Isolation unverified"), *WARN, *ON_MOON);
            }
            if work.grants.wan {
                badge(ui, tr("WAN granted"), *SURFACE_HIGH, *ON_SURFACE);
            }
        });

        ui.add_space(space::S);
        let summary = if work.readiness.summary.is_empty() {
            default_phase_summary(work.phase)
        } else {
            work.readiness.summary.as_str()
        };
        ui.add(
            Label::new(
                RichText::new(summary)
                    .font(bold(text::TITLE))
                    .color(*ON_SURFACE),
            )
            .wrap(),
        );

        let meta_parts: Vec<&str> = [
            work.readiness.windows_edition.as_str(),
            work.readiness.session_provider.as_str(),
            work.readiness.encoder.as_str(),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
        if !meta_parts.is_empty() {
            ui.add_space(space::XS);
            ui.add(
                Label::new(
                    RichText::new(meta_parts.join(" · "))
                        .font(regular(text::LABEL))
                        .color(*ON_SURFACE_VARIANT),
                )
                .wrap(),
            );
        }

        if let Some(notice) = work.status_notice.as_deref().filter(|s| !s.is_empty()) {
            ui.add_space(space::S);
            ui.add(
                Label::new(
                    RichText::new(notice)
                        .font(semibold(text::LABEL))
                        .color(*ACCENT_TEXT),
                )
                .wrap(),
            );
        }

        // Local auth / host approval notices before starting.
        if work.grants.local_auth_required {
            ui.add_space(space::S);
            ui.add(
                Label::new(
                    RichText::new(tr("Local biometric or PIN verification on this device is required before attaching."))
                        .font(regular(text::LABEL))
                        .color(*WARN),
                )
                .wrap(),
            );
        }
        if work.grants.approval_required {
            ui.add_space(space::XS);
            ui.add(
                Label::new(
                    RichText::new(tr("Local approval on the PC is required before starting, resuming, or taking control."))
                        .font(regular(text::LABEL))
                        .color(*WARN),
                )
                .wrap(),
            );
        }

        if !work.readiness.checks.is_empty() {
            ui.add_space(space::S);
            for check in &work.readiness.checks {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = space::S;
                    let (mark, color) = if check.ready {
                        ("●", *OK)
                    } else {
                        ("▲", *ERROR)
                    };
                    ui.label(RichText::new(mark).font(semibold(text::LABEL)).color(color));
                    ui.label(
                        RichText::new(&check.label)
                            .font(semibold(text::LABEL))
                            .color(*ON_SURFACE),
                    );
                    if let Some(detail) = check.detail.as_deref().filter(|s| !s.is_empty()) {
                        ui.label(
                            RichText::new(detail)
                                .font(regular(text::CAPTION))
                                .color(*ON_SURFACE_VARIANT),
                        );
                    }
                });
            }
        }

        if let Some(next_step) = work
            .readiness
            .next_step
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            ui.add_space(space::S);
            ui.add(
                Label::new(
                    RichText::new(trf("Next step: {}", &[&next_step]))
                        .font(regular(text::LABEL))
                        .color(*ON_SURFACE_VARIANT),
                )
                .wrap(),
            );
        }

        ui.add_space(space::M);
        ui.separator();
        ui.add_space(space::M);

        // Primary session actions: explicit user click/Enter only (never auto-triggered).
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(space::S, space::S);

            match work.phase {
                WorkSessionPhase::Idle | WorkSessionPhase::Ended => {
                    if work.grants.can_control() {
                        let start = work_button(
                            ui,
                            Id::unique(ACTION_START_ID),
                            Some(Icon::Play),
                            tr("Start"),
                            Tone::Primary,
                            work.readiness.ready,
                            tv,
                        );
                        if start.clicked() && work.readiness.ready {
                            intents.push(WorkIntent::Start);
                        }
                    } else if work.grants.can_watch() {
                        ui.label(
                            RichText::new(tr("Waiting for a controller to start a workstation session."))
                                .font(regular(text::LABEL))
                                .color(*ON_SURFACE_VARIANT),
                        );
                    }
                }
                WorkSessionPhase::Detached => {
                    if work.grants.can_control() {
                        let resume = work_button(
                            ui,
                            Id::unique(ACTION_RESUME_ID),
                            Some(Icon::Play),
                            tr("Resume"),
                            Tone::Primary,
                            work.readiness.ready,
                            tv,
                        );
                        if resume.clicked() && work.readiness.ready {
                            intents.push(WorkIntent::Resume);
                        }
                    }
                    if work.grants.can_watch() {
                        let watch = work_button(
                            ui,
                            Id::unique(ACTION_WATCH_ID),
                            Some(Icon::Eye),
                            tr("Watch"),
                            Tone::Quiet,
                            work.readiness.ready,
                            tv,
                        );
                        if watch.clicked() && work.readiness.ready {
                            intents.push(WorkIntent::Watch);
                        }
                    }
                }
                WorkSessionPhase::Active => {
                    if work.self_is_controller() {
                        let disconnect = work_button(
                            ui,
                            Id::unique(ACTION_DISCONNECT_ID),
                            Some(Icon::Unlink),
                            tr("Disconnect"),
                            Tone::Primary,
                            true,
                            tv,
                        )
                        .on_hover_text(tr("Leaves your workstation running on the PC."));
                        if disconnect.clicked() {
                            intents.push(WorkIntent::Disconnect);
                        }
                        let restart = work_button(
                            ui,
                            Id::unique(ACTION_RESTART_ID),
                            Some(Icon::Refresh),
                            tr("Restart workstation"),
                            Tone::Quiet,
                            true,
                            tv,
                        );
                        if restart.clicked() {
                            state.dialog.open(WorkDialog::RestartWorkstation {
                                expected_generation: work.generation,
                                expected_revision: work.revision,
                                affected_apps: work.running_app_names(),
                            });
                        }
                        let end = work_button(
                            ui,
                            Id::unique(ACTION_END_ID),
                            Some(Icon::Power),
                            tr("End workstation"),
                            Tone::Danger,
                            true,
                            tv,
                        );
                        if end.clicked() {
                            state.dialog.open(WorkDialog::EndWorkstation {
                                expected_generation: work.generation,
                                expected_revision: work.revision,
                                running_apps: work.running_app_names(),
                            });
                        }
                    } else {
                        if work.grants.can_control() {
                            let handoff = work_button(
                                ui,
                                Id::unique(ACTION_HANDOFF_ID),
                                Some(Icon::Link),
                                tr("Continue here"),
                                Tone::Primary,
                                work.readiness.ready,
                                tv,
                            );
                            if handoff.clicked() && work.readiness.ready {
                                intents.push(WorkIntent::Handoff);
                            }
                        }
                        if work.self_is_viewer() {
                            let disconnect = work_button(
                                ui,
                                Id::unique(ACTION_DISCONNECT_ID),
                                Some(Icon::Unlink),
                                tr("Disconnect"),
                                Tone::Quiet,
                                true,
                                tv,
                            );
                            if disconnect.clicked() {
                                intents.push(WorkIntent::Disconnect);
                            }
                        } else if work.grants.can_watch() {
                            let watch = work_button(
                                ui,
                                Id::unique(ACTION_WATCH_ID),
                                Some(Icon::Eye),
                                tr("Watch"),
                                if work.grants.can_control() {
                                    Tone::Quiet
                                } else {
                                    Tone::Primary
                                },
                                work.readiness.ready,
                                tv,
                            );
                            if watch.clicked() && work.readiness.ready {
                                intents.push(WorkIntent::Watch);
                            }
                        }
                    }
                }
                WorkSessionPhase::Checking | WorkSessionPhase::Starting => {
                    ui.label(
                        RichText::new(tr("Verifying workstation boundaries…"))
                            .font(regular(text::LABEL))
                            .color(*ON_SURFACE_VARIANT),
                    );
                }
                WorkSessionPhase::Blocked => {
                    ui.label(
                        RichText::new(tr("Delivery stopped because isolation or authorization changed. Check the PC before resuming."))
                            .font(regular(text::LABEL))
                            .color(*ERROR),
                    );
                }
            }

            let refresh = work_button(
                ui,
                Id::unique(ACTION_REFRESH_ID),
                Some(Icon::Refresh),
                tr("Refresh status"),
                Tone::Quiet,
                true,
                tv,
            );
            if refresh.clicked() {
                intents.push(WorkIntent::RefreshStatus);
            }
        });

        if work.self_is_controller() || work.self_is_viewer() {
            ui.add_space(space::XS);
            ui.label(
                RichText::new(tr(
                    "Disconnect leaves work running on the PC. End workstation signs out.",
                ))
                .font(regular(text::CAPTION))
                .color(*ON_SURFACE_VARIANT),
            );
        }
    });
}

fn show_members_card(
    state: &mut WorkUiState,
    ui: &mut Ui,
    work: &WorkHostState,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("Controller and audience"),
            Some(tr(
                "One remote input owner at a time. Additional authorized devices can watch read-only.",
            )),
        );
        ui.add_space(space::S);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            ui.label(
                RichText::new(tr("Controller:"))
                    .font(semibold(text::LABEL))
                    .color(*ON_SURFACE_VARIANT),
            );
            if let Some(controller) = &work.controller {
                let name = if controller.is_self {
                    trf("{} (this device)", &[&controller.device])
                } else {
                    controller.device.clone()
                };
                ui.label(
                    RichText::new(name)
                        .font(semibold(text::LABEL))
                        .color(*ON_SURFACE),
                );
                if !controller.since_label.is_empty() {
                    ui.label(
                        RichText::new(&controller.since_label)
                            .font(regular(text::CAPTION))
                            .color(*ON_SURFACE_VARIANT),
                    );
                }
            } else {
                ui.label(
                    RichText::new(tr("None attached"))
                        .font(regular(text::LABEL))
                        .color(*ON_SURFACE_VARIANT),
                );
            }
        });

        ui.add_space(space::S);
        ui.label(
            RichText::new(trf("Viewers ({})", &[&work.viewers.len().to_string()]))
                .font(semibold(text::LABEL))
                .color(*ON_SURFACE_VARIANT),
        );
        if work.viewers.is_empty() {
            ui.label(
                RichText::new(tr("No viewers attached."))
                    .font(regular(text::LABEL))
                    .color(*ON_SURFACE_VARIANT),
            );
        } else {
            for viewer in &work.viewers {
                ui.add_space(space::XS);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = space::S;
                    let label = if viewer.is_self {
                        trf("{} (this device)", &[&viewer.device])
                    } else {
                        viewer.device.clone()
                    };
                    ui.label(
                        RichText::new(label)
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
                    if work.grants.can_control()
                        && work.self_is_controller()
                        && !viewer.is_self
                        && viewer.visit_id != 0
                    {
                        let remove = work_button(
                            ui,
                            Id::unique(("work-overview-remove-viewer", viewer.visit_id)),
                            Some(Icon::Close),
                            tr("Remove"),
                            Tone::Danger,
                            true,
                            tv,
                        );
                        if remove.clicked() {
                            intents.push(WorkIntent::RemoveViewer {
                                visit_id: viewer.visit_id,
                            });
                        }
                    }
                });
            }
        }

        if work.grants.can_control() && work.self_is_controller() {
            ui.add_space(space::M);
            ui.separator();
            ui.add_space(space::S);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
                let edit = egui::TextEdit::singleline(&mut state.viewer_invite_input)
                    .id(Id::unique(INVITE_INPUT_ID))
                    .hint_text(tr("Paired device key to invite as viewer"))
                    .min_size(vec2(220.0, t::SIZE_TOUCH_MIN))
                    .margin(Margin::symmetric(10, 8));
                ui.add(edit);
                let trimmed = state.viewer_invite_input.trim();
                let invite = work_button(
                    ui,
                    Id::unique(INVITE_SUBMIT_ID),
                    Some(Icon::Plus),
                    tr("Invite viewer"),
                    Tone::Quiet,
                    !trimmed.is_empty(),
                    tv,
                );
                if invite.clicked() && !trimmed.is_empty() {
                    let device = trimmed.to_owned();
                    state.viewer_invite_input.clear();
                    intents.push(WorkIntent::InviteViewer { device });
                }
            });
        }
    });
}

fn show_recent_workspaces_card(
    ui: &mut Ui,
    work: &WorkHostState,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("Recent workspaces"),
            Some(tr(
                "Named arrangements of approved apps and displays. Restoring never runs without confirmation.",
            )),
        );
        ui.add_space(space::S);
        if work.recent_workspaces.is_empty() {
            ui.label(
                RichText::new(tr("No recent workspaces yet."))
                    .font(regular(text::LABEL))
                    .color(*ON_SURFACE_VARIANT),
            );
            return;
        }
        for ws in &work.recent_workspaces {
            ui.add_space(space::XS);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
                ui.label(
                    RichText::new(&ws.name)
                        .font(semibold(text::CARD_TITLE))
                        .color(*ON_SURFACE),
                );
                badge(
                    ui,
                    tr(template_label(ws.template)),
                    *SURFACE_HIGH,
                    *ON_SURFACE,
                );
                ui.label(
                    RichText::new(format!(
                        "{} {} · {} {}",
                        ws.apps,
                        tr("apps"),
                        ws.displays,
                        tr("displays")
                    ))
                    .font(regular(text::CAPTION))
                    .color(*ON_SURFACE_VARIANT),
                );
                if work.grants.can_control() {
                    let restore = work_button(
                        ui,
                        Id::unique(("work-overview-restore-ws", ws.key.as_str())),
                        Some(Icon::Play),
                        tr("Restore"),
                        Tone::Quiet,
                        work.readiness.ready,
                        tv,
                    );
                    if restore.clicked() && work.readiness.ready {
                        intents.push(WorkIntent::RestoreWorkspace {
                            key: ws.key.clone(),
                        });
                    }
                }
            });
        }
    });
}

fn phase_badge(phase: WorkSessionPhase) -> (&'static str, egui::Color32, egui::Color32) {
    match phase {
        WorkSessionPhase::Idle => ("Ready to start", *SURFACE_HIGH, *ON_SURFACE),
        WorkSessionPhase::Checking => ("Checking", *SURFACE_HIGH, *ON_SURFACE),
        WorkSessionPhase::Starting => ("Starting", *MOON, *ON_MOON),
        WorkSessionPhase::Active => ("Active", *OK, *ON_MOON),
        WorkSessionPhase::Detached => ("Running (detached)", *MOON, *ON_MOON),
        WorkSessionPhase::Blocked => ("Blocked", *ERROR, *ON_MOON),
        WorkSessionPhase::Ended => ("Ended", *SURFACE_HIGH, *ON_SURFACE_VARIANT),
    }
}

fn default_phase_summary(phase: WorkSessionPhase) -> &'static str {
    match phase {
        WorkSessionPhase::Idle => tr("Workstation ready to start"),
        WorkSessionPhase::Checking => tr("Checking workstation readiness"),
        WorkSessionPhase::Starting => tr("Starting workstation session"),
        WorkSessionPhase::Active => tr("Workstation session active"),
        WorkSessionPhase::Detached => tr("Workstation running in background"),
        WorkSessionPhase::Blocked => tr("Workstation paused for safety"),
        WorkSessionPhase::Ended => tr("Workstation session ended"),
    }
}

fn template_label(template: Template) -> &'static str {
    match template {
        Template::Development => "Development",
        Template::Office => "Office",
        Template::Creative => "Creative",
        Template::General => "General",
    }
}
