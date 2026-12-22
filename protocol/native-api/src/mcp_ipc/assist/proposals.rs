//! Settings an assistant proposed. Nothing changes until the owner applies one
//! in the console, and what was applied can be undone there. Undo gives back the
//! values from before only where the proposal's own values still stand: a newer
//! change of the owner's always wins.
//!
//! Kept in memory: a restart of the host forgets them, never a setting.
use serde::Serialize;
use std::collections::VecDeque;

/// Proposals kept for the owner and the assistant to look back at.
pub const MAX_KEPT: usize = 20;
/// Settings one proposal may change.
pub const MAX_CHANGES: usize = 5;
/// How long a proposal waits for the owner.
pub const WAIT_MS: u64 = 30 * 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Waiting,
    Applied,
    Declined,
    Undone,
    /// The owner did not answer, or ended the access.
    Lapsed,
}

/// One setting's change. The texts are what the settings file holds; `None` is
/// unset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Change {
    pub setting: &'static str,
    pub label: String,
    #[serde(skip)]
    pub from: Option<String>,
    #[serde(skip)]
    pub to: Option<String>,
    /// Both in the console's words.
    #[serde(rename = "from")]
    pub from_words: String,
    #[serde(rename = "to")]
    pub to_words: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Proposal {
    pub id: String,
    pub state: State,
    /// The paired device's uuid when only that device changes. Never serialized:
    /// the assistant reads its mark, the owner its name.
    #[serde(skip)]
    pub device: Option<String>,
    pub changes: Vec<Change>,
    pub reason: String,
    #[serde(skip)]
    pub asked_ms: u64,
}

/// Why a click on a proposal does nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// There is no such proposal, or it is not in the state for this.
    Gone,
    /// A setting changed since; the console shows the values of now.
    Changed(String),
    /// The save itself failed.
    Failed(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Gone => f.write_str("This proposal is no longer open."),
            Self::Changed(label) => write!(
                f,
                "\"{label}\" was changed since, so nothing was touched to keep that change."
            ),
            Self::Failed(why) => write!(f, "The settings were not saved: {why}"),
        }
    }
}

/// The value a target has now, by setting.
pub type Read<'a> = dyn Fn(&str) -> Option<String> + 'a;
/// One setting on its way from the value the owner saw to the next one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub setting: &'static str,
    /// What it must still be when it is saved; `None` is unset.
    pub expected: Option<String>,
    pub next: Option<String>,
}
/// Saves all of the steps or none. Under its own lock it compares `expected` once more
/// and answers [`Refusal::Changed`] with the setting's key when somebody was faster.
pub type Save<'a> = dyn FnMut(&[Step]) -> Result<(), Refusal> + 'a;

#[derive(Default)]
pub struct Proposals {
    list: VecDeque<Proposal>,
    issued: u64,
}

impl Proposals {
    fn lapse(&mut self, now_ms: u64) {
        for proposal in &mut self.list {
            if proposal.state == State::Waiting
                && now_ms.saturating_sub(proposal.asked_ms) >= WAIT_MS
            {
                proposal.state = State::Lapsed;
            }
        }
    }

    /// Newest first.
    pub fn list(&mut self, now_ms: u64) -> Vec<Proposal> {
        self.lapse(now_ms);
        self.list.iter().cloned().collect()
    }

    pub fn waiting(&mut self, now_ms: u64) -> bool {
        self.lapse(now_ms);
        self.list.iter().any(|p| p.state == State::Waiting)
    }

    /// Adds a proposal and returns its ID. The caller checked its values and that
    /// none is [`waiting`](Self::waiting).
    pub fn add(
        &mut self,
        device: Option<String>,
        changes: Vec<Change>,
        reason: String,
        now_ms: u64,
    ) -> String {
        self.issued += 1;
        let id = format!("change-{}", self.issued);
        self.list.push_front(Proposal {
            id: id.clone(),
            state: State::Waiting,
            device,
            changes,
            reason,
            asked_ms: now_ms,
        });
        self.list.truncate(MAX_KEPT);
        id
    }

    /// Closes what still waits, but for the suggestions of the access that began at
    /// `since_ms`; `None` when no access may suggest now.
    pub fn keep_since(&mut self, since_ms: Option<u64>) {
        for proposal in &mut self.list {
            if proposal.state == State::Waiting
                && since_ms.is_none_or(|since| proposal.asked_ms < since)
            {
                proposal.state = State::Lapsed;
            }
        }
    }

    fn find(&mut self, id: &str, state: State) -> Result<&mut Proposal, Refusal> {
        self.list
            .iter_mut()
            .find(|proposal| proposal.id == id && proposal.state == state)
            .ok_or(Refusal::Gone)
    }

    /// The device proposal `id` is for: `Ok(None)` for all devices.
    pub fn target(&self, id: &str) -> Result<Option<String>, Refusal> {
        self.list
            .iter()
            .find(|proposal| proposal.id == id)
            .map(|proposal| proposal.device.clone())
            .ok_or(Refusal::Gone)
    }

    pub fn decline(&mut self, id: &str, now_ms: u64) -> Result<(), Refusal> {
        self.lapse(now_ms);
        self.find(id, State::Waiting)?.state = State::Declined;
        Ok(())
    }

    /// The owner applies `id`: all of it or nothing.
    pub fn apply(
        &mut self,
        id: &str,
        now_ms: u64,
        read: &Read,
        save: &mut Save,
    ) -> Result<(), Refusal> {
        self.lapse(now_ms);
        self.step(id, State::Waiting, State::Applied, read, save)
    }

    /// The owner takes `id` back.
    pub fn undo(&mut self, id: &str, read: &Read, save: &mut Save) -> Result<(), Refusal> {
        self.step(id, State::Applied, State::Undone, read, save)
    }

    fn step(
        &mut self,
        id: &str,
        from: State,
        to: State,
        read: &Read,
        save: &mut Save,
    ) -> Result<(), Refusal> {
        let proposal = self.find(id, from)?;
        let back = to == State::Undone;
        let mut steps = Vec::with_capacity(proposal.changes.len());
        for change in &proposal.changes {
            let (expected, next) = if back {
                (&change.to, &change.from)
            } else {
                (&change.from, &change.to)
            };
            if read(change.setting) != *expected {
                return Err(Refusal::Changed(change.label.clone()));
            }
            steps.push(Step {
                setting: change.setting,
                expected: expected.clone(),
                next: next.clone(),
            });
        }
        save(&steps).map_err(|refusal| match refusal {
            Refusal::Changed(key) => Refusal::Changed(
                proposal
                    .changes
                    .iter()
                    .find(|change| change.setting == key)
                    .map_or(key, |change| change.label.clone()),
            ),
            other => other,
        })?;
        proposal.state = to;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
