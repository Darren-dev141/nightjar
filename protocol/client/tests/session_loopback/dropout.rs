//! A host that ended the stream while the network was away: the app hears a lost connection, which
//! reconnects, unless the host names another reason.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use nightjar_core::session::{error, SessionConfig};

use crate::host::start_host;
use crate::recorder::{roaming_config, start_session, until, Record};

/// What the app hears after the host was silent for `away` and then says that the stream failed;
/// asked why, it answers `reason`.
fn told_after(away: Duration, reason: Option<&'static str>) -> Option<i32> {
    let host = start_host(None);
    let record = Arc::new(Mutex::new(Record {
        host_failure: reason,
        ..Default::default()
    }));
    // Without video no missing picture ends the stream first.
    let config = SessionConfig {
        input_only: true,
        ..roaming_config()
    };
    let session = start_session(&host, config, &record);
    until("the control stream", || {
        !host.control_messages.lock().unwrap().is_empty()
    });
    host.silent.store(true, Ordering::SeqCst);
    thread::sleep(away);
    host.reason
        .store(error::HOST_FAILED as u32, Ordering::SeqCst);
    host.terminate.store(true, Ordering::SeqCst);
    host.silent.store(false, Ordering::SeqCst);
    until("the end of the stream", || {
        record.lock().unwrap().terminated.is_some()
    });
    let gave_up = session.host_gave_up();
    assert_eq!(gave_up, away > Duration::from_secs(5), "{away:?}");
    session.stop();
    let record = record.lock().unwrap();
    record.terminated
}

#[test]
fn a_dropout_reconnects_unless_the_host_ended_the_stream_for_its_own_reason() {
    let long = Duration::from_millis(5_500);
    let short = Duration::from_millis(500);
    let removed = Some("The player removed you from the game");
    let cases = [
        (long, None, error::DISCONNECTED),
        (
            long,
            Some("the client's control stream timed out"),
            error::DISCONNECTED,
        ),
        (long, removed, error::HOST_FAILED),
        (short, None, error::HOST_FAILED),
    ];
    thread::scope(|scope| {
        let runs = cases.map(|(away, reason, expected)| {
            (
                scope.spawn(move || told_after(away, reason)),
                away,
                reason,
                expected,
            )
        });
        for (run, away, reason, expected) in runs {
            assert_eq!(run.join().unwrap(), Some(expected), "{away:?} {reason:?}");
        }
    });
}
