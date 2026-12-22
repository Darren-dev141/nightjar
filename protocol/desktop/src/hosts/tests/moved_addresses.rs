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

/// Real checks over HTTP: the PC that is found there moves, the one that is not keeps its place.
#[test]
fn a_pc_at_another_ones_old_address_is_found_by_its_announcement() {
    use std::io::{BufRead, BufReader, Write};

    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for client in socket.incoming() {
            let mut client = client.unwrap();
            let mut reader = BufReader::new(client.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 0) && !line.ends_with("\r\n\r\n") {}
            let body = r#"<root status_code="200"><hostname>Den</hostname><uniqueid>den</uniqueid><PairStatus>0</PairStatus><state>MJ_SERVER_FREE</state></root>"#;
            let _ = write!(
                client,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let saved = |server: &str, address: &str| HostRecord {
        http_port: port,
        server_certificate: None,
        ..pc(server, address)
    };
    let (wake, ready) = channel();
    let mut hosts = Hosts::without_discovery(
        vec![saved("desk", "127.0.0.1"), saved("den", "127.0.0.2")],
        Arc::new(move || {
            let _ = wake.send(());
        }),
    );
    let identity = Arc::new(ClientIdentity::generate().unwrap());
    hosts.set_identity(Arc::clone(&identity));
    for host in &mut hosts.list {
        host.reach = Reach::Offline;
    }
    sight(&mut hosts, "Den", "127.0.0.1", port);
    for _ in 0..2 {
        ready
            .recv_timeout(Duration::from_secs(10))
            .expect("both PCs are checked");
        hosts.drain(&egui::Context::default());
    }
    assert_eq!(hosts.list.len(), 2);
    let den = &hosts.list[1];
    assert_eq!(
        (den.reach, den.record.address.as_str()),
        (Reach::Online, "127.0.0.1")
    );
    let desk = &hosts.list[0];
    assert_eq!(
        (desk.reach, desk.record.server_id()),
        (Reach::Offline, "desk")
    );

    // A paired PC's check ends at the other certificate. Who has it is asked over HTTP.
    let desk = saved("desk", "127.0.0.1");
    let client = client_for(&identity, &desk, "127.0.0.1").unwrap();
    let mismatch = Err(nightjar_core::http::Error::CertificateMismatch);
    let met = stranger_at(&client, &mismatch, &desk).unwrap();
    assert_eq!(
        (met.unique_id.as_str(), met.hostname.as_str()),
        ("den", "Den")
    );
    // The same server ID with another certificate is no other PC: it was set up again.
    assert!(stranger_at(&client, &mismatch, &saved("den", "127.0.0.1")).is_none());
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
        let added = hosts.add_manual(HERE, None);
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
    // Not asked yet since Nightjar started.
    hosts.list[0].reach = Reach::Unknown;
    hosts.list[1].reach = Reach::Offline;
    assert_eq!(hosts.add_manual(HERE, None), desk);
    assert_eq!(hosts.list.len(), 2);
}
