//! Choosing a cover at SteamGridDB: the games a name finds and one game's covers, a page at a time,
//! for a person to pick from. What Nightjar looks up by itself is [`super::job`]'s; nothing here is
//! asked before somebody opens the list.
//!
//! Each question is a function of the replies so far and says what comes next, so neither app keeps
//! an order of requests of its own.

use serde::Serialize;
use serde_json::Value;

use super::job::{Reply, Request};
use super::names;
use super::pace::MAX_BACKOFF_MS;
use super::services;

/// Covers in one page: the most SteamGridDB gives.
pub const PAGE: u64 = 50;

/// Games shown for a name. "Desktop" finds more than anybody reads.
const GAMES: usize = 8;

/// The least pause after a question that came to nothing, in milliseconds.
const PAUSE_MS: u64 = 5_000;

/// A game to show covers of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    pub id: u64,
    pub name: String,
    /// The year it came out, which tells two games of one name apart.
    pub year: Option<u16>,
}

/// The games a name found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Games {
    pub games: Vec<Found>,
    /// The id of the one whose covers are shown at first: the game of that name, else the service's
    /// first. None when nothing was found, and for an entry that is no game unless a game has just
    /// its name: what "Desktop" finds otherwise only has the word in its name.
    pub first: Option<u64>,
}

/// A cover to choose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Cover {
    pub id: u64,
    pub url: String,
    /// A small copy of it for the list.
    pub thumb: String,
    /// Who made it, by their name there.
    pub author: Option<String>,
}

/// One page of a game's covers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Covers {
    pub covers: Vec<Cover>,
    /// Whether another page follows.
    pub more: bool,
}

/// Why there is nothing to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// There is no key, or SteamGridDB refused it.
    Key,
    /// It could not be reached.
    Offline,
    /// It was reached and has no answer now: too many requests, a fault of its own, or something
    /// that is no answer.
    Busy,
}

/// A question that came to nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Trouble {
    pub why: Why,
    /// How long the list asks nothing more by itself, however it is scrolled. What a person asks
    /// for goes at once.
    pub wait_ms: u64,
}

impl Trouble {
    /// `retry_after` is what SteamGridDB said, in seconds.
    fn new(why: Why, retry_after: Option<u64>) -> Self {
        let said = retry_after.unwrap_or(0).saturating_mul(1_000);
        Self {
            why,
            wait_ms: said.clamp(PAUSE_MS, MAX_BACKOFF_MS),
        }
    }
}

/// What to do next.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Next<T> {
    /// Send this and ask again with its reply added.
    Send(Request),
    Got(T),
    Trouble(Trouble),
}

/// The `data` of a reply and the whole of it, or None where SteamGridDB has nothing by that number
/// or name.
fn read(reply: &Reply) -> Result<Option<Value>, Trouble> {
    let why = match reply.status {
        0 => Why::Offline,
        401 | 403 => Why::Key,
        404 => return Ok(None),
        200..=299 => {
            let answer = serde_json::from_str::<Value>(&reply.body).ok();
            match answer.filter(|a| a.get("success").and_then(Value::as_bool) == Some(true)) {
                Some(answer) => return Ok(Some(answer)),
                None => Why::Busy,
            }
        }
        _ => Why::Busy,
    };
    Err(Trouble::new(why, reply.retry_after))
}

fn found(value: &Value) -> Option<Found> {
    Some(Found {
        id: value.get("id")?.as_u64()?,
        name: value.get("name")?.as_str()?.to_owned(),
        year: value
            .get("release_date")
            .and_then(Value::as_i64)
            .filter(|seconds| *seconds > 0)
            .and_then(services::unix_year),
    })
}

/// The games for `words`, which are asked as they stand. `steam` is the game's Steam number while
/// the words are still its own name: SteamGridDB then knows the very game, and the words are only
/// asked when it does not.
pub fn games(key: &str, words: &str, steam: Option<u64>, replies: &[Reply]) -> Next<Games> {
    let key = key.trim();
    if key.is_empty() {
        return Next::Trouble(Trouble::new(Why::Key, None));
    }
    let mut replies = replies.iter();
    if let Some(app) = steam {
        let Some(reply) = replies.next() else {
            return Next::Send(services::sgdb_by_steam(key, app));
        };
        match read(reply) {
            Err(trouble) => return Next::Trouble(trouble),
            Ok(answer) => {
                if let Some(game) = answer.as_ref().and_then(|a| found(a.get("data")?)) {
                    return Next::Got(Games {
                        first: Some(game.id),
                        games: vec![game],
                    });
                }
            }
        }
    }
    let words = words.trim();
    if words.is_empty() {
        return Next::Got(Games::default());
    }
    let Some(reply) = replies.next() else {
        return Next::Send(services::sgdb_search(key, words));
    };
    match read(reply) {
        Err(trouble) => Next::Trouble(trouble),
        Ok(answer) => {
            let data = answer.as_ref().and_then(|a| a.get("data")?.as_array());
            let games: Vec<Found> = data
                .into_iter()
                .flatten()
                .filter_map(found)
                .take(GAMES)
                .collect();
            let listed: Vec<&str> = games.iter().map(|game| game.name.as_str()).collect();
            let first = if names::is_no_game(words) {
                listed
                    .iter()
                    .position(|name| names::likeness(words, name) >= 1.0)
            } else {
                names::best(words, &listed).or(Some(0))
            };
            Next::Got(Games {
                first: first.and_then(|at| games.get(at)).map(|game| game.id),
                games,
            })
        }
    }
}

/// One page of the covers of `game`, the first being 0: upright still pictures both apps can show,
/// without the ones flagged adult, joke or flashing.
pub fn covers(key: &str, game: u64, page: u64, reply: Option<&Reply>) -> Next<Covers> {
    let key = key.trim();
    if key.is_empty() {
        return Next::Trouble(Trouble::new(Why::Key, None));
    }
    let Some(reply) = reply else {
        return Next::Send(services::sgdb_cover_page(key, game, page, PAGE));
    };
    let answer = match read(reply) {
        Err(trouble) => return Next::Trouble(trouble),
        Ok(None) => return Next::Got(Covers::default()),
        Ok(Some(answer)) => answer,
    };
    let list = answer.get("data").and_then(Value::as_array);
    let covers = list
        .into_iter()
        .flatten()
        .filter_map(|cover| {
            let picture = |field: &str| {
                let url = cover.get(field)?.as_str()?;
                own_picture(url).then(|| url.to_owned())
            };
            Some(Cover {
                id: cover.get("id")?.as_u64()?,
                url: picture("url")?,
                thumb: picture("thumb")?,
                author: cover
                    .pointer("/author/name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned),
            })
        })
        .collect();
    let number = |field: &str| answer.get(field).and_then(Value::as_u64);
    let more = number("total").is_some_and(|total| (page + 1).saturating_mul(PAGE) < total);
    Next::Got(Covers { covers, more })
}

/// Whether `url` is on SteamGridDB's own servers. Nothing else is loaded for a list, whatever an
/// answer names.
pub fn own_picture(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.to_ascii_lowercase();
    // No name and password, no port, no backslash: some readers take what stands behind for the host.
    host.split('.').all(|label| {
        !label.is_empty()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    }) && (host == "steamgriddb.com" || host.ends_with(".steamgriddb.com"))
        && !url.bytes().any(|b| b <= b' ' || b == 0x7f || b == b'\\')
}
