//! The V-Sync present on Apple's Metal layer, with at most one picture waiting in front of the
//! display (two while they come unevenly), and the display's times it judges by.

use sdl3_sys::everything::*;

use super::{PromotionPacer, Reserve, Turn, Watch, native};
use crate::config::FramePacing;
use crate::stream::Streaming;
use crate::stream::present::{NoWait, PacingMode};
use nightjar_core::session;

/// How often a measurement run (`NIGHTJAR_TIMING_CSV`) logs its presents.
const TALLY_US: u64 = 10_000_000;

/// The most lines of one kind a stream logs.
const MOST_LINES: u32 = 8;

/// Presents without a refresh time before the log says so.
const UNTOLD_PRESENTS: u32 = 120;

/// Presents without a time from the display before the log says that the first guess stays.
const UNSHOWN_PRESENTS: u32 = 600;

/// Whether these presents work on this display, and what the log said about them.
#[derive(Debug, Default)]
pub struct Said {
    /// Too few pictures reached the display: Metal's queue until the display changes.
    off: bool,
    watch: Watch,
    /// Whether the last present went by refresh times, None before the first line.
    timed: Option<bool>,
    untold: u32,
    /// Presents while the display told nothing about any.
    unshown: u32,
    changes: u32,
    learned: u32,
    depth_changes: u32,
}

impl Said {
    /// Another display gets another try.
    pub fn restart(&mut self) {
        self.off = false;
        self.watch = Watch::default();
        self.untold = 0;
    }
}

impl Streaming {
    /// The display's last refresh on the session clock (us) and its current period (ns), from the
    /// stream window's display link, which this starts. None on macOS 13, and while the display link
    /// has told nothing for 100 ms: right after its start, and for a window that is not on screen.
    pub(in crate::stream) fn display_link_refresh(
        &mut self,
        renderer: *mut SDL_Renderer,
    ) -> Option<(i64, i64)> {
        if !self.macos_display_link_probed {
            self.macos_display_link_probed = true;
            // SAFETY: live renderer on the presenting (main) thread.
            let native_window = unsafe {
                let window = SDL_GetRenderWindow(renderer);
                if self.on_monitor() {
                    crate::ios_bridge::monitor::window()
                } else if window.is_null() {
                    std::ptr::null_mut()
                } else {
                    #[cfg(any(target_os = "ios", target_os = "tvos"))]
                    let prop = SDL_PROP_WINDOW_UIKIT_WINDOW_POINTER;
                    #[cfg(target_os = "macos")]
                    let prop = SDL_PROP_WINDOW_COCOA_WINDOW_POINTER;
                    SDL_GetPointerProperty(
                        SDL_GetWindowProperties(window),
                        prop,
                        std::ptr::null_mut(),
                    )
                }
            };
            // SAFETY: `native_window` is null or SDL's live `NSWindow`/`UIWindow` on the main thread.
            self.macos_display_link = unsafe { native::DisplayLinkLatch::new(native_window) };
            native::tell_shown_times();
        }
        let now_us = session::now_us();
        let (latch, now_media) = self.macos_display_link.as_ref()?.latest()?;
        PromotionPacer::phase_timing(latch, now_media, now_us)
    }

    /// A V-Sync present that lets no second picture wait in front of the display, or no third while
    /// pictures come unevenly. One that `skips` gives way to the next picture rather than wait longer
    /// than its hold (`SkippedPicture`), any other waits its turn. The frame pacings that show every
    /// picture keep their queue. `Failed`, with nothing presented, where the display's refreshes are
    /// not known: SDL's own present, and Metal's queue, take over.
    pub(in crate::stream) fn present_one_waiting(
        &mut self,
        renderer: *mut SDL_Renderer,
        skips: bool,
    ) -> NoWait {
        let wanted = self.pacer.mode == PacingMode::Vsync && self.skip_over_waiting;
        let refresh = if wanted && !self.one_waiting_said.off {
            self.display_link_refresh(renderer)
        } else {
            None
        };
        if wanted {
            self.say_how_presented(refresh);
        }
        let Some(refresh) = refresh else {
            self.one_waiting.restart();
            return NoWait::Failed;
        };
        self.learn_from_shown();
        self.one_waiting
            .depth
            .set_whole(self.settings.frame_pacing == FramePacing::Balanced);
        let drawing_us = session::now_us();
        // Draws into the next drawable, so that only the present is left after the wait.
        // SAFETY: the live renderer of this thread.
        if !unsafe { SDL_FlushRenderer(renderer) } {
            self.one_waiting.restart();
            return NoWait::Failed;
        }
        let mut issued_us = session::now_us();
        let drew_us = issued_us - drawing_us;
        if !self.pacer.keeps_every_picture() {
            let hold = skips.then(|| self.skipped.hold());
            let begun_us = issued_us;
            loop {
                match self.one_waiting.turn(issued_us, hold) {
                    Turn::Now => break,
                    Turn::NextPicture => {
                        self.one_waiting.gave_way();
                        self.count_present(issued_us, true, refresh);
                        return NoWait::Refused;
                    }
                    // SAFETY: a plain timer sleep.
                    Turn::At(at_us) => unsafe { SDL_DelayNS((at_us - issued_us) * 1000) },
                }
                issued_us = session::now_us();
            }
            if issued_us > begun_us {
                self.one_waiting.waited(issued_us - begun_us);
            }
        }
        let before = native::presented_so_far();
        // SAFETY: the live renderer of this thread.
        if !unsafe { SDL_RenderPresent(renderer) } {
            return NoWait::PresentFailed;
        }
        // One drawable went to the display in there: its number is this present's.
        let serial = native::presented_so_far();
        self.one_waiting.presented(
            issued_us,
            refresh,
            (serial == before.wrapping_add(1)).then_some(serial),
        );
        // SDL's Metal renderer takes the drawable in the draw, its GPU renderer in the present.
        self.one_waiting
            .drew(drew_us + (session::now_us() - issued_us));
        if skips {
            self.count_present(issued_us, false, refresh);
        }
        self.log_one_waiting(issued_us);
        NoWait::Shown
    }

    /// Takes what the display told about earlier presents.
    fn learn_from_shown(&mut self) {
        if self.one_waiting.lead.told() == 0 && self.one_waiting_said.unshown < UNSHOWN_PRESENTS {
            self.one_waiting_said.unshown += 1;
            if self.one_waiting_said.unshown == UNSHOWN_PRESENTS {
                eprintln!(
                    "nightjar: Apple display timing: the display does not tell when it shows a picture; {:.1} ms before a refresh is supposed to be in time",
                    self.one_waiting.lead.lead_us() as f64 / 1000.0
                );
            }
        }
        let offset_us = session::now_us() as i64 - (native::media_time() * 1e6).round() as i64;
        for (serial, shown_secs) in native::shown_times() {
            // Metal tells 0 for a picture it dropped.
            let shown_us =
                (shown_secs > 0.0).then(|| (shown_secs * 1e6).round() as i64 + offset_us);
            let Some(way_us) = self.one_waiting.shown(serial, shown_us) else {
                continue;
            };
            self.one_waiting_said.learned += 1;
            if self.one_waiting_said.learned <= MOST_LINES {
                eprintln!(
                    "nightjar: Apple display timing: this display shows a picture {:.1} ms after its present at the earliest",
                    way_us as f64 / 1000.0
                );
            }
        }
    }

    /// Counts a picture that was presented or gave way, for how many may wait and for whether these
    /// presents work here at all.
    fn count_present(&mut self, now_us: u64, gave_way: bool, refresh: (i64, i64)) {
        if self.one_waiting.depth.picture(now_us, gave_way) {
            self.one_waiting_said.depth_changes += 1;
            if self.one_waiting_said.depth_changes <= MOST_LINES {
                eprintln!(
                    "nightjar: Apple display timing: {}",
                    match self.one_waiting.depth.reserve() {
                        Reserve::None => "pictures come evenly, no reserve is kept",
                        Reserve::Earlier =>
                            "pictures come unevenly, so the PC is asked for them a little earlier",
                        Reserve::Picture =>
                            "pictures come unevenly, so a second one may wait for the display",
                    }
                );
            }
        }
        let refresh_hz = 1e9 / refresh.1.max(1) as f64;
        if self
            .one_waiting_said
            .watch
            .picture(now_us, gave_way, refresh_hz)
        {
            self.one_waiting_said.off = true;
            eprintln!(
                "nightjar: Apple display timing: too few pictures reach the display, so its refresh times cannot be right"
            );
        }
    }

    /// One line each time the way of presenting changes, and why.
    fn say_how_presented(&mut self, refresh: Option<(i64, i64)>) {
        let timed = refresh.is_some();
        if self.one_waiting_said.timed == Some(timed) {
            return;
        }
        // The display link tells nothing for its first refreshes.
        if !timed && self.one_waiting_said.timed.is_none() && self.macos_display_link.is_some() {
            self.one_waiting_said.untold += 1;
            if self.one_waiting_said.untold < UNTOLD_PRESENTS {
                return;
            }
        }
        self.one_waiting_said.timed = Some(timed);
        self.one_waiting_said.changes += 1;
        if self.one_waiting_said.changes > MOST_LINES {
            return;
        }
        match refresh {
            Some((_, period_ns)) => eprintln!(
                "nightjar: Apple display timing: presents by the display's refresh times, {:.1} Hz, {}",
                1e9 / period_ns.max(1) as f64,
                if self.pacer.keeps_every_picture() {
                    "every picture in turn"
                } else {
                    "no pictures piling up"
                }
            ),
            None => eprintln!(
                "nightjar: Apple display timing: the display's refresh times are not known, so pictures wait in Metal's queue as in 8.0.2"
            ),
        }
    }

    /// One line every ten seconds of a measurement run.
    fn log_one_waiting(&mut self, now_us: u64) {
        if self.timing_csv.is_none() || now_us.saturating_sub(self.one_waiting_logged_us) < TALLY_US
        {
            return;
        }
        self.one_waiting_logged_us = now_us;
        let tally = self.one_waiting.take_tally();
        eprintln!(
            "nightjar: pacing: {} presents, {} waited for the last picture (longest {:.1} ms), {} gave way, longest draw and present {:.1} ms, reserve {:?}, {} refreshes and {:.1} ms to the screen ({} times told)",
            tally.presents,
            tally.waited,
            tally.longest_wait_us as f64 / 1000.0,
            tally.gave_way,
            tally.longest_draw_us as f64 / 1000.0,
            self.one_waiting.depth.reserve(),
            self.one_waiting.lead.refreshes(),
            self.one_waiting.lead.lead_us() as f64 / 1000.0,
            self.one_waiting.lead.told(),
        );
    }
}
