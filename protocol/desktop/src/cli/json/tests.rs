//! `nightjar json`: its command line, and the objects other programs are promised.

use super::*;
use crate::cli::{Parsed, parse as command_line};
use nightjar_core::http::NativeLibrary;
use nightjar_core::http::native_api::library::{Artwork, Game as Listed, Library};
use nightjar_policy::console::ClassicApp;

const CERTIFICATE: &str = "-----BEGIN CERTIFICATE-----";

fn args(line: &[&str]) -> Result<Request, String> {
    match command_line(line.iter().map(OsString::from))? {
        Parsed::Json(request) => Ok(request),
        other => panic!("{other:?}"),
    }
}

fn pc(id: &str) -> HostRecord {
    HostRecord {
        unique_id: id.into(),
        name: "GAMING-PC".into(),
        address: "192.0.2.10".into(),
        server_certificate: Some(CERTIFICATE.into()),
        mac: Some("02:00:00:00:00:01".into()),
        ..Default::default()
    }
}

fn seen(paired: Option<bool>, extra: &str) -> Seen {
    let xml = format!(
        "<root status_code=\"200\"><hostname>GAMING-PC</hostname><uniqueid>u1</uniqueid><PairStatus>1</PairStatus>{extra}</root>"
    );
    Seen {
        address: "192.0.2.10".into(),
        paired,
        info: ServerInfo::parse(&xml, 47989).expect("serverinfo"),
    }
}

fn game(id: i32, uuid: &str, name: &str, art: &str) -> Game {
    Game {
        id,
        uuid: uuid.into(),
        name: name.into(),
        art: art.into(),
    }
}

struct Folder(std::path::PathBuf, Store);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nightjar-json-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::at(dir.clone()).expect("a settings folder");
        Self(dir, store)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn every_request_reads_from_the_command_line() {
    assert_eq!(args(&["json", "hosts"]), Ok(Request::Hosts));
    assert_eq!(
        args(&["json", "games", "Gaming PC", "--covers"]),
        Ok(Request::Games {
            host: "Gaming PC".into(),
            covers: true
        })
    );
    assert_eq!(
        args(&["json", "wake", "u1"]),
        Ok(Request::Wake("u1".into()))
    );
    assert_eq!(
        args(&["json", "state", "--watch"]),
        Ok(Request::State { watch: true })
    );
    assert_eq!(args(&["json", "disconnect"]), Ok(Request::Disconnect));
    assert_eq!(args(&["json", "quit"]), Ok(Request::Quit(None)));
    assert_eq!(
        args(&["json", "quit", "u1"]),
        Ok(Request::Quit(Some("u1".into())))
    );
    assert_eq!(
        args(&["json", "settings"]),
        Ok(Request::Settings(SettingsChange::default()))
    );
    assert_eq!(
        args(&[
            "json",
            "settings",
            "--resolution",
            "1280x800",
            "--fps=90",
            "--bitrate",
            "30000",
            "--no-hdr"
        ]),
        Ok(Request::Settings(SettingsChange {
            resolution: Some((1280, 800)),
            fps: Some(90),
            bitrate_kbps: Some(30_000),
            hdr: Some(false),
        }))
    );
    assert_eq!(
        args(&[
            "json",
            "settings",
            "--resolution=native",
            "--fps=display",
            "--bitrate=auto"
        ]),
        Ok(Request::Settings(SettingsChange {
            resolution: Some((0, 0)),
            fps: Some(0),
            bitrate_kbps: Some(0),
            hdr: None,
        }))
    );
}

#[test]
fn a_wrong_request_is_an_error_and_never_a_window() {
    for line in [
        &["json"][..],
        &["json", "dance"],
        &["json", "games"],
        &["json", "games", " "],
        &["json", "hosts", "u1"],
        &["json", "hosts", "--covers"],
        &["json", "wake", "u1", "--watch"],
        &["json", "settings", "--fps", "9000"],
        &["json", "settings", "--fps"],
        &["json", "settings", "--resolution", "0x0"],
        &["json", "settings", "--bitrate", "1"],
        &["json", "state", "--hdr"],
        &["json", "hosts", "--kiosk"],
    ] {
        assert!(args(line).is_err(), "{line:?}");
        assert!(!crate::cli::shows_usage_box(false, line), "{line:?}");
    }
    assert!(
        !matches!(
            command_line(["stream", "json", "Desktop"].map(OsString::from)),
            Ok(Parsed::Json(_))
        ),
        "a PC may be called json"
    );
}

#[test]
fn every_answer_says_what_it_is_and_whether_it_went_well() {
    let good = reply(Ok(json!({ "hosts": [] })));
    assert_eq!(
        good,
        json!({ "interface": 1, "nightjar": crate::VERSION, "ok": true, "hosts": [] })
    );
    let bad = reply(refuse("no_such_host", "no saved PC is named x"));
    assert_eq!(bad["ok"], false);
    assert_eq!(
        bad["error"],
        json!({ "code": "no_such_host", "message": "no saved PC is named x" })
    );
    assert!(!good.to_string().contains('\n'), "one object a line");
}

#[test]
fn a_pc_is_on_playing_away_or_unpaired() {
    let games = [game(7, "app-7", "Seven", "")];
    let state = |record: &HostRecord, seen: Option<&Seen>| host_json(record, seen, &games);
    let busy = seen(
        Some(true),
        "<state>SUNSHINE_SERVER_BUSY</state><currentgame>7</currentgame>",
    );
    let free = seen(Some(true), "<state>SUNSHINE_SERVER_FREE</state>");

    assert_eq!(
        state(&pc("u1"), Some(&busy)),
        json!({
            "id": "u1", "name": "GAMING-PC", "state": "playing", "can_wake": true,
            "running": { "id": 7, "uuid": "app-7", "name": "Seven" },
        })
    );
    assert_eq!(state(&pc("u1"), Some(&free))["state"], "on");
    assert_eq!(state(&pc("u1"), None)["state"], "away");
    assert_eq!(state(&pc("u1"), None)["running"], Value::Null);
    let forgotten = seen(Some(false), "<state>SUNSHINE_SERVER_FREE</state>");
    assert_eq!(state(&pc("u1"), Some(&forgotten))["state"], "unpaired");
    let never = HostRecord {
        server_certificate: None,
        alias: Some("Den".into()),
        mac: None,
        ..pc("u2")
    };
    let never = state(&never, Some(&free));
    assert_eq!(
        (&never["state"], &never["name"]),
        (&json!("unpaired"), &json!("Den"))
    );
    assert_eq!(never["can_wake"], false);
}

#[test]
fn the_first_address_to_answer_speaks_for_its_pc_and_a_silent_one_does_not_hold_the_rest() {
    let two = HostRecord {
        other_addresses: vec!["192.0.2.11".into()],
        ..pc("u1")
    };
    let silent = HostRecord {
        address: "192.0.2.12".into(),
        ..pc("u2")
    };
    let began = Instant::now();
    let seen = probe_all(
        &[two, silent],
        Duration::from_millis(300),
        |_, address| match address {
            "192.0.2.10" => None,
            "192.0.2.12" => {
                std::thread::sleep(Duration::from_secs(5));
                None
            }
            other => Some(other.to_owned()),
        },
    );
    assert_eq!(seen, [Some("192.0.2.11".to_owned()), None]);
    assert!(began.elapsed() < Duration::from_secs(4));
}

#[test]
fn a_saved_list_names_the_games_of_a_pc_that_is_away() {
    let folder = Folder::new("saved");
    let store = &folder.1;
    assert!(saved_games(store, &pc("u1")).is_empty());
    store
        .save_classic_apps(
            "u1",
            &ClassicApps {
                version: 1,
                apps: vec![ClassicApp {
                    id: 3,
                    name: "Three".into(),
                    uuid: String::new(),
                    art_version: "a".into(),
                }],
            },
        )
        .unwrap();
    assert_eq!(saved_games(store, &pc("u1")), [game(3, "", "Three", "a")]);

    let library = NativeLibrary::from(Library {
        revision: "r1".into(),
        games: vec![Listed {
            install_id: "app-7".into(),
            app_id: 7,
            title: "Seven".into(),
            game_id: None,
            store: None,
            installed: None,
            running: false,
            artwork: Artwork {
                cover: None,
                hero: None,
                version: "v2".into(),
            },
            last_played: None,
            playtime_minutes: None,
            collections: Vec::new(),
        }],
    });
    store.save_library("u1", &library).unwrap();
    assert_eq!(
        saved_games(store, &pc("u1")),
        [game(7, "app-7", "Seven", "v2")],
        "the library, where the PC has one"
    );
    assert_eq!(
        with_saved_art(
            vec![game(7, "app-7", "Seven", "v1"), game(8, "", "Eight", "x")],
            &saved_games(store, &pc("u1"))
        ),
        [game(7, "app-7", "Seven", "v2"), game(8, "", "Eight", "x")]
    );
}

#[test]
fn a_game_carries_the_players_marks_and_its_kept_cover() {
    let folder = Folder::new("marks");
    let store = &folder.1;
    let record = pc("u1");
    let seven = game(7, "app-7", "Seven", "v1");
    let mark = |host: &str| Favourite {
        host: host.into(),
        install_id: "app-7".into(),
        app_id: 7,
        title: "Seven".into(),
    };
    store.save_favourites(&[mark("u1")]).unwrap();
    store.save_hidden_games(&[mark("another-pc")]).unwrap();
    let show = || game_json(store, &record, &seven, true, &Marks::of(store, &record));
    assert_eq!(
        show(),
        json!({
            "id": 7, "uuid": "app-7", "name": "Seven", "running": true, "favourite": true,
            "hidden": false, "last_played": null, "cover": null,
        })
    );
    let path = store.art_path("u1", 7, "v1");
    assert!(crate::hosts::keep_cover(&path, b"picture"));
    assert_eq!(show()["cover"], path.to_str().unwrap());
}

#[test]
fn only_missing_covers_are_loaded_and_only_pictures_are_kept() {
    let folder = Folder::new("covers");
    let store = &folder.1;
    let record = pc("u1");
    let games: Vec<Game> = (1..=9).map(|id| game(id, "", "Game", "")).collect();
    crate::hosts::keep_cover(&store.art_path("u1", 1, ""), b"kept");
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3, 4)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let asked = std::sync::Mutex::new(Vec::new());
    fetch_covers(store, &record, &games, |id| {
        asked.lock().unwrap().push(id);
        match id {
            2 => None,
            3 => Some(b"<html>".to_vec()),
            _ => Some(png.get_ref().clone()),
        }
    });
    let mut asked = asked.into_inner().unwrap();
    asked.sort_unstable();
    assert_eq!(asked, [2, 3, 4, 5, 6, 7, 8, 9]);
    let kept = |id| store.art_path("u1", id, "").exists();
    assert!(kept(4) && kept(9) && !kept(2) && !kept(3));
}

#[test]
fn the_window_that_streams_speaks_for_all_of_them() {
    let idle = || {
        Heard::Answer(Answer::State {
            starting: false,
            stream: None,
        })
    };
    let streaming = Heard::Answer(Answer::State {
        starting: false,
        stream: Some(Box::new(StreamState {
            host: "u1".into(),
            ..Default::default()
        })),
    });
    assert_eq!(
        state(Vec::new()),
        json!({ "open": false, "starting": false, "stream": null })
    );
    assert_eq!(state(vec![Heard::Silent])["open"], true);
    let shown = state(vec![idle(), streaming]);
    assert_eq!(shown["stream"]["host"], "u1");
    assert_eq!(shown["stream"]["live"]["shown_fps"], Value::Null);

    let done = || Heard::Answer(Answer::Done);
    let none = || Heard::Answer(Answer::NoStream);
    assert!(left(vec![none(), done()]).is_ok());
    for (heard, code) in [
        (vec![], "no_stream"),
        (vec![none()], "no_stream"),
        (vec![none(), Heard::Silent], "busy"),
        (vec![Heard::Answer(Answer::Locked), none()], "locked"),
    ] {
        assert_eq!(left(heard).unwrap_err().code, code);
    }
}

#[test]
fn settings_go_to_the_window_that_is_open_and_to_the_file_when_none_is() {
    let folder = Folder::new("settings");
    let store = &folder.1;
    let change = SettingsChange {
        fps: Some(90),
        ..Default::default()
    };
    let before = store.settings().fps;

    let held = StreamSettings {
        fps: 90,
        ..Default::default()
    };
    let window = vec![Heard::Answer(Answer::Settings(held))];
    assert_eq!(
        settings(store, &change, window).unwrap()["settings"]["fps"],
        90
    );
    assert_eq!(store.settings().fps, before, "the window writes the file");

    let refused = settings(store, &change, vec![Heard::Silent]).unwrap_err();
    assert_eq!(
        refused.code, "busy",
        "a window that is open would write over it"
    );
    assert_eq!(store.settings().fps, before);

    let changed = settings(store, &change, Vec::new()).unwrap();
    assert_eq!(changed["settings"]["fps"], 90);
    assert_eq!(store.settings().fps, 90);
}
