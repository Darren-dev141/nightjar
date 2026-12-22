//! What the streams with the newest stream's settings show: problems worth a try, and other
//! settings that did better here.
use super::compare::{
    self, Shift, alike, bad_evenings, decode, evenings, lossy, lower_by, newest, shown, summary,
    uneven,
};
use super::{
    Change, Codec, Finding, Here, Kind, Link, MIN_SECONDS, Pacing, Place, Record, Setup, Side,
};

/// Streams older than this no longer speak for today's.
const FRESH_DAYS: u64 = 60;
/// The newest evenings a problem is judged over, and how many of them must have it.
const JUDGED: usize = 5;
const TROUBLED: usize = 4;
/// Clean evenings that show the network has room.
const ROOM_EVENINGS: usize = 3;

/// The smallest gains worth a click: milliseconds sooner, uneven seconds per thousand fewer.
const SOONER_MS: f32 = 2.;
pub(super) const STEADIER: f32 = 30.;
/// What a change may cost elsewhere: milliseconds of delay for an even picture, and seconds per
/// thousand with missing or lost pictures for a sooner one.
const DELAY_COST_MS: f32 = 6.;
const UNEVEN_COST: f32 = 10.;

/// From here on, lost pictures are a problem of the stream and not one bad moment.
pub(super) const LOSSY: u16 = 20;
/// Up to here a stream counts as clean.
pub(super) const CLEAN: u16 = 5;
/// A stream long enough to show whether the device gets hot.
pub(super) const HEAT_SECONDS: u32 = 15 * 60;
/// Evenings that stayed cool for longer than others took to get hot, to call a rate steady.
const COOL_EVENINGS: usize = 2;
/// No advice below this frame rate, and no bitrate below this.
const LOWEST_FPS: u32 = 60;
const LOWEST_KBPS: u32 = 5_000;
/// Tenths of the app's own choice of bitrate above which a player hardly sees more: whoever left
/// the bitrate alone is never told to raise it.
const ENOUGH_BITRATE: u64 = 14;
/// Decoding must leave this much of a picture's time free before more bitrate is suggested.
const DECODER_ROOM: f32 = 0.6;

/// How strict to be: a finding on show stays until it is clearly gone, so it does not come and go
/// with every stream.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Bar {
    New,
    OnShow,
}

impl Bar {
    fn of(self, value: f32) -> f32 {
        match self {
            Self::New => value,
            Self::OnShow => value * 0.6,
        }
    }

    fn troubled(self) -> usize {
        match self {
            Self::New => TROUBLED,
            Self::OnShow => TROUBLED - 1,
        }
    }
}

impl Here {
    /// The frame rates the screen shows evenly. On a fixed refresh rate every picture must stay for
    /// the same number of refreshes: 90 fps on a 120 Hz screen stutter all the time.
    fn rates(&self) -> impl Iterator<Item = u32> + '_ {
        self.frame_rates
            .iter()
            .copied()
            .filter(|&rate| self.vrr || self.screen_hz.iter().any(|&hz| even(hz, rate)))
    }
}

/// Whether `hz` is a multiple of `rate`, with room for names that are rounded: 119 for 120.
fn even(hz: u32, rate: u32) -> bool {
    if rate == 0 || hz + 1 < rate {
        return false;
    }
    let refreshes = (hz + rate / 2) / rate;
    hz.abs_diff(refreshes * rate) <= 1
}

struct Case<'a> {
    here: &'a Here,
    /// Every stream that counts in the newest one's place, oldest first.
    records: Vec<&'a Record>,
    setup: Setup,
    place: &'a Place,
    /// The streams with the settings in use.
    now: Vec<&'a Record>,
    bar: Bar,
}

/// Whether `record` can speak for the settings of its PC at all.
pub(super) fn counts(record: &Record) -> bool {
    record.seconds >= MIN_SECONDS && !record.own_settings
}

/// Everything the records show, the most urgent first.
pub(super) fn all(records: &[Record], here: &Here, now: u64, bar: Bar) -> Vec<Finding> {
    let Some(last) = records.iter().rev().find(|record| counts(record)) else {
        return Vec::new();
    };
    // Changed by hand since, or a codec with rules of its own: nothing to say.
    if last.settings != here.settings || !hardware(last.setup.codec) {
        return Vec::new();
    }
    let oldest = now.saturating_sub(FRESH_DAYS * compare::DAY);
    let records: Vec<_> = records
        .iter()
        .filter(|record| {
            counts(record) && record.ended >= oldest && record.place.matches(&last.place)
        })
        .collect();
    let case = Case {
        here,
        now: newest(records.iter().copied(), &last.setup),
        records,
        setup: last.setup,
        place: &last.place,
        bar,
    };
    let mut found: Vec<_> = [
        case.router(),
        case.loss(),
        case.decoder(),
        case.heat(),
        case.room(),
    ]
    .into_iter()
    .flatten()
    .collect();
    found.extend(case.better());
    // The larger gain first within one kind; the id settles the rest, so the order is always the same.
    found.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then(b.gain.total_cmp(&a.gain))
            .then_with(|| a.id.cmp(&b.id))
    });
    found
}

fn hardware(codec: Codec) -> bool {
    matches!(codec, Codec::H264 | Codec::Hevc | Codec::Av1)
}

/// A bitrate in the steps a player would choose, rounded down.
fn round_down(kbps: u64) -> u32 {
    let step = match kbps {
        0..20_000 => 1_000,
        20_000..100_000 => 5_000,
        _ => 10_000,
    };
    u32::try_from(kbps / step * step).unwrap_or(u32::MAX)
}

/// The bitrate that still gives a usable picture: 0.07 bits a pixel.
fn floor_kbps(setup: &Setup) -> u32 {
    let pixels = u64::from(setup.width)
        .saturating_mul(u64::from(setup.height))
        .saturating_mul(u64::from(setup.fps));
    u32::try_from(pixels.saturating_mul(7) / 100_000).map_or(u32::MAX, |kbps| kbps.max(LOWEST_KBPS))
}

/// The streams of the newest evenings of `side`.
fn judged<'s, 'a>(side: &'s [&'a Record]) -> &'s [&'a Record] {
    let lengths: Vec<usize> = evenings(side).map(<[_]>::len).collect();
    let streams: usize = lengths.iter().rev().take(JUDGED).sum();
    &side[side.len() - streams..]
}

impl Case<'_> {
    /// How many streams had a problem, when it is one of these settings and not of single
    /// evenings: nearly all of the newest had it, one of the last two included.
    fn troubled(&self, side: &[&Record], had: impl Fn(&Record) -> bool) -> Option<usize> {
        let evenings = bad_evenings(side, &had);
        let bad = evenings.iter().filter(|bad| **bad).count();
        let current = evenings.iter().rev().take(2).any(|bad| *bad);
        (evenings.len() >= TROUBLED && bad >= self.bar.troubled() && current)
            .then(|| side.iter().filter(|record| had(record)).count())
    }

    fn side(&self, change: Change) -> Vec<&Record> {
        newest(self.records.iter().copied(), &change.applied(self.setup))
    }

    fn finding(
        &self,
        kind: Kind,
        change: Change,
        now: Side,
        other: Option<Side>,
        gain: f32,
    ) -> Finding {
        Finding {
            id: id(kind, change),
            kind,
            missed: false,
            change,
            setup: self.setup,
            place: self.place.clone(),
            now,
            other,
            gain,
        }
    }

    fn slower_rate(&self) -> Option<u32> {
        self.here
            .rates()
            .filter(|rate| (LOWEST_FPS..self.setup.fps).contains(rate))
            // 120 to 119 is no step.
            .filter(|&rate| u64::from(rate) * 10 <= u64::from(self.setup.fps) * 9)
            .max()
    }

    /// The router keeps leaving its channel, whatever this device's settings are.
    fn router(&self) -> Option<Finding> {
        if self.place.link == Link::Wired {
            return None;
        }
        let judged = judged(&self.records);
        let bad = self.troubled(judged, |record| record.router_scan_ms.is_some())?;
        Some(self.finding(Kind::Router, Change::Router, summary(judged, bad), None, 0.))
    }

    /// Pictures get lost: about a third less bitrate, unless streams at less lost them too.
    fn loss(&self) -> Option<Finding> {
        if self.here.automatic_bitrate {
            return None;
        }
        let had = |record: &Record| record.lossy.is_some_and(|share| share >= LOSSY);
        let judged = judged(&self.now);
        let bad = self.troubled(judged, had)?;
        let from = self.setup.bitrate_kbps;
        let to = round_down(u64::from(from) * 7 / 10).max(floor_kbps(&self.setup));
        if u64::from(to) * 10 > u64::from(from) * 8 {
            return None;
        }
        // Loss at a lower bitrate as well: the bitrate is not what causes it.
        let lower: Vec<&Record> = self
            .records
            .iter()
            .copied()
            .filter(|record| {
                record.setup.bitrate_kbps < from
                    && !compare::same_bitrate(record.setup.bitrate_kbps, from)
            })
            .collect();
        let also = lower.iter().filter(|record| had(record)).count();
        if also * 3 > lower.len() {
            return None;
        }
        let change = Change::Bitrate { from, to };
        let other = self.side(change);
        let other = (!other.is_empty()).then(|| summary(&other, 0));
        Some(self.finding(Kind::Loss, change, summary(judged, bad), other, 0.))
    }

    /// The decoder needs longer than a picture lasts, and pictures are missing for it.
    fn decoder(&self) -> Option<Finding> {
        let frame = self.setup.frame_ms()?;
        let judged = judged(&self.now);
        let bad = self.troubled(judged, |record| {
            record.decode_ms.is_some_and(|ms| ms >= frame)
                && record
                    .uneven
                    .is_some_and(|share| f32::from(share) >= STEADIER)
        })?;
        let codec = match self.setup.codec {
            Codec::Av1 => Some(Codec::Hevc),
            // H.264 has no HDR here, and needs more bitrate for the same picture.
            Codec::Hevc if !self.setup.hdr => Some(Codec::H264),
            _ => None,
        };
        let now = summary(judged, bad);
        let codec = codec
            .filter(|codec| self.here.codecs.contains(codec))
            .map(|to| Change::Codec {
                from: self.setup.codec,
                to,
            })
            .filter(|&change| {
                // Tried before and as slow: no.
                compare::median(decode(&self.side(change))).is_none_or(|ms| ms < frame * 0.9)
            });
        let change = codec.or_else(|| {
            let to = self.slower_rate()?;
            let from = self.setup.fps;
            // Fewer pictures help only if the decoder keeps up with those.
            (now.decode_ms? < 1000. / to as f32).then_some(Change::FrameRate { from, to })
        })?;
        let other = self.side(change);
        let other = (!other.is_empty()).then(|| summary(&other, 0));
        Some(self.finding(Kind::Decoder, change, now, other, 0.))
    }

    /// The device gets hot: the highest frame rate that stayed cool here, else the next lower one.
    fn heat(&self) -> Option<Finding> {
        let long = |record: &&&Record| record.seconds >= HEAT_SECONDS && record.heat.is_some();
        let hot = |record: &Record| record.heat.and_then(|heat| heat.hot_after).is_some();
        let told: Vec<_> = self.now.iter().filter(long).copied().collect();
        let judged = judged(&told);
        let bad = self.troubled(judged, hot)?;
        let now = summary(judged, bad);
        let hot_after = now.hot_after_minutes?.saturating_mul(60);
        let from = self.setup.fps;
        let mut steady: Option<(u32, Side)> = None;
        for to in self.here.rates() {
            if !(LOWEST_FPS..from).contains(&to) || steady.is_some_and(|(best, _)| best >= to) {
                continue;
            }
            // The bitrate goes down with the rate, so it may differ here.
            let side: Vec<&Record> = self
                .records
                .iter()
                .copied()
                .filter(|record| {
                    let setup = Setup {
                        bitrate_kbps: self.setup.bitrate_kbps,
                        ..record.setup
                    };
                    alike(
                        &setup,
                        &Setup {
                            fps: to,
                            ..self.setup
                        },
                    ) && record.place.decoder == self.place.decoder
                        && record.seconds >= hot_after.max(HEAT_SECONDS)
                        && record.heat.is_some()
                })
                .collect();
            if evenings(&side).count() >= COOL_EVENINGS && !side.iter().any(|record| hot(record)) {
                steady = Some((to, summary(&side, 0)));
            }
        }
        let (to, other) = match steady {
            Some((to, side)) => (to, Some(side)),
            None => (self.slower_rate()?, None),
        };
        Some(self.finding(Kind::Heat, Change::FrameRate { from, to }, now, other, 0.))
    }

    /// Clean streams over a network that brings large pictures much faster than they need.
    fn room(&self) -> Option<Finding> {
        if self.place.link == Link::Metered || !self.here.codecs.contains(&self.setup.codec) {
            return None;
        }
        let judged = judged(&self.now);
        let clean = |record: &&Record| record.lossy.is_some_and(|share| share <= CLEAN);
        if !judged.iter().all(clean) || evenings(judged).count() < ROOM_EVENINGS {
            return None;
        }
        let frame = self.setup.frame_ms()?;
        if compare::median(decode(judged))? > frame * DECODER_ROOM {
            return None;
        }
        // Every one of the streams must have shown the room, so the worst of them counts.
        let room = judged
            .iter()
            .map(|record| record.room_kbps)
            .min()
            .flatten()?;
        let from = self.setup.bitrate_kbps;
        // Bursts arrive faster than a steady stream may: two thirds of it, and never above twice
        // of what is known to work.
        let to = (u64::from(room) * 2 / 3)
            .min(u64::from(from) * 2)
            .min(u64::from(self.here.usual_kbps) * ENOUGH_BITRATE / 10);
        let to = round_down(to);
        if from == 0 || u64::from(to) * 2 < u64::from(from) * 3 {
            return None;
        }
        let mut now = summary(judged, 0);
        now.room_kbps = Some(room);
        let change = Change::Bitrate { from, to };
        Some(self.finding(Kind::Room, change, now, None, 0.))
    }

    /// Other values of one setting that did clearly better in this place.
    fn better(&self) -> Vec<Finding> {
        let Setup {
            codec, pacing, fps, ..
        } = self.setup;
        let codecs = self
            .here
            .codecs
            .iter()
            .filter(|&&to| to != codec && hardware(to))
            .map(|&to| Change::Codec { from: codec, to });
        let pacings = self
            .here
            .pacings
            .iter()
            .filter(|&&to| to != pacing && to != Pacing::Other && pacing != Pacing::Other)
            .map(|&to| Change::Pacing { from: pacing, to });
        let rates = self
            .here
            .rates()
            .filter(|to| (LOWEST_FPS..fps).contains(to))
            .map(|to| Change::FrameRate { from: fps, to });
        let hdr = self.setup.hdr.then_some(Change::Hdr {
            from: true,
            to: false,
        });
        codecs
            .chain(pacings)
            .chain(rates)
            .chain(hdr)
            .filter_map(|change| self.compared(change))
            .collect()
    }

    fn compared(&self, change: Change) -> Option<Finding> {
        let other = self.side(change);
        let steadier = lower_by(&uneven(&self.now), &uneven(&other));
        let at = self.now.last()?.shown_at;
        let sooner = lower_by(&shown(&self.now, at), &shown(&other, at));
        let cleaner = lower_by(&lossy(&self.now), &lossy(&other));
        // Losing more pictures is no gain, whatever else is better. Not measured is not fine.
        if cleaner?.middle < -UNEVEN_COST {
            return None;
        }
        let clear = |shift: &Shift, least: f32| {
            shift.middle >= self.bar.of(least) && shift.cautious >= self.bar.of(least / 2.)
        };
        // HDR is worth a missing picture now and then: twice the difference to give it up.
        let least = match change {
            Change::Hdr { .. } => STEADIER * 2.,
            _ => STEADIER,
        };
        let found = |kind, gain| {
            Some(self.finding(
                kind,
                change,
                summary(&self.now, 0),
                Some(summary(&other, 0)),
                gain,
            ))
        };
        if let Some(shift) = steadier.filter(|shift| clear(shift, least))
            && sooner.is_none_or(|sooner| sooner.middle > -DELAY_COST_MS)
        {
            return found(Kind::Steadier, shift.middle);
        }
        // A lower frame rate is always later, and H.264 is sooner at the price of the picture.
        let may = matches!(
            change,
            Change::Codec {
                to: Codec::Hevc | Codec::Av1,
                ..
            } | Change::Pacing { .. }
        );
        let shift = sooner.filter(|shift| may && clear(shift, SOONER_MS))?;
        (steadier?.middle >= -UNEVEN_COST).then_some(())?;
        found(Kind::Sooner, shift.middle)
    }
}

fn id(kind: Kind, change: Change) -> String {
    fn name(value: impl std::fmt::Debug) -> String {
        format!("{value:?}").to_ascii_lowercase()
    }
    let (from, to) = match change {
        Change::Codec { from, to } => (name(from), name(to)),
        Change::Bitrate { from, to } => (format!("{from}kbps"), format!("{to}kbps")),
        Change::FrameRate { from, to } => (format!("{from}fps"), format!("{to}fps")),
        Change::Pacing { from, to } => (name(from), name(to)),
        Change::Hdr { from, to } => (format!("hdr-{from}"), format!("hdr-{to}")),
        Change::Router => return name(kind),
    };
    format!("{}:{from}>{to}", name(kind))
}
