//! What a game's card and page say about the update its store still has to finish.

use super::merge::Source;
use crate::http::native_api::library::{Game, GameUpdate, UpdateState};
use serde::{Deserialize, Serialize};

/// The line, without its words: Android reads it as JSON, the desktop directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UpdateLine {
    /// "Update waiting, 12 GB": what is still to download, when the store knows.
    Waiting { bytes: Option<u64> },
    /// "Updating, 40 %"; without the per cent before the download starts and after its end, while
    /// the store unpacks.
    Updating { percent: Option<u8> },
    /// "Update paused, 40 %".
    Paused { percent: Option<u8> },
}

impl UpdateLine {
    /// None for a state a newer host may send.
    pub fn of(update: &GameUpdate) -> Option<Self> {
        let total = update.bytes_total.filter(|total| *total > 0);
        let done = total.map(|total| update.bytes_done.unwrap_or(0).min(total));
        let percent = total
            .zip(done)
            .filter(|(total, done)| done < total)
            .map(|(total, done)| (u128::from(done) * 100 / u128::from(total)) as u8);
        match update.state {
            UpdateState::Waiting => Some(Self::Waiting {
                bytes: total
                    .zip(done)
                    .map(|(total, done)| total - done)
                    .filter(|left| *left > 0),
            }),
            UpdateState::Updating => Some(Self::Updating { percent }),
            UpdateState::Paused => Some(Self::Paused { percent }),
            UpdateState::Unknown => None,
        }
    }

    /// Whether Update now has something to ask the store for.
    pub fn can_start(self) -> bool {
        matches!(self, Self::Waiting { .. } | Self::Paused { .. })
    }
}

/// The line for `game` on `source`. None while the PC is away, since a saved library's update is
/// old news, and for a game that is not installed, which says so itself.
pub fn update_line(source: &Source<'_>, game: &Game) -> Option<UpdateLine> {
    if !source.online || !source.paired || game.installed == Some(false) {
        return None;
    }
    UpdateLine::of(game.update.as_ref()?)
}
