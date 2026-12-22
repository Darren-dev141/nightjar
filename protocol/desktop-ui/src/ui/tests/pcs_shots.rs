//! Screenshots of the PCs page, the first run, pairing, the dialogs, connecting and a failed start, over
//! the demo's library, in the windows, looks and languages of the design's pictures:
//! `NIGHTJAR_SHOTS=<dir> cargo test -p nightjar-desktop-ui --lib pcs_screenshots -- --ignored`.
//! `NIGHTJAR_SHOTS_ONLY=<part of a name>[,<another>]` writes only the files whose name has one, and
//! `NIGHTJAR_SHOTS_JA_FONT=<font file>` adds the Japanese ones.

use super::super::demo::{DemoDialog, Page};
use super::super::launch_scene::Failure;
use super::*;
use crate::config::Theme;

/// A window: its name, size and scale, and whether it is a TV's.
type Window = (&'static str, [f32; 2], f32, bool);
const DESKTOP: Window = ("1280x800", [1280.0, 800.0], 1.0, false);
const HANDHELD: Window = ("handheld", [853.0, 480.0], 1.5, false);
const SMALL: Window = ("small", [720.0, 480.0], 1.0, false);
const PHONE: Window = ("phone", [390.0, 844.0], 2.0, false);
const TV: Window = ("tv", [960.0, 540.0], 2.0, true);
const WINDOWS: [Window; 7] = [
    DESKTOP,
    ("1280x720", [1280.0, 720.0], 1.0, false),
    ("1920x1080", [1920.0, 1080.0], 1.0, false),
    ("4k", [1920.0, 1080.0], 2.0, false),
    HANDHELD,
    SMALL,
    PHONE,
];
const NIGHT: (Theme, bool) = (Theme::Dark, false);
const PAGES: [&str; 13] = [
    "pcs",
    "pc",
    "files",
    "first-run",
    "first-run-found",
    "pair",
    "pair-failed",
    "add",
    "remove",
    "pc-menu",
    "connecting",
    "error",
    "ended",
];

fn page(name: &str, window: Window, look: (Theme, bool), language: Language) -> Frames {
    let size = window.1.into();
    let mut f = match name {
        "first-run" => first_run_frames(Vec::new()),
        "first-run-found" => first_run_frames(
            ["Living Room PC", "Office PC"]
                .iter()
                .enumerate()
                .map(|(n, name)| HostRecord {
                    address: format!("192.0.2.{}", 12 + n),
                    ..record(name, false, false)
                })
                .collect(),
        ),
        _ => demo_frames(size),
    };
    f.size = size;
    f.native_ppp = window.2;
    f.shots = true;
    f.l.tv = window.3;
    f.l.settings.ui_zoom = 100;
    (f.l.settings.theme, f.l.settings.high_contrast) = look;
    f.l.settings.language = language;
    f.l.settings.reduce_motion = ReduceMotion::Reduce;
    f.l.input_source = if window.3 {
        crate::input_source::InputSource::Remote
    } else {
        crate::input_source::InputSource::Pad(crate::glyphs::Style::Xbox)
    };
    if language == Language::Japanese
        && let Some(path) = std::env::var_os("NIGHTJAR_SHOTS_JA_FONT")
    {
        let font = egui::FontData::from_owned(std::fs::read(path).expect("the Japanese font"));
        f.ctx
            .data_mut(|d| d.insert_temp(crate::theme::fonts_key(), crate::strings::Lang::Ja));
        f.ctx
            .set_fonts(crate::theme::definitions(crate::theme::SystemFonts {
                regular: Some(font.clone()),
                semibold: Some(font),
                ..Default::default()
            }));
    }
    for host in f
        .hosts
        .list
        .iter_mut()
        .filter(|_| name == "first-run-found")
    {
        host.reach = Reach::Online;
    }
    f.l.go(Screen::Hosts);
    f.settle();
    let demo = |f: &mut Frames, page: Page| demo_page(f, page);
    let launch = |f: &Frames| ConnectingView {
        app: "Open World".into(),
        host: "Living Room PC".into(),
        stage: "Starting video".into(),
        host_id: f.hosts.list[0].id,
        app_id: 1002,
        notice: None,
        hint: Some("Start+Back opens the Control Center".into()),
    };
    match name {
        "pc" => demo(&mut f, Page::Pc),
        "files" => demo(&mut f, Page::Files),
        "pair" => demo(&mut f, Page::Dialog(DemoDialog::Pairing)),
        "pair-failed" => {
            let id = f.hosts.list[3].id;
            let pin = "4071".to_owned();
            f.l.ask(Dialog::Pairing { host: id, pin });
            f.settle();
            f.l.pairing_finished(id, Err(crate::hosts::PAIR_PIN_WRONG.into()));
        }
        "add" => demo(&mut f, Page::Dialog(DemoDialog::Add)),
        "remove" => demo(&mut f, Page::Dialog(DemoDialog::Remove)),
        "pc-menu" => demo(&mut f, Page::Dialog(DemoDialog::PcMenu)),
        "connecting" => f.connecting = Some(launch(&f)),
        "error" | "ended" => {
            let (body, failure) = if name == "error" {
                ("The PC did not answer in time.", Failure::Start)
            } else {
                ("The connection to the PC was lost.", Failure::Stream)
            };
            let settings = Some(settings_line((1920, 1080, 60, 20_000)));
            f.l.connection_failed(launch(&f), body.into(), settings, failure);
        }
        _ => {}
    }
    f
}

#[test]
#[ignore = "writes PNGs; set NIGHTJAR_SHOTS"]
fn pcs_screenshots() {
    let Some(dir) = std::env::var_os("NIGHTJAR_SHOTS").map(std::path::PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&dir).expect("the folder for the screenshots");
    let only = std::env::var("NIGHTJAR_SHOTS_ONLY").unwrap_or_default();
    let (en, de, ja) = (Language::English, Language::German, Language::Japanese);
    let mut cases: Vec<(&str, Window, (Theme, bool), Language)> = WINDOWS
        .into_iter()
        .chain([TV])
        .map(|window| ("night", window, NIGHT, en))
        .collect();
    for window in [DESKTOP, PHONE] {
        cases.push(("day", window, (Theme::Light, false), en));
        cases.push(("hc", window, (Theme::Dark, true), en));
        cases.push(("de", window, NIGHT, de));
    }
    cases.push(("oled", DESKTOP, (Theme::Oled, false), en));
    cases.extend([SMALL, TV].map(|window| ("de", window, NIGHT, de)));
    if std::env::var_os("NIGHTJAR_SHOTS_JA_FONT").is_some() {
        cases.extend([DESKTOP, PHONE].map(|window| ("ja", window, NIGHT, ja)));
    }
    for (look_name, window, look, language) in cases {
        for name in PAGES {
            let file = format!("{name}-{look_name}-{}", window.0);
            if !only.split(',').any(|part| file.contains(part)) {
                continue;
            }
            let mut f = page(name, window, look, language);
            // Past every fade and spring: what the page looks like at rest.
            for _ in 0..6 {
                f.settle();
            }
            f.shoot(&dir, &file);
        }
    }
}
