//! Discovery worker decisions through the desktop event queue and host store.

use super::classic_and_links::PEM;
use super::*;
use nightjar_core::hosts::poll::{PollIpError, PollIpSuccess};
use nightjar_policy::hosts::PollErrorKind;

const OLD: &str = "192.0.2.1";
const NEW: &str = "192.0.2.2";
const FIRST: u16 = DEFAULT_HTTP_PORT;
const SECOND: u16 = 48989;

fn saved(key: &str, port: u16) -> HostRecord {
    let mut record = paired_record("pc");
    record.set_host_key(key.into(), "pc");
    record.http_port = port;
    record.server_certificate = Some(PEM.into());
    record.set_alias(key);
    record
}

/// Only the network probe is simulated. Both services have the same server
/// certificate, so a successful pinned handshake alone cannot select one.
fn answer(hosts: &Hosts, id: u64, old_https: Option<u16>) -> Event {
    let host = hosts.get(id).unwrap();
    let event = Event::Info {
        id,
        seq: host.poll_seq + 1,
        address: host.record.address.clone(),
        path: InfoPath::Plain,
        result: Ok(Box::new(native_info_of("pc", false))),
    };
    hosts.selection(Some(host), host.record.server_id()).finish(
        event,
        true,
        |server, probe, cert| {
            assert_eq!(server, "pc");
            if let Some(cert) = cert {
                assert_eq!(cert, [1, 2, 3]);
            }
            let mut info = native_info_of(server, cert.is_some());
            if probe.port == FIRST {
                info.https_port = old_https.ok_or_else(|| PollIpError {
                    candidate: probe.clone(),
                    kind: PollErrorKind::Unreachable,
                    message: None,
                })?;
            }
            Ok(PollIpSuccess {
                candidate: probe.clone(),
                info,
                path: if cert.is_some() {
                    InfoPath::Pinned
                } else {
                    InfoPath::Plain
                },
                should_clear_cert: false,
            })
        },
    )
}

#[test]
fn copied_pin_on_distinct_services_splits_and_survives_reopen() {
    let mut literal = saved("pc", 49989);
    literal.set_host_key("pc#48989".into(), "pc#48989");
    let mut hosts = Hosts::without_discovery(vec![saved("pc", FIRST), literal], Arc::new(|| {}));
    let id = hosts.add_manual(OLD, Some(SECOND));
    let event = answer(&hosts, id, Some(47983));
    send(&mut hosts, event);
    assert_eq!(hosts.list.len(), 3);
    let sibling = &hosts.get(id).unwrap().record;
    assert_eq!(sibling.server_id(), "pc");
    assert_eq!(sibling.unique_id, "pc#1");
    assert!(sibling.server_certificate.is_none());
    assert_eq!(
        hosts.list[0].record.server_certificate.as_deref(),
        Some(PEM)
    );
    assert!(hosts.list[0].record.other_http_ports.is_empty());

    let (store, dir) = covers::art_store("sibling-discovery");
    store.save_hosts(&hosts.records()).unwrap();
    let mut reopened = Hosts::without_discovery(store.hosts(), Arc::new(|| {}));
    std::fs::remove_dir_all(dir).unwrap();
    let id = reopened.add_manual(OLD, Some(SECOND));
    let event = answer(&reopened, id, None);
    send(&mut reopened, event);
    assert_eq!(reopened.get(id).unwrap().record.unique_id, "pc#1");
    assert_eq!(reopened.list[1].record.server_id(), "pc#48989");
    assert_eq!(reopened.list.len(), 3);
}

#[test]
fn a_live_alias_keeps_the_saved_port_and_a_move_preserves_overrides() {
    for (old_https, port, alternate) in [(Some(47984), FIRST, SECOND), (None, SECOND, FIRST)] {
        let mut hosts = Hosts::without_discovery(vec![saved("pc", FIRST)], Arc::new(|| {}));
        let known = hosts.list[0].id;
        let id = hosts.add_manual(OLD, Some(SECOND));
        let event = answer(&hosts, id, old_https);
        hosts.rename(known, "Keep this name");
        send(&mut hosts, event);
        assert_eq!(hosts.canonical_id(id), known);
        assert_eq!(hosts.list.len(), 1);
        let r = &hosts.list[0].record;
        assert_eq!(r.http_port, port);
        assert_eq!(r.other_http_ports, [alternate]);
        assert_eq!(r.server_certificate.as_deref(), Some(PEM));
        assert_eq!(r.alias.as_deref(), Some("Keep this name"));
    }
}

#[test]
fn copied_pins_follow_established_ports_after_dhcp_and_reject_an_unknown_port() {
    let records = vec![saved("pc", FIRST), saved("pc#48989", SECOND)];
    let mut hosts = Hosts::without_discovery(records, Arc::new(|| {}));
    let id = hosts.add_manual(NEW, Some(SECOND));
    let event = answer(&hosts, id, None);
    send(&mut hosts, event);
    assert_eq!(hosts.canonical_id(id), hosts.list[1].id);
    assert_eq!(hosts.list[0].record.address, OLD);
    let moved = &hosts.list[1].record;
    assert_eq!(moved.address, NEW);
    assert!(moved.other_addresses.contains(&OLD.to_owned()));
    assert_eq!(moved.unique_id, "pc#48989");
    let before = hosts.records();
    let id = hosts.add_manual(NEW, Some(49989));
    let event = answer(&hosts, id, None);
    send(&mut hosts, event);
    assert_eq!(
        hosts.get(id).unwrap().error.as_deref(),
        Some(ANOTHER_PC_ANSWERS)
    );
    assert_eq!(&hosts.records()[..2], before);
}

#[test]
fn stale_discovery_pairing_and_unpair_cannot_change_a_new_selection() {
    let mut saved = saved("pc", FIRST);
    saved.other_addresses.push(NEW.into());
    let mut hosts = Hosts::without_discovery(vec![saved], Arc::new(|| {}));
    let known = hosts.list[0].id;
    let id = hosts.add_manual(OLD, Some(SECOND));
    let discovery = answer(&hosts, id, Some(47984));
    let unpair = hosts
        .selection(hosts.get(known), "pc")
        .checked(Event::Unpaired {
            id: known,
            result: Ok(()),
        });
    assert!(hosts.pin_address(known, Some(NEW)));
    send(&mut hosts, discovery);
    send(&mut hosts, unpair);
    assert_eq!(hosts.list.len(), 2);
    assert!(hosts.get(known).unwrap().paired());
    assert_eq!(hosts.get(known).unwrap().record.address, NEW);

    hosts.forget_pairing(known);
    let pair = hosts
        .selection(hosts.get(known), "pc")
        .checked(Event::Paired {
            id: known,
            request: hosts.pairing_generation,
            result: Ok(PEM.into()),
        });
    assert!(hosts.pin_address(known, None));
    send(&mut hosts, pair);
    assert!(!hosts.get(known).unwrap().paired());

    let discovery = answer(&hosts, id, None);
    let same = hosts.get(known).unwrap().record.clone();
    hosts.remove(known);
    let replacement = hosts.insert(same.clone());
    send(&mut hosts, discovery);
    assert_eq!(hosts.get(replacement).unwrap().record, same);
    assert!(hosts.get(id).unwrap().record.unique_id.is_empty());
}

#[test]
fn a_pending_pin_cannot_follow_a_selection_change_before_the_handshake() {
    let mut hosts = Hosts::without_discovery(Vec::new(), Arc::new(|| {}));
    let id = hosts.add_manual(OLD, Some(SECOND));
    let pending = hosts.get(id).unwrap().target();
    hosts.pending_pair = Some((Box::new(pending), Secret::Pin("1234".into())));
    hosts.get_mut(id).unwrap().record.address = NEW.into();
    hosts.sender.send(answer(&hosts, id, None)).unwrap();
    let (events, _) = hosts.drain(&egui::Context::default());
    assert!(
        matches!(events.as_slice(), [Event::Paired { result: Err(why), .. }] if why == PAIR_UNVERIFIED)
    );
    assert!(hosts.pending_pair.is_none());
    assert!(!hosts.get(id).unwrap().paired());
}

#[test]
fn a_sibling_key_is_not_a_wire_id_and_a_copied_pin_cannot_revoke_from_an_alternate() {
    let mut hosts = Hosts::without_discovery(
        vec![saved("pc", FIRST), saved("pc#48989", SECOND)],
        Arc::new(|| {}),
    );
    let id = hosts.list[1].id;
    for (address, wire, path) in [
        (OLD, "pc#48989", InfoPath::Pinned),
        (NEW, "pc", InfoPath::Refused),
    ] {
        let event = Event::Info {
            id,
            seq: hosts.list[1].info_seq + 1,
            address: address.into(),
            path,
            result: Ok(Box::new(native_info_of(wire, false))),
        };
        let checked =
            hosts
                .selection(hosts.get(id), "pc")
                .finish(event, false, |_, _, _| unreachable!());
        send(&mut hosts, checked);
        assert_eq!(hosts.list[1].error.as_deref(), Some(ANOTHER_PC_ANSWERS));
        assert_eq!(
            hosts.list[1].record.server_certificate.as_deref(),
            Some(PEM)
        );
        assert_eq!(hosts.list[1].record.address, OLD);
    }
}
