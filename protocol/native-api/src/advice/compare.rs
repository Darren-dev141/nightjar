//! How two groups of streams are compared: one number a stream, robust against a few odd ones.
use super::{MIN_STREAMS, Record, Setup, ShownAt, Side};
use std::collections::BTreeSet;

pub(super) const DAY: u64 = 24 * 60 * 60;
/// Streams of one side that count: the newest.
const MAX_SIDE: usize = 12;
/// Standard deviations the cautious end lies below the middle: one false alarm in a hundred.
const CAUTION: f64 = 2.33;

/// Whether two bitrates are close enough for streams at them to be compared: within a quarter.
pub(super) fn same_bitrate(a: u32, b: u32) -> bool {
    let (low, high) = (u64::from(a.min(b)), u64::from(a.max(b)));
    high * 4 <= low * 5
}

pub(super) fn alike(a: &Setup, b: &Setup) -> bool {
    same_bitrate(a.bitrate_kbps, b.bitrate_kbps)
        && *a
            == Setup {
                bitrate_kbps: a.bitrate_kbps,
                ..*b
            }
}

/// The middle value; `values` need no order.
pub(super) fn median(mut values: Vec<f32>) -> Option<f32> {
    values.retain(|value| value.is_finite());
    values.sort_by(f32::total_cmp);
    let half = values.len() / 2;
    Some(match values.len() {
        0 => return None,
        len if len % 2 == 1 => values[half],
        _ => (values[half - 1] + values[half]) / 2.,
    })
}

/// The newest streams with `setup`, oldest first. `records` are in that order too.
pub(super) fn newest<'a>(
    records: impl DoubleEndedIterator<Item = &'a Record>,
    setup: &Setup,
) -> Vec<&'a Record> {
    let mut side: Vec<_> = records
        .rev()
        .filter(|record| alike(&record.setup, setup))
        .take(MAX_SIDE)
        .collect();
    side.reverse();
    side
}

pub(super) fn days(side: &[&Record]) -> usize {
    side.iter()
        .map(|record| record.ended / DAY)
        .collect::<BTreeSet<_>>()
        .len()
}

/// The difference between two sides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shift {
    /// How much lower `other` usually is: the middle of all differences between a stream here and
    /// a stream there (Hodges and Lehmann).
    pub middle: f32,
    /// Its cautious end: at least this much lower, but for one case in a hundred (the matching
    /// bound of the Mann-Whitney test). With few streams, the smallest difference of all.
    pub cautious: f32,
}

/// How much lower the values of `other` are than those of `now`, once enough streams of both
/// sides measured them.
pub(super) fn lower_by(now: &[f32], other: &[f32]) -> Option<Shift> {
    if now.len() < MIN_STREAMS || other.len() < MIN_STREAMS {
        return None;
    }
    let mut differences: Vec<f32> = now
        .iter()
        .flat_map(|now| other.iter().map(move |other| now - other))
        .filter(|difference| difference.is_finite())
        .collect();
    differences.sort_by(f32::total_cmp);
    let (n, m) = (now.len() as f64, other.len() as f64);
    let spread = (n * m * (n + m + 1.) / 12.).sqrt();
    let at = (n * m / 2. - CAUTION * spread).floor().max(0.) as usize;
    let cautious = *differences.get(at)?;
    Some(Shift {
        middle: median(differences)?,
        cautious,
    })
}

/// The times to the screen of `side`, all measured up to the same point: the newest stream's.
pub(super) fn shown(side: &[&Record], at: ShownAt) -> Vec<f32> {
    side.iter()
        .filter(|record| record.shown_at == at)
        .filter_map(|record| record.shown_ms)
        .collect()
}

pub(super) fn uneven(side: &[&Record]) -> Vec<f32> {
    side.iter()
        .filter_map(|record| record.uneven.map(f32::from))
        .collect()
}

pub(super) fn lossy(side: &[&Record]) -> Vec<f32> {
    side.iter()
        .filter_map(|record| record.lossy.map(f32::from))
        .collect()
}

pub(super) fn decode(side: &[&Record]) -> Vec<f32> {
    side.iter().filter_map(|record| record.decode_ms).collect()
}

/// `side` in the numbers a player can read, with `troubled` streams that had the problem.
pub(super) fn summary(side: &[&Record], troubled: usize) -> Side {
    let whole = |values: Vec<f32>| median(values).map(|value| value.round() as u16);
    let at = side
        .last()
        .map_or(ShownAt::HandOff, |record| record.shown_at);
    let hot: Vec<f32> = side
        .iter()
        .filter_map(|record| Some(record.heat?.hot_after? as f32 / 60.))
        .collect();
    let seconds: u64 = side.iter().map(|record| u64::from(record.seconds)).sum();
    Side {
        streams: side.len() as u32,
        minutes: u32::try_from(seconds / 60).unwrap_or(u32::MAX),
        shown_ms: median(shown(side, at)),
        shown_at: at,
        decode_ms: median(decode(side)),
        uneven: whole(uneven(side)),
        lossy: whole(lossy(side)),
        room_kbps: median(
            side.iter()
                .filter_map(|record| record.room_kbps.map(|kbps| kbps as f32))
                .collect(),
        )
        .map(|kbps| kbps as u32),
        troubled: troubled as u32,
        hot_after_minutes: median(hot).map(|minutes| minutes.round().max(1.) as u32),
    }
}
