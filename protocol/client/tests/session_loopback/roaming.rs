//! End-to-end client roaming, metered hold, and roaming-disabled loopback tests.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nightjar_core::control::driver::{INPUT_CONTACT_LOST_AFTER, SILENT_REBIND_AFTER};
use nightjar_core::roaming::{RoamEvent, RoamTrigger};
use nightjar_core::session::{NetworkChange, NetworkHint, SessionConfig};
use nightjar_core::video::FrameType;
use rubylight_protocol::roaming::Payload;

use crate::host::{start_host_with, Media, CHALLENGE};
use crate::media::{audio_stream, h264_idr, Packetizer};
use crate::recorder::{
    await_mic_from, input_arrives, loopback_addresses, roam_events, roaming_config,
    send_initial_audio, silence_host, start_session, until, Record,
};

/// A roam onto another local address: PROBE, CONFIRM and MIGRATED move the control stream,
/// and video, audio and the microphone carry on to and from the new address.
#[test]
fn a_session_roams_control_and_media_to_a_new_address() {
    let Some((old, new)) = loopback_addresses() else {
        return;
    };
    let host = start_host_with(None, true);
    let record = Arc::new(Mutex::new(Record::default()));
    let session = start_session(&host, roaming_config(), &record);
    assert!(session.microphone_available());

    // Before the roam everything runs from the first address.
    let mut packetizer = Packetizer {
        seq: 100,
        spi: 0,
        frame: 1,
    };
    let client = host.peer_from(Media::Video, old);
    let mut sent = 0u64;
    for packet in packetizer.frame(&h264_idr(), 2) {
        sent += host.video.send_to(&packet, client).unwrap() as u64;
    }
    until("a frame", || record.lock().unwrap().frames.len() == 1);
    let audio = audio_stream(1300);
    let (before, after) = audio.split_at(300);
    let client = host.peer_from(Media::Audio, old);
    send_initial_audio(&host, client, &session, &record, sent, before);
    assert_eq!(
        await_mic_from(&host.mic, old, || {
            session.send_microphone(b"before").unwrap()
        }),
        b"before"
    );

    session.roam_to(Some(new)).unwrap();
    until("the roam", || {
        roam_events(&record)
            .iter()
            .any(|e| matches!(e, RoamEvent::Roamed { .. }))
    });
    let roaming = host.roaming.lock().unwrap().clone();
    assert!(
        matches!(roaming[0].1, Payload::Probe { flags: 1, .. }),
        "a PROBE with the media rebound flag first: {roaming:?}"
    );
    assert!(roaming.contains(&(
        roaming[0].0,
        Payload::Confirm {
            challenge: CHALLENGE
        }
    )));
    assert!(
        roaming.iter().all(|(from, _)| from.ip() == new),
        "{roaming:?}"
    );

    // Video, audio and the microphone resume on the new address.
    let client = host.peer_from(Media::Video, new);
    for packet in packetizer.frame(&h264_idr(), 2) {
        host.video.send_to(&packet, client).unwrap();
    }
    until("a frame after the roam", || {
        record.lock().unwrap().frames.len() == 2
    });
    let played = record.lock().unwrap().audio.len();
    let client = host.peer_from(Media::Audio, new);
    // Sent as a host streams, until enough of it plays: one burst could all
    // land before a slow (sanitizer) client reads the new socket, and the
    // wait then timed out with nothing more coming.
    let mut packets = after.iter();
    until("audio after the roam", || {
        if let Some(packet) = packets.next() {
            host.audio.send_to(packet, client).unwrap();
        }
        record.lock().unwrap().audio.len() >= played + 50
    });
    assert_eq!(
        await_mic_from(&host.mic, new, || {
            session.send_microphone(b"after").unwrap()
        }),
        b"after"
    );
    // So does the control stream.
    input_arrives(&session, &host);

    session.stop();
    until("the disconnect", || {
        host.control_disconnected.load(Ordering::SeqCst)
    });
    let r = record.lock().unwrap();
    assert_eq!(r.frames, [(1, FrameType::Idr), (2, FrameType::Idr)]);
    assert!(r.audio.iter().all(Option::is_some));
    assert_eq!(r.terminated, None);
}

/// Some networks drop marked packets, and a dropped ping leaves the PC without an address to send
/// to: a stream from outside marks none, before a roam and after it. At home the marks stay.
#[cfg(target_os = "linux")]
#[test]
fn only_a_stream_at_home_marks_its_media_packets() {
    use nightjar_core::session::Location;

    let Some((_, new)) = loopback_addresses() else {
        return;
    };
    // Loopback is not private, so Auto is remote.
    for (location, video, audio) in [(Location::Auto, 0, 0), (Location::Local, 0x88, 0xB8)] {
        let host = start_host_with(None, true);
        let record = Arc::new(Mutex::new(Record::default()));
        let config = SessionConfig {
            location,
            ..roaming_config()
        };
        let session = start_session(&host, config, &record);
        let marked = |when: &str| {
            until(when, || {
                let marks = &host.media.lock().unwrap().marks;
                [Media::Video, Media::Audio]
                    .iter()
                    .all(|media| marks.iter().any(|(of, _)| of == media))
            });
            for (media, mark) in std::mem::take(&mut host.media.lock().unwrap().marks) {
                let expected = if media == Media::Video { video } else { audio };
                assert_eq!(mark, expected, "{location:?}, {when}: {media:?}");
            }
        };
        marked("the first pings");
        session.roam_to(Some(new)).unwrap();
        until("the roam", || {
            roam_events(&record)
                .iter()
                .any(|e| matches!(e, RoamEvent::Roamed { .. }))
        });
        host.media.lock().unwrap().marks.clear();
        marked("pings after the roam");
        session.stop();
    }
}

/// Mobile data and tunnels may lose ENet's usual 1392 bytes; at home nothing changes.
#[test]
fn only_a_stream_from_outside_keeps_to_small_control_datagrams() {
    use nightjar_core::session::Location;

    // Loopback is not private, so Auto is remote.
    for (location, size) in [(Location::Auto, 1200), (Location::Local, 1392)] {
        let host = start_host_with(None, false);
        let record = Arc::new(Mutex::new(Record::default()));
        let config = SessionConfig {
            location,
            ..roaming_config()
        };
        let session = start_session(&host, config, &record);
        until("the control connection", || {
            host.control_datagram.load(Ordering::SeqCst) != 0
        });
        assert_eq!(host.control_datagram.load(Ordering::SeqCst), size, "{location:?}");
        session.stop();
    }
}

/// The host drops media pings from the new address until MIGRATED, so on Roamed video and
/// audio ping at once rather than an interval (500 ms) later.
#[test]
fn media_ping_from_the_new_address_at_once_on_roamed() {
    let Some((old, new)) = loopback_addresses() else {
        return;
    };
    let host = start_host_with(None, true);
    let record = Arc::new(Mutex::new(Record::default()));
    let session = start_session(&host, roaming_config(), &record);
    host.peer_from(Media::Video, old);
    host.peer_from(Media::Audio, old);

    session.roam_to(Some(new)).unwrap();
    until("the roam", || {
        roam_events(&record)
            .iter()
            .any(|e| matches!(e, RoamEvent::Roamed { .. }))
    });
    let roamed = Instant::now();
    let pinged_from_new = |media: Media| {
        let state = host.media.lock().unwrap();
        state
            .pings
            .iter()
            .any(|&(m, from, _)| m == media && from.ip() == new)
    };
    until("video and audio pings from the new address", || {
        pinged_from_new(Media::Video) && pinged_from_new(Media::Audio)
    });
    let waited = roamed.elapsed();
    assert!(
        waited < Duration::from_millis(250),
        "the media pinged {} ms after Roamed",
        waited.as_millis()
    );

    session.stop();
    until("the disconnect", || {
        host.control_disconnected.load(Ordering::SeqCst)
    });
    assert_eq!(record.lock().unwrap().terminated, None);
}

/// A network change that leaves the route toward the host where it was (loopback stays on
/// 127.0.0.1) is spurious: nothing moves and nothing is probed.
#[test]
fn a_network_change_on_the_same_address_does_not_roam() {
    let host = start_host_with(None, true);
    let record = Arc::new(Mutex::new(Record::default()));
    let session = start_session(&host, roaming_config(), &record);
    let client = host.peer(Media::Video);

    // Not roamed, and the connection carries on: the front end must not reconnect.
    assert_eq!(
        session.network_changed(NetworkHint::default()),
        NetworkChange::CarriesOn
    );
    // The control stream carries on, the host saw no PROBE and video stays where it was.
    input_arrives(&session, &host);
    assert_eq!(*host.roaming.lock().unwrap(), []);
    assert!(roam_events(&record).is_empty());
    assert_eq!(host.peer(Media::Video), client);
    assert!(
        record
            .lock()
            .unwrap()
            .logs
            .iter()
            .any(|l| l.contains("still on 127.0.0.1; not roaming")),
        "{:?}",
        record.lock().unwrap().logs
    );

    session.stop();
    until("the disconnect", || {
        host.control_disconnected.load(Ordering::SeqCst)
    });
    assert_eq!(record.lock().unwrap().terminated, None);
}

/// The host takes media pings only from the address the control stream roamed to: media left
/// behind by a control socket that moved alone follow it on Roamed, and video carries on.
#[test]
fn media_left_behind_follow_the_control_stream_on_roamed() {
    let Some((old, new)) = loopback_addresses() else {
        return;
    };
    let host = start_host_with(None, true);
    let record = Arc::new(Mutex::new(Record::default()));
    let session = start_session(&host, roaming_config(), &record);
    let mut packetizer = Packetizer {
        seq: 100,
        spi: 0,
        frame: 1,
    };
    let client = host.peer_from(Media::Video, old);
    for packet in packetizer.frame(&h264_idr(), 2) {
        host.video.send_to(&packet, client).unwrap();
    }
    until("a frame", || record.lock().unwrap().frames.len() == 1);

    session.roam_control_only(new).unwrap();
    until("the roam", || {
        roam_events(&record)
            .iter()
            .any(|e| matches!(e, RoamEvent::Roamed { .. }))
    });
    let client = host.peer_from(Media::Video, new);
    for packet in packetizer.frame(&h264_idr(), 2) {
        host.video.send_to(&packet, client).unwrap();
    }
    until("a frame after the roam", || {
        record.lock().unwrap().frames.len() == 2
    });
    let _ = host.peer_from(Media::Audio, new);
    assert_eq!(
        await_mic_from(&host.mic, new, || {
            session.send_microphone(b"after").unwrap()
        }),
        b"after"
    );

    session.stop();
    until("the disconnect", || {
        host.control_disconnected.load(Ordering::SeqCst)
    });
    let r = record.lock().unwrap();
    assert!(
        r.logs.iter().any(|l| l.contains("the media were left on")),
        "{:?}",
        r.logs
    );
    assert_eq!(r.terminated, None);
}

/// On a metered network without "Continue on mobile data" the client neither moves nor
/// probes, on the hint or through a silence after it: the network grace period decides,
/// and the stream rides the silence out where it was.
#[test]
fn on_a_metered_network_without_the_opt_in_the_grace_period_decides() {
    let host = start_host_with(None, true);
    let record = Arc::new(Mutex::new(Record::default()));
    let config = SessionConfig {
        network_grace: Duration::from_secs(20),
        ..roaming_config()
    };
    let session = start_session(&host, config, &record);
    let client = host.peer(Media::Video);

    assert_eq!(
        session.network_changed(NetworkHint { metered: true }),
        NetworkChange::CarriesOn
    );
    until("the hold", || roam_events(&record) == [RoamEvent::Held]);
    silence_host(&host, &session);
    // The control stream carries on; the host has taken everything sent before this input.
    input_arrives(&session, &host);
    {
        let r = record.lock().unwrap();
        assert!(
            r.logs
                .iter()
                .any(|l| l.contains("the network grace period decides")),
            "{:?}",
            r.logs
        );
    }
    assert_eq!(roam_events(&record), [RoamEvent::Held]);
    assert_eq!(*host.roaming.lock().unwrap(), []);

    // The same video port carries on.
    let mut packetizer = Packetizer {
        seq: 100,
        spi: 0,
        frame: 1,
    };
    for packet in packetizer.frame(&h264_idr(), 2) {
        host.video.send_to(&packet, client).unwrap();
    }
    until("a frame", || record.lock().unwrap().frames.len() == 1);
    session.stop();
    until("the disconnect", || {
        host.control_disconnected.load(Ordering::SeqCst)
    });
    assert_eq!(record.lock().unwrap().terminated, None);
}

/// A stream that rides out a silence longer than these tests make.
fn patient_config() -> SessionConfig {
    SessionConfig {
        network_grace: Duration::from_secs(20),
        ..roaming_config()
    }
}

fn moved_to_new_ports(record: &Mutex<Record>) -> bool {
    let r = record.lock().unwrap();
    r.logs.iter().any(|l| l.contains("moved to new ports"))
}

/// A firewall on the PC blocks the control stream's connection while the picture still arrives,
/// as Windows Firewall does when the PC's network changes from Public to Private after waking:
/// the stream moves to new ports, which the firewall lets through, and carries on.
#[test]
fn a_blocked_control_port_moves_the_stream_to_new_ports_while_video_arrives() {
    let host = start_host_with(None, true);
    let record = Arc::new(Mutex::new(Record::default()));
    let session = start_session(&host, patient_config(), &record);
    let (video, audio) = (host.peer(Media::Video), host.peer(Media::Audio));
    let mut packetizer = Packetizer {
        seq: 100,
        spi: 0,
        frame: 1,
    };
    input_arrives(&session, &host);

    host.block.store(true, Ordering::SeqCst);
    until("the roam", || {
        for packet in packetizer.frame(&h264_idr(), 2) {
            host.video.send_to(&packet, video).unwrap();
        }
        roam_events(&record)
            .iter()
            .any(|e| matches!(e, RoamEvent::Roamed { .. }))
    });
    assert!(moved_to_new_ports(&record));
    // Everything moved: the control stream, video and audio.
    let roaming = host.roaming.lock().unwrap().clone();
    assert!(
        matches!(roaming[0].1, Payload::Probe { flags: 1, .. }),
        "a PROBE with the media rebound flag first: {roaming:?}"
    );
    input_arrives(&session, &host);
    host.peer_where(Media::Audio, |peer| peer != audio);
    let client = host.peer_where(Media::Video, |peer| peer != video);
    assert_eq!(client.ip(), video.ip());
    let first = packetizer.frame;
    until("a frame after the roam", || {
        for packet in packetizer.frame(&h264_idr(), 2) {
            host.video.send_to(&packet, client).unwrap();
        }
        let r = record.lock().unwrap();
        r.frames.iter().any(|&(number, _)| number >= first)
    });

    session.stop();
    until("the disconnect", || {
        host.control_disconnected.load(Ordering::SeqCst)
    });
    assert_eq!(record.lock().unwrap().terminated, None);
}

/// A dropout in which nothing arrives, neither the control stream nor the picture: the old
/// ports are the quickest way back, so nothing moves however long the PC leaves the probes
/// unanswered, and the stream carries on where it was.
#[test]
fn a_dropout_of_everything_moves_nothing() {
    let host = start_host_with(None, true);
    let record = Arc::new(Mutex::new(Record::default()));
    let session = start_session(&host, patient_config(), &record);
    let peers = [host.peer(Media::Video), host.peer(Media::Audio)];
    let mut packetizer = Packetizer {
        seq: 100,
        spi: 0,
        frame: 1,
    };
    let mut picture = |until: Instant| {
        while Instant::now() < until {
            for packet in packetizer.frame(&h264_idr(), 2) {
                host.video.send_to(&packet, peers[0]).unwrap();
            }
            thread::sleep(Duration::from_millis(10));
        }
    };
    // The picture runs through one of the roamer's looks, a second apart.
    picture(Instant::now() + Duration::from_millis(1100));

    // Past the request for new ports, 2.5 seconds after the PC was last heard, and the look
    // that follows it.
    host.silent.store(true, Ordering::SeqCst);
    thread::sleep(INPUT_CONTACT_LOST_AFTER + SILENT_REBIND_AFTER + Duration::from_millis(1500));
    assert!(session.stats().input_contact_lost);
    let frames = record.lock().unwrap().frames.len();
    host.silent.store(false, Ordering::SeqCst);
    input_arrives(&session, &host);
    // Through two more looks with the picture back: nothing is left of the request.
    picture(Instant::now() + Duration::from_millis(2100));
    assert!(record.lock().unwrap().frames.len() > frames);
    assert!(!moved_to_new_ports(&record));
    assert_eq!([host.peer(Media::Video), host.peer(Media::Audio)], peers);
    let events = roam_events(&record);
    assert!(
        matches!(
            events[..],
            [
                RoamEvent::Started {
                    trigger: RoamTrigger::HostSilent
                },
                RoamEvent::Unneeded { .. }
            ]
        ),
        "{events:?}"
    );

    session.stop();
    until("the disconnect", || {
        host.control_disconnected.load(Ordering::SeqCst)
    });
    assert_eq!(record.lock().unwrap().terminated, None);
}

/// With client roaming off, a host that advertises it is never probed: not on a network
/// change, not on a simulated roam, not through a silence.
#[test]
fn with_roaming_off_nothing_is_probed() {
    let host = start_host_with(None, true);
    let record = Arc::new(Mutex::new(Record::default()));
    let mut config = SessionConfig {
        network_grace: Duration::from_secs(20),
        ..roaming_config()
    };
    config.roaming.enabled = false;
    let session = start_session(&host, config, &record);
    assert!(
        record
            .lock()
            .unwrap()
            .logs
            .iter()
            .any(|l| l == "Roaming: off in the client's settings"),
        "{:?}",
        record.lock().unwrap().logs
    );

    // Without a roamer the session still tells the same address carries on, and a route from
    // another address than it started on cannot: it kept its start address.
    assert_eq!(
        session.network_changed(NetworkHint::default()),
        NetworkChange::CarriesOn
    );
    let elsewhere = SocketAddr::from((Ipv4Addr::new(192, 0, 2, 7), 0));
    assert_eq!(
        session.network_changed_on(Ok(elsewhere)),
        NetworkChange::CannotContinue
    );
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    assert_eq!(
        session.network_changed_on(Ok(here)),
        NetworkChange::CarriesOn
    );
    for local in [None, Some(IpAddr::from(Ipv4Addr::LOCALHOST))] {
        let refused = session.roam_to(local).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::Unsupported, "{refused}");
    }
    silence_host(&host, &session);
    input_arrives(&session, &host);

    assert!(roam_events(&record).is_empty());
    assert_eq!(*host.roaming.lock().unwrap(), []);
    session.stop();
    until("the disconnect", || {
        host.control_disconnected.load(Ordering::SeqCst)
    });
    assert_eq!(record.lock().unwrap().terminated, None);
}
