//! The rules one by one, then simulated players with noisy streams: how often advice is wrong, how
//! often it comes when it should, and that it never leads back and forth.
use super::compare::DAY;
use super::*;

mod players;

/// 1 December 2026, in Unix seconds.
const START: u64 = 1_796_083_200;

fn here() -> Here {
    Here {
        settings: "s".into(),
        codecs: vec![Codec::H264, Codec::Hevc, Codec::Av1],
        frame_rates: vec![30, 60, 90, 120],
        screen_hz: vec![60, 90, 120],
        vrr: false,
        pacings: vec![Pacing::Latency, Pacing::Balanced, Pacing::Smoothest],
        usual_kbps: 36_000,
        automatic_bitrate: false,
    }
}

fn setup() -> Setup {
    Setup {
        codec: Codec::Av1,
        width: 2560,
        height: 1440,
        fps: 60,
        hdr: false,
        bitrate_kbps: 20_000,
        pacing: Pacing::Latency,
    }
}

/// A clean stream of half an hour that ended on day `day`.
fn stream(day: u64, setup: Setup) -> Record {
    Record {
        ended: START + day * DAY,
        seconds: 1800,
        place: Place {
            peer: "pc".into(),
            network: "home".into(),
            screen: "tv".into(),
            system: "v1".into(),
            decoder: "d1".into(),
            link: Link::Wifi,
        },
        setup,
        settings: "s".into(),
        shown_ms: Some(14.),
        decode_ms: Some(6.),
        uneven: Some(5),
        lossy: Some(0),
        room_kbps: Some(25_000),
        ..Record::default()
    }
}

fn book(records: impl IntoIterator<Item = Record>) -> (Book, u64) {
    let mut book = Book::default();
    let mut now = START;
    for record in records {
        now = now.max(record.ended);
        book.add(record, now);
    }
    (book, now)
}

fn hevc() -> Setup {
    Setup {
        codec: Codec::Hevc,
        ..setup()
    }
}

/// Five evenings with HEVC, `gain` + 0.5 ms sooner, then five with AV1.
fn two_codecs(gain: f32) -> Vec<Record> {
    let hevc = (0..5).map(|day| Record {
        shown_ms: Some(14. - gain + day as f32 * 0.1),
        ..stream(day, hevc())
    });
    let av1 = (5..10).map(|day| Record {
        shown_ms: Some(14. + day as f32 * 0.1),
        ..stream(day, setup())
    });
    hevc.chain(av1).collect()
}

const TO_HEVC: Change = Change::Codec {
    from: Codec::Av1,
    to: Codec::Hevc,
};

#[test]
fn a_clearly_sooner_codec_is_named_with_its_numbers() {
    let (book, now) = book(two_codecs(3.));
    let finding = book.peek(&here(), now).unwrap();
    assert_eq!((finding.kind, finding.change), (Kind::Sooner, TO_HEVC));
    assert_eq!(finding.id, "sooner:av1>hevc");
    assert_eq!(finding.now.streams, 5);
    assert_eq!(finding.other.unwrap().streams, 5);
    assert!((finding.gain - 3.5).abs() < 0.05, "{}", finding.gain);
    let english = finding.in_english();
    assert_eq!(
        english.what,
        "On this device, HEVC pictures are shown 3.5 ms sooner than AV1."
    );
    assert_eq!(english.suggestion, "HEVC instead of AV1");
    assert!(english.tried);
    assert_eq!(english.evidence.len(), 2);
}

#[test]
fn too_little_too_unclear_or_too_different_says_nothing() {
    let silent = |records: Vec<Record>, why: &str| {
        let (book, now) = book(records);
        assert_eq!(book.peek(&here(), now), None, "{why}");
    };
    silent(Vec::new(), "no streams");
    silent(two_codecs(3.)[1..].to_vec(), "four evenings on one side");
    silent(two_codecs(1.), "one millisecond");
    let change = |change: fn(&mut Record)| {
        let mut records = two_codecs(3.);
        records.iter_mut().take(5).for_each(change);
        records
    };
    silent(change(|r| r.seconds = 299), "short streams");
    silent(change(|r| r.own_settings = true), "a game's own settings");
    silent(change(|r| r.place.network = "hotel".into()), "network");
    silent(change(|r| r.place.screen = "phone".into()), "screen");
    silent(change(|r| r.place.system = "old".into()), "a system update");
    silent(change(|r| r.setup.fps = 120), "frame rate");
    silent(change(|r| r.setup.bitrate_kbps = 40_000), "bitrate");
    silent(change(|r| r.setup.hdr = true), "HDR");
    silent(
        change(|r| r.shown_at = ShownAt::Screen),
        "measured elsewhere",
    );
    silent(change(|r| r.shown_ms = None), "not measured");
    silent(change(|r| r.lossy = Some(30)), "sooner, but loses pictures");
    silent(change(|r| r.lossy = None), "loss not measured");
    silent(change(|r| r.uneven = Some(30)), "sooner, but uneven");
    silent(change(|r| r.ended = START), "one evening");
}

/// Each codec has a decoder of its own; within one, another decoder starts over.
#[test]
fn the_decoder_has_to_stay_the_same_within_one_codec_only() {
    let decoded_by = |names: fn(usize) -> &'static str| {
        let mut records = two_codecs(3.);
        for (n, record) in records.iter_mut().enumerate() {
            record.place.decoder = names(n).into();
        }
        let (book, now) = book(records);
        book.peek(&here(), now).map(|finding| finding.change)
    };
    assert_eq!(
        decoded_by(|n| if n < 5 { "hevc" } else { "av1" }),
        Some(TO_HEVC)
    );
    assert_eq!(decoded_by(|n| if n < 2 { "old hevc" } else { "new" }), None);
}

/// An evening elsewhere, or lowered for that evening only, takes nothing back.
#[test]
fn only_a_lasting_change_in_the_same_place_ends_the_check() {
    let changes: [fn(&mut Record); 2] = [
        |record| record.place.network = "mobile".into(),
        |record| record.own_settings = true,
    ];
    for change in changes {
        let (mut book, now) = accepted(11., 1);
        let mut record = Record {
            ended: now + DAY,
            ..stream(0, setup())
        };
        change(&mut record);
        book.add(record, now + DAY);
        assert!(book.checking().is_some());
    }
}

#[test]
fn a_change_by_hand_or_a_missing_codec_silences_the_advice() {
    let (book, now) = book(two_codecs(3.));
    let other = Here {
        settings: "changed".into(),
        ..here()
    };
    assert_eq!(book.peek(&other, now), None);
    let no_hevc = Here {
        codecs: vec![Codec::Av1],
        ..here()
    };
    assert_eq!(book.peek(&no_hevc, now), None);
    assert_eq!(book.peek(&here(), now + 15 * DAY), None, "two weeks later");
}

#[test]
fn h264_is_never_suggested_for_its_delay_alone() {
    let mut records = two_codecs(5.);
    for record in &mut records[..5] {
        record.setup.codec = Codec::H264;
    }
    let (book, now) = book(records);
    assert_eq!(book.peek(&here(), now), None);
}

#[test]
fn a_steadier_frame_rate_is_named() {
    let fast = Setup {
        fps: 120,
        ..setup()
    };
    let records = (0..5)
        .map(|day| stream(day, Setup { fps: 90, ..fast }))
        .chain((5..10).map(|day| Record {
            uneven: Some(70 + day as u16),
            ..stream(day, fast)
        }));
    let (book, now) = book(records);
    let finding = book.peek(&here(), now).unwrap();
    assert_eq!(finding.kind, Kind::Steadier);
    assert_eq!(finding.change, Change::FrameRate { from: 120, to: 90 });
    assert_eq!(
        finding.in_english().what,
        "On this device, the picture is steadier with 90 fps than with 120 fps."
    );
}

fn lossy(day: u64) -> Record {
    let mut record = stream(day, setup());
    record.setup.bitrate_kbps = 60_000;
    record.lossy = Some(40);
    record
}

#[test]
fn lost_pictures_suggest_a_third_less_bitrate() {
    let (book, now) = book((0..4).map(lossy));
    let finding = book.peek(&here(), now).unwrap();
    assert_eq!(
        finding.change,
        Change::Bitrate {
            from: 60_000,
            to: 40_000
        }
    );
    assert_eq!(
        finding.in_english().what,
        "Pictures were lost in 4 of the last 4 streams at 60 Mbps."
    );
    let automatic = Here {
        automatic_bitrate: true,
        ..here()
    };
    assert_eq!(book.peek(&automatic, now), None);
}

#[test]
fn loss_that_a_lower_bitrate_did_not_cure_is_not_put_down_to_the_bitrate() {
    let less = (0..2).map(|day| {
        let mut record = lossy(day);
        record.setup.bitrate_kbps = 30_000;
        record
    });
    let (book, now) = book(less.chain((2..6).map(lossy)));
    assert_eq!(book.peek(&here(), now), None);
}

#[test]
fn one_bad_evening_is_not_a_problem_however_many_streams_it_had() {
    let evening = (0..6).map(|hour| Record {
        ended: START + 4 * DAY + hour * 3600,
        ..lossy(0)
    });
    let clean = (0..4).map(|day| Record {
        lossy: Some(0),
        room_kbps: None,
        ..lossy(day)
    });
    let (book, now) = book(clean.chain(evening));
    assert_eq!(book.peek(&here(), now), None);
}

#[test]
fn a_problem_that_went_away_is_not_named() {
    let gone = (4..6).map(|day| Record {
        lossy: Some(0),
        room_kbps: None,
        ..lossy(day)
    });
    let (book, now) = book((0..4).map(lossy).chain(gone));
    assert_eq!(book.peek(&here(), now), None);
}

#[test]
fn a_slow_decoder_suggests_another_codec_then_fewer_pictures() {
    let slow = |day, codec, ms| Record {
        decode_ms: Some(ms),
        uneven: Some(60),
        ..stream(
            day,
            Setup {
                codec,
                fps: 120,
                ..setup()
            },
        )
    };
    let av1: Vec<_> = (0..4).map(|day| slow(day, Codec::Av1, 10.)).collect();
    let (one, now) = book(av1.clone());
    let finding = one.peek(&here(), now).unwrap();
    assert_eq!((finding.kind, finding.change), (Kind::Decoder, TO_HEVC));
    assert_eq!(
        finding.in_english().what,
        "This device needs 10 ms for one AV1 picture, but a new one comes every 8.3 ms."
    );
    // HEVC was tried and is as slow: 90 fps leaves 11 ms.
    let (both, now) = book(
        (0..2)
            .map(|day| slow(day, Codec::Hevc, 10.))
            .chain((2..6).map(|day| slow(day, Codec::Av1, 10.))),
    );
    let finding = both.peek(&here(), now).unwrap();
    assert_eq!(finding.change, Change::FrameRate { from: 120, to: 90 });
    // A slow decoder that still shows every picture works in parallel: no problem.
    let (fine, now) = book(av1.into_iter().map(|record| Record {
        uneven: Some(2),
        ..record
    }));
    assert_eq!(fine.peek(&here(), now), None);
}

fn warm(day: u64, fps: u32, minutes: u32, hot_after: Option<u32>) -> Record {
    Record {
        seconds: minutes * 60,
        heat: Some(Heat {
            hot_after: hot_after.map(|minutes| minutes * 60),
        }),
        ..stream(day, Setup { fps, ..setup() })
    }
}

#[test]
fn heat_names_the_highest_rate_that_stayed_cool() {
    let hot = (3..7).map(|day| warm(day, 120, 40, Some(20)));
    let (one, now) = book(hot.clone());
    let finding = one.peek(&here(), now).unwrap();
    assert_eq!(finding.kind, Kind::Heat);
    assert_eq!(finding.change, Change::FrameRate { from: 120, to: 90 });
    assert_eq!(finding.other, None, "a try");
    let cool = |fps, minutes| (0..2).map(move |day| warm(day, fps, minutes, None));
    let (both, now) = book(cool(90, 45).chain(hot.clone()));
    assert_eq!(
        both.peek(&here(), now).unwrap().in_english().what,
        "This device gets hot after 20 minutes at 120 fps. 90 fps held steady."
    );
    // Cool for 16 minutes says nothing about minute 20.
    let (short, now) = book(cool(90, 16).chain(hot.clone()));
    assert_eq!(short.peek(&here(), now).unwrap().other, None);
    // 90 got hot too, 60 did not.
    let (lower, now) = book(
        cool(60, 45)
            .chain((0..2).map(|day| warm(day, 90, 45, Some(25))))
            .chain(hot),
    );
    let finding = lower.peek(&here(), now).unwrap();
    assert_eq!(finding.change, Change::FrameRate { from: 120, to: 60 });
}

/// 90 fps on a 120 Hz screen without a 90 Hz mode shows every third picture twice as long.
#[test]
fn a_rate_the_screen_cannot_show_evenly_is_not_named() {
    let with = |screen_hz: &[u32], vrr| Here {
        screen_hz: screen_hz.to_vec(),
        vrr,
        ..here()
    };
    let to = |book: &Book, now, here: &Here| {
        book.peek(here, now).map(|finding| match finding.change {
            Change::FrameRate { from: 120, to } => to,
            other => panic!("{other:?}"),
        })
    };
    let fast = Setup {
        fps: 120,
        ..setup()
    };
    let slow = |day| Record {
        decode_ms: Some(10.),
        uneven: Some(60),
        ..stream(day, fast)
    };
    let hevc = |day| Record {
        setup: Setup {
            codec: Codec::Hevc,
            ..fast
        },
        ..slow(day)
    };
    // Hot, with 90 fps known to stay cool; too slow a decoder; steadier at 90 fps.
    let (hot, hot_now) = book(
        (0..2)
            .map(|day| warm(day, 90, 45, None))
            .chain((2..6).map(|day| warm(day, 120, 40, Some(20)))),
    );
    let (decoder, decoder_now) = book((0..2).map(hevc).chain((2..6).map(slow)));
    let (steadier, steadier_now) = book(
        (0..5)
            .map(|day| stream(day, Setup { fps: 90, ..fast }))
            .chain((5..10).map(|day| Record {
                uneven: Some(70 + day as u16),
                ..stream(day, fast)
            })),
    );
    for (screen, vrr, tries, measured) in [
        (&[120][..], false, Some(60), None),
        (&[119], false, Some(60), None),
        (&[60, 120], false, Some(60), None),
        (&[120, 90], false, Some(90), Some(90)),
        (&[180], false, Some(90), Some(90)),
        (&[120], true, Some(90), Some(90)),
        // 144 Hz shows neither 60 nor 90 evenly, and an unknown screen promises nothing.
        (&[144], false, None, None),
        (&[], false, None, None),
    ] {
        let here = with(screen, vrr);
        let why = format!("{screen:?}, variable refresh rate {vrr}");
        assert_eq!(to(&hot, hot_now, &here), tries, "hot, {why}");
        assert_eq!(to(&decoder, decoder_now, &here), tries, "decoder, {why}");
        assert_eq!(
            to(&steadier, steadier_now, &here),
            measured,
            "steadier, {why}"
        );
    }
}

fn roomy(day: u64, room_kbps: u32) -> Record {
    Record {
        room_kbps: Some(room_kbps),
        ..stream(day, setup())
    }
}

#[test]
fn room_for_more_bitrate_is_two_thirds_of_the_worst_stream_and_at_most_double() {
    let target = |rooms: [u32; 4]| {
        let (book, now) = book((0..4).map(|day| roomy(day, rooms[day as usize])));
        book.peek(&here(), now).map(|finding| {
            assert_eq!(finding.kind, Kind::Room);
            finding.change
        })
    };
    let to = |to| Some(Change::Bitrate { from: 20_000, to });
    assert_eq!(target([60_000; 4]), to(40_000));
    assert_eq!(target([900_000; 4]), to(40_000), "never more than double");
    assert_eq!(target([900_000, 48_000, 900_000, 900_000]), to(30_000));
    assert_eq!(target([900_000, 40_000, 900_000, 900_000]), None);
    let (book, now) = book((0..4).map(|day| roomy(day, 60_000)));
    assert_eq!(
        book.peek(&here(), now).unwrap().in_english().what,
        "Your Wi-Fi carries 60 Mbps without loss. You use 20 Mbps."
    );
    for (why, here) in
        [("the app's own choice of bitrate", 20_000), ("unknown", 0)].map(|(why, usual_kbps)| {
            (
                why,
                Here {
                    usual_kbps,
                    ..here()
                },
            )
        })
    {
        assert_eq!(book.peek(&here, now), None, "{why}");
    }
}

#[test]
fn mobile_data_is_never_told_to_use_more() {
    let (book, now) = book((0..4).map(|day| {
        let mut record = roomy(day, 60_000);
        record.place.link = Link::Metered;
        record
    }));
    assert_eq!(book.peek(&here(), now), None);
}

#[test]
fn a_router_that_leaves_its_channel_is_named_whatever_the_settings_are() {
    let scanned = |day: u64, seen: bool| Record {
        router_scan_ms: seen.then_some(5_000 + day as u32),
        ..stream(day, if day.is_multiple_of(2) { setup() } else { hevc() })
    };
    let (mut often, now) = book((0..5).map(|day| scanned(day, day != 1)));
    let finding = often.show(&here(), now).unwrap();
    assert_eq!(
        (finding.kind, finding.change),
        (Kind::Router, Change::Router)
    );
    assert_eq!((finding.now.troubled, finding.now.streams), (4, 5));
    let english = finding.in_english();
    assert!(english.what.contains("every 5 seconds"), "{}", english.what);
    assert_eq!(english.evidence, ["seen in 4 of the last 5 streams"]);
    // There is no change to check: it is read and comes back once, later.
    assert!(often.answer(&finding.id, Answer::Accept, now));
    assert_eq!(often.checking(), None);
    assert_eq!(often.peek(&here(), now), None);

    let (seldom, now) = book((0..5).map(|day| scanned(day, day > 1)));
    assert_eq!(seldom.peek(&here(), now), None, "three evenings");
    let (wired, now) = book((0..5).map(|day| {
        let mut record = scanned(day, true);
        record.place.link = Link::Wired;
        record
    }));
    assert_eq!(wired.peek(&here(), now), None);
}

/// A book whose HEVC advice was accepted, then streams with HEVC shown after `after` ms.
fn accepted(after: f32, streams: u64) -> (Book, u64) {
    let (mut book, now) = book(two_codecs(3.));
    let finding = book.show(&here(), now).unwrap();
    assert!(book.answer(&finding.id, Answer::Accept, now));
    assert_eq!(book.show(&here(), now), None, "one thing at a time");
    let mut last = now;
    for day in 1..=streams {
        last = now + day * DAY;
        let record = Record {
            ended: last,
            shown_ms: Some(after),
            ..stream(0, hevc())
        };
        book.add(record, last);
    }
    (book, last)
}

#[test]
fn a_kept_promise_is_quiet_and_a_missed_one_offers_the_way_back() {
    let (kept, now) = accepted(11.5, 4);
    assert_eq!(kept.checking(), None);
    assert_eq!(kept.peek(&here(), now + 4 * DAY), None);

    let (early, now) = accepted(14.2, 3);
    assert!(early.checking().is_some());
    assert_eq!(early.peek(&here(), now), None);

    let (mut missed, now) = accepted(14.2, 4);
    let finding = missed.show(&here(), now).unwrap();
    assert!(finding.missed);
    assert_eq!(finding.change, TO_HEVC.back());
    assert_eq!(finding.setup.codec, Codec::Hevc);
    assert!((finding.gain - 0.5).abs() < 0.06, "{}", finding.gain);
    assert_eq!(
        finding.in_english().what,
        "HEVC did not bring what was expected here. Go back to AV1?"
    );
    assert!(missed.answer(&finding.id, Answer::Accept, now));
    // Back on AV1 with the same old records: HEVC is settled.
    let mut later = now;
    for day in 5..12 {
        later = now + day * DAY;
        missed.add(
            Record {
                ended: later,
                ..stream(0, setup())
            },
            later,
        );
    }
    assert_eq!(missed.peek(&here(), later), None);
}

#[test]
fn a_gain_that_loses_pictures_was_no_gain() {
    let (mut book, now) = accepted(11., 0);
    for day in 1..=4 {
        let record = Record {
            ended: now + day * DAY,
            shown_ms: Some(11.),
            uneven: Some(80),
            ..stream(0, hevc())
        };
        book.add(record, now + day * DAY);
    }
    assert!(book.peek(&here(), now + 4 * DAY).unwrap().missed);
}

#[test]
fn undo_and_a_change_by_hand_settle_it_too() {
    let (mut book, now) = accepted(11., 1);
    assert_eq!(book.undo(now), Some(TO_HEVC.back()));
    assert_eq!(book.undo(now), None);
    assert_eq!(book.checking(), None);

    let (mut book, now) = accepted(11., 1);
    let by_hand = Record {
        ended: now + DAY,
        ..stream(0, setup())
    };
    book.add(by_hand, now + DAY);
    assert_eq!(book.checking(), None);
    for day in 5..9 {
        let record = Record {
            ended: now + day * DAY,
            ..stream(0, setup())
        };
        book.add(record, now + day * DAY);
        assert_eq!(book.peek(&here(), now + day * DAY), None);
    }
}

/// Keeps playing with AV1 and says when advice shows, by day after the first.
fn shown_days(mut book: Book, now: u64, days: u64, answer: Option<Answer>) -> Vec<u64> {
    let mut shown = Vec::new();
    for day in 0..days {
        let now = now + day * DAY;
        for (n, codec) in [hevc(), setup()].into_iter().enumerate() {
            let shown_ms = Some(if n == 0 { 11. } else { 14.5 });
            let ended = now - 100 + n as u64;
            book.add(
                Record {
                    ended,
                    shown_ms,
                    ..stream(0, codec)
                },
                now,
            );
        }
        let read = book.peek(&here(), now);
        let finding = book.show(&here(), now);
        assert_eq!(read, finding, "day {day}: Home reads, then shows");
        if let Some(finding) = finding {
            assert_eq!(finding.change, TO_HEVC);
            shown.push(day);
            if let Some(answer) = answer {
                assert!(book.answer(&finding.id, answer, now));
            }
        }
    }
    shown
}

#[test]
fn what_was_dismissed_or_ignored_never_comes_back() {
    let (book, now) = book(two_codecs(3.));
    let days = shown_days(book.clone(), now, 800, Some(Answer::Dismiss));
    assert_eq!(days, [0]);
    // No answer on three days is an answer, too.
    let days = shown_days(book, now, 800, None);
    assert_eq!(days, [0, 1, 2]);
}

#[test]
fn an_answer_to_something_no_longer_shown_changes_nothing() {
    let (mut book, now) = book(two_codecs(3.));
    let before = book.clone();
    assert!(!book.answer("sooner:av1>hevc", Answer::Accept, now));
    let _ = book.show(&here(), now);
    assert!(!book.answer("sooner:hevc>av1", Answer::Accept, now));
    assert_eq!(before.checking(), book.checking());
}

#[test]
fn a_book_survives_saving_and_reading() {
    for (book, now) in [accepted(14.2, 4), accepted(11., 1), book(two_codecs(3.))] {
        let text = serde_json::to_string(&book).unwrap();
        let read = Book::read(&text, |text| serde_json::from_str(text).ok());
        assert_eq!(read, book);
        assert_eq!(read.peek(&here(), now), book.peek(&here(), now));
    }
    let json = |text: &str| Book::read(text, |text| serde_json::from_str(text).ok());
    assert_eq!(json("{ damaged"), Book::default());
    assert_eq!(json(r#"{"version":2,"records":[]}"#), Book::default());
}

#[test]
fn a_wrong_clock_silences_nothing_for_years() {
    let (mut book, now) = book(two_codecs(3.));
    let finding = book.show(&here(), now).unwrap();
    assert!(book.answer(&finding.id, Answer::Accept, now + 3000 * DAY));
    assert!(book.undo(now + 3000 * DAY).is_some());
    let days = shown_days(book, now, 400, Some(Answer::Dismiss));
    assert_eq!(days.len(), 1, "{days:?}");
    assert!(days[0] <= SETTLED_DAYS, "{days:?}");
}

#[test]
fn every_sentence_has_a_place_for_each_value() {
    for (template, args) in [
        (Template::Sooner, 3),
        (Template::SoonerPacing, 3),
        (Template::Steadier, 2),
        (Template::Loss, 3),
        (Template::Decoder, 3),
        (Template::Heat, 2),
        (Template::HeatSteady, 3),
        (Template::RoomWifi, 2),
        (Template::Room, 2),
        (Template::Missed, 2),
        (Template::Router, 1),
    ] {
        assert_eq!(
            template.english().matches("{}").count(),
            args,
            "{template:?}"
        );
    }
    assert_eq!(words::number(9.96), "10");
    assert_eq!(words::number(3.04), "3");
    assert_eq!(words::number(16.67), "17");
}
