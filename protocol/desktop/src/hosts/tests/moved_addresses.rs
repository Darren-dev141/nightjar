//! PCs that swapped addresses, and other networks that use the same ones.

use super::classic_and_links::PEM;
use super::poll::stranger_at;
use super::*;

const HERE: &str = "192.0.2.1";
const ELSEWHERE: &str = "192.0.2.2";

fn pc(server: &str, address: &str) -> HostRecord {
    HostRecord {
        unique_id: server.into(),
        name: server.into(),
        address: address.into(),
        server_certificate: Some(PEM.into()),
        ..Default::default()
    }
}

/// These PCs, none of which answered its last poll.
fn away(records: Vec<HostRecord>) -> Hosts {
    let mut hosts = Hosts::without_discovery(records, Arc::new(|| {}));
    for host in &mut hosts.list {
        host.reach = Reach::Offline;
    }
    hosts
}

/// The check of the PC `id` found `server` at these addresses instead.
fn stranger_answers(hosts: &mut Hosts, id: u64, server: &str, addresses: &[&str]) {
    let source = hosts.get(id).unwrap();
    let seq = source.poll_seq;
    let mut selection = hosts.selection(Some(source), source.record.server_id());
    selection.strangers = addresses
        .iter()
        .map(|address| Stranger {
            address: (*address).into(),
            server: server.into(),
            name: "Den".into(),
        })
        .collect();
    send(hosts, selection.checked(Event::LanMiss { id, seq }));
}

fn no_answer(hosts: &mut Hosts, id: u64) {
    let host = hosts.get(id).unwrap();
    let event = Event::Info {
        id,
        seq: host.info_seq + 1,
        address: host.record.address.clone(),
        path: InfoPath::Plain,
        result: Err("The PC did not answer.".into()),
    };
    send(hosts, event);
}

#[test]
fn an_announcement_goes_to_the_listed_pc_that_answered_it() {
    let mut hosts = away(vec![pc("desk", HERE), pc("den", ELSEWHERE)]);
    let (desk, den) = (hosts.list[0].id, hosts.list[1].id);
    sight(&mut hosts, "Den", HERE, 0);
    assert_eq!(hosts.get(desk).unwrap().announced, [HERE]);

    stranger_answers(&mut hosts, desk, "den", &[HERE]);
    assert_eq!(hosts.list.len(), 2, "no card of its own for a listed PC");
    assert!(hosts.get(desk).unwrap().announced.is_empty());
    assert_eq!(hosts.get(den).unwrap().announced, [HERE]);
    assert_eq!(hosts.get(den).unwrap().record.address, ELSEWHERE, "a hint");

    // Its own answer moves it. Both are saved there now, and the next announcement is not
    // taken for the PC that left.
    let answer = Event::Info {
        id: den,
        seq: 1,
        address: HERE.into(),
        path: InfoPath::Pinned,
        result: Ok(Box::new(native_info_of("den", true))),
    };
    send(&mut hosts, answer);
    assert_eq!(hosts.get(den).unwrap().record.address, HERE);
    sight(&mut hosts, "Den", HERE, 0);
    assert!(hosts.get(desk).unwrap().announced.is_empty());
    assert_eq!(hosts.get(desk).unwrap().record, pc("desk", HERE));
}

#[test]
fn a_device_that_changes_its_answer_is_not_passed_back() {
    let mut hosts = away(vec![pc("desk", HERE), pc("den", ELSEWHERE)]);
    let (desk, den) = (hosts.list[0].id, hosts.list[1].id);
    for _ in 0..2 {
        sight(&mut hosts, "Den", HERE, 0);
        assert_eq!(hosts.get(desk).unwrap().announced, [HERE], "announced");
        stranger_answers(&mut hosts, desk, "den", &[HERE]);
        stranger_answers(&mut hosts, den, "desk", &[HERE]);
        assert!(hosts.list.iter().all(|h| h.announced.is_empty()));
    }
    assert_eq!(hosts.list.len(), 2);
}

/// Another PC may only be starting where one that is met elsewhere was announced.
#[test]
fn an_answer_from_elsewhere_leaves_the_announced_address_for_a_few_more_polls() {
    let mut desk = pc("desk", ELSEWHERE);
    desk.other_addresses = vec![HERE.into()];
    let mut hosts = away(vec![desk]);
    let id = hosts.list[0].id;
    info_lands(&mut hosts, id, native_info_of("desk", true));
    sight(&mut hosts, "Den", HERE, 0);
    for _ in 0..ANNOUNCED_POLLS {
        info_lands(&mut hosts, id, native_info_of("desk", true));
        assert_eq!(hosts.list[0].announced, [HERE]);
        assert_eq!(hosts.list[0].record.address, ELSEWHERE);
    }
    info_lands(&mut hosts, id, native_info_of("desk", true));
    assert!(hosts.list[0].announced.is_empty(), "not for ever");

    // Met where it was announced, it was the PC itself, with all of its addresses.
    let addresses = vec![HERE.parse().unwrap(), "fd00::7".parse().unwrap()];
    hosts.apply_discovery("Desk".into(), addresses, 0);
    assert_eq!(hosts.list[0].announced, [HERE, "fd00::7"]);
    let answer = Event::Info {
        id,
        seq: hosts.list[0].info_seq + 1,
        address: HERE.into(),
        path: InfoPath::Pinned,
        result: Ok(Box::new(native_info_of("desk", true))),
    };
    send(&mut hosts, answer);
    assert!(hosts.list[0].announced.is_empty());
    assert_eq!(hosts.list[0].record.address, HERE);
}

#[test]
fn an_unknown_pc_at_a_saved_address_joins_the_list_once() {
    for pinned in [false, true] {
        let mut desk = pc("desk", HERE);
        desk.pinned_address = pinned.then(|| HERE.into());
        let mut hosts = away(vec![desk.clone()]);
        let id = hosts.list[0].id;
        let announce = |hosts: &mut Hosts| {
            let addresses = vec![HERE.parse().unwrap(), "fd00::7".parse().unwrap()];
            hosts.apply_discovery("Den".into(), addresses, 0);
        };
        announce(&mut hosts);
        assert_eq!(hosts.list.len(), 1);
        stranger_answers(&mut hosts, id, "den", &[HERE, "fd00::7"]);
        assert_eq!(hosts.list.len(), 2, "pinned: {pinned}");
        let found = hosts.list[1].id;
        let record = &hosts.list[1].record;
        assert_eq!(
            (record.name.as_str(), record.address.as_str()),
            ("Den", HERE)
        );
        assert_eq!(record.other_addresses, ["fd00::7"]);

        // Announced again before and after it said who it is.
        announce(&mut hosts);
        stranger_answers(&mut hosts, id, "den", &[HERE]);
        info_lands(&mut hosts, found, native_info_of("den", false));
        announce(&mut hosts);
        assert_eq!(hosts.list.len(), 2);
        assert_eq!(hosts.list[0].record, desk);
        assert_eq!(hosts.list[1].record.server_id(), "den");
    }
}

/// A PC on this computer that answers as `server`, named `name`. Returns its port.
fn answers_as(server: &str, name: &str) -> u16 {
    use std::io::{BufRead, BufReader, Write};

    let body = format!(
        r#"<root status_code="200"><hostname>{name}</hostname><uniqueid>{server}</uniqueid><PairStatus>0</PairStatus><state>MJ_SERVER_FREE</state></root>"#
    );
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for client in socket.incoming() {
            let mut client = client.unwrap();
            let mut reader = BufReader::new(client.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 0) && !line.ends_with("\r\n\r\n") {}
            let _ = write!(
                client,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
        }
    });
    port
}

fn unpaired(server: &str, address: &str, port: u16) -> HostRecord {
    HostRecord {
        http_port: port,
        server_certificate: None,
        ..pc(server, address)
    }
}

/// These PCs, asked over the network, and what tells that an answer is in.
fn asked(records: Vec<HostRecord>) -> (Hosts, Receiver<()>) {
    let (wake, ready) = channel();
    let mut hosts = Hosts::without_discovery(
        records,
        Arc::new(move || {
            let _ = wake.send(());
        }),
    );
    hosts.set_identity(Arc::new(ClientIdentity::generate().unwrap()));
    (hosts, ready)
}

fn drain_until(hosts: &mut Hosts, ready: &Receiver<()>, done: impl Fn(&Hosts) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(hosts) {
        let left = deadline.saturating_duration_since(Instant::now());
        ready.recv_timeout(left).expect("the PCs are checked");
        hosts.drain(&egui::Context::default());
    }
}

/// Real checks over HTTP: the PC that is found there moves, the one that is not keeps its place.
#[test]
fn a_pc_at_another_ones_old_address_is_found_by_its_announcement() {
    let port = answers_as("den", "Den");
    // On another network with the same addresses the saved PC still reads as online at first.
    for reach in [Reach::Offline, Reach::Online] {
        let (mut hosts, ready) = asked(vec![
            unpaired("desk", "127.0.0.1", port),
            unpaired("den", "127.0.0.2", port),
        ]);
        hosts.list[0].reach = reach;
        hosts.list[1].reach = Reach::Offline;
        sight(&mut hosts, "Den", "127.0.0.1", port);
        if reach == Reach::Online {
            // As far as anyone can tell its own announcement, so it waits for the next poll.
            assert!(hosts.list.iter().all(|h| h.last_poll.is_none()));
            hosts.poll(true, None);
        }
        drain_until(&mut hosts, &ready, |hosts| {
            hosts.list[0].reach == Reach::Offline && hosts.list[1].reach == Reach::Online
        });
        assert_eq!(hosts.list.len(), 2);
        assert_eq!(hosts.list[0].record.server_id(), "desk");
        assert_eq!(hosts.list[1].record.address, "127.0.0.1");
    }

    // A paired PC's check ends at the other certificate. Who has it is asked over HTTP.
    let saved = |server: &str| HostRecord {
        server_certificate: Some(PEM.into()),
        ..unpaired(server, "127.0.0.1", port)
    };
    let identity = Arc::new(ClientIdentity::generate().unwrap());
    let client = client_for(&identity, &unpaired("desk", "127.0.0.1", port), "127.0.0.1").unwrap();
    let mismatch = Err(nightjar_core::http::Error::CertificateMismatch);
    let met = stranger_at(&client, &mismatch, &saved("desk")).unwrap();
    assert_eq!(
        (met.unique_id.as_str(), met.hostname.as_str()),
        ("den", "Den")
    );
    // The same server ID with another certificate is no other PC: it was set up again.
    assert!(stranger_at(&client, &mismatch, &saved("den")).is_none());
}

/// A check ends once the PC itself answers. Who answers after that is taken in by the next one.
#[test]
fn a_pc_that_answers_too_late_for_one_check_is_found_by_the_next() {
    let port = answers_as("desk", "Desk");
    let mut desk = unpaired("desk", "127.0.0.1", port);
    desk.other_addresses = vec![HERE.into()];
    let (mut hosts, ready) = asked(vec![desk]);
    let host = &mut hosts.list[0];
    host.reach = Reach::Online;
    host.announce(vec![HERE.into()], false);
    host.strangers.lock().unwrap().push(Stranger {
        address: HERE.into(),
        server: "den".into(),
        name: "Den".into(),
    });
    hosts.poll(true, None);
    drain_until(&mut hosts, &ready, |hosts| hosts.list.len() == 2);
    let den = &hosts.list[1].record;
    assert_eq!((den.name.as_str(), den.address.as_str()), ("Den", HERE));
    assert!(hosts.list[0].strangers.lock().unwrap().is_empty());
}

#[test]
fn an_address_a_known_pc_has_left_adds_the_pc_that_answers_there() {
    let mut hosts = away(vec![pc("desk", HERE)]);
    let desk = hosts.list[0].id;
    let added = hosts.add_manual(HERE, None);
    assert_ne!(added, desk);
    assert_eq!(hosts.add_manual(HERE, None), added, "asked for twice");
    assert_eq!(hosts.records(), [pc("desk", HERE)], "not saved unanswered");

    info_lands(&mut hosts, added, native_info_of("den", false));
    assert_eq!(hosts.canonical_id(added), added);
    let saved = hosts.records();
    assert_eq!(saved[0], pc("desk", HERE), "still paired, as it was");
    assert_eq!(
        (saved[1].server_id(), saved[1].address.as_str()),
        ("den", HERE)
    );
}

#[test]
fn an_added_address_that_stays_silent_or_is_the_known_pc_leaves_one_card() {
    for answers in [false, true] {
        let mut hosts = away(vec![pc("desk", HERE)]);
        let desk = hosts.list[0].id;
        // Typed right after the start, before the listed PC was asked.
        hosts.list[0].reach = Reach::Unknown;
        let added = hosts.add_typed(HERE, None);
        assert_ne!(added, desk);
        if answers {
            info_lands(&mut hosts, added, native_info_of("desk", true));
        } else {
            no_answer(&mut hosts, added);
        }
        assert_eq!(hosts.list.len(), 1, "answers: {answers}");
        assert_eq!(hosts.canonical_id(added), desk);
        let record = &hosts.list[0].record;
        assert!(record.manual && record.server_certificate.is_some());
        assert_eq!(hosts.records().len(), 1);
    }
}

#[test]
fn a_known_pc_that_is_at_the_address_is_added_at_once() {
    let mut hosts = away(vec![pc("desk", HERE), pc("den", HERE)]);
    let (desk, den) = (hosts.list[0].id, hosts.list[1].id);
    hosts.list[1].reach = Reach::Online;
    assert_eq!(
        hosts.add_manual(HERE, None),
        den,
        "the one that answers there"
    );
    assert_eq!(hosts.add_typed(HERE, None), den);
    // A link to it with another certificate is refused, whoever else is listed there.
    let link = PairingUri {
        host: HERE.into(),
        port: DEFAULT_HTTP_PORT,
        otp: "4821".into(),
        passphrase: "hunter2".into(),
        unique_id: "den".into(),
        cert_sha256: [9; 32],
        name: "Den".into(),
    };
    assert_eq!(hosts.add_linked(&link), den);
    // An address from the command line, before any PC was asked.
    hosts.list[0].reach = Reach::Unknown;
    hosts.list[1].reach = Reach::Offline;
    assert_eq!(hosts.add_manual(HERE, None), desk);
    assert_eq!(hosts.list.len(), 2);
}

/// The router gives the PC an address before the device that had it has left the network.
#[test]
fn an_announcement_with_the_pcs_own_ipv6_address_stays_with_it() {
    let mut desk = pc("desk", ELSEWHERE);
    desk.other_addresses = vec!["fd00::7".into()];
    let mut hosts = away(vec![desk]);
    let id = hosts.list[0].id;
    let addresses = vec![HERE.parse().unwrap(), "fd00::7".parse().unwrap()];
    hosts.apply_discovery("Desk".into(), addresses, 0);
    stranger_answers(&mut hosts, id, "den", &[HERE]);
    assert_eq!(hosts.list.len(), 1);
    assert_eq!(
        hosts.list[0].announced,
        [HERE, "fd00::7"],
        "asked there again"
    );
    // Unless the other PC answers at that one too.
    stranger_answers(&mut hosts, id, "den", &[HERE, "fd00::7"]);
    assert_eq!(hosts.list.len(), 2);
    assert!(hosts.list[0].announced.is_empty());
}

/// A check over the internet can take half a minute to fail. The PC is back meanwhile.
#[test]
fn an_older_failed_check_does_not_take_a_pc_offline_that_answered_as_a_new_one() {
    let mut hosts = away(vec![pc("desk", HERE)]);
    let id = hosts.list[0].id;
    let host = &mut hosts.list[0];
    (host.poll_seq, host.background_poll) = (1, Some(1));
    (host.polling, host.checking) = (true, true);
    let added = hosts.add_typed(HERE, None);
    assert_ne!(added, id);
    let answer = Event::Info {
        id: added,
        seq: 1,
        address: HERE.into(),
        path: InfoPath::Pinned,
        result: Ok(Box::new(native_info_of("desk", true))),
    };
    send(&mut hosts, answer);
    assert_eq!(hosts.list.len(), 1);
    let host = &hosts.list[0];
    assert_eq!((host.reach, host.checking), (Reach::Online, false));
    let late = Event::Info {
        id,
        seq: 1,
        address: HERE.into(),
        path: InfoPath::Plain,
        result: Err("The PC did not answer.".into()),
    };
    send(&mut hosts, late);
    let host = &hosts.list[0];
    assert_eq!(host.reach, Reach::Online);
    assert!(
        !host.polling && host.background_poll.is_none(),
        "asked again when due"
    );
}

/// A router that gives the PC another address every day: each poll and each wake asks all the
/// addresses that are kept.
#[test]
fn a_pc_that_moves_every_day_keeps_its_last_addresses_and_the_ones_typed_for_it() {
    let mut desk = pc("desk", "192.168.1.1");
    // A name, Tailscale, and WireGuard with a private network of its own.
    let typed = ["desk.example.net", "100.101.102.103", "10.8.0.2", "fd12::2"].map(String::from);
    desk.other_addresses = typed.to_vec();
    let mut hosts = away(vec![desk]);
    let id = hosts.list[0].id;
    for day in 2..=100 {
        let event = Event::Info {
            id,
            seq: hosts.get(id).unwrap().info_seq + 1,
            address: format!("192.168.1.{day}"),
            path: InfoPath::Pinned,
            result: Ok(Box::new(native_info_of("desk", true))),
        };
        send(&mut hosts, event);
    }
    let record = &hosts.get(id).unwrap().record;
    assert_eq!(record.address, "192.168.1.100");
    let last = (96..=99).map(|day| format!("192.168.1.{day}"));
    let kept: Vec<String> = typed.into_iter().chain(last).collect();
    assert_eq!(record.other_addresses, kept);
}

#[test]
fn a_pc_paired_again_is_compared_once_its_network_adapters_are_read() {
    let mut old = pc("old", HERE);
    old.wake_macs = vec!["00:1a:2b:3c:4d:5e".into()];
    let mut hosts = away(vec![old, pc("new", ELSEWHERE)]);
    let (old, new) = (hosts.list[0].id, hosts.list[1].id);
    let answer = |paired: u8| {
        let xml = format!(
            "<root status_code=\"200\"><hostname>PC</hostname><uniqueid>new</uniqueid>\
             <PairStatus>{paired}</PairStatus><state>SUNSHINE_SERVER_FREE</state></root>"
        );
        ServerInfo::parse(&xml, 47989).unwrap()
    };
    for (info, may) in [
        (answer(0), true),
        (answer(1), false),
        (native_info_of("new", true), true),
    ] {
        hosts.list[1].info = Some(info);
        assert_eq!(hosts.list[1].may_list_adapters(), may);
    }
    assert!(hosts.adapters_unread(old, new), "nothing read yet");
    native_lands(&mut hosts, new, native_caps(&[feature::WAKE], false));
    assert!(
        hosts.adapters_unread(old, new),
        "it lists adapters, but the read failed"
    );
    hosts.list[1].record.wake_macs = vec!["00:1a:2b:3c:4d:5f".into()];
    assert!(!hosts.adapters_unread(old, new));

    hosts.list[1].record.wake_macs.clear();
    let mut without = native_caps(&[], false);
    without.capabilities.features.retain(|f| f != feature::WAKE);
    hosts.list[1].native.capabilities = Some(without);
    assert!(!hosts.adapters_unread(old, new), "it never lists them");
}

#[test]
fn a_pc_that_only_used_the_address_once_does_not_take_the_place_of_its_card() {
    // Two PCs that swapped addresses: `old` is off, and the other one answers where it is now.
    let mut other = pc("other", ELSEWHERE);
    other.other_addresses = vec![HERE.into()];
    let mut hosts = away(vec![other, pc("old", HERE)]);
    let (other, old) = (hosts.list[0].id, hosts.list[1].id);
    assert!(!hosts.answers_at_address_of(other, old), "it is away");
    hosts.list[0].reach = Reach::Online;
    assert!(!hosts.answers_at_address_of(other, old), "it is elsewhere");

    hosts.list[0].record.address = HERE.into();
    assert!(hosts.answers_at_address_of(other, old));
    hosts.list[0].record.server_certificate = None;
    assert!(!hosts.answers_at_address_of(other, old), "not paired");
}
