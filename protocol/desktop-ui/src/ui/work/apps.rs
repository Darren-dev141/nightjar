//! Work Applications sub-view: search, pin, launch approved apps, create client shortcuts,
//! explicit app transfer/handoff confirmation, workstation-scoped Task Manager (PID + start-time
//! verified), and grant-gated Integrated Terminal launcher.

use egui::{Id, Label, Margin, RichText, Ui, vec2};

use crate::strings::{tr, trf};
use crate::theme::{
    ERROR, MOON, OK, ON_MOON, ON_SURFACE, ON_SURFACE_VARIANT, SURFACE_HIGH, WARN, regular,
    semibold, space, text,
};
use crate::ui::Icon;
use crate::ui::design_tokens as t;
use crate::ui::widgets::Tone;

use super::dialogs::WorkDialog;
use super::model::{
    AppHandoffPolicy, AppLaunchState, WorkAppEntry, WorkHostState, WorkIntent, WorkProcessKind,
};
use super::{WorkUiState, badge, grant_locked_banner, section_heading, work_button, work_card};

pub const APP_SEARCH_ID: &str = "work-apps-search";
pub const OPEN_TERMINAL_ID: &str = "work-apps-open-terminal";

pub fn show(
    state: &mut WorkUiState,
    ui: &mut Ui,
    work: &WorkHostState,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    show_apps_card(state, ui, work, tv, intents);
    ui.add_space(space::M);
    show_task_manager_card(ui, work, tv, intents);
    ui.add_space(space::M);
    show_terminal_card(ui, work, tv, intents);
}

fn show_apps_card(
    state: &mut WorkUiState,
    ui: &mut Ui,
    work: &WorkHostState,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("Approved applications"),
            Some(tr(
                "Opens a separate instance by default. Supported apps offer explicit document handoff without silently closing work on the PC.",
            )),
        );
        ui.add_space(space::S);

        let search_edit = egui::TextEdit::singleline(&mut state.app_search)
            .id(Id::unique(APP_SEARCH_ID))
            .hint_text(tr("Search approved applications"))
            .desired_width(f32::INFINITY)
            .min_size(vec2(180.0, t::SIZE_TOUCH_MIN))
            .margin(Margin::symmetric(12, 8));
        ui.add(search_edit);

        let query = state.app_search.trim().to_ascii_lowercase();
        let mut filtered: Vec<&WorkAppEntry> = work
            .apps
            .iter()
            .filter(|app| {
                query.is_empty()
                    || app.name.to_ascii_lowercase().contains(&query)
                    || app.category.to_ascii_lowercase().contains(&query)
            })
            .collect();
        // Pinned apps appear first while preserving relative order.
        filtered.sort_by_key(|app| !app.pinned);

        ui.add_space(space::M);
        if filtered.is_empty() {
            ui.label(
                RichText::new(tr("No matching approved applications."))
                    .font(regular(text::LABEL))
                    .color(*ON_SURFACE_VARIANT),
            );
            return;
        }

        let can_control = work.grants.can_control();
        for (idx, app) in filtered.iter().enumerate() {
            if idx > 0 {
                ui.add_space(space::S);
                ui.separator();
                ui.add_space(space::S);
            }
            show_app_row(state, ui, app, can_control, tv, intents);
        }
    });
}

fn show_app_row(
    state: &mut WorkUiState,
    ui: &mut Ui,
    app: &WorkAppEntry,
    can_control: bool,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
        ui.label(
            RichText::new(&app.name)
                .font(semibold(text::CARD_TITLE))
                .color(*ON_SURFACE),
        );
        if !app.category.is_empty() {
            badge(ui, &app.category, *SURFACE_HIGH, *ON_SURFACE_VARIANT);
        }
        let (state_text, bg, fg) = match app.state {
            AppLaunchState::Running => (tr("Running"), *OK, *ON_MOON),
            AppLaunchState::Preparing => (tr("Starting"), *MOON, *ON_MOON),
            AppLaunchState::Closed => (tr("Closed"), *SURFACE_HIGH, *ON_SURFACE_VARIANT),
            AppLaunchState::Uncertain => (tr("Uncertain"), *WARN, *ON_MOON),
        };
        badge(ui, state_text, bg, fg);
        if app.pinned {
            badge(ui, tr("Pinned"), *MOON, *ON_MOON);
        }
    });

    if let AppHandoffPolicy::RefusedSingleInstance { reason } = &app.handoff {
        ui.add_space(space::XS);
        ui.add(
            Label::new(
                RichText::new(trf("Single-instance launch refused: {}", &[reason]))
                    .font(regular(text::LABEL))
                    .color(*ERROR),
            )
            .wrap(),
        );
    }

    ui.add_space(space::XS);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
        let refused = matches!(app.handoff, AppHandoffPolicy::RefusedSingleInstance { .. });

        let launch_label = if matches!(app.handoff, AppHandoffPolicy::DocumentHandoff { .. }) {
            tr("New instance")
        } else {
            tr("Launch")
        };
        let launch = work_button(
            ui,
            Id::unique(("work-app-launch", app.app_id)),
            Some(Icon::Play),
            launch_label,
            Tone::Primary,
            can_control && !refused,
            tv,
        );
        if launch.clicked() && can_control && !refused {
            intents.push(WorkIntent::LaunchApp { app_id: app.app_id });
        }

        if let AppHandoffPolicy::DocumentHandoff {
            open_on_pc,
            document_hint,
            affects_original,
        } = &app.handoff
        {
            let transfer_label = if *open_on_pc {
                tr("Transfer from PC…")
            } else {
                tr("Transfer…")
            };
            let transfer = work_button(
                ui,
                Id::unique(("work-app-transfer", app.app_id)),
                Some(Icon::Link),
                transfer_label,
                Tone::Quiet,
                can_control,
                tv,
            );
            if transfer.clicked() && can_control {
                state.dialog.open(WorkDialog::AppTransfer {
                    app_id: app.app_id,
                    app_name: app.name.clone(),
                    document_hint: document_hint.clone(),
                    affects_original: affects_original.clone(),
                    close_original_after_verify: false,
                });
            }
        }

        if app.state == AppLaunchState::Running && can_control {
            let close = work_button(
                ui,
                Id::unique(("work-app-close", app.app_id)),
                Some(Icon::Close),
                tr("Close window"),
                Tone::Quiet,
                true,
                tv,
            );
            if close.clicked() {
                intents.push(WorkIntent::CloseAppWindow { app_id: app.app_id });
            }
        }

        let pin = work_button(
            ui,
            Id::unique(("work-app-pin", app.app_id)),
            Some(if app.pinned { Icon::StarOn } else { Icon::Star }),
            if app.pinned { tr("Unpin") } else { tr("Pin") },
            Tone::Quiet,
            true,
            tv,
        );
        if pin.clicked() {
            intents.push(WorkIntent::TogglePinApp {
                app_id: app.app_id,
                pinned: !app.pinned,
            });
        }

        if app.can_create_shortcut {
            let shortcut = work_button(
                ui,
                Id::unique(("work-app-shortcut", app.app_id)),
                Some(Icon::Plus),
                tr("Create shortcut"),
                Tone::Quiet,
                !refused,
                tv,
            );
            if shortcut.clicked() && !refused {
                intents.push(WorkIntent::CreateAppShortcut { app_id: app.app_id });
            }
        }
    });
}

fn show_task_manager_card(
    ui: &mut Ui,
    work: &WorkHostState,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("Workstation Task Manager"),
            Some(tr(
                "Scoped strictly to this workstation session. Every action verifies PID and start time.",
            )),
        );
        ui.add_space(space::S);

        if work.processes.is_empty() {
            ui.label(
                RichText::new(tr("No workstation processes reported."))
                    .font(regular(text::LABEL))
                    .color(*ON_SURFACE_VARIANT),
            );
            return;
        }

        let can_control = work.grants.can_control();
        for (idx, proc_entry) in work.processes.iter().enumerate() {
            if idx > 0 {
                ui.add_space(space::XS);
                ui.separator();
                ui.add_space(space::XS);
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
                ui.label(
                    RichText::new(&proc_entry.label)
                        .font(semibold(text::LABEL))
                        .color(*ON_SURFACE),
                );
                let kind_label = match proc_entry.kind {
                    WorkProcessKind::App => tr("App"),
                    WorkProcessKind::Worker => tr("Worker"),
                };
                badge(ui, kind_label, *SURFACE_HIGH, *ON_SURFACE_VARIANT);
                ui.label(
                    RichText::new(format!(
                        "PID {} · {:.1}% CPU · {} MiB",
                        proc_entry.pid, proc_entry.cpu_pct, proc_entry.memory_mib
                    ))
                    .font(regular(text::CAPTION))
                    .color(*ON_SURFACE_VARIANT),
                );

                // Never allow terminating the pinned worker or unverified/zero PIDs.
                let terminable = can_control
                    && proc_entry.can_terminate
                    && proc_entry.kind == WorkProcessKind::App
                    && proc_entry.pid != 0
                    && proc_entry.created_unix_ms != 0;
                if proc_entry.kind == WorkProcessKind::App {
                    let end_btn = work_button(
                        ui,
                        Id::unique((
                            "work-proc-terminate",
                            proc_entry.pid,
                            proc_entry.created_unix_ms,
                        )),
                        Some(Icon::Stop),
                        tr("End process"),
                        Tone::Danger,
                        terminable,
                        tv,
                    );
                    if end_btn.clicked() && terminable {
                        intents.push(WorkIntent::TerminateProcess {
                            pid: proc_entry.pid,
                            created_unix_ms: proc_entry.created_unix_ms,
                        });
                    }
                }
            });
        }
    });
}

fn show_terminal_card(ui: &mut Ui, work: &WorkHostState, tv: bool, intents: &mut Vec<WorkIntent>) {
    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("Integrated Terminal"),
            Some(tr(
                "Runs as the workstation user inside the isolated session, never as the host service.",
            )),
        );
        ui.add_space(space::S);

        // Strictly hidden/disabled unless both control and separate terminal grant are active.
        if !work.grants.can_open_terminal() {
            grant_locked_banner(
                ui,
                tr(
                    "Integrated Terminal is hidden until the PC owner enables the separate Terminal grant for this device.",
                ),
            );
            return;
        }

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
            if work.terminal.running {
                badge(ui, tr("Terminal running"), *OK, *ON_MOON);
            }
            let open = work_button(
                ui,
                Id::unique(OPEN_TERMINAL_ID),
                Some(Icon::Terminal),
                if work.terminal.running {
                    tr("Focus workstation terminal")
                } else {
                    tr("Open workstation terminal")
                },
                Tone::Primary,
                true,
                tv,
            );
            if open.clicked() {
                intents.push(WorkIntent::OpenTerminal);
            }
        });
        if let Some(note) = work.terminal.note.as_deref().filter(|s| !s.is_empty()) {
            ui.add_space(space::XS);
            ui.label(
                RichText::new(note)
                    .font(regular(text::CAPTION))
                    .color(*ON_SURFACE_VARIANT),
            );
        }
    });
}
