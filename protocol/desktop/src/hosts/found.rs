//! How many found PCs are listed and asked at once: each one listed has workers and checks of its
//! own. A found PC is saved only once the user adds or pairs it, and those are never limited.

use super::*;

/// Found PCs listed at once.
pub(super) const MOST_FOUND: usize = 48;
/// Of these at one address, each on another port.
pub(super) const MOST_AT_ONE_ADDRESS: usize = 8;
/// Found PCs asked at once.
pub(super) const MOST_FOUND_CHECKS: usize = 16;
/// Addresses taken from one announcement, and known of a PC that has not answered yet. A check asks
/// all of them.
pub(super) const MOST_ADDRESSES: usize = 16;

impl Host {
    /// Listed because it announced itself, and for nothing else.
    pub(super) fn only_found(&self) -> bool {
        !self.record.manual && self.record.server_certificate.is_none()
    }
}

impl Hosts {
    /// How many more found PCs may be asked now. The others wait for an answer or a timeout.
    pub(super) fn room_for_checks(&self) -> usize {
        let asked = |h: &&Host| h.asked_poll.is_some() || h.background_poll.is_some();
        let found = self.list.iter().filter(|h| h.only_found());
        MOST_FOUND_CHECKS.saturating_sub(found.filter(asked).count())
    }

    /// Whether one more PC found at `address` can be listed. The one that has been there the
    /// longest without an answer leaves for it.
    pub(super) fn make_place(&mut self, address: &str) -> bool {
        let found = || self.list.iter().filter(|h| h.only_found());
        let pairing = self.pairing.as_ref().map(|(id, _)| *id);
        let next = self.pending_pair.as_ref().map(|(target, _)| target.id);
        let here = found().filter(|h| h.record.address == address).count();
        let full = found().count() >= MOST_FOUND;
        let crowded = here >= MOST_AT_ONE_ADDRESS;
        if !full && !crowded {
            return true;
        }
        let silent = found()
            .filter(|h| !crowded || h.record.address == address)
            .find(|h| h.reach == Reach::Offline && ![pairing, next].contains(&Some(h.id)))
            .map(|h| h.id);
        if let Some(id) = silent {
            self.remove(id);
            return true;
        }
        if !std::mem::replace(&mut self.found_full, true) {
            eprintln!("nightjar: {MOST_FOUND} found PCs are listed; more can be added by address");
        }
        false
    }
}
