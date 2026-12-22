//! Moonlight's PCs in the list: new ones, ones already found, and ones that must stay as they are.

use super::classic_and_links::PEM;
use super::*;
use nightjar_core::hosts::HostEntry;
use nightjar_policy::hosts::EndpointSlot;

const OTHER_PEM: &str = "-----BEGIN CERTIFICATE-----\nBAUG\n-----END CERTIFICATE-----\n";

fn entry(id: &str, address: &str, certificate: Option<&str>) -> HostEntry {
    let mut entry = HostEntry {
        local_endpoint: EndpointSlot::new(address, DEFAULT_HTTP_PORT),
        remote_endpoint: EndpointSlot::new("203.0.113.7", 50000),
        ..Default::default()
    };
    entry.sync_shared_from_slots();
    entry.shared.unique_id = id.into();
    entry.shared.name = "Desk".into();
    entry.shared.mac = Some("00:11:22:33:44:55".into());
    entry.shared.server_certificate = certificate.map(str::to_owned);
    entry.shared.manual = certificate.is_none();
    entry
}

fn list(records: Vec<HostRecord>) -> Hosts {
    Hosts::without_discovery(records, Arc::new(|| {}))
}

#[test]
fn new_pcs_are_added_and_saved_paired_or_not() {
    let mut hosts = list(Vec::new());
    let added = hosts.adopt(&[
        entry("a", "192.0.2.1", Some(PEM)),
        entry("b", "192.0.2.2", None),
    ]);
    assert_eq!(added, 2);
    let saved = hosts.records();
    assert_eq!(saved.len(), 2, "both survive a restart");
    assert_eq!(saved[0].server_certificate.as_deref(), Some(PEM));
    assert_eq!(saved[0].address, "192.0.2.1");
    assert_eq!(saved[0].remote_address.as_deref(), Some("203.0.113.7"));
    assert_eq!(saved[0].remote_endpoint.as_ref().unwrap().port, 50000);
    assert_eq!(saved[0].mac.as_deref(), Some("00:11:22:33:44:55"));
    assert!(saved[1].server_certificate.is_none() && saved[1].manual);
    // Once more changes nothing.
    assert_eq!(hosts.adopt(&[entry("a", "192.0.2.1", Some(PEM))]), 0);
    assert_eq!(hosts.adopt(&[entry("b", "192.0.2.2", None)]), 0);
    assert_eq!(hosts.records(), saved);
}

#[test]
fn an_existing_pairing_is_never_replaced() {
    let mut record = paired_record("a");
    record.server_certificate = Some(PEM.into());
    let mut hosts = list(vec![record]);
    let before = hosts.records();
    assert!(hosts.has_paired_pc());
    for certificate in [Some(OTHER_PEM), None] {
        assert_eq!(hosts.adopt(&[entry("a", "198.51.100.9", certificate)]), 0);
        assert_eq!(hosts.records(), before);
    }
}

#[test]
fn a_pc_already_found_here_is_paired_in_place() {
    let mut hosts = list(vec![HostRecord {
        unique_id: "a".into(),
        name: "As found".into(),
        address: "192.0.2.50".into(),
        http_port: DEFAULT_HTTP_PORT,
        ..Default::default()
    }]);
    let id = hosts.list[0].id;
    let epoch = hosts.list[0].native_epoch;
    assert!(!hosts.has_paired_pc());
    assert_eq!(hosts.adopt(&[entry("a", "192.0.2.1", Some(PEM))]), 1);
    assert_eq!(hosts.list.len(), 1);
    let host = &hosts.list[0];
    assert_eq!(host.id, id);
    assert_eq!(host.record.server_certificate.as_deref(), Some(PEM));
    // It just answered at its address; Moonlight's may be old.
    assert_eq!(host.record.address, "192.0.2.50");
    assert_eq!(host.record.other_addresses, ["192.0.2.1"]);
    assert_eq!(host.record.name, "As found");
    assert!(host.record.mac.is_some());
    assert!(host.native_epoch > epoch, "older reads no longer land");
}

/// An answer to a question asked before the take-over must not undo it.
#[test]
fn a_poll_asked_with_the_old_key_does_not_unpair_the_pc() {
    let identity = |pem: &str, key: &str| {
        Arc::new(ClientIdentity::from_pem("0123456789abcdef", pem, key).unwrap())
    };
    let mut hosts = list(vec![HostRecord {
        unique_id: "a".into(),
        address: "192.0.2.50".into(),
        http_port: DEFAULT_HTTP_PORT,
        ..Default::default()
    }]);
    hosts.identity = Some(identity(
        include_str!("../../../../client/tests/fixtures/tls/other.pem"),
        include_str!("../../../../client/tests/fixtures/tls/other.key"),
    ));
    let host = &hosts.list[0];
    let late = hosts.selection(Some(host), "a").checked(Event::Info {
        id: host.id,
        seq: host.poll_seq + 1,
        address: "192.0.2.50".into(),
        path: InfoPath::Pinned,
        result: Ok(Box::new(native_info_of("a", false))),
    });
    hosts.identity = Some(identity(
        include_str!("../../../../client/tests/fixtures/tls/client.pem"),
        include_str!("../../../../client/tests/fixtures/tls/client.key"),
    ));
    // Without the network: only what adopting changes in the record matters here.
    let key = hosts.identity.take();
    hosts.adopt(&[entry("a", "192.0.2.1", Some(PEM))]);
    hosts.identity = key;
    send(&mut hosts, late);
    assert_eq!(
        hosts.list[0].record.server_certificate.as_deref(),
        Some(PEM)
    );
}
