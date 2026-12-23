//! Home's stage and the shelves under it: their place in every window, the one ruby control, the focus
//! order, the states without art and without games, and screenshots:
//! `NIGHTJAR_SHOTS=<dir> cargo test -p nightjar-desktop-ui --lib hero_stage_ -- --ignored`.

use super::*;
use crate::config::Theme;
use crate::theme::Look;

/// The demo's hero (its running game) and its app id.
const HERO_APP: i32 = 1001;

fn focused(f: &Frames) -> Option<Id> {
    f.ctx.memory(|m| m.focused())
}

fn rect_of(f: &Frames, id: Id) -> Rect {
    f.ctx
        .read_response(id)
        .unwrap_or_else(|| panic!("{id:?} was laid out"))
        .rect
}

fn placed(f: &Frames) -> stage::Placed {
    home::placed(&f.ctx).expect("Home drew its stage")
}

/// The meshes filled with Play's ruby: each is one primary action.
fn primary_controls(f: &Frames) -> usize {
    meshes_holding(&f.shapes, *MOON).len()
}

fn text_rect(f: &Frames, text: &str) -> Rect {
    f.placed
        .iter()
        .find(|(t, ..)| t == text)
        .unwrap_or_else(|| panic!("{text:?} in {:?}", f.drawn))
        .1
}

/// In every window the stage starts at the window's top, its words and buttons clear of the bar, and the
/// first shelf's covers are in sight without scrolling.
#[test]
fn the_stage_leaves_the_first_shelf_in_sight() {
    for (width, height, tv) in [
        (1280.0, 720.0, false),
        (1280.0, 800.0, false),
        (1920.0, 1080.0, false),
        (3840.0, 2160.0, false),
        (720.0, 600.0, false),
        (960.0, 540.0, false),
        (960.0, 540.0, true),
        (852.0, 393.0, false),
        (834.0, 1194.0, false),
        (393.0, 852.0, false),
    ] {
        let what = format!("{width}x{height}, tv {tv}");
        let mut f = demo_frames(vec2(width, height));
        f.l.tv = tv;
        f.settle();
        let at = placed(&f);
        assert_eq!(at.stage.left_top(), Pos2::ZERO, "{what}: {at:?}");
        assert_eq!(at.stage.width(), width, "{what}: edge to edge");
        let band = frame::bar_band(&f.ctx);
        assert!(at.title.top() > band.max, "{what}: under the bar, {at:?}");
        let play = rect_of(&f, Id::unique("hero-play"));
        assert!(
            at.title.bottom() < play.top() && play.bottom() <= at.stage.bottom() + 0.5,
            "{what}: {play:?} {at:?}"
        );
        assert!(play.height() >= 48.0, "{what}");
        let head = text_rect(&f, "Recently played");
        assert!(
            head.top() >= at.stage.bottom() - 0.5,
            "{what}: {head:?} under {at:?}"
        );
        let foot = height - frame::foot(&f.ctx);
        assert!(
            head.bottom() + 60.0 < foot,
            "{what}: covers show under {head:?}, over {foot}"
        );
    }
}

/// A phone's main action takes the width that More leaves it.
#[test]
fn on_a_phone_play_fills_the_row_beside_more() {
    let f = demo_frames(vec2(393.0, 852.0));
    let play = rect_of(&f, Id::unique("hero-play"));
    let more = rect_of(&f, Id::unique("hero-options"));
    assert_eq!(play.left(), 16.0);
    assert_eq!(more.right(), 377.0);
    assert_eq!(more.left() - play.right(), stage::ACTION_GAP);
    assert!(placed(&f).upright);
}

/// The stage says a game runs only while its PC says so: never from an old running flag, nor when the game
/// is another device's.
#[test]
fn running_is_said_only_while_the_pc_says_so() {
    let mut f = demo_frames(vec2(1280.0, 800.0));
    let words = trf("Running on {}", &[&f.hosts.list[0].display_name()]);
    assert!(shows(&f, &words), "{:?}", f.drawn);
    let pc = &mut f.hosts.list[0];
    let current = pc.info.as_ref().unwrap().current_game;
    pc.info.as_mut().unwrap().current_game = 0;
    pc.native.library_live = false;
    f.settle();
    assert!(!shows(&f, &words));
    f.hosts.list[0].native.library_live = true;
    f.settle();
    assert!(!shows(&f, &words));
    f.hosts.list[0].info.as_mut().unwrap().current_game = current;
    f.settle();
    assert!(shows(&f, &words));
    f.hosts.list[0].reach = Reach::Offline;
    f.settle();
    assert!(!shows(&f, &words));
}

/// Half open, iPhone Duo has the stage above its fold and the shelves below it.
#[test]
fn duo_keeps_the_stages_buttons_clear_of_the_fold() {
    use super::super::safe_area::{Duo, MobileContext, set_mobile_context};

    let mut f = demo_frames(vec2(669.0, 951.0));
    for y in [455.5, 395.5, 344.5] {
        let fold = Rect::from_min_size(pos2(0.0, y), vec2(f.size.x, 40.0));
        let mobile = MobileContext {
            touch_device: true,
            duo: Some(Duo {
                fold: Some(fold),
                ..Default::default()
            }),
            ..Default::default()
        };
        set_mobile_context(&f.ctx, mobile.with_rail_room(f.size, false));
        f.settle();
        let play = rect_of(&f, Id::unique("hero-play"));
        let more = rect_of(&f, Id::unique("hero-options"));
        assert!(play.right() < more.left());
        for rect in [play, more] {
            let ring = rect.expand(design_tokens::FOCUS_RING_WIDTH + design_tokens::FOCUS_GAP);
            assert!(ring.bottom() <= fold.top(), "{ring:?} {fold:?}");
        }
        let shelf = text_rect(&f, "Recently played");
        assert!(shelf.top() > fold.bottom(), "{shelf:?} {fold:?}");
    }
}

/// An app's own picture stays whole on its PC's card, label and all.
#[test]
fn a_pcs_own_app_picture_stays_whole() {
    let mut f = home_with_games(1);
    f.size = vec2(1280.0, 720.0);
    let mut image = egui::ColorImage::filled([60, 80], Color32::DARK_GRAY);
    for row in 14..58 {
        image.pixels[row * 60 + 15..row * 60 + 45].fill(Color32::WHITE);
    }
    let texture = f
        .ctx
        .load_texture("desktop", image.clone(), egui::TextureOptions::LINEAR);
    crate::ambient::register_cover(&f.ctx, texture.id(), &image);
    let pc = &mut f.hosts.list[0];
    let lib = Arc::make_mut(pc.native.library.as_mut().unwrap());
    lib.revision = "desktop".into();
    lib.games[0].artwork.cover = Some("cover".into());
    lib.games[0].running = true;
    pc.info.as_mut().unwrap().current_game = 1000;
    Arc::make_mut(&mut pc.art).insert(1000, Art::Ready(texture.clone()));
    f.l.go(Screen::Hosts);
    f.settle();
    let meshes = meshes_drawn(&f);
    let (picture, clip) = meshes
        .iter()
        .filter(|(m, _)| m.texture_id == texture.id())
        .find(|(m, _)| {
            m.vertices.iter().any(|v| v.uv.x < 0.1) && m.vertices.iter().any(|v| v.uv.x > 0.9)
        })
        .expect("app cover");
    let uv = Rect::from_points(&picture.vertices.iter().map(|v| v.uv).collect::<Vec<_>>());
    // Desktop, Steam and Virtual Desktop occupy rows 142 through 575 of 800.
    assert!(uv.top() < 0.16 && uv.bottom() > 0.74, "{uv:?}");
    assert!(clip.expand(1.0).contains_rect(picture.calc_bounds()));
}

/// Wide art fills the stage; with only a cover the cover stands sharp at the end side; a game without any
/// has its tile there. "Artwork on Home" off leaves the words alone.
#[test]
fn the_stage_shows_the_best_art_there_is() {
    let mut f = demo_frames(vec2(1280.0, 800.0));
    let art = |f: &Frames, wide: bool| {
        let host = &f.hosts.list[0];
        let map = if wide { &host.hero_art } else { &host.art };
        match map.get(&HERO_APP) {
            Some(Art::Ready(texture)) => Some(texture.id()),
            _ => None,
        }
    };
    let on_stage = |f: &Frames, texture: Option<egui::TextureId>| {
        let Some(texture) = texture else { return false };
        let stage = placed(f).stage;
        meshes_drawn(f)
            .iter()
            .any(|(m, _)| m.texture_id == texture && stage.contains(m.calc_bounds().center()))
    };
    // The stage fades from one picture to the next.
    let faded = |f: &mut Frames| (0..6).for_each(|_| drop(f.settle()));
    let (wide, cover) = (art(&f, true), art(&f, false));
    assert!(on_stage(&f, wide) && !on_stage(&f, cover));
    assert_eq!(placed(&f).cover, None, "wide art needs no cover beside it");

    Arc::make_mut(&mut f.hosts.list[0].hero_art).insert(HERO_APP, Art::Missing);
    faded(&mut f);
    let at = placed(&f);
    let sharp = at.cover.expect("the cover stands on the stage");
    assert!(on_stage(&f, cover), "{at:?}");
    assert!(
        sharp.right() == 1240.0 && at.title.right() < sharp.left(),
        "at the end side, clear of the words: {at:?}"
    );

    Arc::make_mut(&mut f.hosts.list[0].art).insert(HERO_APP, Art::Missing);
    faded(&mut f);
    assert!(!on_stage(&f, cover) && placed(&f).cover.is_some(), "a tile");

    let mut f = demo_frames(vec2(1280.0, 800.0));
    let with_art = placed(&f).stage.height();
    f.l.settings.home_artwork = false;
    faded(&mut f);
    assert!(!on_stage(&f, wide) && placed(&f).cover.is_none());
    assert!(placed(&f).stage.height() < with_art, "as high as its words");
}

/// A demo Home whose first game has a cover and no wide art.
fn demo_with_a_cover(size: Vec2) -> Frames {
    let mut f = demo_frames(size);
    Arc::make_mut(&mut f.hosts.list[0].hero_art).insert(HERO_APP, Art::Missing);
    f.settle();
    f
}

/// The same without any art.
fn demo_without_art(size: Vec2) -> Frames {
    let mut f = demo_with_a_cover(size);
    Arc::make_mut(&mut f.hosts.list[0].art).insert(HERO_APP, Art::Missing);
    f.settle();
    f
}

/// On an ultrawide window the art goes from edge to edge and the words stay with the page in its middle.
#[test]
fn on_an_ultrawide_the_words_stay_with_the_page() {
    let f = demo_frames(vec2(2560.0, 1080.0));
    let at = placed(&f);
    let margin = (2560.0 - design_tokens::LAYOUT_STAGE_MAX_WIDTH) / 2.0;
    assert_eq!(at.stage.width(), 2560.0);
    assert_eq!(at.title.left(), margin);
    assert_eq!(text_rect(&f, "Recently played").left(), margin);
}

/// One ruby per screen: Resume, Play, or none when nothing can be started.
#[test]
fn home_has_one_primary_control_whatever_the_state() {
    let mut f = demo_frames(vec2(1280.0, 800.0));
    assert!(
        shows(&f, "Resume")
            && !shows(&f, "Quit game")
            && f.ctx.read_response(Id::unique("hero-options")).is_some(),
        "{:?}",
        f.drawn
    );
    assert_eq!(primary_controls(&f), 1, "running");
    f.l.settings.theme = Theme::Light;
    f.settle();
    assert_eq!(primary_controls(&f), 1, "by day");
    let f = home_with_games(3);
    assert!(shows(&f, "Play"), "{:?}", f.drawn);
    assert_eq!(primary_controls(&f), 1, "idle");
    // Something stops Play: Try again is the quiet way on, never a second ruby.
    let mut f = home_with_games(1);
    f.hosts.list[0].apps = Apps::Failed("The PC did not answer".into());
    f.l.refocus();
    f.settle();
    assert!(shows(&f, "Try again"), "{:?}", f.drawn);
    assert!(primary_controls(&f) <= 1, "with a problem");
}

/// The keyboard starts on Play, then goes to More, the title and the first shelf.
#[test]
fn play_has_the_focus_first_then_tab_goes_on_to_the_shelf() {
    let mut f = demo_frames(vec2(1280.0, 800.0));
    f.l.input_source = crate::input_source::InputSource::Keyboard;
    f.settle();
    for id in ["hero-play", "hero-options", "hero-cover", "heading:recent"] {
        assert_eq!(focused(&f), Some(Id::unique(id)));
        f.press(Key::Tab);
    }
    let at = focused(&f)
        .and_then(|id| f.ctx.read_response(id))
        .expect("focus")
        .rect;
    assert!(
        at.top() > text_rect(&f, "Recently played").bottom(),
        "then the shelf's covers: {at:?}"
    );
}

/// Four games on one PC, all played before.
fn recent_games() -> Frames {
    let mut f = home_with_games(4);
    let pc = &mut f.hosts.list[0];
    pc.apps = Apps::Loaded(Arc::new((1000..1004).map(game).collect()));
    f.l.recents = (0..4)
        .map(|i| crate::config::Recent {
            host: pc.record.unique_id.clone(),
            install_id: format!("install-{i}"),
            app_id: 1000 + i,
            title: String::new(),
            at: 100 - u64::from(i),
        })
        .collect();
    f.settle();
    f
}

/// Down from the stage goes to the first cover of the shelf, sideways to the next, Enter opens its page
/// and Back comes back to it.
#[test]
fn a_pad_goes_from_the_stage_along_the_shelf_and_back() {
    let mut f = recent_games();
    f.l.input_source = crate::input_source::InputSource::Pad(crate::glyphs::Style::Xbox);
    f.ctx
        .memory_mut(|m| m.request_focus(Id::unique("hero-play")));
    f.settle();
    let pc = f.hosts.list[0].id;
    pad_press(&mut f, Key::ArrowDown);
    f.settle();
    assert_eq!(f.l.focused_key, Some(format!("recent:{pc}:1000")));
    pad_press(&mut f, Key::ArrowRight);
    assert_eq!(f.l.focused_key, Some(format!("recent:{pc}:1001")));
    let was = focused(&f);
    pad_press(&mut f, Key::Enter);
    let page = Screen::Game {
        host: pc,
        app: 1001,
    };
    assert_eq!(f.l.screen, page);
    pad_press(&mut f, Key::Escape);
    assert_eq!(f.l.screen, Screen::Home);
    assert_eq!(focused(&f), was);
}

/// A recent game opens on the PC it was played on, even when another PC has the same one.
#[test]
fn a_recent_cover_opens_the_game_on_its_own_pc() {
    let mut f = home_with_games(1);
    let mut hosts = Hosts::without_discovery(
        vec![record("Desk", true, true), record("Den", true, false)],
        Arc::new(|| {}),
    );
    for (n, pc) in hosts.list.iter_mut().enumerate() {
        pc.reach = Reach::Online;
        pc.info = Some(answer(true, 1000));
        pc.native.library = f.hosts.list[0].native.library.clone();
        Arc::make_mut(pc.native.library.as_mut().unwrap()).games[0].running = true;
        pc.apps = Apps::Loaded(Arc::new(vec![game(1000)]));
        pc.record.unique_id = format!("pc-{n}");
    }
    f.hosts = hosts;
    f.settle();
    let second = f.hosts.list[1].id;
    f.l.restore_key = Some(format!("continue:{second}:1000"));
    f.settle();
    let commands = f.press(Key::Enter);
    assert!(!commands.iter().any(|c| matches!(c, Command::Launch { .. })));
    let page = Screen::Game {
        host: second,
        app: 1000,
    };
    assert_eq!(f.l.screen, page);
}

/// A game opened while its PC is away starts only when the player asks for it: not when the PC comes
/// back, and not for the press that was meant for what the button said before.
#[test]
fn a_recent_game_opened_offline_never_starts_when_its_pc_comes_back() {
    let starts = |commands: &[Command]| {
        commands
            .iter()
            .any(|c| matches!(c, Command::Launch { .. } | Command::Wake(_)))
    };
    let mut f = recent_games();
    let pc = f.hosts.list[0].id;
    f.hosts.list[0].reach = Reach::Offline;
    f.l.restore_key = Some(format!("recent:{pc}:1001"));
    f.settle();
    assert!(!starts(&f.press(Key::Enter)));
    let page = Screen::Game {
        host: pc,
        app: 1001,
    };
    assert_eq!(f.l.screen, page, "a cover opens its game's page");
    f.settle();
    let play = Id::unique("game-play");
    f.ctx.memory_mut(|m| m.request_focus(play));
    f.settle();
    assert_eq!(focused(&f), Some(play));

    f.hosts.list[0].reach = Reach::Online;
    let commands = f.press(Key::Enter);
    assert!(!starts(&commands), "meant for the PC that was away");
    for _ in 0..30 {
        assert!(!starts(&f.settle()), "nothing starts by itself");
    }
    let commands = f.press(Key::Enter);
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, Command::Launch { host, app: 1001, .. } if *host == pc)),
        "the player's own press does"
    );
}

/// The menu of a cover opens for the right button and for the pad's key, and starts nothing.
#[test]
fn a_covers_menu_opens_from_the_shelf() {
    let mut f = recent_games();
    let pc = f.hosts.list[0].id;
    f.l.restore_key = Some(format!("recent:{pc}:1001"));
    f.settle();
    let cover = rect_of(&f, focused(&f).expect("the cover"));
    for by_key in [false, true] {
        let commands = if by_key {
            f.press(Key::F2)
        } else {
            f.click_at(cover.center(), egui::PointerButton::Secondary)
        };
        assert!(
            matches!(
                f.l.dialog,
                Dialog::GameMenu {
                    game: GameTarget::Library { app: 1001, .. },
                    ..
                }
            ),
            "by key {by_key}"
        );
        assert_eq!(f.l.screen, Screen::Home);
        assert!(!commands.iter().any(|c| matches!(c, Command::Launch { .. })));
        f.press(Key::Escape);
        assert!(f.no_dialog());
    }
}

#[test]
fn store_heading_opens_just_its_games_and_back_restores_focus() {
    let mut f = store_mix();
    let id = Id::unique("heading:row:store:steam");
    let rect = rect_of(&f, id);
    assert!(rect.height() >= 48.0);
    f.ctx.memory_mut(|m| m.request_focus(id));
    f.settle();
    pad_press(&mut f, Key::Enter);
    assert_eq!(f.l.screen, Screen::AllGames);
    assert_eq!(
        f.l.library_filter,
        console::LibraryFilter::Store("steam".into())
    );
    pad_press(&mut f, Key::Escape);
    assert_eq!(f.l.screen, Screen::Home);
    assert_eq!(focused(&f), Some(id));
}

/// Every word of the stage stays inside the window and its own clip, in the languages with long words.
#[test]
fn nothing_on_the_stage_is_cut_off() {
    use crate::config::Language;
    for language in [Language::English, Language::German] {
        for size in [vec2(960.0, 600.0), vec2(720.0, 600.0), vec2(393.0, 852.0)] {
            let mut f = demo_frames(size);
            f.l.settings.language = language;
            f.settle();
            f.settle();
            let what = format!("{size:?} in {language:?}");
            let window = Rect::from_min_size(Pos2::ZERO, f.size);
            let stage = placed(&f).stage;
            let mut seen = 0;
            for (text, rect, clip) in f
                .placed
                .iter()
                .filter(|(t, r, _)| !t.trim().is_empty() && stage.contains(r.center()))
            {
                seen += 1;
                assert!(
                    window.expand(1.0).contains_rect(*rect),
                    "{what}: {text:?} leaves the window: {rect:?}"
                );
                assert!(
                    rect.left() >= clip.left() - 1.0 && rect.right() <= clip.right() + 1.0,
                    "{what}: {text:?} runs past its clip: {rect:?} {clip:?}"
                );
            }
            assert!(seen >= 4, "{what}: its words: {:?}", f.placed);
        }
    }
}

/// A long title gets smaller, then takes more rows, and the stage grows with it: it never meets the bar,
/// the buttons or the cover.
#[test]
fn a_long_title_stays_between_the_bar_and_the_buttons() {
    for (size, tv) in [
        (vec2(1280.0, 720.0), false),
        (vec2(960.0, 540.0), true),
        (vec2(960.0, 540.0), false),
        (vec2(720.0, 600.0), false),
        (vec2(393.0, 852.0), false),
    ] {
        let mut f = demo_with_a_cover(size);
        f.l.tv = tv;
        let pc = &mut f.hosts.list[0];
        let library = Arc::make_mut(pc.native.library.as_mut().unwrap());
        library.revision = "long".into();
        let game = library
            .games
            .iter_mut()
            .find(|g| g.app_id == HERO_APP as u32)
            .unwrap();
        game.title = "The Long Road Beyond the Northern Mountains: Anniversary Edition".into();
        f.settle();
        let at = placed(&f);
        let play = rect_of(&f, Id::unique("hero-play"));
        let cover = at.cover.expect("the cover");
        assert!(
            at.title.top() > frame::bar_band(&f.ctx).max && at.title.bottom() < play.top(),
            "{size:?}, tv {tv}: {at:?} {play:?}"
        );
        assert!(
            !at.title.intersects(cover),
            "{size:?}, tv {tv}: {at:?} meets its cover"
        );
        assert!(at.title.left() >= 16.0 && at.title.right() <= size.x - 16.0);
    }
}

/// No games: the PC's name, one sentence and the one way on, at the start side under the bar.
#[test]
fn with_no_games_home_says_so_and_what_to_do() {
    let line = "No games here yet. Add them on the PC, then refresh.";
    let f = home_with_stores(&[]);
    let at = placed(&f);
    assert!(at.cover.is_none() && f.ctx.read_response(Id::unique("hero-play")).is_none());
    assert_eq!(
        f.drawn.iter().filter(|t| *t == line).count(),
        1,
        "said once: {:?}",
        f.drawn
    );
    let (words, way) = (text_rect(&f, line), text_rect(&f, "Refresh"));
    assert_eq!(words.left(), 40.0);
    assert!(at.title.bottom() < words.top() && words.bottom() < way.top());
    assert!(at.stage.height() < 400.0, "as high as its words: {at:?}");
}

/// The words over art read at 4.5:1 whatever the art is: white behind them at night, black by day. High
/// contrast keeps 7:1.
#[test]
fn the_scrim_makes_the_words_readable_over_any_art() {
    let mix = |canvas: Color32, art: u8, alpha: f32| {
        let one = |c: u8| (f32::from(c) * alpha + f32::from(art) * (1.0 - alpha)).round() as u8;
        Color32::from_rgb(one(canvas.r()), one(canvas.g()), one(canvas.b()))
    };
    let contrast = |a: Color32, b: Color32| {
        let (a, b) = (cards::tile_luminance(a), cards::tile_luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    };
    for look in [Look::Night, Look::Day, Look::Oled, Look::HighContrast] {
        crate::theme::own_look(look);
        let worst = if look == Look::Day { 0 } else { 255 };
        let ground = mix(*NIGHT, worst, stage::words_scrim());
        let least = if look == Look::HighContrast { 7.0 } else { 4.5 };
        for ink in [*ON_SURFACE, *ON_SURFACE_VARIANT] {
            let ratio = contrast(ink, ground);
            assert!(ratio >= least, "{look:?}: {ink:?} is {ratio:.2}:1");
        }
    }
    crate::theme::own_palette();
}

// One test for each look: together they took 147 to 180 s on GitHub's Macs, three minutes at most are allowed.
#[test]
#[ignore = "writes PNGs; set NIGHTJAR_SHOTS"]
fn hero_stage_night_screenshots() {
    hero_stage_shots("night", Theme::Dark, false);
}

#[test]
#[ignore = "writes PNGs; set NIGHTJAR_SHOTS"]
fn hero_stage_day_screenshots() {
    hero_stage_shots("day", Theme::Light, false);
}

#[test]
#[ignore = "writes PNGs; set NIGHTJAR_SHOTS"]
fn hero_stage_oled_screenshots() {
    hero_stage_shots("oled", Theme::Oled, false);
}

#[test]
#[ignore = "writes PNGs; set NIGHTJAR_SHOTS"]
fn hero_stage_high_contrast_screenshots() {
    hero_stage_shots("high-contrast", Theme::Dark, true);
}

/// Home in one look and each window, with wide art, with a cover, without art, and with no games at all.
fn hero_stage_shots(look_name: &str, theme: Theme, high: bool) {
    const WINDOWS: [(&str, [f32; 2], f32, bool); 8] = [
        ("1280x800", [1280.0, 800.0], 1.5, false),
        ("1920x1080", [1920.0, 1080.0], 1.0, false),
        ("2560x1080", [2560.0, 1080.0], 1.0, false),
        ("720x600", [720.0, 600.0], 1.5, false),
        ("tv", [960.0, 540.0], 2.0, true),
        ("handheld", [960.0, 540.0], 2.0, false),
        ("tablet", [834.0, 1194.0], 1.0, false),
        ("phone", [393.0, 852.0], 2.0, false),
    ];
    let Some(dir) = std::env::var_os("NIGHTJAR_SHOTS").map(std::path::PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&dir).expect("the folder for the screenshots");
    let only = std::env::var("NIGHTJAR_SHOTS_ONLY").unwrap_or_default();
    for (window_name, size, ppp, tv) in WINDOWS {
        for state in ["art", "cover", "no-art", "no-games"] {
            let name = format!("hero-{state}-{look_name}-{window_name}");
            if !(only.is_empty() || only.split(',').any(|p| name.contains(p))) {
                continue;
            }
            let size = Vec2::from(size);
            let mut f = match state {
                "art" => demo_frames(size),
                "cover" => demo_with_a_cover(size),
                "no-art" => demo_without_art(size),
                _ => home_with_stores(&[]),
            };
            f.size = size;
            f.native_ppp = ppp;
            f.l.tv = tv;
            if tv {
                f.l.input_source = crate::input_source::InputSource::Remote;
            }
            f.l.settings.theme = theme;
            f.l.settings.high_contrast = high;
            // Past every fade and spring: what the page looks like at rest.
            for _ in 0..6 {
                f.settle();
            }
            f.shoot(&dir, &name);
        }
    }
}
