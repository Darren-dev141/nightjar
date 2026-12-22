//! Typed host address slots (`(address, port)`), `"<address> <port>"` pinned-address
//! formatting/parsing, bidirectional `SharedHostFields` <-> `HostSlots` sync, and site-local
//! address classification shared across Nightjar clients.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr};

use serde::{Deserialize, Serialize};

use super::record::SharedHostFields;

/// How many of the addresses a router or network hands out stay among a PC's others once the PC
/// has moved on: enough for a PC with several adapters that is used in a few places.
pub const MAX_FORMER_ADDRESSES: usize = 8;

/// Default HTTP port when a legacy entry specifies `0`.
pub const DEFAULT_HTTP_PORT: u16 = 47989;

/// A host address paired with its HTTP port (distinct per slot: local, remote, manual, IPv6,
/// or pinned).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EndpointSlot {
    pub address: String,
    pub port: u16,
}

impl EndpointSlot {
    /// Builds an [`EndpointSlot`] if `address` is non-empty and `port` is in `1..=65535`,
    /// stripping surrounding `[...]` brackets on IPv6 literals.
    pub fn new(address: &str, port: u16) -> Option<Self> {
        if port == 0 {
            return None;
        }
        let trimmed = address.trim();
        if trimmed.is_empty() {
            return None;
        }
        let unbracketed = trimmed
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(trimmed);
        if unbracketed.is_empty() {
            return None;
        }
        Some(Self {
            address: unbracketed.to_owned(),
            port,
        })
    }
}

impl fmt::Display for EndpointSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.address.contains(':') {
            write!(f, "[{}]:{}", self.address, self.port)
        } else {
            write!(f, "{}:{}", self.address, self.port)
        }
    }
}

/// Typed per-role endpoint slots stored beside [`SharedHostFields`] in `hosts.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostSlots {
    pub local: Option<EndpointSlot>,
    pub manual: Option<EndpointSlot>,
    pub ipv6: Option<EndpointSlot>,
    pub remote: Option<EndpointSlot>,
    pub pinned: Option<EndpointSlot>,
}

impl HostSlots {
    /// Whether a remote/WAN endpoint slot is populated.
    pub fn has_remote(&self) -> bool {
        self.remote.is_some()
    }

    /// Whether any of the four candidate slots (`local`, `manual`, `ipv6`, `remote`) is populated.
    pub fn has_any(&self) -> bool {
        self.local.is_some()
            || self.manual.is_some()
            || self.ipv6.is_some()
            || self.remote.is_some()
    }
}

/// Synchronizes Desktop's flat [`SharedHostFields`] from typed [`HostSlots`].
///
/// `shared.address` picks `local.or(manual).or(ipv6)` and NEVER promotes `remote`.
/// Remaining non-remote slots populate `shared.other_addresses` and `shared.other_http_ports`.
/// `shared.manual` is true only when `manual` is populated and `local` is absent.
pub fn sync_shared_from_slots(shared: &mut SharedHostFields, slots: &HostSlots) {
    let primary = slots
        .local
        .as_ref()
        .or(slots.manual.as_ref())
        .or(slots.ipv6.as_ref());
    if let Some(p) = primary {
        shared.address = p.address.clone();
        shared.http_port = p.port;
    } else {
        shared.address.clear();
        shared.http_port = slots.remote.as_ref().map_or(0, |r| r.port);
    }

    shared.remote_address = slots.remote.as_ref().map(|r| r.address.clone());
    shared.manual = slots.manual.is_some() && slots.local.is_none();

    let mut other_addrs: Vec<String> = Vec::new();
    for existing in &shared.other_addresses {
        if !existing.is_empty()
            && *existing != shared.address
            && shared.remote_address.as_deref() != Some(existing.as_str())
            && !other_addrs.contains(existing)
        {
            other_addrs.push(existing.clone());
        }
    }
    let mut other_ports: Vec<u16> = Vec::new();
    for &port in &shared.other_http_ports {
        if port != 0 && port != shared.http_port && !other_ports.contains(&port) {
            other_ports.push(port);
        }
    }
    let known = [&slots.local, &slots.manual, &slots.ipv6];
    drop_former_addresses(&mut other_addrs, |address| {
        known.into_iter().flatten().any(|s| s.address == address)
    });
    for slot in known.into_iter().flatten() {
        if slot.address != shared.address && !other_addrs.contains(&slot.address) {
            other_addrs.push(slot.address.clone());
        }
        if slot.port != 0 && slot.port != shared.http_port && !other_ports.contains(&slot.port) {
            other_ports.push(slot.port);
        }
    }
    shared.other_addresses = other_addrs;
    shared.other_http_ports = other_ports;

    shared.pinned_address = slots.pinned.as_ref().map(|p| p.address.clone());
}

/// Keeps the newest [`MAX_FORMER_ADDRESSES`] of the addresses in `others` (oldest first) that a
/// router or network handed out. A PC whose address changes every day would otherwise get one more
/// each day, and every poll and wake asks all of them. An address `in_use`, a name, a VPN's and a
/// public IPv4 address stay: the player may have typed them, and nothing finds them again.
pub fn drop_former_addresses(others: &mut Vec<String>, in_use: impl Fn(&str) -> bool) {
    let former = |address: &String| handed_out(address) && !in_use(address);
    let mut excess = others
        .iter()
        .filter(|address| former(address))
        .count()
        .saturating_sub(MAX_FORMER_ADDRESSES);
    others.retain(|address| {
        let drop = excess > 0 && former(address);
        excess -= usize::from(drop);
        !drop
    });
}

/// Whether a home router or an IPv6 network gave out this address: discovery finds the PC's next one.
fn handed_out(address: &str) -> bool {
    let literal = address.split_once('%').map_or(address, |(ip, _)| ip);
    match literal.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => v4.is_private() || v4.is_link_local(),
        Ok(v6) => !is_overlay_ip(v6),
        Err(_) => false,
    }
}

/// Populates missing typed [`HostSlots`] from legacy flat [`SharedHostFields`].
pub fn sync_slots_from_shared(shared: &SharedHostFields, slots: &mut HostSlots) {
    let default_port = if shared.http_port == 0 {
        DEFAULT_HTTP_PORT
    } else {
        shared.http_port
    };
    if slots.local.is_none()
        && slots.manual.is_none()
        && slots.ipv6.is_none()
        && !shared.address.is_empty()
    {
        let primary = EndpointSlot::new(&shared.address, default_port);
        if shared.manual {
            slots.manual = primary;
        } else if shared
            .address
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_ipv6())
        {
            slots.ipv6 = primary;
        } else {
            slots.local = primary;
        }
    }
    if slots.remote.is_none()
        && let Some(remote) = shared.remote_address.as_deref()
    {
        slots.remote = EndpointSlot::new(remote, default_port);
    }
    if slots.pinned.is_none()
        && let Some(pinned) = shared.pinned_address.as_deref()
    {
        let port = [&slots.local, &slots.manual, &slots.ipv6, &slots.remote]
            .into_iter()
            .flatten()
            .find(|s| s.address == pinned)
            .map_or(default_port, |s| s.port);
        slots.pinned = EndpointSlot::new(pinned, port);
    }
}

/// Whether an IPv4 address is in RFC 6598 Shared Address Space (`100.64.0.0/10`),
/// used by ISP CGNAT and overlay VPNs such as Tailscale.
pub fn is_cgnat_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..=127).contains(&b)
}

/// Whether an IP address belongs to a private overlay/VPN space (`100.64.0.0/10` CGNAT/Tailscale
/// IPv4 or Tailscale's `fd7a:115c:a1e0::/48` IPv6 range).
pub fn is_overlay_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_cgnat_ipv4(v4),
        IpAddr::V6(v6) => {
            let s = v6.segments();
            s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0
        }
    }
}

/// Whether an IPv4 address is site-local (RFC 1918 private: `10/8`, `172.16/12`, `192.168/16`),
/// matching Java `Inet4Address.isSiteLocalAddress()`.
pub fn is_site_local_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_private()
}

/// Whether an IP address is site-local (RFC 1918 IPv4 or IPv6 ULA `fc00::/7` / site-local
/// `fec0::/10`, excluding Tailscale's `fd7a:115c:a1e0::/48` overlay range).
pub fn is_site_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_site_local_ipv4(v4),
        IpAddr::V6(v6) => {
            if is_overlay_ip(IpAddr::V6(v6)) {
                return false;
            }
            let first = v6.segments()[0];
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfec0
        }
    }
}

/// Parses `text` as a publicly routable IPv4 address for remote reachability, returning `None`
/// for private, CGNAT/Tailscale (`100.64.0.0/10`), loopback, link-local, unspecified, broadcast,
/// multicast, or documentation IPs.
pub fn public_ipv4(text: &str) -> Option<String> {
    let address: Ipv4Addr = text.trim().parse().ok()?;
    let local = address.is_private()
        || is_cgnat_ipv4(address)
        || address.is_loopback()
        || address.is_link_local()
        || address.is_unspecified()
        || address.is_broadcast()
        || address.is_multicast()
        || address.is_documentation();
    (!local).then(|| address.to_string())
}

/// Pure `"<address> <port>"` codec matching Android's `PinnedAddresses` preference storage.
pub struct PinnedAddress;

impl PinnedAddress {
    pub fn parse(stored: &str) -> Option<EndpointSlot> {
        let split = stored.rfind(' ')?;
        if split == 0 {
            return None;
        }
        let addr = &stored[..split];
        let port: u16 = stored[split + 1..].parse().ok()?;
        EndpointSlot::new(addr, port)
    }

    pub fn format(slot: &EndpointSlot) -> String {
        format!("{} {}", slot.address, slot.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_shared_from_slots_clears_pinned_address_when_slot_is_none() {
        let mut shared = SharedHostFields {
            address: "192.168.1.10".into(),
            http_port: DEFAULT_HTTP_PORT,
            pinned_address: Some("192.168.1.10".into()),
            ..SharedHostFields::default()
        };
        let mut slots = HostSlots {
            local: EndpointSlot::new("192.168.1.10", DEFAULT_HTTP_PORT),
            pinned: None,
            ..HostSlots::default()
        };
        sync_shared_from_slots(&mut shared, &slots);
        assert_eq!(
            shared.pinned_address, None,
            "unpinning slot must clear shared.pinned_address"
        );

        slots.pinned = EndpointSlot::new("10.0.0.5", 48000);
        sync_shared_from_slots(&mut shared, &slots);
        assert_eq!(shared.pinned_address.as_deref(), Some("10.0.0.5"));

        slots.pinned = None;
        sync_shared_from_slots(&mut shared, &slots);
        assert_eq!(shared.pinned_address, None);
    }

    #[test]
    fn a_pc_whose_address_changes_every_day_keeps_only_its_last_ones() {
        let typed = ["pc.example.net", "100.101.102.103", "203.0.113.5"];
        let mut shared = SharedHostFields {
            other_addresses: typed.map(String::from).to_vec(),
            ..SharedHostFields::default()
        };
        let mut slots = HostSlots::default();
        for day in 1..=200 {
            // Android's discovery replaces the slots: the old addresses are only in the list.
            slots.local = EndpointSlot::new(&format!("192.168.1.{day}"), DEFAULT_HTTP_PORT);
            slots.ipv6 = EndpointSlot::new(&format!("2001:db8:{day:x}::5"), DEFAULT_HTTP_PORT);
            sync_shared_from_slots(&mut shared, &slots);
        }
        let others = &shared.other_addresses;
        assert!(
            typed.iter().all(|t| others.iter().any(|a| a == t)),
            "{others:?}"
        );
        assert!(
            others.contains(&"2001:db8:c8::5".to_owned()),
            "today's: {others:?}"
        );
        assert!(others.contains(&"2001:db8:c7::5".to_owned()), "yesterday's");
        assert_eq!(others.len(), typed.len() + MAX_FORMER_ADDRESSES + 1);
        // Nothing left to change: the PC is not saved again at every poll.
        let before = shared.clone();
        sync_shared_from_slots(&mut shared, &slots);
        assert_eq!(shared, before);
    }

    #[test]
    fn only_addresses_that_were_handed_out_are_forgotten() {
        for (address, forgotten) in [
            ("192.168.1.20", true),
            ("10.0.0.7", true),
            ("169.254.3.4", true),
            ("2001:db8::7", true),
            ("fd12::7", true),
            ("fe80::7%wlan0", true),
            ("100.64.0.9", false),
            ("fd7a:115c:a1e0::9", false),
            ("203.0.113.9", false),
            ("gaming-pc", false),
            ("gaming-pc.fritz.box", false),
        ] {
            let mut others = vec![address.to_owned()];
            others.extend((1..=MAX_FORMER_ADDRESSES).map(|i| format!("172.16.0.{i}")));
            let mut used = others.clone();
            drop_former_addresses(&mut others, |_| false);
            assert_eq!(!others.iter().any(|a| a == address), forgotten, "{address}");
            drop_former_addresses(&mut used, |a| a == address);
            assert!(used.iter().any(|a| a == address), "{address} is in use");
        }
    }
}
