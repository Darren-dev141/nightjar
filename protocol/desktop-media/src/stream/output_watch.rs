//! Tells a stream with Spatial sound that its output became another kind of output. SDL reports
//! devices that come and go; a default that moves between two connected ones, or headphones in the
//! built-in output's jack, it reports only for a device it has open. Runs for such streams alone.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// How long a Mac's output may be another before it is noticed.
#[cfg(target_os = "macos")]
const EVERY: Duration = Duration::from_secs(1);
/// A run of signals counts as one once it was quiet for this long, or went on for `AT_MOST`.
const QUIET: Duration = Duration::from_millis(250);
const AT_MOST: Duration = Duration::from_secs(2);

/// What reaches the watching thread: the outputs may have changed, or the stream is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Signal {
    Look,
    Stop,
}

/// Ends the watch when dropped.
#[derive(Debug)]
pub(super) struct OutputWatch {
    stop: Sender<Signal>,
    /// `pactl subscribe`, which only ends when told to.
    #[cfg(target_os = "linux")]
    events: std::process::Child,
}

impl Drop for OutputWatch {
    fn drop(&mut self) {
        let _ = self.stop.send(Signal::Stop);
        #[cfg(target_os = "linux")]
        {
            let _ = self.events.kill();
            let _ = self.events.wait();
        }
    }
}

/// Reads the output after every `wake` and calls `changed` when it is another than before, until
/// `wake` says false.
#[cfg_attr(any(target_os = "ios", target_os = "tvos"), allow(dead_code))]
fn run<T: PartialEq>(
    mut wake: impl FnMut() -> bool,
    mut now: impl FnMut() -> T,
    changed: impl Fn(),
) {
    let mut last = now();
    while wake() {
        let next = now();
        if next != last {
            last = next;
            changed();
        }
    }
}

/// Waits for a signal and until it settled. False at the end.
#[cfg_attr(target_vendor = "apple", allow(dead_code))]
fn settled(signals: &Receiver<Signal>, quiet: Duration, at_most: Duration) -> bool {
    if signals.recv() != Ok(Signal::Look) {
        return false;
    }
    let until = Instant::now() + at_most;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match signals.recv_timeout(quiet.min(left)) {
            Ok(Signal::Look) if !left.is_zero() => {}
            Ok(Signal::Stop) => return false,
            // A sender that is gone has nothing more to say; the next wait ends the watch.
            Ok(Signal::Look) | Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                return true;
            }
        }
    }
}

/// Watches the output named `wanted` (empty is the default one). None where the system can't be
/// watched, or tells by itself (iOS and tvOS).
pub(super) fn start(wanted: &str, changed: impl Fn() + Send + 'static) -> Option<OutputWatch> {
    let (stop, signals) = channel();
    #[cfg(any(target_os = "ios", target_os = "tvos"))]
    {
        let _ = (wanted, changed, stop, signals);
        None
    }
    #[cfg(target_os = "macos")]
    {
        // A picked output is SDL's, and nobody else places its sound.
        if !wanted.trim().is_empty() {
            return None;
        }
        thread(move || {
            let wake = || signals.recv_timeout(EVERY) == Err(RecvTimeoutError::Timeout);
            run(wake, super::coreaudio::Route::now, changed);
        })?;
        Some(OutputWatch { stop })
    }
    #[cfg(windows)]
    {
        let (wanted, look) = (wanted.to_owned(), stop.clone());
        thread(move || {
            let Some(_registered) = super::wasapi::OutputSignals::register(look) else {
                eprintln!("nightjar: spatial sound: Windows doesn't tell of a new output");
                return;
            };
            let now = || super::wasapi::probe(&wanted);
            run(|| settled(&signals, QUIET, AT_MOST), now, changed);
        })?;
        Some(OutputWatch { stop })
    }
    #[cfg(target_os = "linux")]
    {
        let (wanted, look) = (wanted.to_owned(), stop.clone());
        let mut events = super::pactl::events()?;
        let lines = events.stdout.take();
        let watch = OutputWatch { stop, events };
        thread(move || super::pactl::forward(lines, || look.send(Signal::Look).is_ok()))?;
        thread(move || {
            let now = || super::pactl::probe(&wanted);
            run(|| settled(&signals, QUIET, AT_MOST), now, changed);
        })?;
        Some(watch)
    }
}

#[cfg(not(any(target_os = "ios", target_os = "tvos")))]
fn thread(work: impl FnOnce() + Send + 'static) -> Option<()> {
    std::thread::Builder::new()
        .name("output-watch".into())
        .spawn(work)
        .inspect_err(|error| eprintln!("nightjar: spatial sound: no watch on the output: {error}"))
        .ok()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[test]
    fn only_another_output_is_news() {
        let outputs = RefCell::new(vec!["speakers", "speakers", "buds", "buds", "buds"]);
        let (wakes, told) = (Cell::new(0), Cell::new(0));
        run(
            || {
                wakes.set(wakes.get() + 1);
                wakes.get() < 5
            },
            || outputs.borrow_mut().pop(),
            || told.set(told.get() + 1),
        );
        // Four looks after the first reading; the buds went once.
        assert_eq!(told.get(), 1);
    }

    #[test]
    fn a_burst_of_signals_is_one_and_the_end_is_seen_at_once() {
        let quiet = Duration::from_millis(20);
        let (signals, seen) = channel();
        for _ in 0..50 {
            signals.send(Signal::Look).unwrap();
        }
        assert!(settled(&seen, quiet, AT_MOST));
        assert!(seen.try_recv().is_err(), "the burst is used up");
        signals.send(Signal::Look).unwrap();
        signals.send(Signal::Stop).unwrap();
        assert!(!settled(&seen, Duration::from_secs(60), AT_MOST));
        drop(signals);
        assert!(!settled(&seen, quiet, AT_MOST));
    }

    #[test]
    fn signals_without_a_pause_do_not_put_it_off_for_good() {
        let (signals, seen) = channel();
        let ticking = std::thread::spawn(move || {
            while signals.send(Signal::Look).is_ok() {
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let start = Instant::now();
        assert!(settled(
            &seen,
            Duration::from_secs(60),
            Duration::from_millis(50)
        ));
        assert!(start.elapsed() < Duration::from_secs(30));
        drop(seen);
        ticking.join().unwrap();
    }
}
