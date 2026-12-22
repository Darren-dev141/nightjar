use super::*;
use crate::radial_wheel::{PollAction, RadialWheelState, StartUpAction};
use crate::shortcuts::Shortcuts;
use serde_json::{Value, json};

fn saved(entries: &[(&str, &str)]) -> Shortcuts {
    let mut all = Shortcuts::default();
    for (name, chord) in entries {
        all.save_chord(None, name, chord, "desktop").unwrap();
    }
    all
}

fn slot_of(shortcut: &Shortcut) -> Slot {
    Slot::shortcut(&shortcut.id, &shortcut.keys).unwrap()
}

/// Every choice a client can offer.
fn every_slot() -> Vec<Slot> {
    let mut all: Vec<Slot> = Sector::ALL.map(Slot::Action).to_vec();
    all.extend(tiles().map(|t| Slot::Tile(t.id)));
    all.extend(shortcuts::BUILT_INS.iter().map(|b| Slot::BuiltIn(b.id)));
    all.extend(
        saved(&[("Task", "CTRL+SHIFT+ESC"), ("Start", "WIN")])
            .data
            .iter()
            .map(slot_of),
    );
    // Android saves keys the desktop has no name for.
    all.push(Slot::shortcut("a1b2-c3", &["ANDROID_KEYCODE_300".into()]).unwrap());
    all.push(Slot::Empty);
    all
}

/// Today's wheel: the same action, countdown and way out in each place, from no setting at all.
#[test]
fn without_a_setting_the_wheel_is_the_usual_eight() {
    for text in ["", "action:control_center", ",,,,,,,"] {
        let wheel = Wheel::parse(text);
        assert_eq!(wheel, Wheel::default(), "{text}");
        assert_eq!(wheel.encode(), "");
        assert_eq!(
            wheel.countdown_places(),
            Sector::Disconnect.place().bit(),
            "as RadialWheelState::new has it"
        );
        for sector in Sector::ALL {
            let seat = wheel.seat(sector.place(), &[], HostPlatform::Windows);
            assert_eq!(seat, Seat::Action(sector));
        }
    }
    let mut set = RadialWheelState::new();
    set.set_countdown_places(Wheel::default().countdown_places());
    assert_eq!(set, RadialWheelState::new());
}

#[test]
fn every_text_reads_back_in_every_place() {
    for slot in every_slot() {
        assert_eq!(Slot::parse(&slot.text()), Some(slot.clone()));
        for place in Place::ALL {
            let mut wheel = Wheel::default();
            wheel.set(place, slot.clone()).unwrap();
            let text = wheel.encode();
            assert_eq!(Wheel::parse(&text), wheel, "{text}");
            assert!(text.len() < MAX_BYTES);
        }
    }
    let longest = Slot::shortcut(&"i".repeat(64), &vec!["K".repeat(64); MAX_KEYS]).unwrap();
    let mut wheel = Wheel::default();
    for place in &Place::ALL[1..] {
        wheel.set(*place, longest.clone()).unwrap();
    }
    assert!(wheel.encode().len() < MAX_BYTES);
    assert_eq!(Wheel::parse(&wheel.encode()), wheel);
}

#[test]
fn an_unknown_or_missing_text_keeps_that_places_usual_action() {
    let wheel = Wheel::parse("tile:zoom,action:teleport,none,tile:server_commands,shortcut:x");
    assert_eq!(wheel.slot(Place::ALL[0]), &Slot::Tile("zoom"));
    assert_eq!(wheel.slot(Place::ALL[2]), &Slot::Empty);
    for i in [1, 3, 4, 5, 6, 7] {
        assert_eq!(wheel.slot(Place::ALL[i]), &Slot::Action(Sector::ALL[i]));
    }
    for unreadable in [
        "{\"version\":2}".to_owned(),
        ["none"; 9].join(","),
        "x".repeat(MAX_BYTES + 1),
    ] {
        assert_eq!(Wheel::parse(&unreadable), Wheel::default());
    }
    for bad in [
        "shortcut:a b:WIN",
        "shortcut:a:",
        "shortcut:a:WIN++TAB",
        "keys:alt_tab",
        "tile:mouse_cursor",
        "tile:suspend_game",
        "",
    ] {
        assert_eq!(Slot::parse(bad), None, "{bad}");
    }
}

/// A tile that is one of the wheel's own actions is that action, and the rest are the ones the
/// Control Center's buttons can have, without PC commands.
#[test]
fn a_choice_has_one_name_and_pc_commands_are_no_choice() {
    assert_eq!(
        Slot::parse("tile:overlay"),
        Some(Slot::Action(Sector::StatsOverlay))
    );
    assert_eq!(
        Slot::parse("tile:close_game"),
        Some(Slot::Tile("quit_game"))
    );
    let ids: Vec<&str> = tiles().map(|t| t.id).collect();
    assert_eq!(
        ids,
        [
            "keyboard",
            "shortcuts",
            "touch_mode",
            "onscreen_controls",
            "bitrate",
            "video_output",
            "zoom",
            "magnifier",
            "clipboard_send",
            "clipboard_receive",
            "overlay_page",
            "native_page",
            "quit_game",
        ]
    );
    assert!(tiles().all(|t| t.label.is_some()));
}

/// Disconnect and Quit game count down wherever they sit, by stick and by touch, and nothing else
/// does.
#[test]
fn every_way_out_counts_down_in_every_place() {
    for slot in every_slot() {
        let ends = slot == Slot::Action(Sector::Disconnect) || slot == Slot::Tile("quit_game");
        assert_eq!(slot.counts_down(), ends, "{slot:?}");
        for place in Place::ALL {
            let mut wheel = Wheel::default();
            wheel.set(place, slot.clone()).unwrap();
            let mut state = RadialWheelState::new();
            state.set_countdown_places(wheel.countdown_places());
            state.on_start_down(true, 1, false, 0);
            assert!(state.on_hold_expired(1));
            state.set_selected_place(Some(place));
            let up = state.on_start_up(1, 500);
            if ends {
                assert_eq!(up, StartUpAction::StartDisconnectCountdown);
                assert_eq!(state.poll(true, 2_499), PollAction::None);
                assert_eq!(state.poll(true, 2_500), PollAction::DisconnectReady(place));
            } else {
                assert_eq!(up, StartUpAction::Commit(place));
            }
        }
    }
}

#[test]
fn the_last_way_out_stays_and_a_file_without_one_gets_the_control_center() {
    let [center, disconnect] = [Sector::ControlCenter, Sector::Disconnect].map(Sector::place);
    let mut wheel = Wheel::default();
    assert!(!wheel.is_last_way_out(center) && !wheel.is_last_way_out(disconnect));
    wheel.set(center, Slot::BuiltIn("switch_window")).unwrap();
    assert!(wheel.is_last_way_out(disconnect));
    // Quitting the game is no way back to the menu.
    let before = wheel.clone();
    for slot in every_slot().into_iter().filter(|s| !s.is_way_out()) {
        assert_eq!(wheel.set(disconnect, slot), Err(LastWayOut));
        assert_eq!(wheel, before);
    }
    wheel
        .set(disconnect, Slot::Action(Sector::ControlCenter))
        .unwrap();

    let by_hand = Wheel::parse(&["none"; 8].join(","));
    assert_eq!(by_hand.slot(center), &Slot::Action(Sector::ControlCenter));
    assert_eq!(by_hand.slot(disconnect), &Slot::Empty);
    assert!(Wheel::windows().places.iter().any(Slot::is_way_out));
}

/// A deleted shortcut leaves an empty place, never the next one in the list, even though the
/// desktop gives the next new one its ID, and even when nobody told the wheel.
#[test]
fn a_deleted_shortcut_leaves_its_place_empty() {
    let mut all = saved(&[("Start", "WIN"), ("Copy", "CTRL+C")]);
    let place = Place::ALL[2];
    let mut wheel = Wheel::default();
    wheel.set(place, slot_of(&all.data[1])).unwrap();
    let missed = wheel.clone();
    let before = all.data.clone();
    let id = all.data[1].id.clone();
    assert_eq!(
        wheel.seat(place, &all.data, HostPlatform::Windows),
        Seat::Shortcut(&before[1])
    );

    all.remove(&id).unwrap();
    assert!(wheel.follow(&before, &all.data));
    assert_eq!(wheel.slot(place), &Slot::Empty);
    let again = all.save_chord(None, "Lock", "WIN+L", "desktop").unwrap();
    assert_eq!(again, id, "the desktop uses the ID again");
    for wheel in [wheel, missed] {
        let seat = wheel.seat(place, &all.data, HostPlatform::Windows);
        assert_eq!(seat, Seat::Empty);
    }
}

#[test]
fn a_place_follows_its_shortcut_to_a_new_name_order_or_keys() {
    let mut all = saved(&[("Start", "WIN"), ("Copy", "CTRL+SHIFT+C")]);
    let id = all.data[1].id.clone();
    let place = Place::ALL[5];
    let mut wheel = Wheel::default();
    wheel.set(place, slot_of(&all.data[1])).unwrap();

    let before = all.data.clone();
    all.save_chord(Some(&id), "Copy it", "c + ctrl + shift", "desktop")
        .unwrap();
    all.move_to(&id, 0).unwrap();
    assert!(!wheel.follow(&before, &all.data));
    let seat = wheel.seat(place, &all.data, HostPlatform::Windows);
    assert_eq!(seat, Seat::Shortcut(&all.data[0]));

    let before = all.data.clone();
    all.save_chord(Some(&id), "Paste", "CTRL+V", "desktop")
        .unwrap();
    assert!(wheel.follow(&before, &all.data));
    let seat = wheel.seat(place, &all.data, HostPlatform::Windows);
    assert_eq!(seat, Seat::Shortcut(&all.data[0]));

    // An imported list with the same ID and other keys is another shortcut.
    let mut imported = all.clone();
    imported
        .save_chord(Some(&id), "Theirs", "ALT+F4", "desktop")
        .unwrap();
    let seat = wheel.seat(place, &imported.data, HostPlatform::Windows);
    assert_eq!(seat, Seat::Empty);
    // Importing the player's own export again changes nothing; theirs empties the place for good.
    assert!(!wheel.retain(&all.data));
    assert!(wheel.retain(&imported.data));
    assert!(!wheel.follow(&all.data, &imported.data));
    assert_eq!(wheel.slot(place), &Slot::Empty);
}

#[test]
fn a_built_in_chord_has_the_pcs_own_keys_or_none() {
    let wheel = Wheel::windows();
    let keys = |platform| match wheel.seat(Place::ALL[1], &[], platform) {
        Seat::BuiltIn { id, keys } => (id, keys),
        other => panic!("{other:?}"),
    };
    let alt_tab: &[&str] = &["ALT", "TAB"];
    let cmd_tab: &[&str] = &["WIN", "TAB"];
    assert_eq!(
        keys(HostPlatform::Windows),
        ("switch_window", Some(alt_tab))
    );
    assert_eq!(
        keys(HostPlatform::Unknown),
        ("switch_window", Some(alt_tab))
    );
    assert_eq!(keys(HostPlatform::MacOs), ("switch_window", Some(cmd_tab)));
    // Linux has no Task Manager chord of its own: the place is dimmed, not sent anyway.
    assert_eq!(
        wheel.seat(Place::ALL[3], &[], HostPlatform::Linux),
        Seat::BuiltIn {
            id: "task_manager",
            keys: None
        }
    );
    for chords in [shortcuts::BUILT_INS_LINUX, shortcuts::BUILT_INS_MACOS] {
        assert!(chords.iter().all(|c| Slot::built_in(c.id).is_some()));
    }
}

fn call(request: Value) -> Value {
    serde_json::from_str(&json::call(&request.to_string())).unwrap()
}

#[test]
fn android_reads_the_same_wheel_through_json() {
    let all = saved(&[("Copy", "CTRL+C")]);
    let read = |slots: &str| {
        call(json!({"op": "read", "slots": slots, "saved": all.data, "host_platform": null}))["ok"]
            .clone()
    };
    let usual = read("");
    for sector in Sector::ALL {
        let seat = &usual[sector.place().index()];
        assert_eq!(seat["kind"], "action");
        assert_eq!(seat["id"], sector.key());
        assert_eq!(seat["countdown"], sector.requires_countdown());
        assert_eq!(seat["last_way_out"], false);
    }

    let choices = call(json!({"op": "choices", "saved": all.data}))["ok"].clone();
    let mut slots = String::new();
    let texts: Vec<Value> = ["shortcuts", "keys", "tiles", "actions"]
        .iter()
        .flat_map(|group| choices[*group].as_array().unwrap().clone())
        .collect();
    for choice in &texts {
        // Whatever the list offers can be put in a place, and reads back as chosen.
        let set = call(json!({"op": "set", "slots": slots, "place": 4, "text": choice["text"]}));
        slots = set["ok"].as_str().unwrap().to_owned();
        let seat = &read(&slots)[4];
        assert_eq!(seat["id"], choice["id"]);
        assert_eq!(seat["text"], choice["text"]);
    }
    let copy = call(json!({"op": "set", "slots": "", "place": 0, "text": texts[0]["text"]}));
    let copy = copy["ok"].as_str().unwrap();
    assert_eq!(read(copy)[0]["name"], "Copy");
    assert_eq!(read(copy)[7]["last_way_out"], true);
    let refused = call(json!({"op": "set", "slots": copy, "place": 7, "text": "none"}));
    assert_eq!(refused, json!({"error": "last_way_out"}));
    let gone = call(json!({"op": "follow", "slots": copy, "before": all.data, "after": []}));
    assert_eq!(read(gone["ok"].as_str().unwrap())[0]["kind"], "none");
    let kept = call(json!({"op": "retain", "slots": copy, "saved": all.data}));
    assert_eq!(kept["ok"], copy);
    let replaced = call(json!({"op": "retain", "slots": copy, "saved": []}));
    assert_eq!(replaced["ok"], gone["ok"]);
    // A list that changed elsewhere leaves the text alone, unknown parts included.
    let newer = "tile:from_the_future,none";
    let kept = call(json!({"op": "follow", "slots": newer, "before": all.data, "after": []}));
    assert_eq!(kept["ok"], newer);
    let windows = call(json!({"op": "windows"}));
    assert_eq!(windows["ok"], Wheel::windows().encode());
}

#[test]
fn a_malformed_request_is_an_error_answer() {
    for bad in [
        json!({}),
        json!({"op": "nothing"}),
        json!({"op": "set", "slots": "", "place": 8, "text": "none"}),
        json!({"op": "set", "slots": "", "place": 0, "text": "tile:server_commands"}),
    ] {
        assert_eq!(call(bad), json!({"error": "invalid"}));
    }
}
