//! Leaving tearing presents once a Wayland compositor throws pictures away for them.
//!
//! With Variable refresh rate on Fastest a stream presents IMMEDIATE (`wl_scanout::vrr_tearing`), as
//! one with V-Sync off does, and the driver asks the compositor for a tearing flip. Where the window
//! goes straight to the display that shows each picture at once. Where the compositor draws the window
//! into a frame of its own it can lose pictures: KWin 6.8 tests the flip with the frame it showed
//! last and then commits the one it has just drawn. On an AMD graphics chip that shares the PC's
//! memory the kernel refuses that one with EINVAL ("Atomic commit failed" in KWin's log), and KWin
//! drops the frame without trying again. A 120 Hz HDR screen on a 780M never showed 33% of a stream's
//! pictures that way, in two streams of two. How many are refused depends on which memory the driver
//! puts each buffer in, so the watch does not wait for a third.
//!
//! No compositor or graphics chip is named here: the watch reads what the compositor answers for each
//! picture (`wl_presentation`) and counts the ones it threw away although nothing newer had come to
//! take their place. Once that is a clear share the window goes over to MAILBOX, which never tears, for
//! as long as a stream lives in it (`sdl::leave_tearing`).

use crate::stream::wl_presentation::{Outcome, Shown};

/// Presents kept until their pictures are answered, twice what can be in flight
/// (`wl_presentation::MAX_PENDING`).
const KEPT: usize = 64;
/// Pictures a look at the answers takes before it starts over, some three seconds at 60 fps.
const LOOK: u32 = 200;
/// Times a look must find pictures thrown away: one picture in twenty where every twentieth is lost. A
/// loss of one in three is found after some thirty pictures. Losses that come at random reach the
/// number with a smaller share too, once enough looks have passed: at 60 fps 3% took about a minute
/// and 2% some six minutes in a model of this watch, and whole frames on the same screen lost fewer
/// than 1%. Pictures lost in a row count once: a refused flip loses one picture between shown ones, a
/// compositor that stalls for a moment several at a time, and a window nobody sees, under another one
/// or on another desktop, all of them.
const LOSSES: u32 = 10;

/// What a look found: this many of the pictures were never shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TearingLoss {
    pub lost: u32,
    pub pictures: u32,
}

#[derive(Clone, Copy, Default)]
struct Present {
    frame: u32,
    at_us: u64,
    /// When the present after it went out, None while it is the newest.
    next_us: Option<u64>,
}

pub struct TearingWatch {
    presents: [Present; KEPT],
    /// Pictures presented so far; the last `KEPT` are in `presents`.
    count: usize,
    shown: u32,
    lost: u32,
    /// How often pictures were lost, each run of them once.
    losses: u32,
    /// Thrown away since the last one shown, not yet in `lost`.
    run: u32,
}

impl Default for TearingWatch {
    fn default() -> Self {
        Self {
            presents: [Present::default(); KEPT],
            count: 0,
            shown: 0,
            lost: 0,
            losses: 0,
            run: 0,
        }
    }
}

impl TearingWatch {
    /// A present goes out: of picture `frame`, or None for one that only draws the last picture again
    /// (the overlay, a pointer), which takes that picture's place all the same.
    pub fn presented(&mut self, frame: Option<u32>, now_us: u64) {
        if let Some(last) = self.count.checked_sub(1) {
            self.presents[last % KEPT].next_us.get_or_insert(now_us);
        }
        if let Some(frame) = frame {
            self.presents[self.count % KEPT] = Present {
                frame,
                at_us: now_us,
                next_us: None,
            };
            self.count += 1;
        }
    }

    /// Reads the compositor's answer for a picture, on a display whose shortest refresh is
    /// `refresh_us` (0 when unknown). Some once a clear share of the pictures is thrown away; the look
    /// then starts over.
    pub fn answered(&mut self, shown: &Shown, refresh_us: u64) -> Option<TearingLoss> {
        match shown.outcome {
            Outcome::Presented { .. } => {
                let run = std::mem::take(&mut self.run);
                self.lost += run;
                self.losses += u32::from(run > 0);
                self.shown += 1;
            }
            Outcome::Discarded => {
                if self.had_its_turn(shown.frame, refresh_us) {
                    self.run = self.run.saturating_add(1);
                }
                return None;
            }
            Outcome::Unanswered => return None,
        }
        let look = TearingLoss {
            lost: self.lost,
            pictures: self.lost + self.shown,
        };
        let found = self.losses >= LOSSES;
        if found || look.pictures >= LOOK {
            (self.shown, self.lost, self.losses) = (0, 0, 0);
        }
        found.then_some(look)
    }

    /// Whether the display had time to show picture `frame` before the next present came: it still is
    /// the newest, or the next one came a refresh and a quarter after it. Two pictures within a
    /// refresh leave room for one, and the first is thrown away by every compositor. The quarter is for
    /// a stream at the display's own rate, whose pictures leave here a refresh apart and reach the
    /// compositor a millisecond or two sooner or later: there only a loss that is told before the next
    /// present counts, as a refused flip's is.
    fn had_its_turn(&self, frame: u32, refresh_us: u64) -> bool {
        let kept = self.count.min(KEPT);
        let present = (1..=kept)
            .map(|back| &self.presents[(self.count - back) % KEPT])
            .find(|present| present.frame == frame);
        match present {
            Some(Present { next_us: None, .. }) => true,
            Some(Present {
                at_us,
                next_us: Some(next_us),
                ..
            }) => refresh_us > 0 && next_us.saturating_sub(*at_us) >= refresh_us + refresh_us / 4,
            None => false,
        }
    }

    /// Forgets the presents and answers of the display the window was on.
    pub fn new_display(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFRESH_US: u64 = 8_333;

    fn answer(frame: u32, shown: bool) -> Shown {
        Shown {
            frame,
            rtp: 0,
            ready_us: 0,
            requested_us: 0,
            refresh_ns: 0,
            outcome: if shown {
                Outcome::Presented {
                    to_glass_ns: Some(4_000_000),
                    flags: 0,
                }
            } else {
                Outcome::Discarded
            },
        }
    }

    /// Presents a picture every `every_us` and reads each one's answer before the next goes out, as
    /// for a flip the kernel refuses. Returns what the watch found and after how many pictures.
    fn stream(
        watch: &mut TearingWatch,
        pictures: u32,
        every_us: u64,
        shows: impl Fn(u32) -> bool,
    ) -> Option<(TearingLoss, u32)> {
        for frame in 0..pictures {
            watch.presented(Some(frame), u64::from(frame) * every_us);
            if let Some(loss) = watch.answered(&answer(frame, shows(frame)), REFRESH_US) {
                return Some((loss, frame + 1));
            }
        }
        None
    }

    /// Two of three pictures shown, for the whole stream: the loss in the module's docs.
    #[test]
    fn a_compositor_that_throws_every_third_picture_away_is_found_within_a_look() {
        let (loss, after) = stream(&mut TearingWatch::default(), 600, 17_000, |frame| {
            frame % 3 != 1
        })
        .unwrap();
        assert_eq!(loss.lost, LOSSES);
        assert!(after <= 33, "{after}");
        // Every other picture, the most that pattern of buffers gives.
        assert!(
            stream(&mut TearingWatch::default(), 600, 17_000, |frame| frame % 2
                == 0)
            .is_some()
        );
        // Two of three.
        assert!(
            stream(&mut TearingWatch::default(), 600, 17_000, |frame| frame % 3
                == 0)
            .is_some()
        );
    }

    /// The share changes with the memory the driver has for its buffers.
    #[test]
    fn a_smaller_loss_that_goes_on_is_found_too() {
        for one_in in [6, 10, 20] {
            let (loss, after) = stream(&mut TearingWatch::default(), 600, 17_000, |frame| {
                frame % one_in != 1
            })
            .unwrap_or_else(|| panic!("one in {one_in}"));
            assert_eq!(loss.lost, LOSSES, "one in {one_in}");
            assert!(after <= LOOK, "one in {one_in}: {after}");
        }
    }

    /// Six pictures in a row, three times in 200: more than one in twenty, and no flip was refused.
    #[test]
    fn a_compositor_that_stalls_now_and_then_keeps_tearing() {
        assert_eq!(
            stream(&mut TearingWatch::default(), 5_000, 17_000, |frame| frame
                % 66
                >= 6),
            None
        );
    }

    #[test]
    fn tearing_stays_where_the_pictures_are_shown() {
        assert_eq!(
            stream(&mut TearingWatch::default(), 5_000, 17_000, |_| true),
            None
        );
        // The most a stream with whole frames lost on that screen was one in a hundred.
        assert_eq!(
            stream(&mut TearingWatch::default(), 5_000, 17_000, |frame| frame
                % 100
                != 1),
            None
        );
        assert_eq!(
            stream(&mut TearingWatch::default(), 5_000, 17_000, |frame| frame
                % 25
                != 1),
            None
        );
    }

    /// Each picture's answer comes once the next one took its place, for all of a long while.
    #[test]
    fn a_window_nobody_sees_says_nothing_about_tearing() {
        let mut watch = TearingWatch::default();
        for frame in 0..2_000 {
            watch.presented(Some(frame), u64::from(frame) * 17_000);
            // Seen for ten pictures, hidden for ninety, again and again.
            if frame > 0 {
                let seen = answer(frame - 1, (frame - 1) % 100 < 10);
                assert_eq!(watch.answered(&seen, REFRESH_US), None, "picture {frame}");
            }
        }
    }

    /// Two pictures within a refresh: the display has room for one, whoever draws it.
    #[test]
    fn a_picture_replaced_within_a_refresh_is_not_lost_to_tearing() {
        let replaced = |refresh_us| {
            let mut watch = TearingWatch::default();
            let mut found = None;
            for pair in 0..200_u32 {
                let at_us = u64::from(pair) * 17_000;
                watch.presented(Some(pair * 2), at_us);
                watch.presented(Some(pair * 2 + 1), at_us + 4_000);
                found = found
                    .or(watch.answered(&answer(pair * 2, false), refresh_us))
                    .or(watch.answered(&answer(pair * 2 + 1, true), refresh_us));
            }
            found
        };
        assert_eq!(replaced(REFRESH_US), None);
        assert_eq!(replaced(0), None, "a display that tells no refresh");
        assert!(replaced(2_083).is_some(), "a 480 Hz screen had time for it");
    }

    /// The overlay drawn over the same picture takes its place on the screen; nothing is missing.
    #[test]
    fn a_picture_drawn_again_with_the_overlay_is_not_lost() {
        let mut watch = TearingWatch::default();
        for frame in 0..600_u32 {
            let at_us = u64::from(frame) * 17_000;
            watch.presented(Some(frame), at_us);
            watch.presented(None, at_us + 2_000);
            let shown = answer(frame, frame % 2 == 0);
            assert_eq!(watch.answered(&shown, REFRESH_US), None);
        }
    }

    /// 119.9 pictures a second on a 120 Hz screen that shows the newest one at each refresh and refuses
    /// none. Each leaves here on time and is up to 2 ms on its way, so that now and then two reach the
    /// compositor within one refresh, a little more than a refresh after each other here.
    #[test]
    fn a_stream_at_the_displays_own_rate_loses_nothing_to_tearing() {
        const EVERY_US: u64 = 8_340;
        let mut way = 1_u32;
        let arrivals: Vec<u64> = (0..120 * 120)
            .map(|frame| {
                way = way.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                frame * EVERY_US + u64::from((way >> 16) % 2_000)
            })
            .collect();
        let refresh = |at_us: u64| at_us / REFRESH_US;
        let shown = |frame: usize| refresh(arrivals[frame]) != refresh(arrivals[frame + 1]);
        let last = arrivals.len() - 1;
        assert!((0..last).filter(|&frame| !shown(frame)).count() > last / 50);
        let mut watch = TearingWatch::default();
        let mut found = 0;
        for frame in 0..last {
            watch.presented(Some(frame as u32), frame as u64 * EVERY_US);
            // A picture that was replaced is told once the next one is there.
            if frame > 0 {
                let told = answer(frame as u32 - 1, shown(frame - 1));
                found += u32::from(watch.answered(&told, REFRESH_US).is_some());
            }
        }
        assert_eq!(found, 0);
        // A flip refused there is told before the next picture leaves.
        let refused = |frame: u32| frame % 3 != 1;
        assert!(stream(&mut TearingWatch::default(), 600, EVERY_US, refused).is_some());
    }

    /// Nothing is settled by a finding: the renderer may not have left tearing.
    #[test]
    fn a_loss_that_goes_on_is_found_again() {
        let mut watch = TearingWatch::default();
        for _ in 0..3 {
            assert!(stream(&mut watch, 600, 17_000, |frame| frame % 3 != 1).is_some());
        }
    }

    #[test]
    fn a_new_display_starts_the_look_over() {
        let mut watch = TearingWatch::default();
        // Nine lost so far, one short of a finding.
        assert_eq!(stream(&mut watch, 28, 17_000, |frame| frame % 3 != 1), None);
        watch.new_display();
        assert_eq!(stream(&mut watch, 28, 17_000, |frame| frame % 3 != 1), None);
    }
}
