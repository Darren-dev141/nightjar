use super::*;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::Mutex;

/// SteamGridDB for a test: it notes what it is asked and gives `replies` one after the other.
#[derive(Default)]
pub(crate) struct Fake {
    pub(crate) key: Mutex<String>,
    pub(crate) replies: Mutex<VecDeque<Reply>>,
    /// The paths asked for, without the address and without the filters.
    pub(crate) asked: Mutex<Vec<String>>,
    pub(crate) loaded: Mutex<Vec<String>>,
    /// The next question waits here before its reply comes.
    hold: Mutex<Option<Receiver<()>>>,
    /// Small copies wait until this is over.
    slow: Mutex<()>,
}

impl CoverSource for Fake {
    fn key(&self) -> String {
        self.key.lock().unwrap().clone()
    }

    fn ask(&self, request: &Request) -> Reply {
        let path = request.url.split_once("/api/v2").unwrap().1;
        let page = path.split_once("&page=").map(|(_, page)| page);
        let path = path.split('?').next().unwrap();
        let asked = page.map_or(path.to_owned(), |page| format!("{path} {page}"));
        self.asked.lock().unwrap().push(asked);
        let reply = self.replies.lock().unwrap().pop_front();
        let hold = self.hold.lock().unwrap().take();
        if let Some(hold) = hold {
            let _ = hold.recv();
        }
        reply.unwrap_or_default()
    }

    fn small(&self, url: &str, _: u32) -> Option<egui::ColorImage> {
        drop(self.slow.lock().unwrap());
        self.loaded.lock().unwrap().push(url.to_owned());
        Some(egui::ColorImage::filled([2, 3], egui::Color32::RED))
    }
}

impl Fake {
    pub(crate) fn new(replies: impl IntoIterator<Item = Reply>) -> Arc<Self> {
        Arc::new(Self {
            key: Mutex::new("key".into()),
            replies: Mutex::new(replies.into_iter().collect()),
            ..Self::default()
        })
    }

    pub(crate) fn service(self: &Arc<Self>) -> CoverService {
        let fake = Arc::clone(self);
        CoverService {
            open: Arc::new(move || Arc::clone(&fake) as Arc<dyn CoverSource>),
            waker: Arc::new(|| {}),
        }
    }

    pub(crate) fn reply(&self, reply: Reply) {
        self.replies.lock().unwrap().push_back(reply);
    }

    /// The next question gets its reply only once this says so, as on a slow line.
    pub(crate) fn hold(&self) -> std::sync::mpsc::Sender<()> {
        let (release, held) = std::sync::mpsc::channel();
        *self.hold.lock().unwrap() = Some(held);
        release
    }

    /// Waits until no thread of the dialog has it any more: the test and the dialog are left.
    fn idle(self: &Arc<Self>) {
        while Arc::strong_count(self) > 2 {
            std::thread::yield_now();
        }
    }

    pub(crate) fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

fn answer(body: serde_json::Value) -> Reply {
    Reply {
        status: 200,
        body: body.to_string(),
        retry_after: None,
    }
}

/// The games a search finds, by their ids and names.
pub(crate) fn games(found: &[(u64, &str)]) -> Reply {
    let data: Vec<_> = found
        .iter()
        .map(|(id, name)| json!({"id": id, "name": name, "release_date": 1_590_000_000}))
        .collect();
    answer(json!({"success": true, "data": data}))
}

/// The game that has a Steam number.
pub(crate) fn steam_game(id: u64, name: &str) -> Reply {
    let game = json!({"id": id, "name": name, "release_date": 1_590_000_000});
    answer(json!({"success": true, "data": game}))
}

/// One page with the covers `ids` of the `total` a game has.
pub(crate) fn covers(ids: Range<u64>, total: u64) -> Reply {
    let data: Vec<_> = ids
        .map(|id| {
            json!({
                "id": id,
                "url": format!("https://cdn2.steamgriddb.com/grid/{id}.png"),
                "thumb": format!("https://cdn2.steamgriddb.com/thumb/{id}.jpg"),
                "author": {"name": if id % 2 == 0 { "Alex" } else { "" }},
            })
        })
        .collect();
    answer(json!({"success": true, "total": total, "data": data}))
}

pub(crate) fn picture_of(title: &str, steam: Option<u64>) -> PictureOf {
    PictureOf {
        host: 1,
        app: 7,
        title: title.into(),
        words: title.into(),
        steam,
        copies: Vec::new(),
    }
}

fn open(fake: &Arc<Fake>, title: &str) -> CoverChoice {
    CoverChoice::open(1, picture_of(title, None), &fake.service())
}

/// Takes answers in until `there` is true, for five seconds at most.
fn until(choice: &mut CoverChoice, now: Instant, there: impl Fn(&CoverChoice) -> bool) {
    let ctx = egui::Context::default();
    let started = Instant::now();
    loop {
        choice.poll(&ctx, now);
        if there(choice) {
            return;
        }
        let waited = started.elapsed();
        assert!(waited < Duration::from_secs(5), "{:?}", choice.listing);
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn loaded(choice: &CoverChoice) -> Vec<usize> {
    let ready = |cover: &ListedCover| matches!(cover.art, Art::Ready(_));
    (0..choice.covers.len())
        .filter(|&at| ready(&choice.covers[at]))
        .collect()
}

#[test]
fn without_a_key_nothing_is_asked() {
    let fake = Fake::new([games(&[(5, "Hades")]), covers(0..1, 1)]);
    fake.key.lock().unwrap().clear();
    let mut choice = open(&fake, "Hades");
    assert_eq!(choice.listing, Listing::NoKey);
    assert!(fake.asked().is_empty());

    *fake.key.lock().unwrap() = "key".into();
    let now = Instant::now();
    choice.retry(now);
    until(&mut choice, now, |c| c.listing == Listing::Covers);
    assert_eq!(
        fake.asked(),
        ["/search/autocomplete/Hades", "/grids/game/5 0"]
    );
}

#[test]
fn the_games_covers_come_a_page_at_a_time() {
    let (now, all) = (Instant::now(), 0..60);
    let fake = Fake::new([
        games(&[(4, "Hades II"), (5, "Hades")]),
        covers(0..50, 60),
        covers(50..60, 60),
    ]);
    let mut choice = open(&fake, "Hades");
    until(&mut choice, now, |c| c.listing == Listing::Covers);
    assert_eq!(
        choice.game.as_ref().map(game_label).unwrap(),
        "Hades (2020)"
    );
    choice.look(0..10, 0..20, 0..40, 100, now);
    assert_eq!(fake.asked().len(), 2, "the end is far away");
    choice.look(30..40, 20..50, 0..50, 100, now);
    until(&mut choice, now, |c| c.covers.len() == 60);
    choice.look(all.clone(), all.clone(), all, 100, now);
    assert_eq!(
        fake.asked(),
        [
            "/search/autocomplete/Hades",
            "/grids/game/5 0",
            "/grids/game/5 1"
        ],
        "none follows the last page"
    );
}

#[test]
fn what_is_in_sight_loads_first_and_what_is_far_goes() {
    let now = Instant::now();
    let fake = Fake::new([games(&[(5, "Hades")]), covers(0..40, 40)]);
    let mut choice = open(&fake, "Hades");
    until(&mut choice, now, |c| c.listing == Listing::Covers);
    let slow = fake.slow.lock().unwrap();
    choice.look(10..15, 5..20, 0..25, 100, now);
    choice.look(10..15, 5..20, 0..25, 100, now);
    let loading = |c: &CoverChoice| -> Vec<usize> {
        let on_its_way = |at: &usize| matches!(c.covers[*at].art, Art::Loading);
        (0..c.covers.len()).filter(on_its_way).collect()
    };
    assert_eq!(loading(&choice), [10, 11, 12, 13], "four at a time");
    drop(slow);
    until(&mut choice, now, |c| loaded(c).len() == 4);
    while loaded(&choice).len() < 15 {
        choice.look(10..15, 5..20, 0..25, 100, now);
        until(&mut choice, now, |c| c.loading == 0);
    }
    assert_eq!(loaded(&choice), Vec::from_iter(5..20));

    choice.look(18..20, 18..20, 18..25, 100, now);
    assert_eq!(loaded(&choice), [18, 19]);
    assert_eq!(fake.loaded.lock().unwrap().len(), 15);
}

#[test]
fn an_entry_that_is_no_game_waits_for_a_search() {
    let now = Instant::now();
    let fake = Fake::new([games(&[(9, "Desktop Quest")])]);
    let mut choice = open(&fake, "Desktop");
    let waits = Listing::NoGame { nothing: false };
    until(&mut choice, now, |c| c.listing == waits);
    assert_eq!(fake.asked().len(), 1, "no covers of another game");

    choice.open_search();
    assert_eq!(choice.search.as_ref().unwrap().text, "Desktop");
    assert_eq!(choice.games[0].name, "Desktop Quest");
    choice.search.as_mut().unwrap().text = "  ".into();
    choice.search();
    assert_eq!(fake.asked().len(), 1, "nothing to ask for");

    fake.reply(games(&[(3, "Space"), (4, "Space Haven")]));
    choice.search.as_mut().unwrap().text = " Space ".into();
    choice.search();
    let listed = |c: &CoverChoice| c.search.as_ref().unwrap().state == SearchState::Listed;
    until(&mut choice, now, listed);
    assert_eq!((choice.words.as_str(), choice.games.len()), ("Space", 2));

    fake.reply(covers(0..0, 0));
    choice.show_game(1, now);
    assert!(choice.search.is_none());
    until(&mut choice, now, |c| c.listing == Listing::NoCovers);
    assert_eq!(
        fake.asked()[1..],
        ["/search/autocomplete/Space", "/grids/game/4 0"]
    );
}

/// The game's Steam number is only good for its own name.
#[test]
fn a_typed_search_leaves_the_steam_number() {
    let now = Instant::now();
    let fake = Fake::new([Reply::default()]);
    let of = picture_of("Hades", Some(1_145_360));
    let mut choice = CoverChoice::open(1, of, &fake.service());
    let offline = Listing::Trouble(Why::Offline);
    until(&mut choice, now, |c| c.listing == offline);

    choice.open_search();
    choice.search.as_mut().unwrap().text = "Hades II".into();
    choice.search();
    let why = |c: &CoverChoice| c.search.as_ref().unwrap().state;
    until(&mut choice, now, |c| {
        why(c) == SearchState::Trouble(Why::Offline)
    });
    assert_eq!(choice.words, "Hades", "that search found nothing yet");
    assert!(choice.leave_search() && !choice.leave_search());

    fake.reply(games(&[]));
    choice.open_search();
    choice.search.as_mut().unwrap().text = "Hades II".into();
    choice.search();
    until(&mut choice, now, |c| why(c) == SearchState::Listed);
    assert!(choice.games.is_empty());
    choice.leave_search();
    fake.reply(games(&[]));
    choice.retry(now);
    let nothing = Listing::NoGame { nothing: true };
    until(&mut choice, now, |c| c.listing == nothing);
    assert_eq!(
        fake.asked(),
        [
            "/games/steam/1145360",
            "/search/autocomplete/Hades%20II",
            "/search/autocomplete/Hades%20II",
            "/search/autocomplete/Hades%20II"
        ]
    );
}

#[test]
fn a_page_that_fails_leaves_the_covers_and_is_asked_for_again_later() {
    let now = Instant::now();
    let busy = Reply {
        status: 429,
        body: String::new(),
        retry_after: Some(30),
    };
    let fake = Fake::new([games(&[(5, "Hades")]), covers(0..50, 90), busy]);
    let mut choice = open(&fake, "Hades");
    until(&mut choice, now, |c| c.listing == Listing::Covers);
    let look = |choice: &mut CoverChoice, now| choice.look(45..50, 40..50, 30..50, 100, now);
    look(&mut choice, now);
    until(&mut choice, now, |c| c.late.is_some());
    assert_eq!((choice.late, choice.covers.len()), (Some(Why::Busy), 50));

    let later = now + Duration::from_secs(29);
    look(&mut choice, later);
    assert_eq!(fake.asked().len(), 3, "SteamGridDB said thirty seconds");
    fake.reply(covers(50..90, 90));
    let later = now + Duration::from_secs(31);
    look(&mut choice, later);
    until(&mut choice, later, |c| c.covers.len() == 90);
    assert_eq!(choice.late, None);
    assert_eq!(fake.asked()[2..], ["/grids/game/5 1", "/grids/game/5 1"]);

    // A key SteamGridDB takes back ends the list: nothing on it could be loaded.
    fake.reply(covers(0..50, 90));
    choice.show_covers(choice.game.clone().unwrap(), later);
    until(&mut choice, later, |c| c.covers.len() == 50);
    fake.reply(Reply {
        status: 401,
        ..Reply::default()
    });
    look(&mut choice, later);
    until(&mut choice, later, |c| c.covers.is_empty());
    assert_eq!(choice.listing, Listing::Trouble(Why::Key));
}

#[test]
fn a_late_answer_is_dropped() {
    let now = Instant::now();
    let fake = Fake::new([games(&[(5, "Hades"), (6, "Hades II")])]);
    let (go, hold) = channel();
    let mut choice = open(&fake, "Hades");
    until(&mut choice, now, |c| c.game.is_some());
    until(&mut choice, now, |c| c.listing != Listing::Searching);

    // Another game is picked while the covers of the first are still on their way.
    *fake.hold.lock().unwrap() = Some(hold);
    fake.reply(covers(0..3, 3));
    choice.retry(now);
    while fake.asked().len() < 3 {
        std::thread::yield_now();
    }
    fake.reply(covers(10..12, 2));
    choice.show_game(1, now);
    until(&mut choice, now, |c| c.listing == Listing::Covers);
    let ctx = egui::Context::default();
    go.send(()).unwrap();
    fake.idle();
    choice.poll(&ctx, now);
    let ids: Vec<u64> = choice.covers.iter().map(|c| c.cover.id).collect();
    assert_eq!(ids, [10, 11]);

    // So is what a search finds after its page was left.
    let (go, hold) = channel();
    *fake.hold.lock().unwrap() = Some(hold);
    fake.reply(games(&[(8, "Bastion")]));
    choice.open_search();
    choice.search.as_mut().unwrap().text = "Bastion".into();
    choice.search();
    choice.leave_search();
    go.send(()).unwrap();
    fake.idle();
    choice.poll(&ctx, now);
    assert_eq!((choice.words.as_str(), choice.games.len()), ("Hades", 2));
}

#[test]
fn one_pick_at_a_time() {
    let fake = Fake::new([]);
    let mut choice = open(&fake, "Hades");
    assert!(choice.pick(Picked::OwnTile));
    assert!(!choice.pick(Picked::Automatic));
    assert_eq!(choice.picked, Some(Picked::OwnTile));
    choice.pick_ended(Some(PickFailed::Kept));
    assert_eq!(
        (&choice.picked, choice.failed),
        (&None, Some(PickFailed::Kept))
    );
    assert!(choice.pick(Picked::File));
    assert_eq!(choice.failed, None);
}
