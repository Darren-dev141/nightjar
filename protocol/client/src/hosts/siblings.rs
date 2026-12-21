//! Distinguish co-located services in the registry while keeping serverinfo IDs opaque.

use std::net::IpAddr;

use nightjar_policy::hosts::{CandidateSlot, HostReachState, ProbeCandidate};

use super::manager::{HostManager, HostSnapshot, LinkAddOutcome};
use super::store::HostEntry;

// A literal server ID can itself end in "#123". Only records we marked when splitting
// a collision use a different local key. HostStore preserves this field across writes.
const SIBLING_OF: &str = "nightjar_sibling_of";

impl HostEntry {
    fn sibling(&self) -> Option<(&str, u16)> {
        let id = self.extra.get(SIBLING_OF)?.as_str()?;
        let (base, suffix) = self.shared.unique_id.rsplit_once('#')?;
        let port = suffix.parse::<u16>().ok()?;
        (id == base && !id.is_empty() && port != 0).then_some((id, port))
    }

    pub(super) fn server_id(&self) -> &str {
        self.sibling().map_or(&self.shared.unique_id, |(id, _)| id)
    }

    /// A literal ID resembling a local key or an unreadable pin must fail closed.
    pub(super) fn accepts_identity(&self, id: &str, cert: Option<&[u8]>) -> bool {
        self.server_id() == id
            && (self.shared.server_certificate.is_none()
                || cert.is_some_and(|der| self.server_certificate_der().as_deref() == Some(der)))
    }

    pub(super) fn set_host_key(&mut self, key: String, id: &str) {
        self.shared.unique_id = key;
        if self.shared.unique_id != id {
            self.extra.insert(SIBLING_OF.into(), id.into());
        } else {
            self.extra.remove(SIBLING_OF);
        }
    }
}

fn same_address(a: &str, b: &str) -> bool {
    fn normalize(s: &str) -> String {
        let s = s.trim().trim_start_matches('[').trim_end_matches(']');
        match s.parse::<IpAddr>() {
            Ok(ip) if ip.is_loopback() => "localhost".into(),
            Ok(ip) => ip.to_canonical().to_string(),
            Err(_) => s.to_ascii_lowercase(),
        }
    }
    !a.is_empty() && normalize(a) == normalize(b)
}

fn collision(
    saved: &HostSnapshot,
    persisted: bool,
    candidate: &HostEntry,
    probe: &ProbeCandidate,
) -> bool {
    let entry = &saved.entry;
    let port = probe.port;
    // A sleeping PC can reappear on a new port. Preserve explicit pins even before
    // the first successful poll, and never split known alternative routes.
    let established = saved.state == HostReachState::Online
        || (persisted && saved.state == HostReachState::Unknown)
        || saved.pinned_endpoint.is_some()
        || entry.shared.server_certificate.is_some();
    if !established
        || probe.slot == CandidateSlot::Remote
        || saved
            .pinned_endpoint
            .as_ref()
            .is_some_and(|ep| ep.port == port)
        || entry.shared.http_port == port
        || entry.shared.other_http_ports.contains(&port)
    {
        return false;
    }
    let overlaps = |addr: &str| {
        same_address(addr, &probe.address)
            || same_address(addr, &candidate.shared.address)
            || candidate
                .shared
                .other_addresses
                .iter()
                .any(|a| same_address(addr, a))
    };
    [
        entry.local_endpoint.as_ref(),
        entry.manual_endpoint.as_ref(),
        entry.ipv6_endpoint.as_ref(),
        saved.pinned_endpoint.as_ref(),
        saved
            .active_endpoint
            .as_ref()
            .filter(|ep| Some(*ep) != entry.remote_endpoint.as_ref()),
    ]
    .into_iter()
    .flatten()
    .any(|ep| ep.port != port && overlaps(&ep.address))
        || (entry.shared.http_port != 0
            && (overlaps(&entry.shared.address)
                || entry.shared.other_addresses.iter().any(|a| overlaps(a))))
}

impl HostManager {
    /// Called under removal_lock. Bring in records written since the manager opened
    /// before selecting a key or looking up its pin. A live tuple takes precedence.
    pub(super) fn add_target(
        &self,
        id: &str,
        candidate: &HostEntry,
        probe: &ProbeCandidate,
    ) -> Result<(String, Option<Vec<u8>>), LinkAddOutcome> {
        let sibling = format!("{id}#{}", probe.port);
        let records = self.inner.store.all();
        let mut persisted = false;
        for entry in &records {
            let key = &entry.shared.unique_id;
            persisted |= key == id;
            if (key == id || key == &sibling) && self.get_tuple(key).is_none() {
                let mut entry = entry.clone();
                entry.sync_slots_from_shared();
                self.upsert_tuple(entry);
            }
        }
        let plain = self.get_snapshot(id);
        let other = self.get_snapshot(&sibling);
        let (key, saved) = if other
            .as_ref()
            .is_some_and(|s| s.entry.sibling() == Some((id, probe.port)))
            || plain
                .as_ref()
                .is_some_and(|s| collision(s, persisted, candidate, probe))
        {
            (sibling, other)
        } else {
            (id.to_owned(), plain)
        };
        let cert = saved
            .as_ref()
            .and_then(|s| s.entry.server_certificate_der());
        if records
            .iter()
            .filter(|e| e.shared.unique_id == key)
            .chain(saved.as_ref().map(|s| &s.entry))
            .any(|e| !e.accepts_identity(id, cert.as_deref()))
        {
            return Err(LinkAddOutcome::CertificateMismatch);
        }
        Ok((key, cert))
    }

    /// Keep a stale slot from winning a parallel poll for the other service.
    /// Check again at commit in case discovery split the records during the poll.
    pub(super) fn owns_port(&self, entry: &HostEntry, port: u16) -> bool {
        if let Some((_, own)) = entry.sibling() {
            return own == port;
        }
        let id = &entry.shared.unique_id;
        self.get_snapshot(&format!("{id}#{port}"))
            .is_none_or(|s| s.entry.sibling() != Some((id, port)))
    }
}
