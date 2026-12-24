//! "Choose picture" as it is used: the way to it, what has the focus, and what the app is told.

use std::time::{Duration, Instant};

use nightjar_policy::console::pictures::{Chosen, PcApp};

use super::demo::PLAYED_GAME;
use super::*;
use crate::cover_choice::tests::{Fake, covers, games, steam_game};
use crate::cover_choice::{CoverChoice, Listing, PickFailed, Picked, SearchState};
use crate::ui::dialogs::picture_of;

const LIBRARY_PC: &str = "demo-Living Room PC";

/// The page of a game of the demo.
fn page(app: u32, fake: Option<&Arc<Fake>>) -> Frames {
    let mut f = demo_frames(vec2(1280.0, 800.0));
    f.l.covers = fake.map(Fake::service);
    let host = f.hosts.list[0].id;
    f.l.go(Screen::Game { host, app });
    f.settle();
    f.settle();
    f
}

/// Its dialog, opened from the page's options. The page behind the menu has a row of that name, too.
fn opened(mut f: Frames) -> Frames {
    click_text(&mut f, "Options");
    let entry = f.placed.iter().rfind(|(t, ..)| t == "Choose picture");
    let at = entry.expect("the menu offers it").1.center();
    f.click_at(at, egui::PointerButton::Primary);
    f
}

fn choice(f: &Frames) -> &CoverChoice {
    match &f.l.dialog {
        Dialog::Picture(choice) => choice,
        _ => panic!("the dialog is not open: {:?}", f.drawn),
    }
}

/// Frames until `there`, as the app's waker brings them.
fn until(f: &mut Frames, there: impl Fn(&CoverChoice) -> bool) {
    let started = Instant::now();
    while !there(choice(f)) {
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", f.drawn);
        std::thread::sleep(Duration::from_millis(1));
        f.frame(Vec::new());
    }
    f.settle();
}

/// What the app was told to show: the dialog's number, the copies it counts for and the pick.
fn picks(commands: Vec<Command>) -> Vec<(u64, Vec<PcApp>, Picked)> {
    let picks = commands.into_iter().filter_map(|command| match command {
        Command::ChoosePicture {
            ask,
            copies,
            picked,
        } => Some((ask, copies, picked)),
        _ => None,
    });
    picks.collect()
}

/// Its PC names the game's Steam number, which SteamGridDB knows.
fn found() -> Arc<Fake> {
    Fake::new([steam_game(5, "Open World"), covers(0..12, 12)])
}

#[test]
fn it_opens_on_what_shows_now_and_lists_the_games_covers() {
    let mut f = opened(page(PLAYED_GAME, Some(&found())));
    assert!(focus_shows(&f, "Automatic"));
    until(&mut f, |c| c.listing == Listing::Covers);
    for text in [
        "Open World \u{b7} Only on this device",
        "Nightjar’s tile",
        "From this device",
        "SteamGridDB",
        "Open World (2020)",
        "Search for another game",
    ] {
        assert!(shows(&f, text), "{text}: {:?}", f.drawn);
    }
    assert!(focus_shows(&f, "Automatic"), "the covers take no focus");
    // More covers lie below: the list's edge fades over the whole row, up to the last one's side.
    let card = |n: usize| {
        let id = Id::unique(("cover-to-choose", choice(&f).covers[n].cover.id));
        f.ctx.read_response(id).expect("it is drawn").rect
    };
    let row = card(0).union(card(4));
    assert_eq!(row.height(), card(0).height(), "five in a row");
    let faded = fades(&f);
    assert!(
        faded
            .iter()
            .any(|fade| fade.left() <= row.left() && fade.right() >= row.right()),
        "{faded:?} {row:?}"
    );
    // Down through the row to the covers; the picked one's whole picture is asked for.
    f.press(Key::ArrowDown);
    assert!(focus_shows(&f, "Search for another game"));
    f.press(Key::ArrowDown);
    let picked = picks(f.press(Key::Enter));
    let url = "https://cdn2.steamgriddb.com/grid/0.png".to_owned();
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].2, Picked::Cover { id: 0, url });
}

#[test]
fn a_pick_goes_out_once_and_the_dialog_stays_until_it_shows() {
    let mut f = opened(page(PLAYED_GAME, Some(&found())));
    f.press(Key::ArrowRight);
    assert!(focus_shows(&f, "Nightjar’s tile"));
    let mut sent = picks(f.press(Key::Enter));
    let (ask, copies, picked) = sent.remove(0);
    assert_eq!((sent.len(), picked), (0, Picked::OwnTile));
    assert_eq!(copies.len(), 1);
    assert_eq!(
        (&*copies[0].host, copies[0].app_id, &*copies[0].install_id),
        (LIBRARY_PC, PLAYED_GAME, "install-2")
    );
    assert!(picks(f.press(Key::Enter)).is_empty(), "one at a time");

    assert!(f.l.picture_wanted(ask) && !f.l.picture_wanted(ask + 1));
    f.l.picture_answered(ask + 1, Ok(()));
    assert_eq!(choice(&f).picked, Some(Picked::OwnTile), "not its answer");
    f.l.picture_answered(ask, Err(Some(PickFailed::Kept)));
    f.settle();
    assert!(shows(&f, "The choice could not be saved."));
    assert_eq!(picks(f.press(Key::Enter)).len(), 1);
    // Nobody chose a file after all.
    f.l.picture_answered(ask, Err(None));
    f.settle();
    assert!(!shows(&f, "The choice could not be saved."));
    assert!(!f.l.picture_wanted(ask), "nothing is on its way");
    f.l.picture_answered(ask, Ok(()));
    assert!(f.no_dialog());

    // Closed while its picture loads: nothing is chosen any more.
    let mut f = opened(f);
    let ask = choice(&f).ask;
    f.press(Key::ArrowRight);
    assert_eq!(picks(f.press(Key::Enter)).len(), 1);
    assert!(f.l.picture_wanted(ask));
    f.press(Key::Escape);
    assert!(f.no_dialog() && !f.l.picture_wanted(ask));
}

#[test]
fn the_picture_chosen_before_comes_first_and_automatic_says_what_it_brings() {
    let mut f = page(PLAYED_GAME, Some(&found()));
    let chosen = |picture: &str| {
        Arc::new(vec![Chosen {
            app: PcApp {
                host: LIBRARY_PC.into(),
                install_id: "install-2".into(),
                ..PcApp::default()
            },
            picture: (!picture.is_empty()).then(|| picture.to_owned()),
        }])
    };
    f.hosts.list[0].chosen = chosen("0a0b0c0d-0000-8000-8000-000000000001");
    let mut f = opened(f);
    // The covers change the dialog's height, and `focus_shows` needs two frames alike.
    until(&mut f, |c| c.listing == Listing::Covers);
    assert!(focus_shows(&f, "Chosen picture"));
    // What Automatic would show is asked for beside it, at the version the PC has.
    let host = f.hosts.list[0].id;
    let asked = f.settle().into_iter().any(|command| {
        matches!(command, Command::RequestAutomaticArt { host: h, app, version }
            if (h, app, version.as_str()) == (host, PLAYED_GAME as i32, "1"))
    });
    assert!(asked);
    assert!(!shows(&f, "Nightjar’s tile"), "not known yet");
    let cover = f.hosts.list[0].art[&(PLAYED_GAME as i32)].clone();
    f.hosts.automatic_art = Some((host, PLAYED_GAME as i32, cover));
    f.settle();
    assert!(shows(&f, "Nightjar’s tile"));
    assert!(picks(f.press(Key::Enter)).is_empty() && f.no_dialog());

    // Nightjar's own tile, chosen: it has the focus, although Automatic is unknown again, and keeps it
    // when the covers come late.
    let slow = found();
    let answer = slow.hold();
    f.l.covers = Some(slow.service());
    f.hosts.list[0].chosen = chosen("");
    f.hosts.automatic_art = None;
    let mut f = opened(f);
    assert_eq!(choice(&f).listing, Listing::Searching);
    assert!(focus_shows(&f, "Nightjar’s tile"));
    assert!(!shows(&f, "Chosen picture"));
    answer.send(()).unwrap();
    until(&mut f, |c| c.listing == Listing::Covers);
    assert!(focus_shows(&f, "Nightjar’s tile"));
}

/// Where Automatic shows Nightjar's own tile, that is no second choice, and an entry that is no game
/// waits for a search.
#[test]
fn an_entry_without_a_cover_has_one_tile() {
    let fake = Fake::new([games(&[(9, "Desktop Quest")])]);
    let mut f = page(1000, Some(&fake));
    Arc::make_mut(&mut f.hosts.list[0].art).insert(1000, Art::Missing);
    let mut f = opened(f);
    until(&mut f, |c| c.listing != Listing::Searching);
    assert!(shows(&f, "Automatic") && !shows(&f, "Nightjar’s tile"));
    assert!(shows(&f, "Search for a game"));
    assert_eq!(fake.asked(), ["/search/autocomplete/Desktop"]);
}

#[test]
fn a_search_leads_back_to_its_row() {
    let fake = found();
    let mut f = opened(page(PLAYED_GAME, Some(&fake)));
    until(&mut f, |c| c.listing == Listing::Covers);
    click_text(&mut f, "Search for another game");
    f.frame(vec![egui::Event::Text(" 3".into())]);
    fake.reply(games(&[(3, "Space Haven")]));
    f.press(Key::Enter);
    let listed = |c: &CoverChoice| c.search.as_ref().unwrap().state == SearchState::Listed;
    until(&mut f, listed);
    assert_eq!(fake.asked()[2..], ["/search/autocomplete/Open%20World%203"]);
    f.press(Key::ArrowDown);
    assert!(focus_shows(&f, "Space Haven (2020)"));
    f.press(Key::Escape);
    assert!(choice(&f).search.is_none());
    assert!(focus_shows(&f, "Search for another game"));

    // The game picked there: its covers, and the focus on the row that names it.
    f.press(Key::Enter);
    fake.reply(covers(0..3, 3));
    f.press(Key::ArrowDown);
    f.press(Key::Enter);
    until(&mut f, |c| c.covers.len() == 3);
    assert!(focus_shows(&f, "Space Haven (2020)"));
    f.press(Key::Escape);
    assert!(f.no_dialog());
}

/// A PC at the TV, 1080p at twice the size: the controller's keyboard takes half the window.
#[test]
fn both_pages_stay_in_a_small_window_with_a_controllers_keyboard() {
    let fake = found();
    let mut f = page(PLAYED_GAME, Some(&fake));
    f.size = vec2(960.0, 540.0);
    f.l.input_source = crate::input_source::InputSource::Pad(crate::glyphs::Style::Xbox);
    f.settle();
    let mut f = opened(f);
    until(&mut f, |c| c.listing == Listing::Covers);
    assert_fits(&f, "the choices", true);
    f.press(Key::ArrowDown);
    f.press(Key::Enter);
    assert!(
        choice(&f).search.is_some() && shows(&f, "Space"),
        "{:?}",
        f.drawn
    );
    assert_fits(&f, "the search", true);
}

#[test]
fn the_way_to_the_key_comes_back_to_the_dialog() {
    let fake = found();
    fake.key.lock().unwrap().clear();
    let mut f = opened(page(PLAYED_GAME, Some(&fake)));
    click_text(&mut f, "Add the key");
    f.settle();
    assert!(f.l.screen == Screen::Settings && f.no_dialog());
    assert!(shows(&f, "SteamGridDB API key"), "{:?}", f.drawn);
    // Back without a key: nothing opens.
    f.l.back(&mut Vec::new(), false);
    f.settle();
    assert!(matches!(f.l.screen, Screen::Game { .. }) && f.no_dialog());

    let mut f = opened(f);
    click_text(&mut f, "Add the key");
    f.settle();
    *fake.key.lock().unwrap() = "key".into();
    f.l.back(&mut Vec::new(), false);
    f.settle();
    assert!(matches!(f.l.screen, Screen::Game { .. }));
    until(&mut f, |c| c.listing == Listing::Covers);
}

#[test]
fn it_is_offered_where_covers_can_be_had() {
    let mut f = page(PLAYED_GAME, None);
    click_text(&mut f, "Options");
    assert!(!shows(&f, "Choose picture"));
    let mut f = page(PLAYED_GAME, Some(&found()));
    f.l.tv = true;
    f.settle();
    click_text(&mut f, "Options");
    assert!(!shows(&f, "Choose picture"));
    // From the menu of a cover, too.
    f.l.tv = false;
    let host = f.hosts.list[0].id;
    f.l.go(Screen::AllGames);
    let game = GameTarget::Library {
        app: PLAYED_GAME,
        favourite: false,
    };
    f.l.ask(Dialog::GameMenu { host, game });
    f.settle();
    click_text(&mut f, "Choose picture");
    assert_eq!(choice(&f).of.title, "Open World");
}

/// One card stands for a game on several PCs: the choice counts for all of them, and from a PC's own
/// list for that PC alone.
#[test]
fn a_choice_counts_for_the_copies_the_card_stands_for() {
    let mut f = page(PLAYED_GAME, None);
    let mut other = f.hosts.list[0].library().unwrap().games[2].clone();
    (other.app_id, other.install_id) = (5, "other".into());
    let studio = f.hosts.list[1].native.library.as_mut().unwrap();
    Arc::make_mut(studio).games.push(other);
    let sources: Vec<Source<'_>> = f.hosts.list.iter().map(Source::of).collect();
    let copies = |only_here| -> Vec<(String, u32)> {
        let game = GameTarget::Library {
            app: PLAYED_GAME,
            favourite: false,
        };
        let of = picture_of(&f.hosts.list[0], game, &sources, only_here).unwrap();
        of.copies.into_iter().map(|c| (c.host, c.app_id)).collect()
    };
    let here = (LIBRARY_PC.to_owned(), PLAYED_GAME);
    assert_eq!(copies(true), std::slice::from_ref(&here));
    assert_eq!(copies(false), [here, ("demo-Studio PC".to_owned(), 5)]);
}

/// The game of these tests: its PC's list names no cover for it.
const BARE: u32 = 1000;

/// Four games of a PC that lists no covers, the first of them a favourite.
fn games_without_covers() -> (Frames, crate::config::Favourite) {
    let mut f = home_with_games(4);
    f.size = vec2(1280.0, 1600.0);
    let game = crate::config::Favourite {
        host: "Desk".into(),
        install_id: "install-0".into(),
        app_id: BARE,
        title: "Game 00".into(),
    };
    f.l.favourites = vec![game.clone()];
    (f, game)
}

/// A second PC with the same games.
fn add_den(f: &mut Frames) -> u64 {
    let desk = &f.hosts.list[0];
    let mut den = Host::new(desk.id + 1, record("Den", true, true));
    den.reach = Reach::Online;
    den.info = desk.info.clone();
    den.native.library = desk.native.library.clone();
    f.hosts.list.push(den);
    f.hosts.list[1].id
}

/// Every page that shows a game of a PC, by its name.
const PAGES: [&str; 5] = [
    "Home",
    "Home, a grid",
    "Home, a list",
    "All games",
    "its page",
];

fn show(f: &mut Frames, page: &str) {
    use crate::config::HomeLayout;
    let host = f.hosts.list[0].id;
    f.l.settings.home_layout = match page {
        "Home, a grid" => HomeLayout::Grid,
        "Home, a list" => HomeLayout::List,
        _ => HomeLayout::Rows,
    };
    f.l.go(match page {
        "All games" => Screen::AllGames,
        "its page" => Screen::Game { host, app: BARE },
        _ => Screen::Home,
    });
    f.settle();
}

/// How often `texture` is drawn, once the page's stage has faded to it.
fn times_drawn(f: &mut Frames, texture: &egui::TextureHandle) -> usize {
    (0..6).for_each(|_| drop(f.settle()));
    let meshes = meshes_drawn(f);
    let same = |(mesh, _): &&(Arc<egui::epaint::Mesh>, Rect)| mesh.texture_id == texture.id();
    meshes.iter().filter(same).count()
}

/// The places of [`PAGES`] that show the game: on Home the stage, the favourite and the library's.
const PLACES: [usize; 5] = [3, 3, 3, 1, 1];

/// A PC's list says that it has no cover for some games, and those are the ones a picture is chosen for. It
/// counts as the game's cover wherever the game shows: each place asks for it, then draws it.
#[test]
fn a_picture_chosen_for_a_game_without_a_cover_shows_everywhere() {
    let picture = "3f0c5a52-9a1e-8c4d-a1b2-0123456789ab";
    let (mut f, game) = games_without_covers();
    f.hosts.list[0].chosen = Arc::new(vec![Chosen {
        app: game.into(),
        picture: Some(picture.into()),
    }]);
    let texture = cover_texture(&f, "chosen");
    let mut seen = Vec::new();
    for page in PAGES {
        Arc::make_mut(&mut f.hosts.list[0].art).clear();
        show(&mut f, page);
        let asked = f.frame(Vec::new()).into_iter().filter_map(|c| match c {
            Command::RequestArt { app, version, .. } => Some((app as u32, version)),
            _ => None,
        });
        let asked: Vec<_> = asked.collect();
        let others = asked.iter().any(|a| *a != (BARE, picture.to_owned()));
        assert!(!others, "{page}: {asked:?}");

        let pc = &mut f.hosts.list[0];
        Arc::make_mut(&mut pc.art).insert(BARE as i32, Art::Ready(texture.clone()));
        Arc::make_mut(&mut pc.art_versions).insert(BARE as i32, picture.to_owned());
        seen.push((asked.len(), times_drawn(&mut f, &texture)));
    }
    assert_eq!(seen, PLACES.map(|n| (n, n)), "asked for and drawn, by page");
}

/// A game on two PCs has one card. A picture chosen for a copy counts like a cover of its PC: the card
/// shows it where the other copy has none, and of two it shows that of the PC that is there.
#[test]
fn a_card_for_two_pcs_shows_the_copy_that_has_a_picture() {
    let (mut f, game) = games_without_covers();
    let desk = f.hosts.list[0].id;
    let den = add_den(&mut f);
    let pictures = [
        "3f0c5a52-9a1e-8c4d-a1b2-0123456789ab",
        "7d2be0c4-51f6-8a3e-9c07-ba9876543210",
    ];
    for (chosen, den_reach, shown) in [
        ([true, false], Reach::Online, [desk]),
        ([false, true], Reach::Online, [den]),
        ([false, true], Reach::Offline, [den]),
        ([true, true], Reach::Offline, [desk]),
    ] {
        f.hosts.list[1].reach = den_reach;
        for ((pc, chosen), picture) in f.hosts.list.iter_mut().zip(chosen).zip(pictures) {
            let mut app = PcApp::from(game.clone());
            app.host = pc.record.unique_id.clone();
            let picture = Some(picture.to_owned());
            pc.chosen = Arc::new(
                chosen
                    .then_some(Chosen { app, picture })
                    .into_iter()
                    .collect(),
            );
        }
        show(&mut f, "All games");
        let asked = f.frame(Vec::new()).into_iter().filter_map(|c| match c {
            Command::RequestArt { host, app, version } => Some((host, app as u32, version)),
            _ => None,
        });
        let wanted = shown.map(|pc| (pc, BARE, pictures[usize::from(pc == den)].to_owned()));
        assert_eq!(
            asked.collect::<Vec<_>>(),
            wanted,
            "{chosen:?}, {den_reach:?}"
        );
    }
}

/// A game its PC has no cover for is asked for on every page that shows it, so that one is looked up there
/// too, with a key and only then. What was found shows wherever the game does.
#[test]
fn every_page_asks_for_a_missing_cover_with_a_key_and_only_then() {
    let (mut f, _) = games_without_covers();
    let list = |f: &mut Frames, version: &str| {
        let library = f.hosts.list[0].native.library.as_mut().unwrap();
        for game in &mut Arc::make_mut(library).games {
            game.artwork.version = version.into();
        }
    };
    let asked = |f: &mut Frames| {
        let commands = f.frame(Vec::new()).into_iter();
        let kept = commands.filter_map(|c| match c {
            Command::RequestArt { app, version, .. } => Some((app as u32, version)),
            _ => None,
        });
        kept.filter(|(app, _)| *app == BARE).collect::<Vec<_>>()
    };
    list(&mut f, "v1");
    for page in PAGES {
        show(&mut f, page);
        assert_eq!(asked(&mut f), [], "{page}: without a key nothing is asked");
    }
    f.hosts.set_facts_source(Some(Arc::new(OfferedArt)));
    let texture = cover_texture(&f, "found");
    for (page, places) in PAGES.into_iter().zip(PLACES) {
        list(&mut f, "v1");
        let pc = &mut f.hosts.list[0];
        Arc::make_mut(&mut pc.art).clear();
        Arc::make_mut(&mut pc.art_versions).clear();
        show(&mut f, page);
        let look = vec![(BARE, "v1".to_owned()); places];
        assert_eq!(asked(&mut f), look, "{page}: asked for");

        // Asked for once, and nothing was found.
        let pc = &mut f.hosts.list[0];
        assert!(pc.begin_art(BARE as i32, "v1").is_some());
        Arc::make_mut(&mut pc.art).insert(BARE as i32, Art::Missing);
        assert_eq!(asked(&mut f), [], "{page}: once is enough");

        // One is there.
        let put = |f: &mut Frames, art: Art| {
            Arc::make_mut(&mut f.hosts.list[0].art).insert(BARE as i32, art);
        };
        put(&mut f, Art::Ready(texture.clone()));
        assert_eq!(times_drawn(&mut f, &texture), places, "{page}");
        assert_eq!(asked(&mut f), [], "{page}: it is here");
        put(&mut f, Art::Dropped);
        assert_eq!(
            asked(&mut f),
            look,
            "{page}: given up for room, asked again"
        );

        // The PC's list changed: what was found for the old one waits for another look.
        put(&mut f, Art::Ready(texture.clone()));
        list(&mut f, "v2");
        let again = vec![(BARE, "v2".to_owned()); places];
        assert_eq!(asked(&mut f), again, "{page}: a new list");
    }
}

/// What a card or a line shows changes when a cover comes, from its PC or from another one that has the game.
/// It is still the same game, and one that has the focus keeps it: with a controller the next step would
/// start at the top of the page.
#[test]
fn a_game_keeps_the_focus_when_its_cover_comes() {
    // How many places show it then, by the PC it is from: Home's stage shows only what the starred copy has.
    let expected = [PLACES, [2, 2, 2, 1, 0]];
    let mut wrong = Vec::new();
    for (pc, places) in expected.into_iter().enumerate() {
        for (page, places) in PAGES[..4].iter().zip(places) {
            let (mut f, _) = games_without_covers();
            add_den(&mut f);
            f.hosts.set_facts_source(Some(Arc::new(OfferedArt)));
            let texture = cover_texture(&f, "found");
            show(&mut f, page);
            let of_game = f.l.cards.iter().filter(|(_, game)| game == "game:steam:0");
            let of_game: Vec<String> = of_game.map(|(key, _)| key.clone()).collect();
            assert!(!of_game.is_empty(), "{page}: {:?}", f.l.cards);
            for key in of_game {
                f.l.restore_key = Some(key.clone());
                f.settle();
                let focus = f.ctx.memory(|m| m.focused());
                assert!(focus.is_some() && f.l.focused_key.as_ref() == Some(&key));

                // It counts for the list it was found for, so its version comes with it.
                let host = &mut f.hosts.list[pc];
                let version = host.cover_version(BARE as i32).to_owned();
                assert!(host.begin_art(BARE as i32, &version).is_some());
                Arc::make_mut(&mut host.art).insert(BARE as i32, Art::Ready(texture.clone()));
                let drawn = times_drawn(&mut f, &texture);
                if drawn != places {
                    wrong.push(format!("{page}, {key}, PC {pc}: shown {drawn} times"));
                }
                if f.ctx.memory(|m| m.focused()) != focus {
                    wrong.push(format!("{page}, {key}, PC {pc}: the focus is gone"));
                }

                let host = &mut f.hosts.list[pc];
                Arc::make_mut(&mut host.art).clear();
                Arc::make_mut(&mut host.art_versions).clear();
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
