//! The AI troubleshooting card under its switch: who asks, who has access and for how long, and
//! suggested settings to apply, decline or undo. What the assistant wrote stands in quotes.

use rubylight_native_api::mcp_ipc::assist::proposals::{Proposal, State};
use rubylight_native_api::mcp_ipc::assist::{AssistActivity, AssistGrant, AssistRight};

use super::*;

/// What to paste into an assistant's settings. Never a token: the assistant asks for access.
pub(super) const ASSIST_CONFIG_JSON: &str = r#"{"mcpServers":{"rubylight-troubleshoot":{"command":"rubylight-mcp","args":["--troubleshoot","--target","nightjar"]}}}"#;

/// Older answered suggestions stay out of the card.
const SHOWN: usize = 5;

fn state_name(state: State) -> &'static str {
    match state {
        State::Waiting => en("Suggested"),
        State::Applied => en("Applied"),
        State::Declined => en("Declined"),
        State::Undone => en("Undone"),
        State::Lapsed => en("Expired"),
    }
}

/// What the calls gave the assistant, each kind once and with how often, newest first.
fn what_it_read(activity: &[AssistActivity]) -> Vec<String> {
    let mut read: Vec<(&'static str, u32)> = Vec::new();
    for call in activity.iter().filter(|call| call.ok) {
        let what = match call.call {
            "doctor" | "live" | "streams" => en("stream measurements"),
            "logs" => en("the log"),
            "settings" => en("the settings"),
            "overview" => en("this device and its display"),
            // Asking, and suggestions, stand above and below.
            _ => continue,
        };
        match read.iter_mut().find(|(known, _)| *known == what) {
            Some((_, times)) => *times += call.times,
            None => read.push((what, call.times)),
        }
    }
    read.into_iter()
        .map(|(what, times)| match times {
            1 => tr(what).to_owned(),
            times => format!("{} ({times}×)", tr(what)),
        })
        .collect()
}

fn words(ui: &mut Ui, text: String, strong: bool) {
    let (font, ink) = if strong {
        (semibold(text::BODY), *ON_SURFACE)
    } else {
        (regular(text::CAPTION), *ON_SURFACE_VARIANT)
    };
    ui.add(egui::Label::new(RichText::new(text).font(font).color(ink)).wrap());
}

pub(super) fn draw(
    ui: &mut Ui,
    view: &AssistView,
    status: &McpBridgeStatus,
    toast: &mut Option<String>,
    commands: &mut Vec<Command>,
) {
    let hc = high_contrast();
    ui.add_space(space::XS);
    Frame::new()
        .fill(if hc { Color32::BLACK } else { *SURFACE_LOW })
        .stroke(if hc {
            Stroke::new(1.5, *ON_SURFACE)
        } else {
            Stroke::new(1.0, *OUTLINE_VARIANT)
        })
        .corner_radius(CornerRadius::same(radius::CONTROL))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(180.0));
            ui.spacing_mut().item_spacing.y = space::XS;
            access(ui, view, status, commands);
            for proposal in view.proposals.iter().take(SHOWN) {
                ui.add_space(space::S);
                suggestion(ui, proposal, commands);
            }
            ui.add_space(space::S);
            let copy = quiet_button(ui, en("Copy MCP config"));
            if copy.clicked() {
                let copied = (crate::platform_hooks::hooks().copy_text)(ASSIST_CONFIG_JSON);
                ui.ctx().copy_text(ASSIST_CONFIG_JSON.to_owned());
                *toast = Some(
                    if copied {
                        tr(en("MCP config copied."))
                    } else {
                        tr(en("Could not copy MCP config."))
                    }
                    .to_owned(),
                );
            }
        });
    ui.add_space(space::XS);
}

fn access(ui: &mut Ui, view: &AssistView, status: &McpBridgeStatus, commands: &mut Vec<Command>) {
    let running = view.access.as_ref().filter(|access| access.enabled);
    let Some(access) = running else {
        words(ui, tr(en("MCP bridge not running")).to_owned(), true);
        if let McpBridgeStatus::Failed(why) = status {
            words(ui, why.clone(), false);
        }
        if quiet_button(ui, "Retry").clicked() {
            commands.push(Command::RetryMcpBridge);
        }
        return;
    };
    if let Some(asked) = &access.pending {
        words(
            ui,
            trf(
                "An AI assistant asks for access. It calls itself “{0}” and says: “{1}”",
                &[&asked.client, &asked.reason],
            ),
            true,
        );
        words(
            ui,
            tr(en("For one hour it could read stream measurements, settings, and which system and display this device has. It usually sends what it reads to its provider. It cannot see the screen, type, click, or change a setting. The log and suggestions stay off until you turn them on.")).to_owned(),
            false,
        );
        ui.horizontal_wrapped(|ui| {
            if primary_button(ui, en("Allow for one hour")).clicked() {
                commands.push(Command::Assist(AssistClick::Allow(asked.id.clone())));
            }
            if quiet_button(ui, en("Don’t allow")).clicked() {
                commands.push(Command::Assist(AssistClick::Deny(asked.id.clone())));
            }
        });
    }
    if let Some(grant) = &access.grant {
        words(
            ui,
            trf(
                "“{0}” has access for {1} more min.",
                &[&grant.client, &grant.remaining_seconds.div_ceil(60)],
            ),
            true,
        );
        rights(ui, grant, commands);
        let read = what_it_read(&access.activity);
        if !read.is_empty() {
            words(ui, trf("Read so far: {}", &[&read.join(", ")]), false);
        }
        if quiet_button(ui, en("End access")).clicked() {
            commands.push(Command::Assist(AssistClick::End));
        }
    } else if access.pending.is_none() {
        words(ui, tr(en("No assistant has access now.")).to_owned(), false);
    }
}

/// What the access covers beyond reading measurements and settings, each with its own button.
fn rights(ui: &mut Ui, grant: &AssistGrant, commands: &mut Vec<Command>) {
    if grant.rights.log {
        words(ui, tr(en("It may read the log. Names and addresses Nightjar knows are removed, but a filter can miss one.")).to_owned(), false);
    }
    if grant.rights.suggest {
        words(
            ui,
            tr(en(
                "It may suggest settings. Nothing changes until you choose Apply.",
            ))
            .to_owned(),
            false,
        );
    }
    ui.horizontal_wrapped(|ui| {
        for (right, on, turn_on, turn_off) in [
            (
                AssistRight::Log,
                grant.rights.log,
                en("Let it read the log"),
                en("Stop it reading the log"),
            ),
            (
                AssistRight::Suggest,
                grant.rights.suggest,
                en("Let it suggest settings"),
                en("Stop its suggestions"),
            ),
        ] {
            if quiet_button(ui, if on { turn_off } else { turn_on }).clicked() {
                let click = AssistClick::Right(grant.id.clone(), right, !on);
                commands.push(Command::Assist(click));
            }
        }
    });
}

fn suggestion(ui: &mut Ui, proposal: &Proposal, commands: &mut Vec<Command>) {
    ui.push_id(&proposal.id, |ui| {
        for change in &proposal.changes {
            words(
                ui,
                format!(
                    "{}: {}: {} → {}",
                    tr(state_name(proposal.state)),
                    tr(&change.label),
                    tr(&change.from_words),
                    tr(&change.to_words)
                ),
                true,
            );
        }
        words(
            ui,
            trf("The assistant says: “{}”", &[&proposal.reason]),
            false,
        );
        ui.horizontal_wrapped(|ui| match proposal.state {
            State::Waiting => {
                if primary_button(ui, en("Apply")).clicked() {
                    commands.push(Command::Assist(AssistClick::Apply(proposal.id.clone())));
                }
                if quiet_button(ui, en("Decline")).clicked() {
                    commands.push(Command::Assist(AssistClick::Decline(proposal.id.clone())));
                }
            }
            State::Applied => {
                if quiet_button(ui, en("Undo")).clicked() {
                    commands.push(Command::Assist(AssistClick::Undo(proposal.id.clone())));
                }
            }
            State::Declined | State::Undone | State::Lapsed => {}
        });
    });
}
