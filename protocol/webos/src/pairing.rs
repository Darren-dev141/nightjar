//! The pairing that runs now. Cancel, and a new pairing, end the one before: its requests to the
//! PC stop, no certificate of it is saved, and its answer is dropped. The desktop does the same
//! (`Hosts::cancel_pairing` in `desktop/src/hosts/pairing.rs`).

use std::sync::{Arc, Mutex, MutexGuard};

use nightjar_core::http::HostClientCanceller;

#[derive(Default)]
struct State {
    /// The attempt that counts. Cancel takes the next number, which no attempt has.
    number: u64,
    /// Ends the requests of that attempt.
    requests: Option<HostClientCanceller>,
}

/// Shared with the worker that pairs.
#[derive(Clone, Default)]
pub struct Attempts(Arc<Mutex<State>>);

impl Attempts {
    /// Ends the attempt before and answers the new one's number.
    pub fn begin(&self) -> u64 {
        self.end().number
    }

    pub fn cancel(&self) {
        drop(self.end());
    }

    /// `attempt` asks the PC with the client of `requests`. False when it was cancelled before.
    pub fn asks_with(&self, attempt: u64, requests: HostClientCanceller) -> bool {
        let mut state = self.state();
        let counts = state.number == attempt;
        if counts {
            state.requests = Some(requests);
        }
        counts
    }

    /// Runs `save` unless `attempt` was cancelled. A Cancel meanwhile waits for it, so none comes
    /// between the check and the file.
    pub fn save<T>(&self, attempt: u64, save: impl FnOnce() -> T) -> Option<T> {
        let state = self.state();
        (state.number == attempt).then(save)
    }

    /// The answer of `attempt` arrived: whether it is still the one the player waits for.
    pub fn answered(&self, attempt: u64) -> bool {
        let mut state = self.state();
        let counts = state.number == attempt;
        if counts {
            state.requests = None;
        }
        counts
    }

    fn end(&self) -> MutexGuard<'_, State> {
        let mut state = self.state();
        state.number += 1;
        if let Some(requests) = state.requests.take() {
            requests.cancel();
        }
        state
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}
