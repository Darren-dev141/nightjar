//! Registry identity, pairing and rediscovery with two loopback services on one PC.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use nightjar_policy::hosts::HostReachState;

use super::manager::{HostManager, LinkAddOutcome};
use super::tests::{reply_http_xml, temp_dir};
use super::{EndpointSlot, HostEntry};
use crate::http::identity::tests::{fixture, fixture_other};

fn service() -> (TcpListener, HostEntry) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut entry = HostEntry {
        local_endpoint: EndpointSlot::new("127.0.0.1", listener.local_addr().unwrap().port()),
        ..Default::default()
    };
    entry.sync_shared_from_slots();
    (listener, entry)
}

fn answer(listener: &TcpListener, id: &str, name: &str) -> std::thread::JoinHandle<()> {
    serve(listener, xml(id, name, 47984))
}

fn xml(id: &str, name: &str, https: u16) -> String {
    // A plaintext pairing claim must never give the new record a pairing.
    format!(
        r#"<root status_code="200"><uniqueid>{id}</uniqueid><hostname>{name}</hostname><state>MJ_SERVER_FREE</state><PairStatus>1</PairStatus><HttpsPort>{https}</HttpsPort></root>"#
    )
}

fn serve(listener: &TcpListener, xml: String) -> std::thread::JoinHandle<()> {
    let listener = listener.try_clone().unwrap();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        reply_http_xml(&mut socket, &xml);
    })
}

#[test]
fn siblings_poll_by_exact_id_and_keep_their_keys_across_reopen_and_removal() {
    let dir = temp_dir("siblings");
    let open = || HostManager::open(&dir, Some(Arc::new(fixture()))).unwrap();
    let mgr = open();
    let (a, first) = service();
    let (b, second) = service();
    let key = format!("pc#{}", second.shared.http_port);
    for (listener, entry, name, expected) in [
        (&a, &first, "A", "pc"),
        (&b, &second, "B", &key),
        (&a, &first, "A", "pc"),
    ] {
        let server = answer(listener, "pc", name);
        let snap = mgr.add_computer_blocking(entry.clone()).unwrap();
        server.join().unwrap();
        assert_eq!(snap.entry.shared.unique_id, expected);
        assert!(!snap.paired);
    }
    mgr.rename_computer(&key, Some("Second")).unwrap();
    drop(mgr);

    let mgr = open();
    assert_eq!(mgr.snapshots().len(), 2);
    // Stale alternative slots must not let one sibling steal the other's poll.
    for (id, listener, other, name) in [
        ("pc", &a, &second, "First refreshed"),
        (key.as_str(), &b, &first, "Second refreshed"),
    ] {
        let mut entry = mgr.get_snapshot(id).unwrap().entry;
        assert!(!mgr.owns_port(&entry, other.shared.http_port));
        entry.manual_endpoint = other.local_endpoint.clone();
        mgr.upsert_tuple(entry);
        let server = answer(listener, "pc", name);
        mgr.poll_host(id, true);
        server.join().unwrap();
        let snap = mgr.get_snapshot(id).unwrap();
        assert_eq!(snap.state, HostReachState::Online);
        assert_eq!(snap.entry.shared.name, name);
        assert!(!snap.paired);
    }

    // Android's ad-hoc check supplies only the registry key and address slots.
    let mut ephemeral = second.clone();
    ephemeral.shared.unique_id = key.clone();
    let server = answer(&b, "pc", "Transient");
    let result = mgr.poll_details(ephemeral, HostReachState::Unknown, None);
    server.join().unwrap();
    assert!(result.ok);
    assert_eq!(result.snapshot.entry.shared.unique_id, key);
    assert!(!result.snapshot.paired);

    mgr.remove_computer("pc").unwrap();
    let server = answer(&b, "pc", "Rediscovered");
    let snap = mgr.add_computer_blocking(second.clone()).unwrap();
    server.join().unwrap();
    assert_eq!(snap.entry.shared.unique_id, key);
    assert_eq!(snap.alias.as_deref(), Some("Second"));
    assert_eq!(mgr.store().all().len(), 1);
    assert!(mgr.get_snapshot("pc").is_none());

    for wrong in ["another", &key] {
        let server = answer(&b, wrong, "Wrong");
        mgr.poll_host(&key, true);
        server.join().unwrap();
        let after = mgr.get_snapshot(&key).unwrap();
        assert!(after.server_info.is_none());
        assert_eq!(after.entry, snap.entry);
        assert_eq!(
            mgr.store().all().as_slice(),
            std::slice::from_ref(&snap.entry)
        );
    }
    let server = answer(&b, "another", "Impersonator");
    let mut known = second.clone();
    known.shared.unique_id = key.clone();
    assert!(mgr.add_computer_blocking(known).is_none());
    server.join().unwrap();
    let server = answer(&b, &key, "Impersonator");
    assert!(mgr.add_computer_blocking(second).is_none());
    server.join().unwrap();
    mgr.remove_computer(&key).unwrap();
    assert!(mgr.store().all().is_empty());
    assert!(mgr.meta().get_alias(&key).is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn saved_pin_and_sibling_link_claims_stay_independent() {
    let dir = temp_dir("sibling-cert");
    let mgr = HostManager::open(&dir, Some(Arc::new(fixture()))).unwrap();
    let (_a, mut first) = service();
    let (b, mut second) = service();
    first.shared.unique_id = "pc".into();
    first.shared.address = "LOCALHOST".into();
    first.local_endpoint = None;
    first.shared.server_certificate = Some(fixture().certificate_pem().into());
    mgr.store().upsert(first.clone()).unwrap();
    let key = format!("pc#{}", second.shared.http_port);
    second.shared.server_certificate = first.shared.server_certificate.clone();
    second.shared.internet_play = Some("unrelated".into());
    let other = fixture_other();
    let sha = crate::http::certificate_sha256_der(other.certificate_der());
    let server = answer(&b, "pc", "B");
    let (result, added) = mgr.add_computer_for_link(second.clone(), sha);
    server.join().unwrap();
    assert_eq!(result, LinkAddOutcome::Added);
    let snap = added.unwrap();
    assert_eq!(snap.entry.shared.unique_id, key);
    assert!(!snap.paired);
    assert!(snap.entry.shared.server_certificate.is_none());
    assert!(snap.entry.shared.internet_play.is_none());
    mgr.set_server_certificate_pem(&key, Some(other.certificate_pem()))
        .unwrap();
    drop(mgr);

    let mgr = HostManager::open(&dir, Some(Arc::new(fixture()))).unwrap();
    // Re-adding must verify the sibling's own pin and the raw ID over HTTPS.
    let (tls, endpoint) = service();
    let port = endpoint.shared.http_port;
    let config = Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![other.certificate_der().to_vec().into()],
                rustls::pki_types::PrivatePkcs8KeyDer::from(other.private_key_pkcs8().to_vec())
                    .into(),
            )
            .unwrap(),
    );
    let verifier = std::thread::spawn(move || {
        for id in ["pc", "different"] {
            let (socket, _) = tls.accept().unwrap();
            let conn = rustls::ServerConnection::new(config.clone()).unwrap();
            let mut stream = rustls::StreamOwned::new(conn, socket);
            stream.read_exact(&mut [0; 4]).unwrap();
            let body = xml(id, "Verified", port);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            stream.flush().unwrap();
        }
    });
    let server = serve(&b, xml("pc", "Discovery", port));
    let verified = mgr.add_computer_blocking(second.clone()).unwrap();
    server.join().unwrap();
    assert!(verified.paired);
    assert_eq!(verified.entry.shared.name, "Verified");
    assert_eq!(verified.entry.shared.unique_id, key);
    mgr.poll_host(&key, true);
    verifier.join().unwrap();
    let rejected = mgr.get_snapshot(&key).unwrap();
    assert!(rejected.server_info.is_none());
    assert_eq!(rejected.entry, verified.entry);

    let server = answer(&b, "pc", "Wrong");
    let wrong = crate::http::certificate_sha256_der(fixture().certificate_der());
    assert_eq!(
        mgr.add_computer_for_link(second, wrong),
        (LinkAddOutcome::CertificateMismatch, None)
    );
    server.join().unwrap();
    assert_eq!(mgr.store().get_by_uuid("pc"), Some(first));
    assert_eq!(
        mgr.store()
            .get_by_uuid(&key)
            .unwrap()
            .server_certificate_der()
            .unwrap(),
        other.certificate_der()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ordinary_multi_address_hosts_keep_alternative_ports_and_literal_hash_ids() {
    let dir = temp_dir("alternate-port");
    let mgr = HostManager::open(&dir, Some(Arc::new(fixture()))).unwrap();
    let (a, mut first) = service();
    let (b, second) = service();
    let (c, third) = service();
    first.shared.other_http_ports.push(second.shared.http_port);
    let id = "pc#123";
    let server = answer(&a, id, "Original");
    mgr.add_computer_blocking(first.clone()).unwrap();
    server.join().unwrap();
    let server = answer(&b, id, "Alternate");
    let updated = mgr.add_computer_blocking(second).unwrap();
    server.join().unwrap();
    assert_eq!(updated.entry.shared.unique_id, id);
    let server = answer(&a, id, "Original again");
    let updated = mgr.add_computer_blocking(first).unwrap();
    server.join().unwrap();
    assert_eq!(updated.entry.shared.unique_id, id);
    let server = answer(&a, "pc", "Wrong");
    mgr.poll_host(id, true);
    server.join().unwrap();
    assert!(mgr.get_snapshot(id).unwrap().server_info.is_none());
    // Same ID at a different address and port is a rediscovery.
    let mut moved = updated.entry;
    moved.local_endpoint = EndpointSlot::new("192.0.2.1", moved.shared.http_port);
    drop(mgr);
    let store = super::HostStore::open(&dir);
    moved.sync_shared_from_slots();
    store.replace_entry(moved).unwrap();
    let mgr = HostManager::open(&dir, Some(Arc::new(fixture()))).unwrap();
    let server = answer(&c, id, "Moved");
    let found = mgr.add_computer_blocking(third).unwrap();
    server.join().unwrap();
    assert_eq!(found.entry.shared.unique_id, id);
    assert_eq!(mgr.snapshots().len(), 1);
    assert!(
        found
            .entry
            .shared
            .other_addresses
            .contains(&"192.0.2.1".to_owned())
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn removal_during_rediscovery_does_not_recreate_the_record() {
    let dir = temp_dir("remove-during-add");
    let mgr = HostManager::open(&dir, Some(Arc::new(fixture()))).unwrap();
    let (listener, entry) = service();
    let server = answer(&listener, "pc", "Original");
    mgr.add_computer_blocking(entry.clone()).unwrap();
    server.join().unwrap();

    let other = mgr.clone();
    let discovery = std::thread::spawn(move || other.add_computer_blocking(entry));
    let (mut socket, _) = listener.accept().unwrap();
    mgr.remove_computer("pc").unwrap();
    reply_http_xml(&mut socket, &xml("pc", "Late", 47984));
    assert!(discovery.join().unwrap().is_none());
    assert!(mgr.snapshots().is_empty());
    assert!(mgr.store().all().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}
