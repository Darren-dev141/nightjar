//! A start that waits for the person playing to let this device in: the PC holds the launch's
//! answer back for up to 45 s, so the screen asks the PC beside it and says who it waits for.
//! Android's `JoinWait` does the same.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::http::{Feature, GUESTS_POLL_MS, HostCapabilities, HostClient};

/// How long a start may take before the PC is asked: most are answered by then.
const FIRST_READ: Duration = Duration::from_secs(1);
/// The PC asks the person playing before it does anything else for a start: one that prepares a
/// game for longer than these reads waits for nobody.
const READS: usize = 3;

/// Runs `start`, a launch or resume on `client`, and calls `waiting` once while the PC waits for
/// the person playing to let this device in. Never after `start` returned, and never on a PC
/// that does not say so.
pub fn saying_a_join_wait<T>(
    client: &HostClient,
    capabilities: &HostCapabilities,
    waiting: impl FnOnce() + Send + 'static,
    start: impl FnOnce() -> T,
) -> T {
    if !capabilities.has(Feature::NativeApi) {
        return start();
    }
    let client = client.detached();
    let asks = move || {
        client
            .session_guests()
            .ok()
            .map(|guests| guests.asking.is_some())
    };
    beside(
        FIRST_READ,
        Duration::from_millis(GUESTS_POLL_MS),
        asks,
        waiting,
        start,
    )
}

/// `asks` answers whether this device waits, or None to ask no more.
fn beside<T>(
    first: Duration,
    then: Duration,
    asks: impl Fn() -> Option<bool> + Send + 'static,
    waiting: impl FnOnce() + Send + 'static,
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
            for _ in 0..READS {
                if over.recv_timeout(pause) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                    return;
                }
                pause = then;
                match asks() {
                    None => return,
                    Some(false) => {}
                    Some(true) => {
                        // Held while it speaks: the start's next stage comes after these words.
                        let ended = watched.lock().unwrap_or_else(PoisonError::into_inner);
                        if !*ended {
                            waiting();
                        }
                        return;
                    }
                }
            }
        });
    if let Err(e) = watcher {
        eprintln!("nightjar: cannot watch for a join that waits: {e}");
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
    fn a_start_that_waits_to_be_let_in_says_so_while_it_waits() {
        let (said, heard) = channel();
        let answers = Mutex::new(vec![Some(true), Some(false)]);
        let result = beside(
            SOON,
            SOON,
            move || answers.lock().unwrap().pop().unwrap(),
            move || said.send(()).unwrap(),
            || heard.recv().map(|()| "let in"),
        );
        assert_eq!(result, Ok("let in"));
    }

    #[test]
    fn a_start_that_waits_for_nobody_says_nothing() {
        for answers in [vec![None], vec![Some(false); READS]] {
            let (said, heard) = channel::<()>();
            let answers = Mutex::new(answers);
            beside(
                SOON,
                SOON,
                move || answers.lock().unwrap().pop().unwrap(),
                move || said.send(()).unwrap(),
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
            move || {
                // Ends once the start is over: `started` is dropped below.
                let _ = starts.lock().unwrap().recv();
                Some(true)
            },
            move || said.send(()).unwrap(),
            || (),
        );
        drop(started);
        assert!(heard.recv().is_err());
    }
}
