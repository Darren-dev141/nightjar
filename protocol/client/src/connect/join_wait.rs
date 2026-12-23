//! A start that waits for something the player should know about: the person playing has to let
//! this device in, or Steam on the PC changes to the account chosen for this device. The PC holds
//! the launch's answer back meanwhile, for up to a minute and a half, so the screen asks the PC
//! beside it and says what it waits for. Android's `JoinWait` does the same.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::http::{Feature, GUESTS_POLL_MS, HostCapabilities, HostClient};
use rubylight_native_api::session::LaunchStep;

/// How long a start may take before the PC is asked: most are answered by then.
const FIRST_READ: Duration = Duration::from_secs(1);
/// The PC asks the person playing before it does anything else for a start: one that prepares a
/// game for longer than these reads waits for nobody.
const GUEST_READS: usize = 3;
/// Longer than the PC waits for Steam.
const READS: usize = 60;

/// What a start waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartWait {
    /// The person playing has to let this device in.
    Join,
    /// Steam on the PC starts again with the account chosen for this device.
    SteamAccount,
}

/// Runs `start`, a launch or resume on `client`, and calls `waiting` once with what the PC waits
/// for. Never after `start` returned, and never on a PC that does not say so.
pub fn saying_a_wait<T>(
    client: &HostClient,
    capabilities: &HostCapabilities,
    waiting: impl FnOnce(StartWait) + Send + 'static,
    start: impl FnOnce() -> T,
) -> T {
    if !capabilities.has(Feature::NativeApi) {
        return start();
    }
    let client = client.detached();
    let asks = move |read| {
        if read < GUEST_READS
            && client
                .session_guests()
                .is_ok_and(|guests| guests.asking.is_some())
        {
            return Some(Some(StartWait::Join));
        }
        // An earlier PC leaves the step out.
        let step = client.session().ok()?.launch_step;
        Some((step == Some(LaunchStep::SteamAccount)).then_some(StartWait::SteamAccount))
    };
    beside(
        FIRST_READ,
        Duration::from_millis(GUESTS_POLL_MS),
        asks,
        waiting,
        start,
    )
}

/// `asks` answers what this device waits for at its nth read, or None to ask no more.
fn beside<T>(
    first: Duration,
    then: Duration,
    asks: impl Fn(usize) -> Option<Option<StartWait>> + Send + 'static,
    waiting: impl FnOnce(StartWait) + Send + 'static,
    start: impl FnOnce() -> T,
) -> T {
    let ended = Arc::new(Mutex::new(false));
    // Dropped once `start` returned, which ends the pause between two reads.
    let (running, over) = std::sync::mpsc::channel::<()>();
    let watched = ended.clone();
    let watcher = std::thread::Builder::new()
        .name("join-wait".into())
        .spawn(move || {
            let mut pause = first;
            for read in 0..READS {
                if over.recv_timeout(pause) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                    return;
                }
                pause = then;
                match asks(read) {
                    None => return,
                    Some(None) => {}
                    Some(Some(wait)) => {
                        // Held while it speaks: the start's next stage comes after these words.
                        let ended = watched.lock().unwrap_or_else(PoisonError::into_inner);
                        if !*ended {
                            waiting(wait);
                        }
                        return;
                    }
                }
            }
        });
    if let Err(e) = watcher {
        eprintln!("nightjar: cannot watch what the start waits for: {e}");
    }
    let result = start();
    *ended.lock().unwrap_or_else(PoisonError::into_inner) = true;
    drop(running);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    const SOON: Duration = Duration::from_millis(1);

    #[test]
    fn a_start_that_waits_says_for_what_while_it_waits() {
        // Steam changes its account only once the PC prepared the display.
        for (wait, at) in [(StartWait::Join, 1), (StartWait::SteamAccount, 9)] {
            let (said, heard) = channel();
            let result = beside(
                SOON,
                SOON,
                move |read| Some((read == at).then_some(wait)),
                move |wait| said.send(wait).unwrap(),
                || heard.recv(),
            );
            assert_eq!(result, Ok(wait));
        }
    }

    #[test]
    fn a_start_that_waits_for_nobody_says_nothing() {
        for answer in [None, Some(None)] {
            let (said, heard) = channel::<()>();
            beside(
                SOON,
                SOON,
                move |_| answer,
                move |_| said.send(()).unwrap(),
                // Ends when the watcher gave up, which drops `said`.
                || assert!(heard.recv().is_err()),
            );
        }
    }

    #[test]
    fn an_answer_that_comes_after_the_start_says_nothing() {
        let (started, starts) = channel::<()>();
        let (said, heard) = channel::<()>();
        let starts = Mutex::new(starts);
        beside(
            SOON,
            SOON,
            move |_| {
                // Ends once the start is over: `started` is dropped below.
                let _ = starts.lock().unwrap().recv();
                Some(Some(StartWait::Join))
            },
            move |_| said.send(()).unwrap(),
            || (),
        );
        drop(started);
        assert!(heard.recv().is_err());
    }
}
