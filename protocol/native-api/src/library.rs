//! `GET /library`.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    /// A hash of the whole response without `running`. Clients refetch when
    /// it changes.
    pub revision: String,
    pub games: Vec<Game>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    /// The app's `uuid` in `apps.json`. The client's primary key per host.
    pub install_id: String,
    /// CRC32 of the name unless pinned. Only for `/appasset` and old calls.
    pub app_id: u32,
    pub title: String,
    /// `<source>:<store id>`, `null` for manual apps. Merges one title across
    /// hosts.
    pub game_id: Option<String>,
    pub store: Option<Store>,
    /// From the host's last launcher scan, `null` for manual apps or when no
    /// scan has run.
    pub installed: Option<bool>,
    /// The app is the host's current game, whoever owns it.
    pub running: bool,
    pub artwork: Artwork,
    /// When the game was last played, in seconds since the epoch, from its
    /// store (Steam, Playnite); `0` when the store says never played. Absent
    /// when no store says, and from hosts older than the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_played: Option<u64>,
    /// How long the game has been played, in minutes, from its store (Steam, Playnite); `0`
    /// when the store says never. Absent when no store says, and from hosts older than the
    /// field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playtime_minutes: Option<u64>,
    /// The groups the user keeps the game in on the host's stores: Steam collections and Playnite
    /// categories, by name. Absent when it is in none, and from hosts older than the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<String>,
    /// What the store still has to download for the installed game. Absent when it is up to date,
    /// when the store's files don't say, and from hosts older than the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<GameUpdate>,
}

/// An installed game's update, from its store's own files (feature `library.updates`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameUpdate {
    pub state: UpdateState,
    /// The whole download in bytes; absent while the store has not worked it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_total: Option<u64>,
    /// How much of it is here, never more than `bytes_total` and only beside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_done: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    /// The store knows of an update and is not downloading it.
    Waiting,
    /// The store is downloading or installing it.
    Updating,
    /// Started, then paused in the store.
    Paused,
    /// A state from a newer host. Clients say nothing about it.
    #[serde(other)]
    Unknown,
}

/// The body of `POST /library/update`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateRequest {
    /// The [`Game::install_id`] to update.
    pub install_id: String,
}

/// The answer to `POST /library/update`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateReply {
    /// The store was asked to update the game. False when there was nothing to ask for: the game
    /// is up to date or already updating.
    pub asked: bool,
    /// The game's update as it was when the request came.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<GameUpdate>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Store {
    /// A string, not a closed enum, so later stores don't break v1 clients.
    pub source: String,
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artwork {
    /// A path on the same HTTPS origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    /// Optional wide hero artwork path on the same HTTPS origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hero: Option<String>,
    /// Changes when the image file changes.
    pub version: String,
}
