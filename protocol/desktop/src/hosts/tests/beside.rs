//! An address typed without a port, with fake PCs on the usual port and beside it.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use super::*;

/// A port where nobody (`None`), another host (`Some(false)`) or a Rubylight listens.
fn fake(what: Option<bool>, id: &'static str, late: Duration) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let Some(rubylight) = what else {
        return port;
    };
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let Ok(mut client) = client else { break };
            std::thread::spawn(move || {
                let mut reader = BufReader::new(client.try_clone().unwrap());
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 && !line.ends_with("\r\n\r\n") {}
                std::thread::sleep(late);
                let version = if rubylight {
                    "<RustHostVersion>8.1.2</RustHostVersion>"
                } else {
                    ""
                };
                let body = format!(
                    r#"<root status_code="200"><appversion>7.1.431.-1</appversion><uniqueid>{id}</uniqueid><HttpsPort>1</HttpsPort><PairStatus>0</PairStatus><state>SUNSHINE_SERVER_FREE</state>{version}</root>"#
                );
                let _ = write!(
                    client,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    port
}

fn hosts() -> Hosts {
    let mut hosts = Hosts::without_discovery(Vec::new(), Arc::new(|| {}));
    hosts.set_identity(Arc::new(ClientIdentity::generate().unwrap()));
    hosts
}

/// What [`Hosts::add_typed`] does without a port, with the test's ports in place of the real ones.
fn type_address(hosts: &mut Hosts, usual: u16, beside: &[u16]) -> u64 {
    hosts.beside_ports = beside.to_vec();
    hosts.add_typed_beside("127.0.0.1", Some(usual))
}

fn run(hosts: &mut Hosts, for_how_long: Duration) {
    let until = Instant::now() + for_how_long;
    while Instant::now() < until {
        hosts.drain(&egui::Context::default());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Runs until `done`, then a moment longer in which nothing more may come. Windows takes about
/// two seconds to say that nobody listens on a port, Linux no time at all.
fn run_until(hosts: &mut Hosts, done: impl Fn(&Hosts) -> bool) {
    let began = Instant::now();
    while !done(hosts) && began.elapsed() < Duration::from_secs(10) {
        run(hosts, Duration::from_millis(10));
    }
    assert!(done(hosts), "still not so after ten seconds");
    run(hosts, Duration::from_millis(300));
}

/// Whether the usual port of the card `id` gave up and the time for the others is over.
fn given_up(hosts: &Hosts, id: u64) -> bool {
    hosts.get(id).is_some_and(|h| h.reach == Reach::Offline) && !hosts.beside_waiting(id)
}

/// The listed PCs as port and whether they answered.
fn listed(hosts: &Hosts) -> Vec<(u16, bool)> {
    let mut all: Vec<(u16, bool)> = hosts
        .list
        .iter()
        .map(|h| (h.record.http_port, h.reach == Reach::Online))
        .collect();
    all.sort_unstable();
    all
}

fn both(a: u16, b: u16) -> Vec<(u16, bool)> {
    let mut all = vec![(a, true), (b, true)];
    all.sort_unstable();
    all
}

const SOON: Duration = Duration::from_millis(1800);

#[test]
fn a_rubylight_beside_another_host_gets_a_card_of_its_own() {
    let mut hosts = hosts();
    let usual = fake(Some(false), "apollo", Duration::ZERO);
    let side = fake(Some(true), "rubylight", Duration::ZERO);
    let id = type_address(&mut hosts, usual, &[side]);
    run(&mut hosts, SOON);
    assert_eq!(listed(&hosts), both(usual, side));
    assert_eq!(
        hosts.canonical_id(id),
        id,
        "pairing stays with the usual port"
    );
    assert!(hosts.records().iter().any(|r| r.http_port == side));
}

#[test]
fn only_the_side_port_answering_takes_the_cards_place() {
    let mut hosts = hosts();
    let usual = fake(None, "", Duration::ZERO);
    let side = fake(Some(true), "rubylight", Duration::from_millis(200));
    let id = type_address(&mut hosts, usual, &[side]);
    run_until(&mut hosts, |h| listed(h) == [(side, true)]);
    assert_eq!(listed(&hosts), [(side, true)]);
    let now = hosts.canonical_id(id);
    assert_eq!(hosts.get(now).unwrap().record.http_port, side);
}

#[test]
fn typing_the_address_again_replaces_the_card_that_never_answered() {
    let mut hosts = hosts();
    let usual = fake(None, "", Duration::ZERO);
    let off = fake(None, "", Duration::ZERO);
    let first = type_address(&mut hosts, usual, &[off]);
    run_until(&mut hosts, |h| given_up(h, first));
    assert_eq!(listed(&hosts), [(usual, false)]);
    let side = fake(Some(true), "rubylight", Duration::ZERO);
    let again = type_address(&mut hosts, usual, &[side]);
    assert_eq!(again, first);
    run_until(&mut hosts, |h| listed(h) == [(side, true)]);
    assert_eq!(listed(&hosts), [(side, true)]);
    let now = hosts.canonical_id(again);
    assert_eq!(hosts.get(now).unwrap().record.http_port, side);
}

#[test]
fn with_a_listed_pc_off_at_that_address_pairing_goes_to_the_side_port() {
    let usual = fake(None, "", Duration::ZERO);
    let side = fake(Some(true), "rubylight", Duration::from_millis(200));
    let record = HostRecord {
        unique_id: "old".into(),
        address: "127.0.0.1".into(),
        http_port: usual,
        manual: true,
        ..Default::default()
    };
    let mut hosts = Hosts::without_discovery(vec![record], Arc::new(|| {}));
    hosts.set_identity(Arc::new(ClientIdentity::generate().unwrap()));
    let id = type_address(&mut hosts, usual, &[side]);
    run_until(&mut hosts, |h| listed(h).contains(&(side, true)));
    assert_eq!(listed(&hosts).len(), 2);
    let now = hosts.canonical_id(id);
    assert_eq!(hosts.get(now).unwrap().record.http_port, side);
}

#[test]
fn nobody_and_another_program_beside_change_nothing() {
    for beside in [None, Some(false)] {
        let mut hosts = hosts();
        let usual = fake(Some(false), "apollo", Duration::ZERO);
        let side = fake(beside, "sunshine", Duration::ZERO);
        type_address(&mut hosts, usual, &[side]);
        run(&mut hosts, SOON);
        assert_eq!(listed(&hosts), [(usual, true)]);

        let mut hosts = self::hosts();
        let silent = fake(None, "", Duration::ZERO);
        let id = type_address(&mut hosts, silent, &[side]);
        run_until(&mut hosts, |h| given_up(h, id));
        assert_eq!(listed(&hosts), [(silent, false)]);
        assert!(!hosts.beside_waiting(id));
    }
}

#[test]
fn a_slow_side_port_comes_too_late() {
    let mut hosts = hosts();
    let usual = fake(None, "", Duration::ZERO);
    let late = Duration::from_secs(5);
    let slow = fake(Some(true), "rubylight", late);
    let began = Instant::now();
    let id = type_address(&mut hosts, usual, &[slow]);
    while !hosts.beside_waiting(id) && began.elapsed() < late {
        run(&mut hosts, Duration::from_millis(10));
    }
    assert!(hosts.beside_waiting(id), "nothing is said for a moment");
    run(&mut hosts, Duration::from_millis(1100));
    assert!(!hosts.beside_waiting(id), "and then it is");
    assert!(
        began.elapsed() < late,
        "the slow port has not answered so far"
    );
    run(
        &mut hosts,
        (late + Duration::from_millis(500)).saturating_sub(began.elapsed()),
    );
    assert_eq!(listed(&hosts), [(usual, false)]);
}

#[test]
fn only_an_address_without_a_port_is_asked_beside() {
    let mut hosts = hosts();
    hosts.beside_ports = Vec::new();
    hosts.add_typed("192.0.2.10", Some(47989));
    assert!(hosts.beside.is_none());
    hosts.add_typed("192.0.2.10", None);
    assert!(hosts.beside.is_some());
}
