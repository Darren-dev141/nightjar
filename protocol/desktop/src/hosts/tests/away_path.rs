//! The path over the internet and desktop's own poll, over real sockets on loopback: when it starts,
//! what ends it and which one is waited for. No server on the internet is asked.

use super::poll::internet_reply;
use super::*;
use nightjar_core::internet;
use std::net::{TcpListener, UdpSocket};
use std::sync::atomic::AtomicBool;

/// Play over the internet on, for one test at a time.
struct On(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

fn on() -> On {
    static ONE: Mutex<()> = Mutex::new(());
    let guard = ONE.lock().unwrap_or_else(|e| e.into_inner());
    internet::ask_no_servers();
    internet::set_enabled(true);
    On(guard)
}

impl Drop for On {
    fn drop(&mut self) {
        internet::set_enabled(false);
    }
}

/// A port nothing listens on: it refuses at once.
fn closed_port() -> u16 {
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    taken.local_addr().unwrap().port()
}

/// A PC at `http` on this computer, whose end of the path is at `rendezvous` and says nothing.
fn saved(id: &str, http: u16, rendezvous: &UdpSocket) -> HostRecord {
    let details = format!(
        r#"{{"version":1,"enabled":true,"secret":"{}","session":"{}","endpoints":["{}"],"ports":{{"http":{},"https":{},"rtsp":{},"video":47998,"audio":48000,"control":47999,"mic":48002}}}}"#,
        "07".repeat(32),
        "01".repeat(16),
        rendezvous.local_addr().unwrap(),
        closed_port(),
        closed_port(),
        closed_port(),
    );
    HostRecord {
        unique_id: id.into(),
        address: "127.0.0.1".into(),
        http_port: http,
        internet_play: Some(details),
        settings: Some(serde_json::from_str(r#"{"internet_play":true}"#).unwrap()),
        ..Default::default()
    }
}

/// [`saved`], with a home network that this device is not on.
fn away(id: &str, http: u16, rendezvous: &UdpSocket) -> HostRecord {
    HostRecord {
        wake_broadcasts: vec!["192.0.2.255".into()],
        ..saved(id, http, rendezvous)
    }
}

/// The PC, checked for the first time since the start, and what tells that an answer is in.
fn checked(record: HostRecord) -> (Hosts, u64, Receiver<()>) {
    let (wake, ready) = channel();
    let mut hosts = Hosts::without_discovery(
        vec![record],
        Arc::new(move || {
            let _ = wake.send(());
        }),
    );
    hosts.set_identity(Arc::new(ClientIdentity::generate().unwrap()));
    let id = hosts.list[0].id;
    assert_eq!(hosts.list[0].reach, Reach::Unknown);
    hosts.poll_one(id);
    (hosts, id, ready)
}

/// Waits for the answer of the check that is out.
fn landed(hosts: &mut Hosts, ready: &Receiver<()>) -> Reach {
    let deadline = Instant::now() + Duration::from_secs(20);
    while hosts.list[0].asked_poll.is_some() {
        let left = deadline.saturating_duration_since(Instant::now());
        ready.recv_timeout(left).expect("the PC is checked");
        hosts.drain(&egui::Context::default());
    }
    hosts.list[0].reach
}

/// Without a network nothing is looked for: such a computer runs these tests too.
fn has_network() -> bool {
    !super::wake_relay::own_subnets().is_empty()
}

#[test]
fn away_the_first_poll_starts_the_path_and_the_pcs_own_answer_ends_it() {
    use std::io::{BufRead, BufReader, Write};
    const ID: &str = "desktop-away-answers";
    let _on = on();
    let http = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = http.local_addr().unwrap().port();
    let beside = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&beside);
    std::thread::spawn(move || {
        for mut client in http.incoming().map_while(Result::ok) {
            let runs = internet::active(ID) && !internet::waited_for(ID);
            seen.fetch_or(runs, std::sync::atomic::Ordering::AcqRel);
            let mut reader = BufReader::new(client.try_clone().unwrap());
            let mut head = String::new();
            while reader.read_line(&mut head).is_ok_and(|n| n > 0) && !head.ends_with("\r\n\r\n") {}
            let body = format!(
                r#"<root status_code="200"><hostname>PC</hostname><uniqueid>{ID}</uniqueid><PairStatus>0</PairStatus><state>MJ_SERVER_FREE</state></root>"#
            );
            let _ = write!(
                client,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let rendezvous = UdpSocket::bind("127.0.0.1:0").unwrap();
    let (mut hosts, _, ready) = checked(away(ID, port, &rendezvous));
    assert_eq!(landed(&mut hosts, &ready), Reach::Online);
    let started = beside.load(std::sync::atomic::Ordering::Acquire);
    assert_eq!(started, has_network(), "beside the poll");
    assert!(!internet::active(ID), "ended by the answer");
}

#[test]
fn away_a_silent_pc_is_offline_at_once_and_looked_for_until_that_is_switched_off() {
    const ID: &str = "desktop-away-off";
    let _on = on();
    let rendezvous = UdpSocket::bind("127.0.0.1:0").unwrap();
    let (mut hosts, id, ready) = checked(away(ID, closed_port(), &rendezvous));
    assert_eq!(landed(&mut hosts, &ready), Reach::Offline);
    assert_eq!(internet::active(ID), has_network());
    assert!(!internet::waited_for(ID));

    // Off for this PC alone: its next poll ends what still looks for it.
    hosts.list[0].record.settings =
        Some(serde_json::from_str(r#"{"internet_play":false}"#).unwrap());
    hosts.poll_one(id);
    landed(&mut hosts, &ready);
    assert!(!internet::active(ID));
}

/// As right after an invite over the internet: somebody waits for the path already, so the poll
/// does too, though the PC reads as neither away nor offline.
#[test]
fn a_poll_waits_for_a_path_that_is_waited_for_already() {
    const ID: &str = "desktop-waited";
    let _on = on();
    let rendezvous = UdpSocket::bind("127.0.0.1:0").unwrap();
    let record = saved(ID, closed_port(), &rendezvous);
    internet::tunnel(ID, &internet_reply(&record).unwrap()).unwrap();
    assert!(internet::waited_for(ID));
    let (mut hosts, _, ready) = checked(record);
    // Its address refuses at once.
    std::thread::sleep(Duration::from_secs(1));
    hosts.drain(&egui::Context::default());
    assert!(hosts.list[0].asked_poll.is_some(), "it waits");
    assert_eq!(hosts.list[0].reach, Reach::Unknown);
    internet::stop(ID);
    assert_eq!(landed(&mut hosts, &ready), Reach::Offline);
}
