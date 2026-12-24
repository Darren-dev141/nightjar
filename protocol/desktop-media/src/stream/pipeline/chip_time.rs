//! How long the chip decodes. A hardware decoder's own call returns once the chip has the picture's
//! job, a fraction of a millisecond, and the decoding goes on behind it for several. A thread of
//! its own waits for each picture's end ([`media::Finish`]), so neither the decoder thread nor the
//! presenter does.
//!
//! For people to read only: the Debug overlay and the log. From its start to its end a picture also
//! waits behind the ones before it, and a chip works on several at once, so neither this time nor a
//! chip that is always at work says that it cannot keep up. Automatic bitrate, Automatic quality and
//! Stream Health judge the decoder without it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use nightjar_core::priority::{ThreadLevel, raise_current_thread};
use nightjar_core::session;

use super::{Shared, lock};
use crate::media::{Finish, Finished};
use crate::stream::stage_times::Stages;

/// Pictures that may wait for the thread: more than any decoder holds at once.
const QUEUE: usize = 16;
/// The longest single wait, after which the thread looks whether it is to end.
const SLICE: Duration = Duration::from_millis(50);

/// One picture (or access unit of several) at the chip.
struct Job {
    /// Session clock, us: when the decoder began with it.
    input_us: u64,
    finish: Box<dyn Finish>,
}

/// What the chip did since the last [`ChipTimes::take`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChipTick {
    /// From the start of a picture to its end, on average and at the longest.
    pub finish_ms: f32,
    pub longest_ms: f32,
    /// The share of the time the chip had a picture, 0 to 1.
    pub busy: f32,
}

impl ChipTick {
    /// The Debug overlay's words.
    pub fn line(&self) -> String {
        format!(
            "{:.2} ms with the wait for earlier pictures ({:.2} at most), at work {:.0} % of the time",
            self.finish_ms,
            self.longest_ms,
            self.busy * 100.0
        )
    }
}

#[derive(Default)]
struct Window {
    pictures: u32,
    busy_us: u64,
    finish_us: u64,
    longest_us: u64,
}

struct Times {
    window: Window,
    /// The end of the last picture.
    ended_us: u64,
    /// The whole stream, for the log.
    stream: Stages<2>,
}

/// The chip's times of a stream, over every decoder it had.
pub struct ChipTimes(Mutex<Times>);

impl Default for ChipTimes {
    fn default() -> Self {
        Self(Mutex::new(Times {
            window: Window::default(),
            ended_us: 0,
            stream: Stages::new(["start to end", "of it after the picture before"]),
        }))
    }
}

impl ChipTimes {
    /// The picture the decoder began with at `input_us` ended at `now_us`.
    fn ended(&self, input_us: u64, now_us: u64) {
        let mut times = lock(&self.0);
        let finish = now_us.saturating_sub(input_us);
        let alone = now_us.saturating_sub(input_us.max(times.ended_us));
        times.ended_us = now_us;
        let window = &mut times.window;
        window.pictures += 1;
        window.busy_us += alone;
        window.finish_us += finish;
        window.longest_us = window.longest_us.max(finish);
        times.stream.add_us([finish, alone]);
        times.stream.commit();
    }

    /// The times since the last call, `window_us` ago. None when no picture ended that was watched:
    /// the decoder waits for its pictures itself, or there were none.
    pub fn take(&self, window_us: u64) -> Option<ChipTick> {
        let window = std::mem::take(&mut lock(&self.0).window);
        let ms = |us: u64, n: u32| (us as f64 / f64::from(n) / 1000.0) as f32;
        (window.pictures > 0).then(|| ChipTick {
            finish_ms: ms(window.finish_us, window.pictures),
            longest_ms: ms(window.longest_us, 1),
            busy: (window.busy_us as f64 / window_us.max(1) as f64).min(1.0) as f32,
        })
    }

    /// The stream's log line, None without a measured picture.
    pub fn summary(&self) -> Option<String> {
        let times = lock(&self.0);
        let summary = times.stream.summary()?;
        Some(format!("decoded by the chip {summary}"))
    }
}

/// A decoder's thread that waits for the chip. It starts with the first picture that needs it and
/// is gone, with all it held of the device, once this is dropped.
#[derive(Default)]
pub(super) struct ChipClock {
    thread: Option<(SyncSender<Job>, JoinHandle<()>)>,
    stop: Arc<AtomicBool>,
    /// The thread is up: before, it would measure its own start.
    ready: Arc<AtomicBool>,
    /// The thread could not be started, which was said.
    refused: bool,
}

impl ChipClock {
    /// Watches the picture the decoder began with at `input_us` and just handed to the chip. One
    /// that finds the queue full goes unwatched.
    pub(super) fn watch(&mut self, shared: &Arc<Shared>, input_us: u64, finish: Box<dyn Finish>) {
        if self.thread.is_none() && !self.refused {
            self.start(shared);
        }
        if let Some((jobs, _)) = &self.thread
            && self.ready.load(Ordering::Acquire)
        {
            let _ = jobs.try_send(Job { input_us, finish });
        }
    }

    fn start(&mut self, shared: &Arc<Shared>) {
        let (jobs, queue) = sync_channel(QUEUE);
        let (shared, stop, ready) = (shared.clone(), self.stop.clone(), self.ready.clone());
        let started = std::thread::Builder::new()
            .name("decode-clock".into())
            .spawn(move || {
                // Woken late it would measure itself, and it sleeps all but a moment of each frame.
                if let Err(error) = raise_current_thread(ThreadLevel::Decode) {
                    eprintln!("nightjar: the decode clock keeps normal priority: {error}");
                }
                ready.store(true, Ordering::Release);
                run(&shared.counters.chip, &queue, &stop);
            });
        match started {
            Ok(thread) => self.thread = Some((jobs, thread)),
            Err(error) => {
                self.refused = true;
                eprintln!("nightjar: the chip's decode time is not measured: no thread: {error}");
            }
        }
    }
}

impl Drop for ChipClock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some((jobs, thread)) = self.thread.take() {
            drop(jobs);
            let _ = thread.join();
        }
    }
}

fn run(times: &ChipTimes, queue: &Receiver<Job>, stop: &AtomicBool) {
    while let Ok(job) = queue.recv() {
        let finished = loop {
            if stop.load(Ordering::Acquire) {
                break Finished::Unknown;
            }
            match job.finish.wait(SLICE) {
                Finished::NotYet => {}
                finished => break finished,
            }
        };
        if finished == Finished::Yes {
            times.ended(job.input_us, session::now_us());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(pictures: impl IntoIterator<Item = (u64, u64)>) -> ChipTimes {
        let times = ChipTimes::default();
        for (input, end) in pictures {
            times.ended(input, end);
        }
        times
    }

    #[test]
    fn a_picture_waits_behind_another_and_the_chip_is_busy_once() {
        // 120 fps, 6 ms each. The second came on time, the third while the second was at work.
        let times = times([(0, 6_000), (8_000, 14_000), (12_000, 20_000)]);
        let tick = times.take(24_000).unwrap();
        assert!((tick.finish_ms - 20.0 / 3.0).abs() < 1e-4, "{tick:?}");
        assert_eq!((tick.longest_ms, tick.busy), (8.0, 0.75));
        assert_eq!(
            tick.line(),
            "6.67 ms with the wait for earlier pictures (8.00 at most), at work 75 % of the time"
        );
        assert_eq!(times.take(24_000), None, "each window counts once");
        assert!(times.summary().unwrap().contains("over 3 frames"));
        assert_eq!(ChipTimes::default().summary(), None);
    }

    /// 5.6 ms for each picture at 240 fps, several at the chip at once: it keeps up, though it never
    /// rests and each picture takes longer than a frame.
    #[test]
    fn a_chip_that_keeps_up_may_be_at_work_all_the_time() {
        let times = times((0..240).map(|n| (n * 4_167, n * 4_167 + 5_600)));
        let tick = times.take(240 * 4_167).unwrap();
        assert!((tick.finish_ms - 5.6).abs() < 1e-4, "{tick:?}");
        assert_eq!(tick.busy, 1.0);
    }

    /// Ends after `polls` waits that were too short.
    struct Fake(std::sync::atomic::AtomicU32, Finished);

    impl Finish for Fake {
        fn wait(&self, limit: Duration) -> Finished {
            assert!(limit <= SLICE);
            std::thread::sleep(Duration::from_millis(1));
            if self.0.fetch_sub(1, Ordering::Relaxed) > 1 {
                return Finished::NotYet;
            }
            self.0.store(1, Ordering::Relaxed);
            self.1
        }
    }

    fn started(shared: &Arc<Shared>) -> ChipClock {
        let mut clock = ChipClock::default();
        while !clock.ready.load(Ordering::Acquire) {
            clock.watch(shared, 0, Box::new(Fake(1.into(), Finished::Unknown)));
            std::thread::sleep(Duration::from_millis(1));
        }
        clock
    }

    /// Automatic bitrate, Automatic quality, PyroWave and Stream Health get `decode_window` and
    /// `decode_totals` (`stats::decoder_stats`): the chip's end changes neither, however late.
    #[test]
    fn the_end_is_the_chips_the_decoder_thread_never_waits_and_nobody_is_judged_by_it() {
        let shared = Shared::new(Arc::new(|| {}), 1);
        let mut clock = started(&shared);
        let begun = session::now_us();
        // Two frames at 60 fps are 33 ms.
        let slow = Box::new(Fake(40.into(), Finished::Yes));
        clock.watch(&shared, begun, slow);
        let handed = session::now_us() - begun;
        assert!(
            handed < 15_000,
            "handing over took as long as the decoding: {handed} us"
        );
        let tick = loop {
            match shared.counters.chip.take(1_000_000) {
                Some(tick) => break tick,
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        };
        assert!(tick.longest_ms >= 40.0, "{tick:?}");
        drop(clock);
        let window = lock(&shared.decode_window);
        assert_eq!((window.late, window.samples), (0, 0));
        assert_eq!(shared.counters.decode_totals(), (0, 0));
    }

    #[test]
    fn a_hung_chip_does_not_keep_the_decoder_from_ending() {
        let shared = Shared::new(Arc::new(|| {}), 1);
        let mut clock = started(&shared);
        for _ in 0..QUEUE + 4 {
            let hung = Box::new(Fake(u32::MAX.into(), Finished::Yes));
            clock.watch(&shared, session::now_us(), hung);
        }
        let began = std::time::Instant::now();
        drop(clock);
        assert!(began.elapsed() < Duration::from_secs(2));
        assert_eq!(shared.counters.chip.take(1), None);
    }
}
