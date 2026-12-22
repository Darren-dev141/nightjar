//! Whether a change kept its promise: the evenings since then against the numbers it was made on.
use super::compare::{self, bad_evenings, decode, evenings, lossy, median, shown, uneven};
use super::find::{CLEAN, HEAT_SECONDS, LOSSY, STEADIER};
use super::{CHECK_EVENINGS, Finding, Kind, Record};
use serde::{Deserialize, Serialize};

/// The share of the promised gain that keeps the promise: a few evenings measure it only roughly,
/// and a gain looks larger than it is on the day it is noticed.
const KEPT: f32 = 0.4;

/// What the change brought instead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Missed {
    /// In the unit of [`Finding::gain`].
    pub gain: f32,
    /// Streams that still had the problem.
    pub troubled: usize,
}

/// The verdict on `finding` after the streams `with` its change. `None` while they are too few or
/// did not measure what was promised.
pub(super) fn of(finding: &Finding, with: &[&Record]) -> Option<Result<(), Missed>> {
    if evenings(with).count() < CHECK_EVENINGS {
        return None;
    }
    let before = &finding.now;
    let (gain, troubled, kept) = match finding.kind {
        // Nothing was changed here.
        Kind::Router => return None,
        Kind::Sooner => {
            let after = shown(with, before.shown_at);
            let gain = before.shown_ms? - enough(after)?;
            (gain, 0, gain >= finding.gain * KEPT)
        }
        Kind::Steadier => {
            let gain = f32::from(before.uneven?) - enough(uneven(with))?;
            (gain, 0, gain >= finding.gain * KEPT)
        }
        Kind::Loss => {
            let after = enough(lossy(with))?;
            // Half of it gone, and most evenings without the problem.
            let kept = after <= f32::from(before.lossy?) / 2. && mostly_without(with, lost);
            (0., count(with, lost), kept)
        }
        Kind::Decoder => {
            let after = enough(decode(with))?;
            let frame = finding.change.applied(finding.setup).frame_ms()?;
            let troubled = count(with, |record| {
                record.decode_ms.is_some_and(|ms| ms >= frame)
            });
            (before.decode_ms? - after, troubled, after < frame)
        }
        Kind::Heat => {
            // Only a stream as long as those that got hot shows that this one does not.
            let least = before
                .hot_after_minutes?
                .saturating_mul(60)
                .max(HEAT_SECONDS);
            let hot = |record: &Record| record.heat.and_then(|heat| heat.hot_after).is_some();
            let telling: Vec<&Record> = with
                .iter()
                .copied()
                .filter(|record| record.heat.is_some() && (hot(record) || record.seconds >= least))
                .collect();
            if evenings(&telling).count() < CHECK_EVENINGS {
                return None;
            }
            (0., count(&telling, hot), mostly_without(&telling, hot))
        }
        Kind::Room => {
            let after = enough(lossy(with))?;
            let kept =
                after <= f32::from(before.lossy?.max(CLEAN)) * 2. && mostly_without(with, lost);
            (0., count(with, lost), kept)
        }
    };
    // More missing pictures than before spoil every other gain.
    let worse = match (before.uneven, median(uneven(with))) {
        (Some(before), Some(after)) => after > f32::from(before) + STEADIER,
        _ => false,
    };
    Some(if kept && !worse {
        Ok(())
    } else {
        Err(Missed { gain, troubled })
    })
}

/// The usual value, once enough evenings measured it.
fn enough(values: Vec<f32>) -> Option<f32> {
    (values.len() >= CHECK_EVENINGS)
        .then(|| compare::median(values))
        .flatten()
}

fn lost(record: &Record) -> bool {
    record.lossy.is_some_and(|share| share >= LOSSY)
}

fn mostly_without(with: &[&Record], had: impl Fn(&Record) -> bool) -> bool {
    let evenings = bad_evenings(with, had);
    evenings.iter().filter(|bad| **bad).count() * 2 < evenings.len()
}

fn count(with: &[&Record], had: impl Fn(&Record) -> bool) -> usize {
    with.iter().filter(|record| had(record)).count()
}
