//! Putting a PC to sleep, restarting or shutting it down, and installing its host update, as the
//! desktop app does (`desktop/src/hosts/power.rs`): the token and state rules live in
//! `nightjar_core::hosts::power`; this file runs them on a worker and words the failures.

use std::sync::mpsc::Sender;
use std::time::Duration;

use nightjar_core::hosts::power::{self as core, Handed, PcPowerFailure, SleepFailure};
use nightjar_core::http::{Error, HostClient, LateRefusal, PcPower};
use nightjar_desktop_config::failure_text::ANOTHER_PC_ANSWERS;
use nightjar_desktop_config::strings::{tr, trf};
use nightjar_desktop_ui::hosts_model::{
    self as ui, PC_POWER_BUSY, SLEEP_BUSY, SLEEP_NOT_ALLOWED, SLEEP_UNSUPPORTED,
};
use nightjar_policy::hosts::{
    PC_POWER_REFUSAL_POLL_MS, PC_POWER_REFUSAL_READS, PcPowerStepAction, SleepUnavailableReason,
    UPDATE_MAX_WAIT_MS, UPDATE_POLL_MS, UPDATE_WAIT_MS, UpdateStepAction,
};

/// A PC's answer, kept with the token's full time stamp, which the interface's copy drops.
pub enum Step {
    Offer { token: String, at: Handed, wake_from_off: bool },
    Accepted,
    /// After the 202, Windows did not confirm it in time: the PC may still go down.
    Unconfirmed(String),
}

impl Step {
    pub fn sleep(self) -> ui::SleepStep {
        match self {
            Self::Offer { token, at, .. } => ui::SleepStep::Offer {
                token,
                at: ui::Handed(at.at),
            },
            Self::Accepted | Self::Unconfirmed(_) => ui::SleepStep::Accepted,
        }
    }

    pub fn pc_power(self) -> ui::PcPowerStep {
        match self {
            Self::Offer {
                token,
                at,
                wake_from_off,
            } => ui::PcPowerStep::Offer {
                token,
                at: ui::Handed(at.at),
                wake_from_off,
            },
            Self::Accepted => ui::PcPowerStep::Accepted,
            Self::Unconfirmed(words) => ui::PcPowerStep::Unconfirmed(words),
        }
    }

    pub fn handed(&self) -> Option<Handed> {
        match self {
            Self::Offer { at, .. } => Some(*at),
            _ => None,
        }
    }
}

/// What a worker reports back; `Sleep`'s and `PcPower`'s `action` is `None` for sleep.
pub enum Answer {
    Power {
        uuid: String,
        ask: u64,
        name: String,
        action: Option<PcPower>,
        confirmed: bool,
        result: Result<Step, String>,
    },
    Update {
        uuid: String,
        name: String,
        result: Result<ui::UpdateStep, String>,
    },
}

pub fn describe(error: &Error) -> String {
    match error {
        Error::Io(e) if e.kind() == std::io::ErrorKind::TimedOut => tr("The PC did not answer.").into(),
        Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
            tr("The PC refused the connection. Is its streaming app running?").into()
        }
        Error::Status { code: 401, .. } | Error::NotPaired => tr("This PC is not paired.").into(),
        Error::CertificateMismatch => tr(ANOTHER_PC_ANSWERS).into(),
        other => {
            let text = other.to_string();
            let mut chars = text.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => text,
            }
        }
    }
}

/// The PC's own words (with its title and next step when it sent them), else what failed.
pub fn native_error(error: &Error) -> String {
    match error.api_error().filter(|api| !api.message.is_empty()) {
        Some(api) => nightjar_desktop_config::host_error::host_text(api),
        None => describe(error),
    }
}

fn sleep_failure(err: SleepFailure) -> String {
    match err {
        SleepFailure::Unavailable(SleepUnavailableReason::Unsupported) => tr(SLEEP_UNSUPPORTED).into(),
        SleepFailure::Unavailable(SleepUnavailableReason::NotAllowed) => tr(SLEEP_NOT_ALLOWED).into(),
        SleepFailure::Unavailable(SleepUnavailableReason::Busy) => tr(SLEEP_BUSY).into(),
        SleepFailure::Refused { message, .. } if !message.is_empty() => message,
        SleepFailure::Refused { status, .. } => trf("The PC refused with status {}.", &[&status]),
        SleepFailure::Transport(e) => describe(&e),
    }
}

fn pc_power_failure(err: PcPowerFailure) -> String {
    match err {
        PcPowerFailure::Unavailable(reason) if reason.is_empty() => tr(PC_POWER_BUSY).into(),
        PcPowerFailure::Unavailable(reason) => reason,
        PcPowerFailure::Transport(e) => native_error(&e),
    }
}

/// Asks for a token (`token: None`) or spends one, for sleep (`action: None`) or a PC power action.
pub fn run(
    client: Result<HostClient, String>,
    uuid: String,
    ask: u64,
    name: String,
    action: Option<PcPower>,
    token: Option<(String, Handed)>,
    send: impl Fn(Answer),
) {
    let confirmed = token.is_some();
    let answer = |result: Result<Step, String>| Answer::Power {
        uuid: uuid.clone(),
        ask,
        name: name.clone(),
        action,
        confirmed,
        result,
    };
    let client = match client {
        Ok(client) => client,
        Err(e) => return send(answer(Err(e))),
    };
    let result = match (action, token) {
        (None, None) => core::sleep_token(&client)
            .map(|(token, at)| Step::Offer {
                token,
                at,
                wake_from_off: false,
            })
            .map_err(sleep_failure),
        (None, Some((token, at))) => core::sleep_confirmed(&client, token, at)
            .map(|()| Step::Accepted)
            .map_err(sleep_failure),
        (Some(action), None) => core::pc_power_token(&client, action)
            .map(|(token, at, wake_from_off)| Step::Offer {
                token,
                at,
                wake_from_off,
            })
            .map_err(pc_power_failure),
        (Some(action), Some((token, at))) => match core::pc_power_confirmed(&client, action, token, at) {
            Ok(PcPowerStepAction::Accepted) | Ok(_) => Ok(Step::Accepted),
            Err(e) => Err(pc_power_failure(e)),
        },
    };
    let follow = confirmed && action.is_some() && matches!(result, Ok(Step::Accepted));
    send(answer(result));
    if !follow {
        return;
    }
    // Windows may still refuse after taking the request: read the PC's answer a few times.
    let pause = Duration::from_millis(PC_POWER_REFUSAL_POLL_MS);
    if let Some(refusal) = core::pc_power_refusal(&client, PC_POWER_REFUSAL_READS as u32, || {
        std::thread::sleep(pause)
    }) {
        send(answer(match refusal {
            LateRefusal::Refused(words) if !words.is_empty() => Err(words),
            LateRefusal::Refused(_) => Err(tr(PC_POWER_BUSY).into()),
            LateRefusal::Unconfirmed(words) => Ok(Step::Unconfirmed(words)),
        }));
    }
}

/// Installs the PC's update and follows it until the PC answers with the new version.
pub fn install_update(client: Result<HostClient, String>, uuid: String, name: String, send: impl Fn(Answer)) {
    let answer = |result: Result<ui::UpdateStep, String>| Answer::Update {
        uuid: uuid.clone(),
        name: name.clone(),
        result,
    };
    let client = match client {
        Ok(client) => client,
        Err(e) => return send(answer(Err(e))),
    };
    let target = match client
        .install_host_update()
        .map_err(|e| native_error(&e))
        .and_then(|u| core::update_target(&u).map_err(|_| tr("The PC has no update to install.").to_owned()))
    {
        Ok(target) => target,
        Err(e) => return send(answer(Err(e))),
    };
    send(answer(Ok(ui::UpdateStep::Started(target.clone()))));
    let polls = (UPDATE_WAIT_MS / UPDATE_POLL_MS) as u32;
    let most = (UPDATE_MAX_WAIT_MS / UPDATE_POLL_MS) as u32;
    let pause = Duration::from_millis(UPDATE_POLL_MS);
    let result = match core::follow_update(&client, &target, polls, most, || std::thread::sleep(pause), |reason| {
        send(answer(Ok(ui::UpdateStep::Waiting(reason))))
    }) {
        UpdateStepAction::Back { version } => Ok(ui::UpdateStep::Back(version)),
        UpdateStepAction::UpdateFailed { error } => {
            Err(error.unwrap_or_else(|| tr("The update failed on the PC.").to_owned()))
        }
        UpdateStepAction::CameBackOn {
            current_version,
            error,
        } => {
            let back = trf(
                "The PC came back on version {}; the update did not install.",
                &[&current_version],
            );
            Err(error.map_or(back.clone(), |e| format!("{back} {e}")))
        }
        UpdateStepAction::TimedOut { target } => {
            Err(trf("The PC did not come back with version {} in time.", &[&target]))
        }
        UpdateStepAction::Continue | UpdateStepAction::Waiting { .. } => {
            Err(tr("The update failed on the PC.").to_owned())
        }
    };
    send(answer(result));
}

/// Sends a worker's answers to the app.
pub fn sender(tx: Sender<crate::app::Event>) -> impl Fn(Answer) {
    move |answer| {
        let _ = tx.send(crate::app::Event::Power(answer));
    }
}
