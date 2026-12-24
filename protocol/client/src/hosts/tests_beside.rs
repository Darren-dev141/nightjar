//! An address typed without a port, with fake PCs on the usual port and beside it.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use nightjar_policy::hosts::EndpointSlot;

use super::manager::{HostManager, LinkAddOutcome};
use super::store::HostEntry;
use crate::http::ClientIdentity;

/// What listens on a port: `Some(true)` a Rubylight, `Some(false)` another host, `None` nobody.
struct Fake {
    port: u16,
    asked: Arc<AtomicUsize>,
}

fn fake(what: Option<bool>, id: &'static str, late: Duration) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Arc::new(AtomicUsize::new(0));
    let Some(rubylight) = what else {
        return Fake { port, asked };
    };
    let count = asked.clone();
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let Ok(mut client) = client else { break };
            count.fetch_add(1, Ordering::SeqCst);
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
                    r#"<root status_code="200"><hostname>PC</hostname><appversion>7.1.431.-1</appversion><uniqueid>{id}</uniqueid><HttpsPort>1</HttpsPort><PairStatus>0</PairStatus><state>SUNSHINE_SERVER_FREE</state>{version}</root>"#
                );
                let _ = write!(
                    client,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    Fake { port, asked }
}

fn manager(tag: &str) -> (HostManager, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("nightjar-beside-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let identity = Arc::new(ClientIdentity::generate().unwrap());
    (HostManager::open(&dir, Some(identity)).unwrap(), dir)
}

fn typed(port: u16) -> HostEntry {
    HostEntry {
        manual_endpoint: EndpointSlot::new("127.0.0.1", port),
        ..Default::default()
    }
}

/// How long this system takes to say that nobody listens on a port: no time on Linux, about two
/// seconds on Windows, which asks again before it believes it.
fn refusal() -> Duration {
    let nobody = fake(None, "", Duration::ZERO);
    let began = Instant::now();
    assert!(TcpStream::connect(("127.0.0.1", nobody.port)).is_err());
    began.elapsed()
}

/// The ports of the listed PCs, once the side ports had their time.
fn listed(manager: &HostManager) -> Vec<u16> {
    std::thread::sleep(Duration::from_millis(1500));
    let mut ports: Vec<u16> = manager
        .snapshots()
        .iter()
        .filter_map(|s| s.entry.manual_endpoint.as_ref().map(|slot| slot.port))
        .collect();
    ports.sort_unstable();
    ports
}

fn sorted(mut ports: Vec<u16>) -> Vec<u16> {
    ports.sort_unstable();
    ports
}

#[test]
fn a_rubylight_beside_another_host_is_added_too() {
    let (manager, dir) = manager("both");
    let usual = fake(Some(false), "apollo", Duration::ZERO);
    let side = fake(Some(true), "rubylight", Duration::ZERO);
    let added = manager.add_beside(typed(usual.port), &[side.port]).unwrap();
    assert_eq!(added.entry.shared.unique_id, "apollo");
    assert_eq!(listed(&manager), sorted(vec![usual.port, side.port]));
    drop(manager);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_the_side_port_answering_adds_that_pc() {
    let (manager, dir) = manager("side");
    let usual = fake(None, "", Duration::ZERO);
    let none = fake(None, "", Duration::ZERO);
    let side = fake(Some(true), "rubylight", Duration::from_millis(200));
    let added = manager
        .add_beside(typed(usual.port), &[none.port, side.port])
        .unwrap();
    assert_eq!(added.entry.shared.unique_id, "rubylight");
    assert_eq!(listed(&manager), [side.port]);
    drop(manager);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_saved_pc_that_does_not_match_the_side_port_says_so() {
    let (manager, dir) = manager("mismatch");
    let usual = fake(None, "", Duration::ZERO);
    let side = fake(Some(true), "rubylight", Duration::ZERO);
    let mut saved = typed(1);
    saved.shared.unique_id = "rubylight".into();
    saved.shared.server_certificate = Some("not a certificate".into());
    manager.upsert_tuple(saved);
    let result = manager.add_beside(typed(usual.port), &[side.port]);
    assert_eq!(result.unwrap_err(), LinkAddOutcome::CertificateMismatch);
    drop(manager);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn with_nothing_beside_the_usual_answer_is_all() {
    let (manager, dir) = manager("usual");
    let usual = fake(Some(true), "only", Duration::ZERO);
    let none = fake(None, "", Duration::ZERO);
    assert!(manager.add_beside(typed(usual.port), &[none.port]).is_ok());
    assert_eq!(listed(&manager), [usual.port]);
    drop(manager);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn nothing_anywhere_is_unreachable() {
    let (manager, dir) = manager("none");
    let usual = fake(None, "", Duration::ZERO);
    let none = fake(None, "", Duration::ZERO);
    let result = manager.add_beside(typed(usual.port), &[none.port]);
    assert_eq!(result.unwrap_err(), LinkAddOutcome::Unreachable);
    assert!(listed(&manager).is_empty());
    drop(manager);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn another_program_on_the_side_port_is_left_alone() {
    let (manager, dir) = manager("other");
    let usual = fake(Some(false), "apollo", Duration::ZERO);
    let other = fake(Some(false), "sunshine", Duration::ZERO);
    assert!(manager.add_beside(typed(usual.port), &[other.port]).is_ok());
    assert_eq!(listed(&manager), [usual.port]);

    let silent = fake(None, "", Duration::ZERO);
    let result = manager.add_beside(typed(silent.port), &[other.port]);
    assert_eq!(result.unwrap_err(), LinkAddOutcome::Unreachable);
    assert!(other.asked.load(Ordering::SeqCst) >= 1);
    assert_eq!(listed(&manager), [usual.port]);
    drop(manager);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_slow_side_port_holds_nothing_up() {
    // Later than the usual port's refusal and the wait after it.
    let refusal = refusal();
    let late = Duration::from_millis(2500) + refusal;
    // Waiting would take [`beside::PATIENCE`] every time; a busy machine is slow only now and then.
    let mut took = Vec::new();
    let (manager, dir, usual, slow) = loop {
        let (manager, dir) = manager(&format!("slow{}", took.len()));
        let usual = fake(Some(false), "apollo", Duration::ZERO);
        let slow = fake(Some(true), "rubylight", late);
        let began = Instant::now();
        assert!(manager.add_beside(typed(usual.port), &[slow.port]).is_ok());
        took.push(began.elapsed());
        if took.last() < Some(&Duration::from_millis(800)) {
            break (manager, dir, usual, slow);
        }
        assert!(took.len() < 3, "{took:?}");
        drop(manager);
        let _ = std::fs::remove_dir_all(dir);
    };
    std::thread::sleep(Duration::from_secs(2) + refusal);
    assert_eq!(listed(&manager), [usual.port]);

    let silent = fake(None, "", Duration::ZERO);
    let began = Instant::now();
    let result = manager.add_beside(typed(silent.port), &[slow.port]);
    assert_eq!(result.unwrap_err(), LinkAddOutcome::Unreachable);
    assert!(
        began.elapsed() < Duration::from_millis(1900) + refusal,
        "{:?}",
        began.elapsed()
    );
    drop(manager);
    let _ = std::fs::remove_dir_all(dir);
}
