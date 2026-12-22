//! The V-Sync present on Apple's Metal layer, with at most one picture waiting in front of the
//! display, and the display link's refresh times it judges by.

use sdl3_sys::everything::*;

use super::{PromotionPacer, Turn, native::DisplayLinkLatch};
use crate::stream::Streaming;
use crate::stream::present::{NoWait, PacingMode};
use nightjar_core::session;

/// How often a measurement run (`NIGHTJAR_TIMING_CSV`) logs its presents.
const TALLY_US: u64 = 10_000_000;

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
            self.macos_display_link = unsafe { DisplayLinkLatch::new(native_window) };
        }
        let now_us = session::now_us();
        let (latch, now_media) = self.macos_display_link.as_ref()?.latest()?;
        PromotionPacer::phase_timing(latch, now_media, now_us)
    }

    /// A V-Sync present that lets no second picture wait in front of the display. One that `skips`
    /// gives way to the next picture rather than wait longer than its hold (`SkippedPicture`), any
    /// other waits its turn. The frame pacings that show every picture keep their queue. `Failed`,
    /// with nothing presented, where the display's refreshes are not known: SDL's own present, and
    /// Metal's queue, take over.
    pub(in crate::stream) fn present_one_waiting(
        &mut self,
        renderer: *mut SDL_Renderer,
        skips: bool,
    ) -> NoWait {
        let refresh = if self.pacer.mode == PacingMode::Vsync && self.skip_over_waiting {
            self.display_link_refresh(renderer)
        } else {
            None
        };
        let Some(refresh) = refresh else {
            self.one_waiting.restart();
            return NoWait::Failed;
        };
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
        // SAFETY: the live renderer of this thread.
        if !unsafe { SDL_RenderPresent(renderer) } {
            return NoWait::PresentFailed;
        }
        self.one_waiting.presented(issued_us, refresh);
        // SDL's Metal renderer takes the drawable in the draw, its GPU renderer in the present.
        self.one_waiting
            .drew(drew_us + (session::now_us() - issued_us));
        self.log_one_waiting(issued_us);
        NoWait::Shown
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
            "nightjar: pacing: {} presents, {} waited for the last picture (longest {:.1} ms), {} gave way, longest draw and present {:.1} ms",
            tally.presents,
            tally.waited,
            tally.longest_wait_us as f64 / 1000.0,
            tally.gave_way,
            tally.longest_draw_us as f64 / 1000.0,
        );
    }
}
