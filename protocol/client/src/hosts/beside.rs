//! A PC with another host beside Rubylight. Rubylight's setup then moves it to a port of its own,
//! and an address typed without a port reaches the other program only: whoever adds one asks
//! there too (desktop, iPhone, Android and webOS).

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use nightjar_policy::hosts::{CandidateSlot, ProbeCandidate};

use super::client_pool::HostClientPool;
use super::poll::{PollCancel, try_poll_ip_cancellable};

/// The first two ports Rubylight's setup takes beside another host
/// (`SIDE_BY_SIDE_PORTS` in rust/setup).
pub const PORTS: [u16; 2] = [48589, 48689];

/// How long after the answer of the usual port these may still count. Nothing waits longer.
pub const PATIENCE: Duration = Duration::from_secs(1);

/// Asks `address` on every one of `ports` at once. Sends the ports a Rubylight answers on, and
/// closes once all have answered or given up. Any other program there is left alone.
pub fn ask(
    pool: &Arc<HostClientPool>,
    address: &str,
    ports: &[u16],
    cancel: Option<&PollCancel>,
) -> Receiver<u16> {
    let (found, answers) = channel();
    for &port in ports {
        let (pool, found, cancel) = (pool.clone(), found.clone(), cancel.cloned());
        let candidate = ProbeCandidate {
            slot: CandidateSlot::Manual,
            address: address.to_owned(),
            port,
            https_port: 0,
        };
        std::thread::spawn(move || {
            let answer =
                try_poll_ip_cancellable(&pool, &candidate, None, None, true, cancel.as_ref());
            // Only Rubylight tells its own version.
            if answer.is_ok_and(|a| a.info.capabilities.host_version().is_some()) {
                let _ = found.send(candidate.port);
            }
        });
    }
    answers
}
