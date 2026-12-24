//! Recorded arrivals replayed through the V-Sync paths: how many pictures are lost, how evenly the
//! rest come out and how long they take.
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

    /// The first refresh at or after `at_us`.
    fn first_after(self, at_us: u64) -> u64 {
        let guess = at_us.saturating_sub(START_US + self.phase_us) / (self.refresh_us() + 1);
        (guess.saturating_sub(1)..)
            .find(|&index| self.refresh(index) >= at_us)
            .unwrap()
    }

    /// The first refresh a picture presented at `at_us` can make.
    fn first_for(self, at_us: u64) -> u64 {
        self.first_after(at_us + self.needs_us)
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
    /// Steps on the screen over three quarters of a refresh longer or shorter than the PC's.
    badly_timed: usize,
    /// From decoded to shown.
    delay_us: u64,
    /// Of what was shown at which refresh.
    checksum: u64,
}

impl Sum {
    fn add(&mut self, replay: &Replay, arrivals: &[Arrival], panel: Panel) {
        self.lost += arrivals.len() - replay.shown.len();
        self.shown += replay.shown.len();
        for &(number, refresh) in &replay.shown {
            self.delay_us += panel.refresh(refresh) - arrivals[number].ready_us;
            self.checksum =
                (self.checksum ^ (number as u64 * 65_537 + refresh)).wrapping_mul(0x100_0000_01b3);
        }
        for pair in replay.shown.windows(2) {
            let ((last, from), (number, to)) = (pair[0], pair[1]);
            let screen_us = panel.refresh(to) - panel.refresh(from);
            let pc_us = arrivals[number].pc_us - arrivals[last].pc_us;
            let off_us = screen_us.abs_diff(pc_us);
            self.badly_timed += usize::from(off_us * 4 > panel.refresh_us() * 3);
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
    let mut skipped = SkippedPicture::new(REFUSED_HOLD).with_frame_pacing(pacer.frame_pacing);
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
        if pacer.host_grid() {
            let refresh = panel.refresh(panel.first_after(now_us));
            let grid = refresh_grid(refresh as i64, refresh_us as i64 * 1000);
            pacer.set_grid(grid, deadline_before_refresh(panel.hz as f32));
        }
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
                skipped.skipped(now_us, pacer.frame_us(), refresh_us);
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
        let number = taken.decoded.number as usize;
        replay.shown.push((number, refresh));
    }
}

/// A KMS plane: a picture is committed a quarter of a refresh before the next one, or at once if it
/// comes later than that, and the commit returns at the refresh.
fn on_a_plane(pacer: Pacer, arrivals: &[Arrival], panel: Panel) -> Replay {
    let mut pacer = pacer.with_kms(true);
    let refresh_us = panel.refresh_us();
    let mut replay = Replay::default();
    let (mut now_us, mut next) = (0, 0);
    loop {
        let decoded_us = arrivals.get(next).map(|a| a.ready_us + HANDOFF_US);
        let Some(wake_us) = decoded_us.into_iter().chain(pacer.next_due()).min() else {
            return replay;
        };
        now_us = wake_us.max(now_us);
        accept(&mut pacer, arrivals, &mut next, now_us);
        if let Some(last) = replay.last() {
            let returned_us = panel.refresh(last);
            let commit_us = returned_us + refresh_us - (refresh_us / 4).clamp(1_500, 4_000);
            if (returned_us..commit_us).contains(&now_us) {
                now_us = commit_us;
                accept(&mut pacer, arrivals, &mut next, now_us);
            }
        }
        let Some(taken) = pacer.take_due_for_kms(now_us, true).0 else {
            continue;
        };
        let refresh = panel.first_for(now_us).max(replay.next_refresh());
        let number = taken.decoded.number as usize;
        replay.shown.push((number, refresh));
        now_us = panel.refresh(refresh);
    }
}

type Present = fn(Pacer, &[Arrival], Panel) -> Replay;

/// A stream at the display's own rate on every display clock.
fn at_the_displays_rate(present: Present, pacing: FramePacing, fps: u64, needs_us: u64) -> Sum {
    on_displays(present, pacing, fps, fps, needs_us)
}

/// A stream at `fps` on displays of `hz`, on every display clock.
fn on_displays(present: Present, pacing: FramePacing, fps: u64, hz: u64, needs_us: u64) -> Sum {
    let arrivals = arrivals_at(fps);
    let mut sum = Sum::default();
    for panel in Panel::each(hz, needs_us) {
        let mut pacer = Pacer::new(PacingMode::Vsync, panel.refresh_us() as i64)
            .with_frame_pacing(pacing, fps as u32);
        pacer.set_link_profile(LinkProfile::Lan);
        sum.add(&present(pacer, &arrivals, panel), &arrivals, panel);
    }
    println!(
        "{pacing:?} at {fps} fps on {hz} Hz: {} us, {sum:?}",
        sum.mean_delay_us()
    );
    sum
}

/// Low latency, the default, is as quick as in 8.0.1: the same pictures at the same refreshes in a
/// composed window, shown directly and on a KMS plane. The checksums are those of 8.0.1's pacing.
#[test]
fn lowest_latency_shows_the_same_as_in_8_0_1() {
    let latency = FramePacing::Latency;
    let sums = [(60, 5_200), (60, 1_500), (120, 4_500), (120, 1_500)]
        .map(|(fps, needs_us)| at_the_displays_rate(without_waiting, latency, fps, needs_us))
        .map(|sum| sum.checksum);
    let in_8_0_1: [u64; 4] = [
        0xedc6_a350_5862_1133,
        0x25ef_2823_191d_18f2,
        0x01d4_5808_299d_4d12,
        0xe385_9da7_9188_0e0b,
    ];
    assert_eq!(sums, in_8_0_1);
    let sums = [60, 120]
        .map(|fps| at_the_displays_rate(on_a_plane, latency, fps, 600))
        .map(|sum| sum.checksum);
    let in_8_0_1: [u64; 2] = [0x3da9_c688_515a_885e, 0x2b85_38fe_e874_7c3f];
    assert_eq!(sums, in_8_0_1);
}

/// Ultra low latency never waits for many misses' sake: earlier than Low latency on every display
/// at the stream's own rate, for more pictures nobody sees. The checksums keep it as it was measured.
#[cfg(not(target_vendor = "apple"))]
#[test]
fn ultra_low_latency_is_quicker_than_low_latency_and_loses_more() {
    let [low, ultra] = [FramePacing::Latency, FramePacing::Ultra].map(|pacing| {
        [(60, 5_200), (60, 1_500), (120, 4_500), (120, 1_500)]
            .map(|(fps, needs_us)| at_the_displays_rate(without_waiting, pacing, fps, needs_us))
            .into_iter()
            .chain([60, 120].map(|fps| at_the_displays_rate(on_a_plane, pacing, fps, 600)))
            .collect::<Vec<_>>()
    });
    for (low, ultra) in low.iter().zip(&ultra) {
        assert!(ultra.mean_delay_us() < low.mean_delay_us());
        assert!(ultra.lost > low.lost);
    }
    assert!(
        ultra[0].mean_delay_us() + 3_000 < low[0].mean_delay_us(),
        "60 Hz, composed"
    );
    let as_measured: [u64; 6] = [
        0x2e83_1655_eca5_5568,
        0xd227_f522_f6c0_47ff,
        0x3f39_38dd_ed8a_7611,
        0x2022_b430_61d6_2a42,
        0xa2b6_d044_e60e_e647,
        0xd995_65b6_0df0_d19e,
    ];
    let checksums: Vec<u64> = ultra.iter().map(|sum| sum.checksum).collect();
    assert_eq!(checksums, as_measured);
}

/// Balanced is the choice for even motion: in a composed window it has at most half of Lowest
/// latency's badly timed pictures, loses fewer and takes at most 2.5 ms longer.
#[cfg(not(target_vendor = "apple"))]
#[test]
fn balanced_is_evener_than_lowest_latency_for_at_most_2_5_ms() {
    for (fps, needs_us) in [(60, 5_200), (120, 4_500)] {
        let [latency, balanced] = [FramePacing::Latency, FramePacing::Balanced]
            .map(|pacing| at_the_displays_rate(without_waiting, pacing, fps, needs_us));
        assert!(balanced.badly_timed * 2 <= latency.badly_timed);
        assert!(balanced.lost < latency.lost);
        assert!(balanced.mean_delay_us() <= latency.mean_delay_us() + 2_500);
    }
}

/// Where Windows shows a borderless window directly, Low latency makes an earlier refresh while
/// Balanced keeps to the composed desktop's deadline: still the evener one, for up to 8 ms more.
#[cfg(not(target_vendor = "apple"))]
#[test]
fn balanced_takes_up_to_8_ms_longer_where_nothing_composes() {
    for (fps, more_us) in [(60, 8_500), (120, 4_500), (240, 3_000)] {
        let [latency, balanced] = [FramePacing::Latency, FramePacing::Balanced]
            .map(|pacing| at_the_displays_rate(without_waiting, pacing, fps, 1_500));
        assert!(balanced.badly_timed * 4 <= latency.badly_timed * 3);
        assert!(balanced.mean_delay_us() <= latency.mean_delay_us() + more_us);
    }
}

/// On a display faster than the stream one late picture does not hold the ones after it back:
/// Balanced takes at most a millisecond longer than Low latency.
///
/// At 120 fps it also loses fewer: 970 and 1,003 of 491,520 pictures at 144 and 165 Hz, Lowest
/// latency 1,361 and 1,669. At 60 fps it loses 40 to 48 and Low latency 12 to 27: of pictures that
/// come together after a stall Balanced shows only the newest, however short its wait is.
#[cfg(not(target_vendor = "apple"))]
#[test]
fn balanced_stays_quick_on_a_display_faster_than_the_stream() {
    for (fps, hz) in [
        (60, 75),
        (60, 90),
        (60, 144),
        (60, 165),
        (120, 144),
        (120, 165),
    ] {
        let [latency, balanced] = [FramePacing::Latency, FramePacing::Balanced]
            .map(|pacing| on_displays(without_waiting, pacing, fps, hz, 4_500));
        assert!(balanced.mean_delay_us() <= latency.mean_delay_us() + 1_000);
        let more = if fps == 60 { 30 } else { 0 };
        assert!(balanced.lost <= latency.lost + more, "{fps} fps on {hz} Hz");
        if (fps, hz) == (60, 144) {
            assert!(balanced.badly_timed * 4 <= latency.badly_timed * 3);
        }
    }
}

/// On a KMS plane Balanced shows the pictures in turn.
#[test]
fn balanced_is_evener_than_lowest_latency_on_a_kms_plane() {
    for fps in [60, 120] {
        let [latency, balanced] = [FramePacing::Latency, FramePacing::Balanced]
            .map(|pacing| at_the_displays_rate(on_a_plane, pacing, fps, 600));
        assert!(balanced.badly_timed * 10 <= latency.badly_timed * 9);
        assert!(balanced.lost < latency.lost);
        assert!(balanced.mean_delay_us() <= latency.mean_delay_us() + 1_000);
    }
}

/// A Rubylight host sends a still picture twice a second. After a minute of them, Balanced shows
/// the first moving pictures at the refreshes Low latency does.
#[test]
fn a_still_screen_does_not_hold_balanceds_first_moving_pictures() {
    const STILL: u64 = 120;
    let moving_us = START_US + STILL * 500_000;
    let arrivals = arrivals(
        (0..STILL)
            .map(|k| START_US + k * 500_000)
            .chain((0..60).map(|k| moving_us + k * 16_667)),
    );
    // A fifth of a second. The delay is learnt for a quarter.
    let first = STILL as usize + 12;
    for panel in Panel::each(60, 5_200) {
        let [latency, balanced] = [FramePacing::Latency, FramePacing::Balanced].map(|pacing| {
            let pacer = Pacer::new(PacingMode::Vsync, panel.refresh_us() as i64)
                .with_frame_pacing(pacing, 60);
            let mut shown = without_waiting(pacer, &arrivals, panel).shown;
            shown.retain(|&(number, _)| number < first);
            shown
        });
        assert_eq!(balanced, latency, "{panel:?}");
    }
}
