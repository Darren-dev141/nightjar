//! How evenly a stream's pictures came on the screen, against how evenly the PC made them, for the
//! log's line at the stream's end and the problem report. A game that stutters and a way to the
//! screen that does look the same to the eye; here they are two figures.
//!
//! The PC stamps each picture with the time the game showed it there (RTP, 90 kHz). When the screen
//! showed one a Wayland compositor reports (`wl_presentation`), and on Windows `screen_times` works
//! out. From one shown picture to the next the screen should have taken as long as the game did: the
//! difference is what came after the game, which is the PC's capture, encoding and sending as well as
//! the network, the decoder, the pacing and the display. The intervals of the PC's own times say what
//! the game did.
//!
//! Every figure goes into a histogram made with the stream: a picture costs a few additions.

use super::stage_times::percentile;
#[cfg(any(target_os = "linux", test))]
use super::wl_presentation::Shown;

/// 10 µs buckets up to 100 ms, `stage_times`' own; longer counts in the last one.
const BUCKET_US: u64 = 10;
const BUCKETS: usize = 10_000;
/// A longer interval of the PC's is a still screen, a menu or a loading screen, not a rhythm
/// (`present_clock`'s STILL_STEP_US). They are counted apart.
const PAUSE_US: u64 = 100_000;

struct Histogram {
    counts: Vec<u32>,
    n: usize,
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            counts: vec![0; BUCKETS],
            n: 0,
        }
    }
}

impl Histogram {
    fn add(&mut self, us: u64) {
        self.counts[((us / BUCKET_US) as usize).min(BUCKETS - 1)] += 1;
        self.n += 1;
    }

    /// `p50/p95/p99 a/b/c ms`.
    fn line(&self) -> String {
        let at = |p| f64::from(percentile(&self.counts, self.n, p)) / 1000.0;
        format!("p50/p95/p99 {:.2}/{:.2}/{:.2} ms", at(50), at(95), at(99))
    }

    /// The share of the values longer than `us`, in percent, to a bucket.
    fn share_over(&self, us: u64) -> f64 {
        let first = ((us / BUCKET_US) as usize + 1).min(BUCKETS);
        let over: u64 = self.counts[first..].iter().map(|&n| u64::from(n)).sum();
        percent(over, self.n)
    }
}

fn percent(part: u64, whole: usize) -> f64 {
    if whole == 0 {
        return 0.0;
    }
    part as f64 * 100.0 / whole as f64
}

/// The time from RTP timestamp `from` to `to`, None unless `to` is later.
fn rtp_step_us(from: u32, to: u32) -> Option<u64> {
    let ticks = to.wrapping_sub(from) as i32;
    (ticks > 0).then(|| ticks as u64 * 100 / 9)
}

/// How far the times something happened at from picture to picture were off the PC's: the screen
/// showing them, or on Windows the present calls.
#[derive(Default)]
pub struct Way {
    /// The last picture with a time: its RTP timestamp, and the time (µs).
    last: Option<(u32, u64)>,
    /// How far each interval was from the PC's for the same two pictures.
    off: Histogram,
    /// Of those, by more than half of the display's refresh.
    off_half: u64,
    /// That refresh, as of the last picture (0 while unknown).
    refresh_us: u64,
}

impl Way {
    /// It happened to the picture the PC stamped `rtp` at `at_us`; the display's shortest refresh is
    /// `refresh_us` (0 while unknown). A picture nobody told a time for is left out: the next
    /// interval then runs over it on both sides.
    pub fn at(&mut self, rtp: u32, at_us: u64, refresh_us: u64) {
        self.refresh_us = refresh_us;
        let Some((before_rtp, before_us)) = self.last.replace((rtp, at_us)) else {
            return;
        };
        let Some(pc_us) = rtp_step_us(before_rtp, rtp).filter(|&us| us < PAUSE_US) else {
            return;
        };
        let off_us = at_us.saturating_sub(before_us).abs_diff(pc_us);
        self.off.add(off_us);
        self.off_half += u64::from(refresh_us > 0 && off_us * 2 > refresh_us);
    }

    /// No interval runs from the times so far to the coming ones (another clock).
    #[cfg(any(windows, test))]
    pub fn restart(&mut self) {
        self.last = None;
    }

    /// The intervals counted.
    pub fn intervals(&self) -> usize {
        self.off.n
    }

    /// `p50/p95/p99 a/b/c ms, d% of n by more than half a refresh (e ms)`.
    pub fn figures(&self) -> String {
        let mut figures = self.off.line();
        if self.refresh_us > 0 {
            figures.push_str(&format!(
                ", {:.1}% of {} by more than half a refresh ({:.2} ms)",
                percent(self.off_half, self.off.n),
                self.off.n,
                self.refresh_us as f64 / 2000.0
            ));
        }
        figures
    }
}

#[derive(Default)]
pub struct Evenness {
    /// The last picture handed to the display: its number and RTP timestamp.
    presented: Option<(u32, u32)>,
    /// The PC's own intervals, between pictures that follow each other.
    pc: Histogram,
    pauses: u64,
    /// The screen, showing them.
    pub screen: Way,
    /// The window came here from another display, whose figures are not in these.
    moved: bool,
}

impl Evenness {
    /// Picture `number`, which the PC stamped `rtp`, goes to the display.
    pub fn presented(&mut self, number: u32, rtp: u32) {
        let last = self.presented.replace((number, rtp));
        // Across a lost or a skipped picture the PC's interval is not known.
        let Some(step_us) = last
            .filter(|(before, _)| before.wrapping_add(1) == number)
            .and_then(|(_, before)| rtp_step_us(before, rtp))
        else {
            return;
        };
        if step_us < PAUSE_US {
            self.pc.add(step_us);
        } else {
            self.pauses += 1;
        }
    }

    /// The compositor answered for a picture; the display's shortest refresh is `refresh_us` (0 while
    /// unknown). One never shown has no time.
    #[cfg(any(target_os = "linux", test))]
    pub fn answered(&mut self, answer: &Shown, refresh_us: u64) {
        if let Some(at_us) = answer.glass_us() {
            self.screen.at(answer.rtp, at_us, refresh_us);
        }
    }

    /// The window moved to another display: the figures start over, as two displays' in one say
    /// nothing about either, and the line says so ([`Self::since`]).
    #[cfg(any(windows, target_os = "linux", test))]
    pub fn new_display(&mut self) {
        let moved = self.moved || self.pc.n > 0 || self.screen.intervals() > 0;
        *self = Self {
            moved,
            ..Self::default()
        };
    }

    /// The figures in one line, None before the display told of two pictures. `floor_hz` is the
    /// lowest refresh rate it goes down to for a VRR stream, where known.
    #[cfg(any(target_os = "linux", test))]
    pub fn line(&self, floor_hz: Option<f64>) -> Option<String> {
        (self.screen.intervals() > 0).then(|| {
            format!(
                "{}from picture to picture the screen was off the PC's timing by {}; {}",
                self.since(),
                self.screen.figures(),
                self.pcs_own(floor_hz)
            )
        })
    }

    /// What a line of these figures begins with once the window moved ([`Self::new_display`]).
    pub fn since(&self) -> &'static str {
        if self.moved {
            "since the window came to this screen, "
        } else {
            ""
        }
    }

    /// What the PC did itself, the second half of the line.
    pub fn pcs_own(&self, floor_hz: Option<f64>) -> String {
        let mut line = format!(
            "the PC's own intervals were {} over {}",
            self.pc.line(),
            self.pc.n
        );
        if let Some(hz) = floor_hz.filter(|hz| *hz > 0.0) {
            line.push_str(&format!(
                ", {:.1}% longer than this screen waits ({:.2} ms at its lowest {hz:.0} Hz)",
                self.pc.share_over((1e6 / hz) as u64),
                1000.0 / hz
            ));
        }
        if self.pauses > 0 {
            line.push_str(&format!(", {} pauses over 100 ms", self.pauses));
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::super::wl_presentation::Outcome;
    use super::*;

    const REFRESH_US: u64 = 8_333;

    fn answer(frame: u32, rtp: u32, at_us: u64) -> Shown {
        Shown {
            frame,
            rtp,
            ready_us: 0,
            requested_us: at_us,
            refresh_ns: 0,
            outcome: Outcome::Presented {
                to_glass_ns: Some(0),
                flags: 0,
            },
        }
    }

    fn rtp(us: u64) -> u32 {
        (us * 9 / 100) as u32
    }

    /// Shows each picture `(PC time, screen time)`, in order, on a 120 Hz screen.
    fn stream(pictures: impl IntoIterator<Item = (u64, u64)>) -> Evenness {
        let mut even = Evenness::default();
        for (frame, (pc_us, screen_us)) in (0..).zip(pictures) {
            even.presented(frame, rtp(pc_us));
            even.answered(&answer(frame, rtp(pc_us), screen_us), REFRESH_US);
        }
        even
    }

    #[test]
    fn an_uneven_game_on_an_even_way_is_the_games_doing() {
        // Every other interval of the PC's is 25 ms, and the screen keeps all of them.
        let mut at_us = 1_000_000;
        let line = stream((0..1_001).map(|frame| {
            at_us += if frame % 2 == 0 { 25_000 } else { 15_000 };
            (at_us, at_us + 9_000)
        }))
        .line(Some(48.0))
        .unwrap();
        assert!(
            line.contains("off the PC's timing by p50/p95/p99 0.0"),
            "{line}"
        );
        assert!(
            line.contains(", 0.0% of 1000 by more than half a refresh (4.17 ms)"),
            "{line}"
        );
        assert!(line.contains("own intervals were p50/p95/p99 "), "{line}");
        assert!(line.contains("/25.00/25.00 ms over 1000"), "{line}");
        assert!(
            line.ends_with(", 50.0% longer than this screen waits (20.83 ms at its lowest 48 Hz)"),
            "{line}"
        );
    }

    #[test]
    fn an_even_game_on_an_uneven_way_is_the_ways_doing() {
        // A steady 60 fps, every fourth picture 5 ms late on the screen: two intervals in four are off.
        let even = stream((0..1_001_u64).map(|frame| {
            let at_us = 1_000_000 + frame * 16_670;
            (at_us, at_us + if frame % 4 == 3 { 14_000 } else { 9_000 })
        }));
        let line = even.line(Some(48.0)).unwrap();
        assert!(line.contains("/5.00/5.0"), "{line}");
        assert!(
            line.contains(", 50.0% of 1000 by more than half a refresh"),
            "{line}"
        );
        assert!(line.contains("16.67/16.6"), "{line}");
        assert!(
            line.contains(", 0.0% longer than this screen waits"),
            "{line}"
        );
        // Nothing about a refresh or a lowest rate that nobody told.
        let mut even = Evenness::default();
        for frame in 0..3_u32 {
            let at_us = u64::from(frame) * 16_670;
            even.presented(frame, rtp(at_us));
            even.answered(&answer(frame, rtp(at_us), at_us), 0);
        }
        let line = even.line(None).unwrap();
        assert!(
            !line.contains("refresh") && !line.contains("lowest"),
            "{line}"
        );
    }

    #[test]
    fn a_picture_never_shown_lengthens_both_sides_alike() {
        let mut even = Evenness::default();
        for frame in 0..300_u32 {
            let at_us = u64::from(frame) * 16_670;
            even.presented(frame, rtp(at_us));
            let mut told = answer(frame, rtp(at_us), at_us);
            if frame % 3 == 1 {
                told.outcome = Outcome::Discarded;
            }
            even.answered(&told, REFRESH_US);
        }
        assert_eq!(even.screen.off_half, 0);
        assert_eq!(even.screen.off.n, 199);
        assert_eq!(even.pc.n, 299, "the PC made every picture in time");
    }

    #[test]
    fn a_lost_picture_a_pause_and_a_new_clock_are_no_interval_of_the_pcs() {
        let mut even = Evenness::default();
        even.presented(1, 1_000);
        even.presented(3, 4_000);
        assert_eq!(even.pc.n, 0, "picture 2 never came");
        even.presented(4, 4_000 + 90 * 500);
        assert_eq!(
            (even.pc.n, even.pauses),
            (0, 1),
            "half a second of a still screen"
        );
        even.presented(5, 7);
        assert_eq!((even.pc.n, even.pauses), (0, 1), "the clock started again");
        even.presented(6, 7 + 1_500);
        assert_eq!(even.pc.n, 1);
        // Over the counter's end.
        even.presented(7, u32::MAX - 100);
        even.presented(8, 1_399);
        assert_eq!(even.pc.n, 2);
        assert!((16_660..=16_670).contains(&percentile(&even.pc.counts, 2, 99)));
    }

    /// Uneven on one screen, even on the next: the line is about the one the window is on.
    #[test]
    fn another_display_starts_the_figures_over_and_the_line_says_so() {
        let mut even = stream((0..500_u64).map(|frame| {
            let at_us = 1_000_000 + frame * 16_670;
            (at_us, at_us + if frame % 2 == 0 { 14_000 } else { 9_000 })
        }));
        let before = even.line(None).unwrap();
        assert!(
            before.starts_with("from picture to picture the screen was"),
            "{before}"
        );
        even.new_display();
        assert_eq!(even.line(None), None, "nothing shown here yet");
        for frame in 500..600_u32 {
            let at_us = 1_000_000 + u64::from(frame) * 16_670;
            even.presented(frame, rtp(at_us));
            even.answered(&answer(frame, rtp(at_us), at_us + 9_000), REFRESH_US);
        }
        let line = even.line(None).unwrap();
        assert!(
            line.starts_with("since the window came to this screen, from picture to picture"),
            "{line}"
        );
        assert!(line.contains(", 0.0% of 99 by more than half"), "{line}");
        assert!(line.contains(" ms over 99"), "{line}");
        // The display told once more before the first picture is no move.
        let mut even = Evenness::default();
        even.new_display();
        assert!(!even.moved);
    }

    #[test]
    fn a_pause_and_another_display_are_no_interval_on_the_screen() {
        let mut even = Evenness::default();
        even.answered(&answer(1, 0, 1_000_000), REFRESH_US);
        assert_eq!(even.line(None), None, "one picture has no interval");
        even.answered(&answer(2, rtp(500_000), 1_530_000), REFRESH_US);
        assert_eq!(even.screen.off.n, 0, "a pause");
        even.new_display();
        even.answered(&answer(3, rtp(516_670), 9_000_000), REFRESH_US);
        assert_eq!(even.screen.off.n, 0, "the first on this display");
        even.answered(&answer(4, rtp(533_340), 9_016_670), REFRESH_US);
        assert_eq!((even.screen.off.n, even.screen.off_half), (1, 0));
    }
}
