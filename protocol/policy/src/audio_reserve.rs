//! How much sound waits at an output, learned from how late packets really come. For clients that
//! feed a queue the device takes from (desktop, Apple devices, LG TVs); Android's AAudio ring has
//! its own rule, `AudioBufferPolicy`.
//!
//! Each arriving packet has a margin: the sound that would be left if the device took its next
//! period just before the packet came. On-time packets sit at a steady margin, late ones below it.
//! The reserve holds what the second latest second of the last [`MEMORY`] needed, plus
//! [`SAFE_US`]: lateness that came back is jitter worth holding sound for, a single stall is
//! concealed and costs no delay afterwards. An output that cannot conceal holds what the latest
//! second of the last [`MEMORY_SILENT`] needed. Everything is measured against where on-time packets
//! sit, and what is remembered moves with them. So audio that never existed (a host that lost sound
//! in a stall) is not skipped twice, what piled up while the device paused is left out within
//! seconds, and a device clock slower than the host's shows as margin nobody needs, which goes a
//! packet at a time.
//!
//! Pure logic: times come in as microseconds of one monotonic clock.

use std::collections::VecDeque;

/// Seconds of packets remembered. Jitter that stops costs no delay after this long.
const MEMORY: usize = 20;
/// The same for an output that plays silence when it runs dry: a stall every few minutes is worth
/// remembering there.
const MEMORY_SILENT: usize = 600;
/// Seconds seen before a packet is skipped for waiting longer than anything needed. What
/// concealment put in is given back without waiting for them.
const SETTLE: usize = 8;
/// Kept beyond what was needed, for threads that wake late.
const SAFE_US: i64 = 2_500;
/// The most lateness sound is held for. What a longer stall lacks is concealed.
const COVER_US: i64 = 35_000;
/// The same for an output that plays silence instead. The recorded networks have packets 43 to
/// 47 ms late every few minutes.
const COVER_SILENT_US: i64 = 55_000;
/// How long after a gap, at most, packets that come at once are measured against the level at once.
const BURST_US: u64 = 150_000;
/// Packets further apart than this no longer come at once.
const LUMP_US: u64 = 3_000;
/// Lateness that comes back this soon is held for at once, before the seconds show it.
const RETURN_US: u64 = 5_000_000;
/// Seconds between two packets skipped for clock drift or jitter that stopped.
const TRIM_SECONDS: usize = 2;
/// Fewer packets than this say nothing about a second (a pause, the end of an outage).
const MIN_PACKETS: usize = 20;
/// Margins kept of one second: a packet a millisecond.
const MAX_PACKETS: usize = 1_000;
/// On-time packets a second this much below the usual level mean the level itself moved.
const MOVED_US: i64 = 2_000;
/// Seconds in a row this much above it that mean the same.
const UP_SECONDS: usize = 3;
/// Arrivals this soon after a lost packet waited for its repair and say nothing about the network.
const REPAIR_US: u64 = 10_000;
/// A host sends the packets of 10 ms together, so on-time margins vary by this much.
const HOST_PERIOD_US: i64 = 10_000;

/// What to do with a packet that arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Play,
    /// More sound waits than anything recent needed: decode the packet and leave it out.
    Skip,
}

/// The margins of one second, against `Reserve::moved`.
#[derive(Clone, Copy, Debug)]
struct Second {
    /// The latest packet's.
    low: i64,
    /// Where on-time packets sat.
    top: i64,
}

#[derive(Debug)]
pub struct Reserve {
    packet_us: i64,
    device_us: i64,
    /// Whether the output conceals what it lacks; else it plays silence.
    conceals: bool,
    /// The least and the most lateness sound is held for.
    least_us: i64,
    cover_us: i64,
    seconds: VecDeque<Second>,
    /// This second's margins, against `moved`.
    margins: Vec<i64>,
    second_at: Option<u64>,
    /// What skipping and concealing did to the margins so far. Margins are kept without it, so
    /// an edit moves all of them at once.
    moved: i64,
    /// How far late packets come below on-time ones.
    lateness_us: i64,
    since_trim: usize,
    /// Packets to leave out as soon as they are not late themselves.
    trim: u32,
    /// Seconds in a row whose on-time packets sat above the usual level.
    above: usize,
    /// How much was put in, less the lost packets whose time that was.
    filled_us: i64,
    /// Sound was put in since a packet last arrived: what comes next may be a burst.
    gap: bool,
    burst_until: u64,
    /// The packets coming at once now began later than sound could ever be held for.
    hopeless: bool,
    /// When the last packet arrived.
    last_at: u64,
    ignore_until: u64,
    /// When the device last ran dry, and how late the packet after it was.
    last_gap: Option<(u64, i64)>,
    /// The lateness of gaps that came back, held for until then.
    hold_us: i64,
    hold_until: u64,
}

impl Reserve {
    /// `packet_us` of sound in a packet, and how much the device takes at once.
    pub fn new(packet_us: u32, device_us: u32) -> Self {
        Self::with_memory(packet_us, device_us, MEMORY)
    }

    /// For an output that plays silence when it runs dry: one late second is enough to learn
    /// from, and it is remembered for longer. Sound is held for `least_us` of lateness at least.
    pub fn without_concealment(packet_us: u32, device_us: u32, least_us: u32) -> Self {
        let mut reserve = Self::with_memory(packet_us, device_us, MEMORY_SILENT);
        reserve.cover_us = COVER_SILENT_US;
        reserve.least_us = i64::from(least_us).min(COVER_SILENT_US);
        reserve.lateness_us = reserve.lateness_us.max(reserve.least_us);
        reserve
    }

    fn with_memory(packet_us: u32, device_us: u32, memory: usize) -> Self {
        Self {
            packet_us: i64::from(packet_us.max(1)),
            device_us: i64::from(device_us),
            conceals: memory == MEMORY,
            least_us: 0,
            cover_us: COVER_US,
            seconds: VecDeque::with_capacity(memory),
            margins: Vec::with_capacity(MAX_PACKETS),
            second_at: None,
            moved: 0,
            lateness_us: HOST_PERIOD_US / 2,
            since_trim: 0,
            trim: 0,
            above: 0,
            filled_us: 0,
            gap: false,
            burst_until: 0,
            hopeless: false,
            last_at: 0,
            ignore_until: 0,
            last_gap: None,
            hold_us: 0,
            hold_until: 0,
        }
    }

    /// The output now takes `device_us` at once (it was opened again, or moved).
    pub fn set_device(&mut self, device_us: u32) {
        self.device_us = i64::from(device_us);
    }

    /// The lateness sound is held for now.
    pub fn lateness_us(&self) -> u32 {
        self.lateness_us as u32
    }

    /// How much sound should wait, this packet included, when an output that ran dry starts
    /// again.
    pub fn level_us(&self, now_us: u64) -> u32 {
        (self.needed_us(now_us) + self.device_us) as u32
    }

    /// The margin on-time packets should have.
    fn needed_us(&self, now_us: u64) -> i64 {
        let held = if now_us < self.hold_until {
            self.hold_us
        } else {
            0
        };
        self.lateness_us.max(held) + SAFE_US
    }

    /// A packet arrived with `waiting_us` of sound queued before it. `since_take_us` is how long
    /// ago the device last took a period, None when the output does not tell (then as long as it
    /// can be).
    pub fn arrived(&mut self, now_us: u64, waiting_us: u32, since_take_us: Option<u64>) -> Step {
        let taken = since_take_us.map_or(self.device_us, |us| {
            i64::try_from(us)
                .unwrap_or(self.cover_us)
                .min(self.cover_us)
        });
        let margin = i64::from(waiting_us) - taken;
        let second_at = *self.second_at.get_or_insert(now_us);
        if now_us.saturating_sub(second_at) >= 1_000_000 {
            self.end_second(now_us);
            self.second_at = Some(now_us);
        }
        if std::mem::take(&mut self.gap) {
            self.burst_until = now_us + BURST_US;
            self.filled_us = 0;
            if now_us >= self.ignore_until {
                self.gap_ended(now_us, margin);
            }
        } else if now_us.saturating_sub(self.last_at) > LUMP_US {
            self.burst_until = 0;
            self.hopeless = false;
        }
        self.last_at = now_us;
        if now_us >= self.ignore_until && !self.hopeless && self.margins.len() < MAX_PACKETS {
            self.margins.push(margin - self.moved);
        }
        let needed = self.needed_us(now_us);
        let skip = if margin >= self.cover_us + SAFE_US + HOST_PERIOD_US + self.packet_us {
            true
        } else if now_us < self.burst_until {
            margin >= needed + self.packet_us
        } else if self.trim > 0 && margin >= needed {
            self.trim -= 1;
            true
        } else {
            false
        };
        if !skip {
            return Step::Play;
        }
        self.moved -= self.packet_us;
        Step::Skip
    }

    /// A packet with this margin ended a gap. The lateness two gaps in a row had in common is
    /// held for at once; without concealment, that of the first. After a stall that no reserve
    /// covers, the last packets of the backlog look like ones it would: they teach nothing.
    fn gap_ended(&mut self, now_us: u64, margin: i64) {
        self.hopeless = false;
        let Some(top) = self
            .usual_top()
            .or_else(|| self.margins.iter().copied().max())
        else {
            return;
        };
        let late = top + self.moved - margin;
        self.hopeless = late > 2 * self.cover_us;
        if !(1..=self.cover_us + self.packet_us).contains(&late) {
            return;
        }
        let before = self
            .last_gap
            .filter(|(at, _)| now_us.saturating_sub(*at) <= RETURN_US)
            .map(|(_, late)| late)
            .or((!self.conceals).then_some(late));
        if let Some(before) = before {
            let mut hold = late.min(before).min(self.cover_us);
            if now_us < self.hold_until {
                hold = hold.max(self.hold_us);
            }
            self.hold_us = hold;
            self.hold_until = now_us + RETURN_US;
        }
        self.last_gap = Some((now_us, late));
    }

    /// A packet was lost for good. Play its concealment, or skip it when what played while the
    /// device waited for it already filled its time. The packets that waited with it teach
    /// nothing.
    pub fn lost(&mut self, now_us: u64) -> Step {
        self.ignore_until = now_us + REPAIR_US;
        if self.filled_us < self.packet_us {
            return Step::Play;
        }
        self.filled_us -= self.packet_us;
        self.moved -= self.packet_us;
        Step::Skip
    }

    /// A packet was lost for good while silence played: its time passed without it.
    pub fn passed(&mut self) {
        self.moved -= self.packet_us;
    }

    /// The device ran dry and `us` of concealment or silence played instead.
    pub fn filled(&mut self, us: u32) {
        self.moved += i64::from(us);
        self.filled_us += i64::from(us);
        self.gap = true;
    }

    /// Playback starts from nothing (another output, a stop). The levels are gone; the lateness
    /// last learned stands until a new second is in.
    pub fn restart(&mut self) {
        self.seconds.clear();
        self.margins.clear();
        self.second_at = None;
        self.moved = 0;
        self.since_trim = 0;
        self.trim = 0;
        self.above = 0;
        self.filled_us = 0;
        self.gap = false;
        self.burst_until = 0;
        self.hopeless = false;
        self.ignore_until = 0;
        self.last_gap = None;
        self.hold_until = 0;
    }

    fn end_second(&mut self, now_us: u64) {
        if self.margins.len() < MIN_PACKETS {
            self.margins.clear();
            return;
        }
        // The high end, not the highest: Windows hands a host two periods a slot early about
        // twice a second (nightjar#74).
        let at = self.margins.len() * 9 / 10;
        let top = *self.margins.select_nth_unstable(at).1;
        let mut jumped = false;
        if let Some(usual) = self.usual_top() {
            let up = usual + MOVED_US;
            self.above = if top > up { self.above + 1 } else { 0 };
            if top < usual - MOVED_US {
                // The level moved down for good: the host lost sound, or the path got longer.
                // What late packets needed is still what they need, below the new level.
                self.move_level(top - usual, i64::MAX);
            } else if self.above >= UP_SECONDS {
                // It stayed up: the device paused and sound piled up, or the path got shorter.
                self.above = 0;
                let recent = self.seconds.iter().rev().take(UP_SECONDS - 1);
                let level = recent.map(|second| second.top).fold(top, i64::min);
                let by = (level - usual).max(0);
                jumped = by >= self.packet_us;
                self.move_level(by, up);
            }
        }
        let low = self
            .margins
            .iter()
            .copied()
            .filter(|margin| top - margin <= self.cover_us + self.packet_us)
            .min()
            .unwrap_or(top);
        self.margins.clear();
        let memory = if self.conceals { MEMORY } else { MEMORY_SILENT };
        if self.seconds.len() == memory {
            self.seconds.pop_front();
        }
        self.seconds.push_back(Second { low, top });
        self.since_trim += 1;

        let (Some(usual), Some(needed)) = (self.usual_top(), self.needed_low()) else {
            return;
        };
        self.lateness_us = (usual - needed).clamp(self.least_us, self.cover_us);
        let spare = usual + self.moved - self.needed_us(now_us);
        if spare < self.packet_us {
            self.trim = 0;
        } else if self.conceals
            && !jumped
            && self.seconds.len() < SETTLE
            && self.moved >= self.packet_us
        {
            // Concealment put it there, not the network: no reason to wait until the rest is known.
            self.trim = 1;
            self.since_trim = 0;
        } else if jumped || (self.seconds.len() >= SETTLE && self.since_trim >= TRIM_SECONDS) {
            // What piled up in a pause goes at once, everything else a packet at a time.
            self.trim = if jumped {
                (spare / self.packet_us) as u32
            } else {
                1
            };
            self.since_trim = 0;
        }
    }

    /// Moves the remembered seconds whose on-time packets sat no higher than `highest`.
    fn move_level(&mut self, by: i64, highest: i64) {
        for second in &mut self.seconds {
            if second.top <= highest {
                second.low += by;
                second.top += by;
            }
        }
    }

    /// Where on-time packets sat in the middle one of the remembered seconds.
    fn usual_top(&self) -> Option<i64> {
        if self.seconds.is_empty() {
            return None;
        }
        let mut tops = [0; MEMORY_SILENT];
        for (top, second) in tops.iter_mut().zip(&self.seconds) {
            *top = second.top;
        }
        let tops = &mut tops[..self.seconds.len()];
        let middle = tops.len() / 2;
        Some(*tops.select_nth_unstable(middle).1)
    }

    /// The latest packet's margin in the second latest second, or in the latest one without
    /// concealment. One stall can straddle two seconds, so neighbours of the latest do not count.
    fn needed_low(&self) -> Option<i64> {
        let latest = (0..self.seconds.len()).min_by_key(|&i| self.seconds[i].low)?;
        if !self.conceals {
            return Some(self.seconds[latest].low);
        }
        self.seconds
            .iter()
            .enumerate()
            .filter(|(i, _)| i.abs_diff(latest) > 1)
            .map(|(_, second)| second.low)
            .min()
            .or(Some(self.seconds[latest].low))
    }
}

/// One audio sample a [`Splice`] can mix.
pub trait Sample: Copy {
    /// `from` at 0, `to` at 1.
    fn mix(from: Self, to: Self, at: f32) -> Self;
}

impl Sample for f32 {
    fn mix(from: Self, to: Self, at: f32) -> Self {
        to * at + from * (1.0 - at)
    }
}

impl Sample for i16 {
    fn mix(from: Self, to: Self, at: f32) -> Self {
        f32::mix(f32::from(from), f32::from(to), at).round() as i16
    }
}

/// Hides where packets were left out: the first one's start, which goes on from what already
/// played, fades into whatever plays next.
#[derive(Debug, Default)]
pub struct Splice<T> {
    head: Vec<T>,
}

impl<T: Sample> Splice<T> {
    /// A packet was left out; `start` is the beginning of its sound (interleaved), as long as the
    /// fade should be. Of several in a row only the first goes on from what played.
    pub fn skipped(&mut self, start: &[T]) {
        if self.head.is_empty() {
            self.head.extend_from_slice(start);
        }
    }

    /// Fades into `pcm`, the next sound to play.
    pub fn join(&mut self, pcm: &mut [T], channels: usize) {
        let channels = channels.max(1);
        let frames = self.head.len().min(pcm.len()) / channels;
        if frames > 0 {
            let step = 1.0 / frames as f32;
            for (frame, (to, from)) in pcm
                .chunks_exact_mut(channels)
                .zip(self.head.chunks_exact(channels))
                .take(frames)
                .enumerate()
            {
                let at = frame as f32 * step;
                for (sample, &from) in to.iter_mut().zip(from) {
                    *sample = T::mix(from, *sample, at);
                }
            }
        }
        self.head.clear();
    }

    /// Silence or another output comes next: nothing to fade from.
    pub fn clear(&mut self) {
        self.head.clear();
    }
}

#[cfg(test)]
mod tests;
