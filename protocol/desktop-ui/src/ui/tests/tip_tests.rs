//! Home's stream tip: what it says, what its buttons send, and when it stays away.

use super::*;
use rubylight_native_api::advice::{Change, Codec, Finding, Kind, Place, Setup, ShownAt, Side};

const SENTENCE: &str = "On this device, HEVC pictures are shown 3 ms sooner than AV1.";

fn finding() -> Finding {
    let side = |shown_ms| Side {
        streams: 6,
        minutes: 190,
        shown_ms: Some(shown_ms),
        shown_at: ShownAt::Screen,
        lossy: Some(0),
        ..Side::default()
    };
    Finding {
        id: "sooner:av1>hevc".into(),
        kind: Kind::Sooner,
        missed: false,
        change: Change::Codec {
            from: Codec::Av1,
            to: Codec::Hevc,
        },
        setup: Setup::default(),
        place: Place::default(),
        now: side(14.),
        other: Some(side(11.)),
        gain: 3.,
    }
}

fn home_with(says: TipSays) -> Frames {
    let mut f = home_with_games(3);
    f.l.tip = Some(TipView::new("Desk".into(), says));
    f
}

fn home_with_tip() -> Frames {
    home_with(TipSays::Finding(Box::new(finding())))
}

fn answers(commands: &[Command]) -> Vec<TipAction> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Tip(action) => Some(*action),
            _ => None,
        })
        .collect()
}

#[test]
fn the_tip_says_its_sentence_once_and_leaves_the_focus_alone() {
    let mut f = home_with_tip();
    let commands = f.settle();
    assert_eq!(answers(&commands), [TipAction::Seen], "told once");
    for text in [
        "Stream tip · Desk",
        SENTENCE,
        "Switch to HEVC",
        "No thanks",
        "Why?",
    ] {
        assert!(shows(&f, text), "{text}: {:?}", f.drawn);
    }
    assert!(
        !focus_shows(&f, "Switch to HEVC"),
        "coming back to play goes on as before"
    );
    // The same tip read again was seen already; another one was not.
    let again = TipView::new("Desk".into(), TipSays::Finding(Box::new(finding())));
    f.l.tip = f.l.tip.take().and_then(|tip| tip.replaced_by(Some(again)));
    assert!(answers(&f.settle()).is_empty());
    let done = TipView::new("Desk".into(), TipSays::Done(finding().change));
    f.l.tip = f.l.tip.take().and_then(|tip| tip.replaced_by(Some(done)));
    assert_eq!(answers(&f.settle()), [TipAction::Seen]);
}

#[test]
fn each_button_sends_its_answer() {
    for (button, action) in [
        ("Switch to HEVC", TipAction::Accept),
        ("No thanks", TipAction::Dismiss),
    ] {
        let mut f = home_with_tip();
        f.settle();
        assert_eq!(answers(&click_text(&mut f, button)), [action], "{button}");
    }
    let mut f = home_with(TipSays::Done(finding().change));
    f.settle();
    assert!(shows(&f, "HEVC is now set for Desk."), "{:?}", f.drawn);
    assert_eq!(answers(&click_text(&mut f, "Undo")), [TipAction::Undo]);
    let mut f = home_with(TipSays::Done(finding().change));
    f.settle();
    assert_eq!(answers(&click_text(&mut f, "OK")), [TipAction::Close]);
}

#[test]
fn why_shows_both_sides_and_nothing_to_decide() {
    let mut f = home_with_tip();
    f.settle();
    click_text(&mut f, "Why?");
    f.settle();
    for text in [
        "Why this tip?",
        "AV1 · Streams: 6 · 190 min",
        "Shown after 14 ms",
        "HEVC · Streams: 6 · 190 min",
        "Shown after 11 ms",
        "Pictures lost in 0 % of the seconds",
    ] {
        assert!(shows(&f, text), "{text}: {:?}", f.drawn);
    }
    let commands = click_text(&mut f, "Back");
    assert!(answers(&commands).is_empty(), "the card is still there");
    f.settle();
    assert!(f.no_dialog());
    assert!(shows(&f, "No thanks"));
}

#[test]
fn a_change_that_did_not_help_offers_the_way_back() {
    let mut missed = finding();
    missed.missed = true;
    missed.change = missed.change.back();
    let mut f = home_with(TipSays::Finding(Box::new(missed)));
    f.settle();
    for text in [
        "HEVC did not bring what was expected here. Go back to AV1?",
        "Go back to AV1",
        "Keep HEVC",
    ] {
        assert!(shows(&f, text), "{text}: {:?}", f.drawn);
    }
    assert_eq!(
        answers(&click_text(&mut f, "Keep HEVC")),
        [TipAction::Dismiss]
    );
}

#[test]
fn a_router_that_leaves_its_channel_is_a_hint_without_a_setting() {
    let hint = Finding {
        id: "router".into(),
        kind: Kind::Router,
        change: Change::Router,
        now: Side {
            streams: 6,
            troubled: 5,
            router_scan_ms: Some(5_012),
            ..Side::default()
        },
        other: None,
        ..finding()
    };
    let mut f = home_with(TipSays::Finding(Box::new(hint)));
    f.settle();
    for text in [
        "Your Wi-Fi router leaves its channel every 5 seconds to look at others, and the picture stalls each time.",
        "A fixed Wi-Fi channel in the router’s settings may stop this.",
        "Got it",
    ] {
        assert!(shows(&f, text), "{text}: {:?}", f.drawn);
    }
    assert!(!shows(&f, "No thanks"));
    click_text(&mut f, "Why?");
    f.settle();
    assert!(shows(&f, "Seen in streams: 5 of 6"), "{:?}", f.drawn);
    f.l.dialog = Dialog::None;
    f.settle();
    assert_eq!(answers(&click_text(&mut f, "Got it")), [TipAction::Dismiss]);
}

#[test]
fn a_tip_waits_behind_a_dialog_and_a_device_that_asks_to_pair() {
    let mut f = home_with_tip();
    f.l.ask(Dialog::Message {
        title: "Notice".into(),
        body: "Something".into(),
    });
    assert!(answers(&f.settle()).is_empty(), "not seen, so not counted");
    assert!(!shows(&f, SENTENCE));
    f.l.dialog = Dialog::None;
    assert_eq!(answers(&f.settle()), [TipAction::Seen]);

    let mut f = approving_frames(true);
    f.hosts.list[0].native.pairing_requests = vec![tv_request("1")];
    f.l.go(Screen::Home);
    f.l.tip = Some(TipView::new(
        "Desk".into(),
        TipSays::Finding(Box::new(finding())),
    ));
    assert!(answers(&f.settle()).is_empty());
}

/// It comes when a PC answers, seconds after the start: Play must not move away under the pointer.
#[test]
fn a_tip_that_comes_late_waits_until_home_opens_again() {
    let mut f = home_with_tip();
    f.l.tip.as_mut().unwrap().late = true;
    assert!(answers(&f.settle()).is_empty());
    assert!(!shows(&f, SENTENCE));
    f.l.go(Screen::AllGames);
    f.settle();
    f.l.go(Screen::Home);
    assert_eq!(answers(&f.settle()), [TipAction::Seen]);
    assert!(shows(&f, SENTENCE));
}

#[test]
fn the_card_fits_a_phone_and_a_small_window() {
    let mut f = home_with_tip();
    fit_150(&mut f);
    assert_fits(&f, "stream tip", false);
}

/// It stands between the stage and the first shelf: Down from Play goes to its button and on to the
/// games, and Up comes back the same way.
#[test]
fn the_arrow_keys_pass_the_tip_between_play_and_the_games() {
    let mut f = home_with_tip();
    f.l.input_source = crate::input_source::InputSource::Keyboard;
    f.settle();
    let play = Id::unique("hero-play");
    let sentence = f.placed.iter().find(|(t, ..)| t == SENTENCE);
    let sentence = sentence.expect("the tip is on the page").1;
    let at = |f: &Frames, id| f.ctx.read_response(id).expect("on the page").rect;
    let focused = |f: &Frames| f.ctx.memory(|m| m.focused());
    assert!(sentence.top() > at(&f, play).bottom());
    f.ctx.memory_mut(|m| m.request_focus(play));
    f.settle();
    f.press(Key::ArrowDown);
    f.settle();
    assert_eq!(f.l.focused_key.as_deref(), Some("tip-main"));
    f.press(Key::ArrowDown);
    f.settle();
    let first = f.l.focused_key.clone().unwrap_or_default();
    assert!(first.contains(":game:"), "the first game, not {first:?}");
    let mut passed = false;
    for _ in 0..4 {
        f.press(Key::ArrowUp);
        f.settle();
        passed |= f.l.focused_key.as_deref() == Some("tip-main");
        if focused(&f) == Some(play) {
            break;
        }
    }
    assert!(passed, "Up from the shelf stops on the tip");
}

/// The other two cards in that place let the keys go on to the first game too, not to its shelf's heading.
#[test]
fn down_from_the_pairing_banner_and_the_setup_card_goes_to_the_first_game() {
    for card in ["pairing-banner", "setup-card-dismiss"] {
        let mut f = approving_frames(true);
        let games = home_with_games(3);
        f.hosts.list[0].native.library = games.hosts.list[0].native.library.clone();
        if card == "pairing-banner" {
            f.hosts.list[0].native.pairing_requests = vec![tv_request("1")];
        } else {
            f.l.settings.setup_card_host = Some(f.hosts.list[0].id);
        }
        f.l.go(Screen::Home);
        f.settle();
        f.ctx
            .memory_mut(|m| m.request_focus(Id::unique("hero-play")));
        f.settle();
        f.press(Key::ArrowDown);
        f.settle();
        assert_eq!(f.l.focused_key.as_deref(), Some(card));
        f.press(Key::ArrowDown);
        f.settle();
        let first = f.l.focused_key.clone().unwrap_or_default();
        assert!(first.contains(":game:"), "{card}: {first:?}");
    }
}

/// In a narrow window the buttons stand in two lines: Down goes through both before it leaves the card.
#[test]
fn down_goes_through_the_tips_own_lines_first() {
    let mut f = home_with_tip();
    f.size = vec2(320.0, 900.0);
    f.settle();
    let top = |f: &Frames, words: &str| {
        let at = f.placed.iter().find(|(t, ..)| t == words);
        at.expect("a button of the tip").1.top()
    };
    assert!(top(&f, "No thanks") > top(&f, "Switch to HEVC") + 20.0);
    f.l.restore_key = Some("tip-main".into());
    f.settle();
    let mut keys = Vec::new();
    for _ in 0..3 {
        keys.extend(f.l.focused_key.clone());
        f.press(Key::ArrowDown);
        f.settle();
    }
    assert_eq!(keys[..2], ["tip-main", "tip-other"]);
    assert!(keys[2].contains(":game:"), "{keys:?}");
}

/// One card at a time: after the first pairing Home first says that everything is ready.
#[test]
fn the_tip_waits_for_the_setup_card() {
    let mut f = home_with_tip();
    f.l.settings.setup_card_host = Some(f.hosts.list[0].id);
    assert!(answers(&f.settle()).is_empty(), "not seen, so not counted");
    assert!(shows(&f, "Everything is ready") && !shows(&f, SENTENCE));
    f.l.settings.setup_card_host = None;
    assert_eq!(answers(&f.settle()), [TipAction::Seen]);
}
