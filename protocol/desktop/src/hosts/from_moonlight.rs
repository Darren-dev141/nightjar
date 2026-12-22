//! Adds the PCs taken over from Moonlight to the list. A PC paired here is never touched.

use nightjar_core::hosts::HostEntry;

use super::*;

/// The record a desktop PC is kept as.
fn record_of(entry: &HostEntry) -> HostRecord {
    let mut record = HostRecord::default();
    record.apply_shared_fields(&entry.shared);
    record.remote_endpoint = entry.remote_endpoint.clone();
    record
}

/// Fills what `known` lacks from `found`, the same PC in Moonlight's list. What was seen here,
/// the address above all, stays first.
fn fill(known: &mut HostRecord, found: HostRecord) {
    for address in std::iter::once(&found.address).chain(&found.other_addresses) {
        let listed = |a: &String| a.eq_ignore_ascii_case(address);
        if !address.is_empty()
            && !listed(&known.address)
            && !known.other_addresses.iter().any(listed)
        {
            known.other_addresses.push(address.clone());
        }
    }
    let own = http_port(known.http_port);
    for port in std::iter::once(found.http_port).chain(found.other_http_ports) {
        let port = http_port(port);
        if port != own && !known.other_http_ports.contains(&port) {
            known.other_http_ports.push(port);
        }
    }
    if known.remote_address.is_none() {
        known.remote_address = found.remote_address;
        known.remote_endpoint = found.remote_endpoint;
    }
    if !known
        .mac
        .as_deref()
        .is_some_and(nightjar_policy::wol::usable_mac)
    {
        known.mac = found.mac;
    }
    if known.name.is_empty() {
        known.name = found.name;
    }
    if known.alias.is_none() {
        known.alias = found.alias;
    }
    known.manual |= found.manual;
    known.server_certificate = found.server_certificate;
}

impl Hosts {
    pub fn has_paired_pc(&self) -> bool {
        self.list
            .iter()
            .any(|host| host.record.server_certificate.is_some())
    }

    /// Whether a pairing is under way, which would end with a key that is no longer ours.
    pub fn is_pairing(&self) -> bool {
        self.pairing.is_some() || self.pending_pair.is_some()
    }

    /// Adds `entries` and asks each PC at once: one that refuses this device reads as not paired,
    /// one that sleeps stays with Wake up. Returns how many are new or know more than before.
    pub fn adopt(&mut self, entries: &[HostEntry]) -> usize {
        let mut asked = Vec::new();
        for entry in entries {
            let found = record_of(entry);
            // Two services of one PC can share its ID: the one at Moonlight's port is meant.
            let port = http_port(found.http_port);
            let known = self
                .list
                .iter_mut()
                .filter(|host| host.record.server_id() == found.unique_id)
                .min_by_key(|host| http_port(host.record.http_port) != port);
            let id = match known {
                Some(host) if host.record.server_certificate.is_some() => continue,
                Some(host) => {
                    let before = host.record.clone();
                    fill(&mut host.record, found);
                    if host.record == before {
                        continue;
                    }
                    if host.record.server_certificate.is_some() {
                        // As after a pairing: what was read without the certificate is void.
                        host.invalidate_identity();
                        host.native.loading = false;
                        host.native.full_at = None;
                        host.apps = Apps::NotLoaded;
                    }
                    crate::logfile::add_secrets(&host.record);
                    host.id
                }
                None => self.insert(found),
            };
            asked.push(id);
        }
        for &id in &asked {
            self.check_now(id);
        }
        asked.len()
    }
}
