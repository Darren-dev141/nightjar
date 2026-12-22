//! The head of Work's page: what the workstation is doing, the PC's name, one line of facts, what has
//! to be known first, and the actions that fit the state. It stands above every section. Nothing here
//! starts a stream on its own.

use egui::{Id, Label, Ui};

use crate::hosts::Host;
use crate::strings::{en, tr, trf};
use crate::theme::{ACCENT_TEXT, ERROR, OK, ON_SURFACE, WARN, bold, regular, space, text};
use crate::ui::Icon;
use crate::ui::widgets::{self, Size, Tone};

use super::WorkUiState;
use super::dialogs::WorkDialog;
use super::model::{WorkHostState, WorkIntent, WorkSessionPhase};
use super::rows::{self, Act, Item, Line};

pub const ACTION_START_ID: &str = "work-action-start";
pub const ACTION_RESUME_ID: &str = "work-action-resume";
pub const ACTION_WATCH_ID: &str = "work-action-watch";
pub const ACTION_HANDOFF_ID: &str = "work-action-handoff";
pub const ACTION_DISCONNECT_ID: &str = "work-action-disconnect";
pub const ACTION_RESTART_ID: &str = "work-action-restart";
pub const ACTION_END_ID: &str = "work-action-end";
pub const ACTION_REFRESH_ID: &str = "work-action-refresh";
pub const ACTION_MORE_ID: &str = "work-action-more";

/// A head this narrow sets the PC's name smaller and gives its main action a line of its own.
const NARROW: f32 = 600.0;

/// Something the head offers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Do {
    Start,
    Resume,
    Handoff,
    Watch,
    Disconnect,
    End,
    Refresh,
    More,
}

pub(super) fn show(
    state: &mut WorkUiState,
    ui: &mut Ui,
    pc: &Host,
    work: &WorkHostState,
    intents: &mut Vec<WorkIntent>,
) {
    let narrow = ui.available_width() < NARROW;
    show_status(ui, pc, work);
    ui.add_space(space::XS);
    show_name(ui, pc.display_name(), narrow);
    let facts = facts(work);
    if !facts.is_empty() {
        ui.add_space(space::XS);
        rows::line_in(ui, &Line::facts(facts), regular(text::BODY));
    }
    let notes = notes(work);
    if !notes.is_empty() {
        ui.add_space(space::S);
        for note in &notes {
            ui.add_space(space::XS);
            rows::line_in(ui, note, regular(text::BODY));
        }
    }
    ui.add_space(space::XL);
    show_actions(state, ui, work, narrow, intents);
}

fn is_waiting(phase: WorkSessionPhase) -> bool {
    matches!(
        phase,
        WorkSessionPhase::Checking | WorkSessionPhase::Starting
    )
}

/// Nothing runs that could be joined or resumed.
fn is_idle(phase: WorkSessionPhase) -> bool {
    matches!(phase, WorkSessionPhase::Idle | WorkSessionPhase::Ended)
}

fn phase_words(phase: WorkSessionPhase) -> &'static str {
    match phase {
        WorkSessionPhase::Idle => en("Workstation ready to start"),
        WorkSessionPhase::Checking => en("Checking workstation readiness"),
        WorkSessionPhase::Starting => en("Starting workstation session"),
        WorkSessionPhase::Active => en("Workstation session active"),
        WorkSessionPhase::Detached => en("Workstation running in background"),
        WorkSessionPhase::Blocked => en("Workstation paused for safety"),
        WorkSessionPhase::Ended => en("Workstation ended · ready to start"),
    }
}

/// The host's own words for its state, or ours.
fn summary(work: &WorkHostState) -> &str {
    if work.readiness.summary.is_empty() {
        tr(phase_words(work.phase))
    } else {
        tr(&work.readiness.summary)
    }
}

fn show_status(ui: &mut Ui, pc: &Host, work: &WorkHostState) {
    if is_waiting(work.phase) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            widgets::spinner(ui, 7.0);
            rows::line_in(ui, &Line::plain(summary(work)), regular(text::BODY));
        });
        return;
    }
    let words = if is_idle(work.phase) {
        pc.path().map_or_else(
            || tr("Online").to_owned(),
            |path| trf("Online · {}", &[&tr(crate::ui::pcs::path_words(path))]),
        )
    } else {
        summary(work).to_owned()
    };
    let dot = match work.phase {
        WorkSessionPhase::Blocked => *ERROR,
        WorkSessionPhase::Active if !work.readiness.ready => *WARN,
        _ => *OK,
    };
    rows::line_in(ui, &Line::plain(words).dot(dot), regular(text::BODY));
}

/// The PC's name on at most two lines.
fn show_name(ui: &mut Ui, name: &str, narrow: bool) {
    let size = if narrow { text::HERO } else { text::DISPLAY };
    let mut job = egui::text::LayoutJob::single_section(
        name.to_owned(),
        egui::TextFormat::simple(bold(size), *ON_SURFACE),
    );
    job.wrap.max_width = ui.available_width();
    job.wrap.max_rows = 2;
    let galley = ui.painter().layout_job(job);
    let cut = galley.elided;
    let response = ui.add(Label::new(galley).selectable(false));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, name));
    if cut {
        let _ = response.on_hover_text(name);
    }
}

fn counted(count: usize, one: &'static str, many: &'static str) -> String {
    if count == 1 {
        tr(one).to_owned()
    } else {
        trf(many, &[&count.to_string()])
    }
}

/// One line of facts under the PC's name.
fn facts(work: &WorkHostState) -> String {
    match work.phase {
        WorkSessionPhase::Idle | WorkSessionPhase::Ended => summary(work).to_owned(),
        WorkSessionPhase::Checking | WorkSessionPhase::Starting => {
            tr("Verifying workstation boundaries…").to_owned()
        }
        WorkSessionPhase::Blocked => String::new(),
        WorkSessionPhase::Active | WorkSessionPhase::Detached => {
            let mut parts = Vec::new();
            let apps = work.running_app_names().len();
            if apps > 0 {
                parts.push(counted(apps, en("1 app"), en("{} apps")));
            }
            let displays = super::overview::display_count(work);
            if displays > 0 {
                parts.push(counted(displays, en("1 display"), en("{} displays")));
            }
            if let Some(controller) = work.controller.as_ref().filter(|c| !c.is_self) {
                parts.push(format!("{} {}", tr("Controller:"), controller.device));
            }
            parts.join(" · ")
        }
    }
}

/// What has to be known before going on.
fn notes(work: &WorkHostState) -> Vec<Line> {
    let mut notes = Vec::new();
    if work.phase == WorkSessionPhase::Blocked {
        notes.push(Line::bad(tr(
            "Delivery stopped because isolation or authorization changed. Check the PC before resuming.",
        )));
    }
    if let Some(notice) = work.status_notice.as_deref().filter(|s| !s.is_empty()) {
        notes.push(Line::plain(tr(notice)).ink(*ACCENT_TEXT));
    }
    let control = work.grants.can_control();
    if !control && !work.grants.can_watch() {
        notes.push(Line::facts(tr(
            "This device does not hold a Work view grant on this PC.",
        )));
    } else if !control && is_idle(work.phase) {
        notes.push(Line::facts(tr(
            "Waiting for a controller to start a workstation session.",
        )));
    } else if !control && work.phase == WorkSessionPhase::Detached {
        notes.push(Line::facts(tr(
            "Waiting for a controller to resume the workstation session.",
        )));
    }
    // Who is in already has been let in.
    let inside = work.phase == WorkSessionPhase::Active
        && (work.self_is_controller() || work.self_is_viewer());
    if !inside && !is_waiting(work.phase) {
        if work.grants.local_auth_required {
            notes.push(Line::warn(tr(
                "Local biometric or PIN verification on this device is required before attaching.",
            )));
        }
        if work.grants.approval_required {
            notes.push(Line::warn(tr(
                "Local approval on the PC is required before starting, resuming, or taking control.",
            )));
        }
    }
    let lost = work.phase == WorkSessionPhase::Blocked
        || (work.phase == WorkSessionPhase::Active && !work.readiness.ready);
    let next = work
        .readiness
        .next_step
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(tr)
        .or_else(|| {
            lost.then(|| {
                tr("Check Rubylight Console -> Workstations on the PC to verify isolation and grants.")
            })
        });
    if let Some(next) = next {
        notes.push(Line::facts(trf("Next step: {}", &[&next])));
    }
    notes
}

/// What can be done now, the main thing first.
fn offers(work: &WorkHostState) -> Vec<Do> {
    let control = work.grants.can_control();
    let mut offers = Vec::new();
    match work.phase {
        WorkSessionPhase::Idle | WorkSessionPhase::Ended if control => offers.push(Do::Start),
        WorkSessionPhase::Detached if control => offers.push(Do::Resume),
        WorkSessionPhase::Active if work.self_is_controller() => {
            return vec![Do::Disconnect, Do::End, Do::More];
        }
        WorkSessionPhase::Active if work.self_is_viewer() => offers.push(Do::Disconnect),
        WorkSessionPhase::Active => {
            if control {
                offers.push(Do::Handoff);
            }
            if work.grants.can_watch() {
                offers.push(Do::Watch);
            }
        }
        _ => {}
    }
    offers.push(Do::Refresh);
    offers
}

fn show_actions(
    state: &mut WorkUiState,
    ui: &mut Ui,
    work: &WorkHostState,
    narrow: bool,
    intents: &mut Vec<WorkIntent>,
) {
    let ready = work.readiness.ready;
    let offers = offers(work);
    let more = Id::unique(ACTION_MORE_ID);
    let main = |id: &'static str, words: &'static str| {
        Act::new(Id::unique(id), words)
            .tone(Tone::Primary)
            .size(Size::PLAY)
    };
    let other =
        |id: &'static str, words: &'static str| Act::new(Id::unique(id), words).size(Size::STAGE);
    let acts: Vec<Act<'_>> = offers
        .iter()
        .map(|offer| match offer {
            Do::Start => main(ACTION_START_ID, tr("Start")).icon(Icon::Play),
            Do::Resume => main(ACTION_RESUME_ID, tr("Resume")).icon(Icon::Play),
            Do::Handoff => main(ACTION_HANDOFF_ID, tr("Continue here")).enabled(ready),
            Do::Watch if work.grants.can_control() => other(ACTION_WATCH_ID, tr("Watch"))
                .icon(Icon::Eye)
                .enabled(ready),
            Do::Watch => main(ACTION_WATCH_ID, tr("Watch"))
                .icon(Icon::Eye)
                .enabled(ready),
            Do::Disconnect => other(ACTION_DISCONNECT_ID, tr("Disconnect"))
                .icon(Icon::Exit)
                .hint(tr("Leaves your workstation running on the PC.")),
            Do::End => other(ACTION_END_ID, tr("End workstation"))
                .icon(Icon::Power)
                .tone(Tone::Danger),
            Do::Refresh if offers.len() == 1 => {
                other(ACTION_REFRESH_ID, tr("Refresh status")).icon(Icon::Refresh)
            }
            Do::Refresh => Act::lone(
                Id::unique(ACTION_REFRESH_ID),
                Icon::Refresh,
                tr("Refresh status"),
            )
            .size(Size::STAGE),
            Do::More => Act::lone(more, Icon::Dots, tr("More")).size(Size::STAGE),
        })
        .collect();
    let used = rows::acts(ui, &acts, narrow).map(|n| offers[n]);
    match used {
        Some(Do::Start) => intents.push(WorkIntent::Start),
        Some(Do::Resume) => intents.push(WorkIntent::Resume),
        Some(Do::Handoff) => intents.push(WorkIntent::Handoff),
        Some(Do::Watch) => intents.push(WorkIntent::Watch),
        Some(Do::Disconnect) => intents.push(WorkIntent::Disconnect),
        Some(Do::Refresh) => intents.push(WorkIntent::RefreshStatus),
        Some(Do::End) => state.open_dialog(WorkDialog::EndWorkstation {
            expected_generation: work.generation,
            expected_revision: work.revision,
            running_apps: work.running_app_names(),
        }),
        Some(Do::More) | None => {}
    }
    if offers.contains(&Do::More) {
        let items = [
            Item {
                key: ACTION_RESTART_ID,
                icon: Icon::Power,
                words: tr("Restart workstation"),
            },
            Item {
                key: ACTION_REFRESH_ID,
                icon: Icon::Refresh,
                words: tr("Refresh status"),
            },
        ];
        match rows::menu(ui.ctx(), more, used == Some(Do::More), &items) {
            Some(0) => state.open_dialog(WorkDialog::RestartWorkstation {
                expected_generation: work.generation,
                expected_revision: work.revision,
                affected_apps: work.running_app_names(),
            }),
            Some(_) => intents.push(WorkIntent::RefreshStatus),
            None => {}
        }
    }
}
