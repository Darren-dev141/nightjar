//! The offer to take over Moonlight's PCs: when it shows, what it says, and that only a click on
//! it asks for anything.

use super::*;
use crate::strings::{Lang, with_lang};
use crate::ui::FromMoonlight;

const TITLE: &str = "Moonlight is on this computer";
const TAKE: &str = "Use its PCs";
const CHOOSE: &str = "Choose file…";
const FOLDER: &str =
    "~/.var/app/com.moonlight_stream.Moonlight/config/Moonlight Game Streaming Project";

fn found() -> Option<FromMoonlight> {
    Some(FromMoonlight {
        found: true,
        folder: None,
    })
}

fn sandboxed() -> Option<FromMoonlight> {
    Some(FromMoonlight {
        found: false,
        folder: Some(FOLDER.into()),
    })
}

/// The first run with this offer, with no PC found or one that is not paired.
fn first_run(offer: Option<FromMoonlight>, pc: bool) -> Frames {
    let mut f = first_run_frames(if pc {
        vec![record("Studio", false, false)]
    } else {
        Vec::new()
    });
    for host in &mut f.hosts.list {
        host.reach = Reach::Online;
    }
    f.l.from_moonlight = offer;
    f.l.go(Screen::Hosts);
    rest(&mut f);
    f
}

fn rest(f: &mut Frames) {
    for _ in 0..4 {
        f.settle();
    }
}

fn said(f: &Frames, part: &str) -> bool {
    f.drawn.iter().any(|text| text.contains(part))
}

#[test]
fn the_first_run_offers_moonlights_pcs_and_says_what_it_means() {
    for pc in [false, true] {
        let mut f = first_run(found(), pc);
        assert!(shows(&f, TITLE) && shows(&f, TAKE) && shows(&f, "Not now"));
        assert!(said(&f, "one device with one set of permissions"));
        assert!(said(&f, "Unpairing one unpairs both"));
        // The page's own first action keeps the focus.
        assert!(focus_shows(&f, if pc { "Pair" } else { "Add PC" }), "{pc}");
        let commands = click_text(&mut f, TAKE);
        assert!(matches!(commands.as_slice(), [Command::FromMoonlight]));
        assert!(!f.l.settings.moonlight_offer_seen, "it may fail");
    }
}

#[test]
fn not_now_puts_the_card_away_for_good_but_add_pc_keeps_it() {
    let mut f = first_run(found(), false);
    let commands = click_text(&mut f, "Not now");
    assert!(matches!(commands.as_slice(), [Command::SaveSettings]));
    assert!(f.l.settings.moonlight_offer_seen);
    rest(&mut f);
    assert!(!shows(&f, TITLE));
    assert!(focus_shows(&f, "Add PC"));
    f.l.add_host_dialog();
    f.settle();
    assert!(click_text(&mut f, "From Moonlight").is_empty());
    f.settle();
    assert!(matches!(f.l.dialog, Dialog::FromMoonlight));
    assert!(focus_shows(&f, TAKE) && shows(&f, CHOOSE));
    let commands = click_text(&mut f, TAKE);
    assert!(matches!(commands.as_slice(), [Command::FromMoonlight]));
    f.settle();
    assert!(matches!(f.l.dialog, Dialog::None));
}

#[test]
fn a_computer_without_moonlight_gets_no_card() {
    for offer in [None, Some(FromMoonlight::default())] {
        let mut f = first_run(offer.clone(), false);
        assert!(!shows(&f, TITLE) && !shows(&f, "Not now"));
        f.l.add_host_dialog();
        f.settle();
        // A TV or a phone has no such file at all; a computer may have a portable copy.
        assert_eq!(shows(&f, "From Moonlight"), offer.is_some());
    }
    // Nothing to offer while Nightjar's own key is being made or can't be read.
    let mut f = first_run(found(), false);
    f.l.identity_ready = false;
    rest(&mut f);
    assert!(!shows(&f, TITLE));
}

#[test]
fn a_sandboxed_nightjar_gets_no_card_and_names_the_folder_under_add_pc() {
    let mut f = first_run(sandboxed(), false);
    assert!(!said(&f, "Moonlight") && !shows(&f, "Not now"));
    f.l.ask(Dialog::FromMoonlight);
    f.settle();
    assert!(focus_shows(&f, CHOOSE) && !shows(&f, TAKE));
    assert!(said(&f, FOLDER) && said(&f, "Moonlight.conf"));
    let commands = click_text(&mut f, CHOOSE);
    assert!(matches!(
        commands.as_slice(),
        [Command::ChooseMoonlightFile]
    ));
}

/// With a PC paired here the words no longer promise a pairing.
#[test]
fn with_a_paired_pc_the_dialog_says_that_nightjars_key_stays() {
    let mut f = Frames::new(record("PC", true, false), Reach::Online);
    f.l.from_moonlight = found();
    f.l.ask(Dialog::FromMoonlight);
    f.settle();
    assert!(said(&f, "its own pairing stays") && !said(&f, "without pairing again"));
    let commands = click_text(&mut f, "Add its PCs");
    assert!(matches!(commands.as_slice(), [Command::FromMoonlight]));
}

/// Every language, in the smallest window and a TV's: the card's words and buttons stay inside
/// the page, and the dialog inside the window.
#[test]
fn the_card_and_the_dialog_fit_every_language() {
    for lang in Lang::all() {
        with_lang(lang, || {
            for (offer, size) in [
                (found(), vec2(360.0, 640.0)),
                (sandboxed(), vec2(360.0, 640.0)),
                (sandboxed(), vec2(1280.0, 720.0)),
            ] {
                let mut f = first_run_frames(Vec::new());
                f.size = size;
                let card = offer.as_ref().is_some_and(|offer| offer.found);
                f.l.from_moonlight = offer;
                f.l.go(Screen::Hosts);
                rest(&mut f);
                let words = tr("Not now");
                for (text, rect, _) in &f.placed {
                    if text == words || text.contains("Moonlight") {
                        assert!(
                            rect.left() >= 0.0 && rect.right() <= size.x,
                            "{lang:?} {size:?} {text}: {rect:?}"
                        );
                    }
                }
                assert_eq!(shows(&f, words), card, "{lang:?} {size:?}");
                f.l.ask(Dialog::FromMoonlight);
                rest(&mut f);
                let area = Id::unique("from-moonlight");
                let rect = f.ctx.memory(|m| m.area_rect(area)).unwrap();
                assert!(
                    Rect::from_min_size(Pos2::ZERO, size).contains_rect(rect),
                    "{lang:?} {size:?} {rect:?}"
                );
            }
        });
    }
}
