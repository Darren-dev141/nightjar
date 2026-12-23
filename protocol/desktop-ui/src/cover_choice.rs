//! What "Choose picture" has in hand while its dialog is open: the games a name finds at SteamGridDB,
//! one game's covers a page at a time with their small copies, and the search for another game. Every
//! question runs on a thread of its own and lands with [`CoverChoice::poll`]; nothing is asked before
//! the dialog opens. What is asked and how a reply reads are the shared rules', the same as on Android
//! (`nightjar_policy::game_info::choices`); the app only carries the requests.

use std::ops::Range;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use nightjar_policy::console::pictures::PcApp;
use nightjar_policy::game_info::choices::{self, Cover, Covers, Found, Games, Next, Trouble, Why};
use nightjar_policy::game_info::job::{Reply, Request};

use crate::hosts::{Art, Waker};

/// Small copies that load at a time.
const LOADING: usize = 4;

/// The pause after a fault of Nightjar's own, in milliseconds; every other one comes with its answer.
const PAUSE_MS: u64 = 5_000;

/// How one dialog reaches SteamGridDB, asked on the dialog's threads. It ends with the dialog, and
/// with it the small copies it kept.
pub trait CoverSource: Send + Sync {
    /// The player's key, empty without one.
    fn key(&self) -> String;
    /// Sends `request` as it is and follows no redirect. Status 0 where no answer came.
    fn ask(&self, request: &Request) -> Reply;
    /// The small copy of a cover at `url`, sized for `width` pixels.
    fn small(&self, url: &str, width: u32) -> Option<egui::ColorImage>;
}

/// What the app gives the launcher to choose covers with.
#[derive(Clone)]
pub struct CoverService {
    /// A source for a dialog that opens.
    pub open: Arc<dyn Fn() -> Arc<dyn CoverSource> + Send + Sync>,
    pub waker: Waker,
}

/// The game a picture is chosen for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PictureOf {
    /// The PC and the app whose covers the dialog shows.
    pub host: u64,
    pub app: i32,
    pub title: String,
    /// What the first search asks for, and the game's Steam number where its PC names one.
    pub words: String,
    pub steam: Option<u64>,
    /// The game on every PC a choice counts for.
    pub copies: Vec<PcApp>,
}

/// What was picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picked {
    /// The PC's cover again, or the one looked up.
    Automatic,
    /// Nightjar's own tile.
    OwnTile,
    /// A cover of the list: the whole picture lies at `url`.
    Cover { id: u64, url: String },
    /// A picture of this device, which the app asks for.
    File,
}

/// Why what was picked does not show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickFailed {
    /// There was no picture to be had.
    Picture,
    /// It could not be kept.
    Kept,
}

/// What stands where the covers go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listing {
    /// There is no key to ask with.
    NoKey,
    Searching,
    Trouble(Why),
    /// No game's covers show by themselves; `nothing` when the name found no game at all.
    NoGame {
        nothing: bool,
    },
    /// The game has none.
    NoCovers,
    Covers,
}

/// The page to search for another game on.
pub struct Search {
    pub text: String,
    pub state: SearchState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchState {
    /// [`CoverChoice::games`] is what [`CoverChoice::words`] found.
    Listed,
    Searching,
    Trouble(Why),
}

/// One cover of the list.
pub struct ListedCover {
    pub cover: Cover,
    /// Its small copy: `Dropped` while it is not loaded.
    pub art: Art,
}

enum Answer {
    Games {
        search: u64,
        /// The words of the search page, None for the dialog's own search.
        typed: Option<String>,
        found: Result<Games, Trouble>,
    },
    Covers {
        list: u64,
        found: Result<Covers, Trouble>,
    },
    Small {
        list: u64,
        at: usize,
        image: Option<egui::ColorImage>,
    },
}

/// The dialog's state.
pub struct CoverChoice {
    pub of: PictureOf,
    /// The number of this dialog: the app's word on what was picked names it.
    pub ask: u64,
    /// The words that found [`Self::games`].
    pub words: String,
    /// The game's Steam number, while the words are its own name.
    steam: Option<u64>,
    pub games: Vec<Found>,
    /// The game whose covers show.
    pub game: Option<Found>,
    pub listing: Listing,
    pub covers: Vec<ListedCover>,
    /// Why no more covers come at the moment, with some of them here.
    pub late: Option<Why>,
    pub search: Option<Search>,
    /// The focus goes to the row that names the game next: its search was left.
    pub at_row: bool,
    /// What was picked and is on its way: nothing else is taken meanwhile.
    pub picked: Option<Picked>,
    pub failed: Option<PickFailed>,
    source: Arc<dyn CoverSource>,
    waker: Waker,
    sender: Sender<Answer>,
    answers: Receiver<Answer>,
    next_page: u64,
    more: bool,
    /// A page of covers is on its way.
    asking: bool,
    /// The list asks nothing more by itself until then.
    pause: Option<Instant>,
    /// Count the searches and the lists of covers, so a late answer to an older one is dropped.
    searches: u64,
    lists: u64,
    /// Small copies on their way, those of an older list too.
    loading: usize,
}

impl CoverChoice {
    /// Opens the dialog for a game and asks for its covers.
    pub fn open(ask: u64, of: PictureOf, service: &CoverService) -> Self {
        let (sender, answers) = channel();
        let mut choice = Self {
            ask,
            words: of.words.clone(),
            steam: of.steam,
            of,
            games: Vec::new(),
            game: None,
            listing: Listing::Searching,
            covers: Vec::new(),
            late: None,
            search: None,
            at_row: false,
            picked: None,
            failed: None,
            source: (service.open)(),
            waker: service.waker.clone(),
            sender,
            answers,
            next_page: 0,
            more: false,
            asking: false,
            pause: None,
            searches: 0,
            lists: 0,
            loading: 0,
        };
        choice.start();
        choice
    }

    /// Whether there is a key to ask with.
    pub fn has_key(&self) -> bool {
        !self.source.key().trim().is_empty()
    }

    /// Looks the game up by its own name.
    fn start(&mut self) {
        self.game = None;
        if !self.has_key() {
            self.show(Listing::NoKey);
            return;
        }
        self.show(Listing::Searching);
        self.find(self.words.clone(), self.steam, None);
    }

    /// Puts `listing` where the covers were, and drops what was still on its way for them.
    fn show(&mut self, listing: Listing) {
        self.listing = listing;
        self.covers.clear();
        self.late = None;
        self.asking = false;
        self.pause = None;
        self.lists += 1;
    }

    fn find(&mut self, words: String, steam: Option<u64>, typed: Option<String>) {
        self.searches += 1;
        let search = self.searches;
        let none = Answer::Games {
            search,
            typed: typed.clone(),
            found: Err(fault()),
        };
        self.run("cover search", none, move |source| {
            let key = source.key();
            let found = settle(source, |replies| {
                choices::games(&key, &words, steam, replies)
            });
            Answer::Games {
                search,
                typed,
                found,
            }
        });
    }

    fn show_covers(&mut self, game: Found, now: Instant) {
        self.game = Some(game);
        self.show(Listing::Searching);
        self.next_page = 0;
        self.more = true;
        self.ask_page(now);
    }

    /// Asks for the next page of the game's covers, unless one is on its way, none follows or the last
    /// one failed a moment ago.
    fn ask_page(&mut self, now: Instant) {
        let Some(game) = self.game.as_ref().map(|game| game.id) else {
            return;
        };
        if !self.more || self.asking || self.pause.is_some_and(|until| now < until) {
            return;
        }
        self.asking = true;
        self.pause = None;
        let (list, page) = (self.lists, self.next_page);
        let none = Answer::Covers {
            list,
            found: Err(fault()),
        };
        self.run("cover list", none, move |source| {
            let key = source.key();
            let found = settle(source, |replies| {
                choices::covers(&key, game, page, replies.last())
            });
            Answer::Covers { list, found }
        });
    }

    /// "Try again" under a list that could not be read.
    pub fn retry(&mut self, now: Instant) {
        match self.game.take() {
            Some(game) => self.show_covers(game, now),
            None => self.start(),
        }
    }

    /// Takes in what the threads found.
    pub fn poll(&mut self, ctx: &egui::Context, now: Instant) {
        while let Ok(answer) = self.answers.try_recv() {
            match answer {
                Answer::Games { search, .. } if search != self.searches => {}
                Answer::Games { typed, found, .. } => match typed {
                    None => self.first_games(found, now),
                    Some(words) => self.searched(words, found),
                },
                Answer::Covers { list, .. } if list != self.lists => {}
                Answer::Covers { found, .. } => self.page(ctx, found, now),
                Answer::Small { list, at, image } => {
                    self.loading = self.loading.saturating_sub(1);
                    if list == self.lists
                        && let Some(cover) = self.covers.get_mut(at)
                        && matches!(cover.art, Art::Loading)
                    {
                        cover.art = image.map_or(Art::Missing, |image| {
                            Art::Ready(ctx.load_texture(
                                "cover-to-choose",
                                image,
                                egui::TextureOptions::LINEAR,
                            ))
                        });
                    }
                }
            }
        }
        // The page that failed is asked for again after its pause, if it is still wanted then.
        if let Some(wait) = self
            .pause
            .and_then(|until| until.checked_duration_since(now))
        {
            ctx.request_repaint_after(wait);
        }
    }

    fn first_games(&mut self, found: Result<Games, Trouble>, now: Instant) {
        match found {
            Err(trouble) => self.show(Listing::Trouble(trouble.why)),
            Ok(found) => {
                self.games = found.games;
                let first = self
                    .games
                    .iter()
                    .find(|game| Some(game.id) == found.first)
                    .cloned();
                match first {
                    Some(game) => self.show_covers(game, now),
                    // "Desktop" finds games that only have the word in their name: they wait on the
                    // search page.
                    None => self.show(Listing::NoGame {
                        nothing: self.games.is_empty(),
                    }),
                }
            }
        }
    }

    fn searched(&mut self, words: String, found: Result<Games, Trouble>) {
        let Some(search) = &mut self.search else {
            return;
        };
        match found {
            Err(trouble) => search.state = SearchState::Trouble(trouble.why),
            Ok(found) => {
                search.state = SearchState::Listed;
                // Only now: after a search that failed, the page still names the games it lists.
                self.words = words;
                self.steam = None;
                self.games = found.games;
            }
        }
    }

    fn page(&mut self, ctx: &egui::Context, found: Result<Covers, Trouble>, now: Instant) {
        self.asking = false;
        match found {
            // The covers already here stay.
            Err(trouble) if trouble.why != Why::Key && !self.covers.is_empty() => {
                let wait = Duration::from_millis(trouble.wait_ms);
                self.late = Some(trouble.why);
                self.pause = Some(now + wait);
                ctx.request_repaint_after(wait);
            }
            Err(trouble) => self.show(Listing::Trouble(trouble.why)),
            Ok(found) => {
                self.late = None;
                self.next_page += 1;
                self.more = found.more;
                self.covers
                    .extend(found.covers.into_iter().map(|cover| ListedCover {
                        cover,
                        art: Art::Dropped,
                    }));
                if !self.covers.is_empty() {
                    self.listing = Listing::Covers;
                } else if self.more {
                    self.ask_page(now);
                } else {
                    self.show(Listing::NoCovers);
                }
            }
        }
    }

    /// Loads the small copies in `sight` and then those `near` it, for cards `width` pixels wide; lets
    /// go of what is outside `kept`; and asks for more covers as the end comes near.
    pub fn look(
        &mut self,
        sight: Range<usize>,
        near: Range<usize>,
        kept: Range<usize>,
        width: u32,
        now: Instant,
    ) {
        for (at, cover) in self.covers.iter_mut().enumerate() {
            if !kept.contains(&at) {
                // One on its way lands for nobody then.
                cover.art = Art::Dropped;
            }
        }
        for at in sight.chain(near.clone()) {
            if self.loading >= LOADING {
                break;
            }
            let Some(cover) = self.covers.get_mut(at) else {
                continue;
            };
            if !matches!(cover.art, Art::Dropped) {
                continue;
            }
            cover.art = Art::Loading;
            self.loading += 1;
            let (list, url) = (self.lists, cover.cover.thumb.clone());
            let none = Answer::Small {
                list,
                at,
                image: None,
            };
            self.run("cover load", none, move |source| Answer::Small {
                list,
                at,
                image: source.small(&url, width),
            });
        }
        if self.listing == Listing::Covers && near.end >= self.covers.len() {
            self.ask_page(now);
        }
    }

    /// Opens the page to search for another game on, with the words the last search asked for.
    pub fn open_search(&mut self) {
        self.search = Some(Search {
            text: self.words.clone(),
            state: SearchState::Listed,
        });
    }

    /// Back from the search page to the covers. False when it was not open.
    pub fn leave_search(&mut self) -> bool {
        if self.search.take().is_none() {
            return false;
        }
        self.searches += 1;
        self.at_row = true;
        true
    }

    /// Searches for the words of the search page. Nothing is asked for none.
    pub fn search(&mut self) {
        let Some(search) = &mut self.search else {
            return;
        };
        let typed = search.text.trim().to_owned();
        if typed.is_empty() {
            return;
        }
        search.state = SearchState::Searching;
        self.find(typed.clone(), None, Some(typed));
    }

    /// Shows the covers of a game of the search page, and leaves that page.
    pub fn show_game(&mut self, at: usize, now: Instant) {
        let Some(game) = self.games.get(at).cloned() else {
            return;
        };
        self.leave_search();
        self.show_covers(game, now);
    }

    /// Notes what was picked. False, and nothing changes, while an earlier pick is on its way.
    pub fn pick(&mut self, picked: Picked) -> bool {
        if self.picked.is_some() {
            return false;
        }
        self.picked = Some(picked);
        self.failed = None;
        true
    }

    /// The app is done with what was picked and the dialog stays: it failed, or nothing was chosen
    /// after all (None).
    pub fn pick_ended(&mut self, failed: Option<PickFailed>) {
        self.picked = None;
        self.failed = failed;
    }

    /// Runs `work` on a thread of its own; `none` is the answer when there is no thread to be had.
    fn run(
        &self,
        name: &str,
        none: Answer,
        work: impl FnOnce(&dyn CoverSource) -> Answer + Send + 'static,
    ) {
        let (source, sender) = (Arc::clone(&self.source), self.sender.clone());
        let waker = Arc::clone(&self.waker);
        let started = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                // Nobody listens once the dialog has closed.
                let _ = sender.send(work(&*source));
                waker();
            });
        if started.is_err() {
            let _ = self.sender.send(none);
            (self.waker)();
        }
    }
}

/// "Space Haven (2020)": the year tells two games of one name apart.
pub fn game_label(game: &Found) -> String {
    match game.year {
        Some(year) => format!("{} ({year})", game.name),
        None => game.name.clone(),
    }
}

fn fault() -> Trouble {
    Trouble {
        why: Why::Busy,
        wait_ms: PAUSE_MS,
    }
}

/// Sends what `next` asks for, a reply at a time, until it has an answer.
fn settle<T>(
    source: &dyn CoverSource,
    mut next: impl FnMut(&[Reply]) -> Next<T>,
) -> Result<T, Trouble> {
    let mut replies = Vec::new();
    loop {
        match next(&replies) {
            Next::Send(request) => replies.push(source.ask(&request)),
            Next::Got(answer) => return Ok(answer),
            Next::Trouble(trouble) => return Err(trouble),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
