//! Close the game from the Control Center or PC list. Both paths wait off the UI thread
//! and report the outcome through the same Quit event.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use nightjar_core::http::{Error, HostClient, InfoPath};
use nightjar_desktop_config::strings::tr;

use crate::logf;
use crate::power::describe;

const RETRY_DELAY: Duration = Duration::from_millis(500);
const QUIT_TIMEOUT: Duration = Duration::from_secs(60);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

enum Progress {
    Verifying,
    Done(Result<(), String>),
}

/// The PC did not say whether the game is closed.
fn no_answer() -> String {
    tr("Check that the PC is on and on this network, then try again.").to_owned()
}

/// The PC answered, and the game still runs there.
fn declined() -> String {
    tr("The PC declined to quit the game.").to_owned()
}

/// A cancel request has no read timeout. Bound it here so a stalled PC cannot hold the
/// stop gate forever. A 599 starts a shorter, read-only wait within the same deadline.
pub fn quit_app(client: HostClient) -> Result<(), String> {
    let canceller = client.canceller();
    let deadline = Instant::now() + QUIT_TIMEOUT;
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("quit-game".into())
        .spawn(move || {
            let result = quit_game(
                || client.cancel(),
                || {
                    // Tell the waiting thread to shorten the timeout even if serverinfo stalls.
                    tx.send(Progress::Verifying).map_err(|_| Error::Cancelled)?;
                    while !client.is_cancelled() {
                        match client.server_info_checked(true) {
                            Ok((info, InfoPath::Pinned)) if info.current_game == 0 => return Ok(()),
                            Ok((_, InfoPath::Pinned)) | Err(Error::Io(_)) => {
                                thread::sleep(RETRY_DELAY)
                            }
                            Ok(_) => return Err(Error::NotPaired),
                            Err(e) => return Err(e),
                        }
                    }
                    Err(Error::Cancelled)
                },
                RETRY_DELAY,
            );
            let _ = tx.send(Progress::Done(result));
        })
        .map_err(|e| {
            logf!("the quit request could not start: {e}");
            no_answer()
        })?;

    let mut verifying = false;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let timeout = if verifying {
            remaining.min(CLOSE_TIMEOUT)
        } else {
            remaining
        };
        match rx.recv_timeout(timeout) {
            Ok(Progress::Done(result)) => return result,
            Ok(Progress::Verifying) => verifying = true,
            Err(RecvTimeoutError::Timeout) => {
                canceller.cancel();
                return Err(if verifying { declined() } else { no_answer() });
            }
            Err(RecvTimeoutError::Disconnected) => return Err(no_answer()),
        }
    }
}

/// A refusal can race RTSP teardown. Retry it just once. A 599 can also mean the game
/// belongs to another client, so only check its status, never send another cancel.
fn quit_game(
    mut cancel: impl FnMut() -> Result<bool, Error>,
    verify_closed: impl FnOnce() -> Result<(), Error>,
    retry_delay: Duration,
) -> Result<(), String> {
    let mut result = cancel();
    if matches!(result, Ok(false)) {
        thread::sleep(retry_delay);
        result = cancel();
    }
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err(declined()),
        Err(e) if e.http_status() == Some(599) => verify_closed().map_err(|e| describe(&e)),
        Err(e) => Err(describe(&e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_only_one_decline() {
        for accepted in [false, true] {
            let mut replies = [false, accepted].into_iter();
            let result = quit_game(
                || Ok(replies.next().unwrap()),
                || unreachable!(),
                Duration::ZERO,
            );
            assert_eq!(result.is_ok(), accepted);
            assert!(replies.next().is_none());
        }
    }

    #[test]
    fn still_running_only_checks_status_and_never_resends_cancel() {
        for closed in [false, true] {
            let mut calls = 0;
            let result = quit_game(
                || {
                    calls += 1;
                    Err(Error::Status {
                        code: 599,
                        message: String::new(),
                    })
                },
                || {
                    if closed {
                        Ok(())
                    } else {
                        Err(Error::NotPaired)
                    }
                },
                Duration::ZERO,
            );
            assert_eq!(calls, 1);
            assert_eq!(result.is_ok(), closed);
        }
    }

    #[test]
    fn ordinary_errors_are_reported_without_retry_or_poll() {
        let mut calls = 0;
        let result = quit_game(
            || {
                calls += 1;
                Err(Error::CertificateMismatch)
            },
            || unreachable!(),
            Duration::ZERO,
        );
        assert_eq!(calls, 1);
        assert_eq!(
            result.unwrap_err(),
            nightjar_desktop_config::failure_text::ANOTHER_PC_ANSWERS
        );
    }
}
