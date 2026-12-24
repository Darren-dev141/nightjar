//! An address typed without a port: a Rubylight that shares the PC with another host answers on a
//! port of its own, which is asked at the same time ([`nightjar_core::hosts::beside`]).

use std::sync::Arc;
use std::time::Instant;

use nightjar_core::hosts::beside::{PATIENCE, ask};
use nightjar_core::hosts::client_pool::HostClientPool;

use super::{Event, Hosts};

/// The address typed last.
pub(super) struct Typed {
    /// The card of its usual port.
    id: u64,
    address: String,
    /// That card was made for this entry, so it goes when only another port answers.
    fresh: bool,
    /// When the usual port answered or gave up, and whether it answered.
    usual: Option<(Instant, bool)>,
    /// Ports that answered before the usual one did.
    held: Vec<u16>,
    asking: bool,
}

impl Hosts {
    /// [`Self::add_typed`] without a port. `usual` is the default one; a test puts its own.
    pub(super) fn add_typed_beside(&mut self, address: &str, usual: Option<u16>) -> u64 {
        let first_new = self.next_id;
        let id = self.add_at(address, usual, |_, answers| answers);
        // A card that never got an answer is from an earlier try at this entry.
        let fresh = id >= first_new || self.get(id).is_some_and(|h| h.record.unique_id.is_empty());
        self.ask_beside(id, address, fresh);
        id
    }

    fn ask_beside(&mut self, id: u64, address: &str, fresh: bool) {
        self.beside = None;
        let Some(identity) = self.identity.clone() else {
            return;
        };
        self.beside = Some(Typed {
            id,
            address: address.to_owned(),
            fresh,
            usual: None,
            held: Vec::new(),
            asking: true,
        });
        let pool = Arc::new(HostClientPool::new(identity));
        let answers = ask(&pool, address, &self.beside_ports, None);
        let (sender, waker) = (self.sender.clone(), self.waker.clone());
        std::thread::spawn(move || {
            for port in answers {
                let _ = sender.send(Event::Beside {
                    id,
                    port: Some(port),
                });
                waker();
            }
            let _ = sender.send(Event::Beside { id, port: None });
            waker();
        });
    }

    /// The usual port of the card `id` answered, or gave up.
    pub(super) fn beside_usual(&mut self, id: u64, answered: bool) -> bool {
        let Some(typed) = self
            .beside
            .as_mut()
            .filter(|t| t.id == id && t.usual.is_none())
        else {
            return false;
        };
        typed.usual = Some((Instant::now(), answered));
        let held = std::mem::take(&mut typed.held);
        if !answered && typed.asking {
            // Wakes whoever waits to say that nothing answered.
            let waker = self.waker.clone();
            std::thread::spawn(move || {
                std::thread::sleep(PATIENCE);
                waker();
            });
        }
        let mut changed = false;
        for port in held {
            changed |= self.add_beside(port);
        }
        changed
    }

    pub(super) fn beside_answered(&mut self, id: u64, port: Option<u16>) -> bool {
        let Some(typed) = self.beside.as_mut().filter(|t| t.id == id) else {
            return false;
        };
        let Some(port) = port else {
            typed.asking = false;
            return false;
        };
        match typed.usual {
            None => {
                typed.held.push(port);
                false
            }
            Some((at, _)) if at.elapsed() <= PATIENCE => self.add_beside(port),
            Some(_) => false,
        }
    }

    /// Whether another port may still stand in for the card `id`, whose usual port did not answer.
    pub(crate) fn beside_waiting(&self, id: u64) -> bool {
        self.beside.as_ref().is_some_and(|t| {
            self.canonical_id(t.id) == id
                && t.asking
                && t.usual
                    .is_some_and(|(at, answered)| !answered && at.elapsed() < PATIENCE)
        })
    }

    fn add_beside(&mut self, port: u16) -> bool {
        let Some(typed) = self.beside.as_ref() else {
            return false;
        };
        let (id, address) = (typed.id, typed.address.clone());
        let silent = typed.usual.is_some_and(|(_, answered)| !answered);
        let replace = silent && typed.fresh;
        // Removed by the user meanwhile: nothing of this entry is wanted any more.
        if self.get(self.canonical_id(id)).is_none() {
            return false;
        }
        let side = self.add_typed(&address, Some(port));
        if replace && side != id {
            // The card is gone already where it was merged into a listed PC of this address.
            if self.get(id).is_some() {
                self.remove(id);
            }
            self.record_merge(id, side);
        }
        true
    }
}
