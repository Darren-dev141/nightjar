//! The games of the paired PCs in an iPhone's or iPad's own search (Spotlight), while the player
//! lets games show outside the app (`nightjar_policy::games_outside`).
//!
//! An entry carries the link to its game's page: a press hands the link over as text, and
//! `play_link` checks and follows it like any other. Neither is ever logged.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightjar_policy::games_outside::allowed;
use rubylight_protocol::play_uri::PlayUri;

use crate::config::OpenGame;
use crate::console;
use crate::hosts::{Apps, Host};
use crate::ios_bridge;

/// How often the games are looked over for a change, and how long they must stay the same before
/// the search is told: at a start and while a PC answers they change several times in a row.
const LOOK_EVERY: Duration = Duration::from_secs(2);
const SETTLE: Duration = Duration::from_secs(3);

/// What the search holds, as far as this run told it.
#[derive(Default)]
pub struct Spotlight {
    told: Option<State>,
    changed: Option<(State, Instant)>,
    looked: Option<Instant>,
    /// Counts what was told, so that a list that took long to make does not follow a later one.
    turn: Arc<Mutex<u64>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Nothing,
    /// The hash of the games.
    Games(u64),
}

impl Spotlight {
    fn look(&mut self, now: Instant) -> bool {
        let due = self.looked.is_none_or(|at| now - at >= LOOK_EVERY);
        if due {
            self.looked = Some(now);
        }
        due
    }

    /// Whether the search is to be told `state` now. Taking everything away does not wait.
    fn due(&mut self, state: State, now: Instant) -> bool {
        if self.told == Some(state) {
            self.changed = None;
            return false;
        }
        let since = match self.changed {
            Some((changed, since)) if changed == state => since,
            _ => now,
        };
        if state != State::Nothing && now - since < SETTLE {
            self.changed = Some((state, since));
            return false;
        }
        self.changed = None;
        self.told = Some(state);
        true
    }
}

/// One PC with the games of it that may show, and what its app list calls them.
#[derive(Hash)]
struct Pc {
    name: String,
    games: Vec<(String, String, u32, String)>,
    apps: Vec<(i32, String)>,
}

impl Pc {
    fn of(host: &Host, hidden: &[crate::config::Favourite]) -> Option<Self> {
        let library = host.library().filter(|_| host.paired())?;
        let view = host.ui_view();
        let source = console::Source::of(&view);
        let games: Vec<_> = library
            .games
            .iter()
            .filter(|game| {
                game.app_id != 0
                    && !game.title.trim().is_empty()
                    && !console::is_hidden(&source, &game.install_id, game.app_id, hidden)
            })
            .map(|game| {
                (
                    host.record.unique_id.clone(),
                    game.install_id.clone(),
                    game.app_id,
                    game.title.clone(),
                )
            })
            .collect();
        let apps = match &host.apps {
            Apps::Loaded(apps) => apps.iter().map(|a| (a.id, a.uuid.clone())).collect(),
            _ => Vec::new(),
        };
        (!games.is_empty()).then(|| Self {
            name: host.display_name().to_owned(),
            games,
            apps,
        })
    }

    fn entries(self) -> impl Iterator<Item = serde_json::Value> {
        let Self { name, games, apps } = self;
        games
            .into_iter()
            .filter_map(move |(host, install_id, app_id, title)| {
                let game = OpenGame {
                    host,
                    install_id,
                    app_id,
                    title,
                };
                let pairs: Vec<(i32, &str)> =
                    apps.iter().map(|(id, u)| (*id, u.as_str())).collect();
                let app = crate::play_link::id_of(&pairs, &game);
                let link = PlayUri::make(&game.host, &app, &game.title)?;
                Some(serde_json::json!({ "link": link, "title": game.title, "pc": name }))
            })
    }
}

fn hash_of(pcs: &[Pc]) -> u64 {
    let mut hasher = DefaultHasher::new();
    pcs.hash(&mut hasher);
    hasher.finish()
}

impl crate::App {
    /// Takes over a press on one of the entries. It waits its turn like any link.
    pub(crate) fn take_search_press(&mut self) {
        if let Some(link) = ios_bridge::take_search_press().filter(|link| PlayUri::is_link(link)) {
            self.links.put(link);
        }
    }

    /// Keeps the entries in step with the games, the switch and the PIN lock.
    pub(crate) fn search_step(&mut self) {
        if !ios_bridge::has_device_search() {
            return;
        }
        let now = Instant::now();
        let pin_lock = self.launcher.pin.as_ref().is_some_and(|pin| pin.lock_on());
        if !allowed(self.launcher.settings.games_outside, pin_lock) {
            if self.spotlight.due(State::Nothing, now) {
                let mut turn = self
                    .spotlight
                    .turn
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                *turn += 1;
                ios_bridge::show_in_search("[]");
            }
            return;
        }
        if !self.spotlight.look(now) {
            return;
        }
        let pcs: Vec<Pc> = self
            .hosts
            .list
            .iter()
            .filter_map(|host| Pc::of(host, &self.launcher.hidden_games))
            .collect();
        if !self.spotlight.due(State::Games(hash_of(&pcs)), now) {
            return;
        }
        let turn = self.spotlight.turn.clone();
        let mine = {
            let mut turn = turn.lock().unwrap_or_else(|e| e.into_inner());
            *turn += 1;
            *turn
        };
        // A library can have thousands of games.
        let made = std::thread::Builder::new()
            .name("device-search".into())
            .spawn(move || {
                let entries: Vec<_> = pcs.into_iter().flat_map(Pc::entries).collect();
                let json = serde_json::Value::from(entries).to_string();
                let turn = turn.lock().unwrap_or_else(|e| e.into_inner());
                if *turn == mine {
                    ios_bridge::show_in_search(&json);
                }
            });
        if let Err(e) = made {
            eprintln!("nightjar: the device's search was not told the games: {e}");
            self.spotlight.told = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_told_once_they_stay_the_same() {
        let mut spotlight = Spotlight::default();
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        assert!(!spotlight.due(State::Games(1), at(0)));
        assert!(!spotlight.due(State::Games(2), at(2_000)));
        assert!(!spotlight.due(State::Games(2), at(4_000)));
        assert!(spotlight.due(State::Games(2), at(5_000)));
        assert!(!spotlight.due(State::Games(2), at(60_000)));
    }

    #[test]
    fn taking_the_games_away_does_not_wait() {
        let mut spotlight = Spotlight::default();
        let now = Instant::now();
        // Also at a start: an earlier run may have left some.
        assert!(spotlight.due(State::Nothing, now));
        assert!(!spotlight.due(State::Nothing, now));
        assert!(!spotlight.due(State::Games(1), now));
        assert!(spotlight.due(State::Games(1), now + SETTLE));
        assert!(spotlight.due(State::Nothing, now + SETTLE));
    }

    #[test]
    fn the_games_are_not_looked_over_in_every_frame() {
        let mut spotlight = Spotlight::default();
        let now = Instant::now();
        assert!(spotlight.look(now));
        assert!(!spotlight.look(now + Duration::from_millis(16)));
        assert!(spotlight.look(now + LOOK_EVERY));
    }
}
