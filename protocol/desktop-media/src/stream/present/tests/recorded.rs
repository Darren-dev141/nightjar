//! Recorded arrivals replayed through the V-Sync paths: how many pictures are lost and how long the
//! rest take.
//!
//! The arrivals are 8,192 pictures from each of the three timing logs of nightjar#412, a wired 4K
//! stream at 60 fps. They are replayed on an even beat at 60 and at 120 fps, each as late as
//! recorded. The pacing is the real code. What the display does with a present is a model, so the
//! numbers compare two ways of pacing and are no measurement of a device.

use super::super::*;

/// Per picture a little-endian `u16`: how many microseconds later than the earliest picture of its
/// log it was decoded.
const ARRIVALS: &[u8] = include_bytes!("../../../../tests/fixtures/arrivals-412.bin");
/// The first picture's time on the PC's clock.
const START_US: u64 = 1_000_000;
/// From the decoder thread to the render loop, and the draw before the present.
const HANDOFF_US: u64 = 100;
const DRAW_US: u64 = 300;

/// A picture's time on the PC's clock and when it was decoded here.
#[derive(Clone, Copy)]
struct Arrival {
    pc_us: u64,
    ready_us: u64,
}

/// Pictures at `times` on the PC's clock, decoded in order and each as late as recorded.
fn arrivals(times: impl Iterator<Item = u64>) -> Vec<Arrival> {
    let (late, _) = ARRIVALS.as_chunks();
    let mut ready_us = 0;
    times
        .zip(late)
        .map(|(pc_us, &late)| {
            let late_us = u64::from(u16::from_le_bytes(late));
            ready_us = (pc_us + late_us).max(ready_us + 50);
            Arrival { pc_us, ready_us }
        })
        .collect()
}

/// The three logs one after the other, a picture every `1 / fps`.
fn arrivals_at(fps: u64) -> Vec<Arrival> {
    arrivals((0..).map(|k| START_US + k * 1_000_000 / fps))
}

/// A display of `hz`, its clock `ppm` slow against the PC's and its refreshes `phase_us` after it.
#[derive(Clone, Copy, Debug)]
struct Panel {
    hz: u64,
    ppm: i64,
    phase_us: u64,
    /// How long before a refresh a picture has to be presented to make it.
    needs_us: u64,
}

impl Panel {
    fn refresh_us(self) -> u64 {
        1_000_000 / self.hz
    }

    fn refresh(self, index: u64) -> u64 {
        START_US + self.phase_us + index * (1_000_000 + self.ppm) as u64 / self.hz
    }

    /// The first refresh a picture presented at `at_us` can make.
    fn first_for(self, at_us: u64) -> u64 {
        let ready_us = at_us + self.needs_us;
        let guess = ready_us.saturating_sub(START_US + self.phase_us) / (self.refresh_us() + 1);
        (guess.saturating_sub(1)..)
            .find(|&index| self.refresh(index) >= ready_us)
            .unwrap()
    }

    /// Clocks from 100 ppm fast to 100 ppm slow, each at four places in the refresh.
    fn each(hz: u64, needs_us: u64) -> impl Iterator<Item = Self> {
        [-100, -30, 5, 30, 100].into_iter().flat_map(move |ppm| {
            (0..4).map(move |quarter| Self {
                hz,
                ppm,
                phase_us: quarter * 1_000_000 / hz / 4,
                needs_us,
            })
        })
    }
}

#[derive(Default)]
struct Replay {
    /// The shown pictures and the refresh each came up at.
    shown: Vec<(usize, u64)>,
    /// Presents tried: the shown pictures and the refused ones.
    tried: usize,
    /// Each new hold for a refused present, and the present it came with.
    holds: Vec<(usize, std::time::Duration)>,
}

impl Replay {
    fn last(&self) -> Option<u64> {
        self.shown.last().map(|&(_, refresh)| refresh)
    }

    fn next_refresh(&self) -> u64 {
        self.last().map_or(0, |refresh| refresh + 1)
    }
}

/// Replays of the same arrivals on several displays, added up.
#[derive(Debug, Default)]
struct Sum {
    lost: usize,
    shown: usize,
    /// From decoded to shown.
    delay_us: u64,
}

impl Sum {
    fn add(&mut self, replay: &Replay, arrivals: &[Arrival], panel: Panel) {
        self.lost += arrivals.len() - replay.shown.len();
        self.shown += replay.shown.len();
        for &(number, refresh) in &replay.shown {
            self.delay_us += panel.refresh(refresh) - arrivals[number].ready_us;
        }
    }

    fn mean_delay_us(&self) -> u64 {
        self.delay_us / self.shown as u64
    }
}

fn picture(number: usize, arrival: Arrival) -> Decoded {
    Decoded {
        picture: media::Picture::Taken,
        setup: nightjar_core::session::VideoSetup {
            format: nightjar_core::sdp::VIDEO_FORMAT_H265,
            width: 3840,
            height: 2160,
            fps: 60,
            chroma_packing: 0,
            logical_width: 3840,
            logical_height: 2160,
            color_space: 1,
            color_range: 1,
        },
        rtp: (arrival.pc_us * 9 / 100) as u32,
        number: number as u32,
        receive_us: arrival.ready_us,
        enqueue_us: arrival.ready_us,
        input_us: arrival.ready_us,
        ready_us: arrival.ready_us,
        host_latency: 0,
        capture_start_host_us: 0,
        early: 0,
        first_block_us: 0,
        visible: None,
    }
}

/// Gives the pacer the pictures decoded by `now_us`; `next` is the first one that is not.
fn accept(pacer: &mut Pacer, arrivals: &[Arrival], next: &mut usize, now_us: u64) {
    while let Some(arrival) = arrivals.get(*next)
        && arrival.ready_us + HANDOFF_US <= now_us
    {
        pacer.accept(picture(*next, *arrival));
        *next += 1;
    }
}

/// Presents that never wait behind the last picture (Windows, X11), as the render loop makes them:
/// one the display has no room for tries for the learnt hold, then gives way to the next picture.
fn without_waiting(mut pacer: Pacer, arrivals: &[Arrival], panel: Panel) -> Replay {
    let refresh_us = panel.refresh_us();
    let mut skipped = SkippedPicture::new(REFUSED_HOLD);
    let mut kept = None;
    let mut replay = Replay::default();
    let (mut now_us, mut next) = (0, 0);
    loop {
        let decoded_us = arrivals.get(next).map(|a| a.ready_us + HANDOFF_US);
        let wake = [decoded_us, pacer.next_due(), skipped.due_us()];
        let Some(wake_us) = wake.into_iter().flatten().min() else {
            return replay;
        };
        now_us = wake_us.max(now_us);
        accept(&mut pacer, arrivals, &mut next, now_us);
        let overdue = skipped.take_due(now_us);
        let (due, _) = pacer.take_due(now_us);
        let (Some(taken), _) = take_over_kept(due, &mut kept, overdue) else {
            continue;
        };
        let held = skipped.hold();
        replay.tried += 1;
        now_us += DRAW_US;
        let last = replay.last();
        // The last picture leaves the queue at its own refresh.
        let free_us = last.map_or(0, |refresh| panel.refresh(refresh));
        if free_us > now_us {
            let hold_us = skipped.hold().as_micros() as u64;
            if skipped.must_wait() {
                now_us = free_us;
            } else if free_us <= now_us + hold_us {
                now_us = free_us + 100;
            } else {
                now_us += hold_us;
                if let Some(longer) = skipped.skipped(now_us, pacer.frame_us(), refresh_us) {
                    replay.holds.push((replay.tried, longer));
                }
                kept = Some(taken);
                continue;
            }
        }
        let refresh = panel.first_for(now_us).max(replay.next_refresh());
        // Windows' statistics say when a refresh repeated a picture although the next was on its way.
        let missed = last.is_some_and(|last| refresh > last + 1)
            && panel.refresh(refresh) - now_us > refresh_us;
        if missed {
            skipped.missed(pacer.frame_us(), refresh_us);
        }
        skipped.shown();
        if skipped.hold() != held {
            replay.holds.push((replay.tried, skipped.hold()));
        }
        let number = taken.decoded.number as usize;
        replay.shown.push((number, refresh));
    }
}

/// A hold that grew is looked at again after 4,096 presents, half a minute at 120 Hz. From 7.0.1 it
/// was after 1,024, and a display that needs the longer hold lost pictures at each step down: 54%
/// more than in 6.5.1 where a picture has to be there 4.5 ms before the refresh.
#[test]
fn a_display_that_needs_a_longer_hold_loses_no_more_pictures_than_in_6_5_1() {
    // What the hold of 6.5.1 loses in this replay. Today's also waits 128 pictures before it grows
    // again, which costs up to 2%.
    for (fps, needs_us, in_6_5_1) in [
        (120, 4_500, 3_803),
        (120, 1_500, 4_064),
        (60, 5_200, 2_380),
        (60, 1_500, 2_571),
    ] {
        let arrivals = arrivals_at(fps);
        let mut sum = Sum::default();
        for panel in Panel::each(fps, needs_us) {
            let pacer = Pacer::new(PacingMode::Vsync, panel.refresh_us() as i64)
                .with_frame_pacing(FramePacing::Latency, fps as u32);
            let replay = without_waiting(pacer, &arrivals, panel);
            sum.add(&replay, &arrivals, panel);
            for change in replay.holds.windows(2) {
                let ((first, before), (last, after)) = (change[0], change[1]);
                // The present a hold came with can be the first of the 4,096.
                assert!(
                    after > before || last - first + 1 >= 4_096,
                    "{panel:?}: {before:?} at present {first}, {after:?} at {last}"
                );
            }
        }
        println!(
            "{fps} fps, {needs_us} us before the refresh: lost {}, 6.5.1 {in_6_5_1}, {} us from decoded to shown",
            sum.lost,
            sum.mean_delay_us()
        );
        assert!(sum.lost * 100 <= in_6_5_1 * 103);
    }
}
