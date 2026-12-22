//! A tip from its streams to the PC's settings and back again.
use super::*;
use rubylight_native_api::advice::{Kind, Setup};

const DAY: u64 = 24 * 60 * 60;
const START: u64 = 1_796_083_200;
const DISPLAY: (u32, u32, u32) = (2560, 1440, 60);

fn host(id: &str) -> HostRecord {
    HostRecord {
        unique_id: id.into(),
        ..HostRecord::default()
    }
}

fn wifi() -> Network {
    Network {
        wifi: true,
        ssid: Some("Home".into()),
        ..Network::default()
    }
}

fn settings(host: &HostRecord) -> Settings {
    host.settings(&Settings {
        bitrate_kbps: 20_000,
        ..Settings::default()
    })
}

fn offered(host: &HostRecord) -> Here {
    here(
        &settings(host),
        &[Codec::H264, Codec::Hevc, Codec::Av1],
        DISPLAY,
        false,
    )
}

/// One more stream from `host`, with its settings as they are, on day `day`.
fn play(tips: &mut Tips, host: &HostRecord, day: u64, lossy: u16) {
    let settings = settings(host);
    tips.add(Ran {
        record: Record {
            seconds: 1_800,
            setup: Setup {
                codec: Codec::Hevc,
                width: 2560,
                height: 1440,
                fps: 60,
                hdr: false,
                bitrate_kbps: settings.bitrate_kbps,
                pacing: Pacing::Latency,
            },
            decode_ms: Some(5.0),
            uneven: Some(0),
            lossy: Some(lossy),
            room_kbps: Some(60_000),
            ..Record::default()
        },
        decoder: "vaapi",
        host,
        address: "192.0.2.10",
        network: &wifi(),
        display: DISPLAY,
        settings: &settings,
        game: None,
        now: START + day * DAY,
    });
}

/// A PC whose Wi-Fi has room for 40 Mbps, and the tip that says so.
fn with_tip(mut pc: HostRecord) -> (Tips, HostRecord, Finding, u64) {
    let mut tips = Tips::default();
    pc.name = "Den PC".into();
    for day in 0..4 {
        play(&mut tips, &pc, day, 0);
    }
    let now = START + 3 * DAY;
    let finding = tips.show(&offered(&pc), now).expect("a tip");
    assert_eq!(finding.kind, Kind::Room);
    (tips, pc, finding, now)
}

fn bitrate(host: &HostRecord) -> Option<&Value> {
    own_value(host, "bitrate_kbps")
}

#[test]
fn accept_writes_the_pcs_own_setting_and_undo_leaves_no_trace() {
    let (mut tips, mut pc, finding, now) = with_tip(host("a"));
    assert!(tips.answer(&finding, Answer::Accept, &mut pc, now));
    assert_eq!(bitrate(&pc), Some(&Value::from(40_000)));
    assert_eq!(settings(&pc).bitrate_kbps, 40_000);
    assert!(tips.undoable(&pc).is_some());
    assert!(tips.undoable(&host("b")).is_none());
    assert_eq!(tips.peek(&offered(&pc), now), None);
    assert!(tips.undo(&mut pc, now));
    assert_eq!(pc.settings, None, "the PC follows the main settings again");
    assert!(!tips.undo(&mut pc, now), "once");
}

#[test]
fn what_was_changed_is_said_until_it_is_closed() {
    let (mut tips, mut pc, finding, now) = with_tip(host("a"));
    assert!(tips.answer(&finding, Answer::Accept, &mut pc, now));
    assert_eq!(tips.just_changed(&pc), Some(finding.change));
    let saved = serde_json::to_string(&tips).unwrap();
    tips.close();
    assert_eq!(tips.just_changed(&pc), None);
    assert!(tips.undoable(&pc).is_some(), "still being checked");
    // Not closed, it is there again after the next start.
    assert!(Tips::read(&saved).just_changed(&pc).is_some());
}

#[test]
fn undo_puts_back_the_value_the_pc_had() {
    let mut pc = host("a");
    write(&mut pc, "bitrate_kbps", Some(Value::from(20_000)));
    write(&mut pc, "hdr", Some(Value::from(false)));
    let before = pc.settings.clone();
    let (mut tips, mut pc, finding, now) = with_tip(pc);
    assert!(tips.answer(&finding, Answer::Accept, &mut pc, now));
    assert!(tips.undo(&mut pc, now));
    assert_eq!(pc.settings, before);
}

#[test]
fn undo_never_overwrites_a_newer_change() {
    let (mut tips, mut pc, finding, now) = with_tip(host("a"));
    assert!(tips.answer(&finding, Answer::Accept, &mut pc, now));
    write(&mut pc, "bitrate_kbps", Some(Value::from(55_000)));
    assert!(tips.undoable(&pc).is_none());
    assert!(!tips.undo(&mut pc, now));
    assert_eq!(bitrate(&pc), Some(&Value::from(55_000)));
}

#[test]
fn a_refused_or_outdated_answer_changes_no_setting() {
    let (mut tips, mut pc, finding, now) = with_tip(host("a"));
    let mut other = host("b");
    assert!(
        !tips.answer(&finding, Answer::Accept, &mut other, now),
        "another PC"
    );
    assert_eq!(other.settings, None);
    assert!(!tips.answer(&finding, Answer::Dismiss, &mut pc, now));
    assert_eq!(pc.settings, None);
    assert!(
        !tips.answer(&finding, Answer::Accept, &mut pc, now),
        "answered already"
    );
    assert_eq!(pc.settings, None);
}

#[test]
fn a_missed_promise_goes_back_to_exactly_what_was() {
    let (mut tips, mut pc, finding, now) = with_tip(host("a"));
    assert!(tips.answer(&finding, Answer::Accept, &mut pc, now));
    for day in 4..8 {
        play(&mut tips, &pc, day, 60);
    }
    let now = START + 7 * DAY;
    let missed = tips
        .show(&offered(&pc), now)
        .expect("the promise was not kept");
    assert!(missed.missed);
    assert!(tips.answer(&missed, Answer::Accept, &mut pc, now));
    assert_eq!(pc.settings, None);
    assert_eq!(tips.peek(&offered(&pc), now + 10 * DAY), None);
}

#[test]
fn a_kept_promise_leaves_nothing_to_undo() {
    let (mut tips, mut pc, finding, now) = with_tip(host("a"));
    assert!(tips.answer(&finding, Answer::Accept, &mut pc, now));
    for day in 4..8 {
        play(&mut tips, &pc, day, 0);
    }
    assert!(tips.undoable(&pc).is_none());
    assert_eq!(tips.changed, None);
}

#[test]
fn a_change_by_hand_silences_the_tip_until_the_next_stream() {
    let (tips, mut pc, _, now) = with_tip(host("a"));
    write(&mut pc, "codec", Some(Value::from("H264")));
    assert_eq!(tips.peek(&offered(&pc), now), None);
}

#[test]
fn the_file_holds_no_name_and_no_address() {
    let (tips, ..) = with_tip(host("0123-the-pc"));
    let text = serde_json::to_string(&tips).unwrap();
    for private in ["Den PC", "0123-the-pc", "192.0.2", "Home"] {
        assert!(!text.contains(private), "{private}");
    }
    assert_eq!(Tips::read(&text), tips);
    assert_eq!(Tips::read("{"), Tips::default());
}

#[test]
fn one_network_has_one_mark() {
    let mark = |address: &str| network_mark(&wifi(), address);
    assert_eq!(mark("192.0.2.10"), mark("192.0.2.77"));
    assert_ne!(mark("192.0.2.10"), mark("198.51.100.10"));
    assert_eq!(mark("[2001:db8::1]"), mark("2001:db8::2"));
    assert_ne!(mark("pc.example"), mark("other.example"));
    let wired = Network {
        link_mbps: 1000,
        ..Network::default()
    };
    assert_ne!(mark("192.0.2.10"), network_mark(&wired, "192.0.2.10"));
    let hotspot = Network {
        metered: true,
        ..wifi()
    };
    assert_eq!(link(&hotspot), Link::Metered);
}

#[test]
fn every_change_has_its_setting() {
    let value = |change| target(change).map(|(key, value)| (key, value.to_string()));
    let some = |key, value: &str| Some((key, value.to_owned()));
    let codec = |to| Change::Codec {
        from: Codec::Av1,
        to,
    };
    assert_eq!(value(codec(Codec::Hevc)), some("codec", "\"Hevc\""));
    assert_eq!(value(codec(Codec::Unknown)), None);
    let rate = Change::FrameRate { from: 120, to: 90 };
    assert_eq!(value(rate), some("fps", "90"));
    let pacing = Change::Pacing {
        from: Pacing::Smoothest,
        to: Pacing::Latency,
    };
    assert_eq!(value(pacing), some("frame_pacing", "\"Latency\""));
    let hdr = Change::Hdr {
        from: true,
        to: false,
    };
    assert_eq!(value(hdr), some("hdr", "false"));
}
