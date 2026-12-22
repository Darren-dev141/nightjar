//! The device's memory: its streams, the player's answers and the one change being checked.
//!
//! **Never back and forth.** An answered change is settled for [`SETTLED_DAYS`]. For codecs, pacing
//! and HDR nothing leads back to a value the player left through advice, and a refused pair stays
//! refused both ways. For bitrates and frame rates no later change may cross the span between the
//! two values of a settled one. So however the measurements wander, a chain of accepted advice is
//! finite and visits no value twice.
use super::compare::{self, DAY, alike};
use super::find::{self, Bar};
use super::verdict::{self, Missed};
use super::{Change, Finding, Here, Place, Record, SETTLED_DAYS};
use serde::{Deserialize, Serialize};
use std::mem::discriminant;

/// The version of the saved book; another one is not read.
pub const VERSION: u32 = 1;
/// Streams kept, and for how long.
pub const MAX_RECORDS: usize = 200;
pub const KEEP_DAYS: u64 = 90;
/// Quiet days after every answer.
const QUIET_DAYS: u64 = 3;
/// How long the first and second "Not now" about the same thing hold. The third holds for good.
const NOT_NOW_DAYS: [u64; 2] = [14, 60];
/// Days a finding is shown without an answer before it counts as "Not now".
const SHOWN_DAYS: u32 = 3;
/// A finding needs a stream this recent, a check is given up after this long.
const CURRENT_DAYS: u64 = 14;
const CHECK_DAYS: u64 = 60;
/// Answers kept. Older ones have long expired.
const MAX_SETTLED: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// The client made the change (or, for a missed promise, went back).
    Accept,
    NotNow,
    /// Never about this again. For a missed promise: keep the change.
    Never,
}

/// A change that is not to be suggested, nor anything that leads back over it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Settled {
    peer: String,
    change: Change,
    /// The player left `change.from` through advice, so nothing may lead back to it.
    #[serde(default)]
    left: bool,
    /// Until when, in Unix seconds; `None` for good.
    until: Option<u64>,
    /// "Not now" answers so far. They are remembered beyond `until`.
    #[serde(default)]
    not_now: u32,
}

/// The finding on show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Offer {
    finding: Finding,
    /// The days it was shown, and the last of them.
    days: u32,
    last_day: u64,
}

/// A change the player made on advice, until its promise is judged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Trial {
    finding: Finding,
    started: u64,
    /// Judged: the promise did not come true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    missed: Option<Missed>,
}

/// See the [module](self). Saved as JSON by its owner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    version: u32,
    /// Oldest first.
    records: Vec<Record>,
    settled: Vec<Settled>,
    #[serde(skip_serializing_if = "Option::is_none")]
    offer: Option<Offer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trial: Option<Trial>,
    /// Nothing new before this time.
    quiet_until: u64,
    /// When a finding was last on the screen, answered or not.
    last_shown: u64,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            version: VERSION,
            records: Vec::new(),
            settled: Vec::new(),
            offer: None,
            trial: None,
            quiet_until: 0,
            last_shown: 0,
        }
    }
}

impl Settled {
    fn stands(&self, now: u64) -> bool {
        self.until.is_none_or(|until| now < until)
    }

    /// Whether `change` is this one, the other way round, or leads back over it.
    fn covers(&self, peer: &str, change: Change) -> bool {
        // The router is the same for every PC.
        (self.peer == peer || change == Change::Router)
            && match (self.change, change) {
                (Change::Bitrate { from: a, to: b }, Change::Bitrate { from, to })
                | (Change::FrameRate { from: a, to: b }, Change::FrameRate { from, to }) => {
                    a.min(b) < from.max(to) && from.min(to) < a.max(b)
                }
                (settled, change) => {
                    settled == change
                        || settled.back() == change
                        || (self.left && leads_to(change, settled))
                }
            }
    }
}

/// Whether `change` ends at the value `left` started from.
fn leads_to(change: Change, left: Change) -> bool {
    match (change, left) {
        (Change::Codec { to, .. }, Change::Codec { from, .. }) => to == from,
        (Change::Pacing { to, .. }, Change::Pacing { from, .. }) => to == from,
        (Change::Hdr { to, .. }, Change::Hdr { from, .. }) => to == from,
        _ => false,
    }
}

impl Book {
    /// The book saved as `text`, read by the owner's JSON `parse`. A damaged one, or one of
    /// another version, is an empty one.
    pub fn read(text: &str, parse: impl FnOnce(&str) -> Option<Self>) -> Self {
        parse(text)
            .filter(|book| book.version == VERSION)
            .unwrap_or_default()
    }

    /// Forgets answers that expired, streams that are too old and a check nobody can finish.
    fn tidy(&mut self, now: u64) {
        let oldest = now.saturating_sub(KEEP_DAYS * DAY);
        // A stream from the future: the clock was wrong then.
        self.records
            .retain(|record| record.ended >= oldest && record.ended <= now.saturating_add(DAY));
        let extra = self.records.len().saturating_sub(MAX_RECORDS);
        self.records.drain(..extra);
        // The clock went back: nothing holds for longer than it would from now on.
        self.quiet_until = self.quiet_until.min(now + QUIET_DAYS * DAY);
        for settled in &mut self.settled {
            settled.until = settled
                .until
                .map(|until| until.min(now + SETTLED_DAYS * DAY));
        }
        self.settled.retain(|settled| {
            settled.stands(now)
                || (settled.not_now > 0 && settled.stands(now.saturating_sub(KEEP_DAYS * DAY)))
        });
        let extra = self.settled.len().saturating_sub(MAX_SETTLED);
        self.settled.drain(..extra);
        if let Some(trial) = &mut self.trial {
            trial.started = trial.started.min(now);
            if trial.missed.is_none() && now - trial.started > CHECK_DAYS * DAY {
                self.trial = None;
            }
        }
    }

    /// Adds an ended stream, and judges the change being checked once enough streams ran with it.
    pub fn add(&mut self, record: Record, now: u64) {
        let record = Record {
            ended: record.ended.min(now),
            ..record
        };
        let at = self
            .records
            .partition_point(|earlier| earlier.ended <= record.ended);
        self.records.insert(at, record);
        self.tidy(now);
        self.judge(now);
    }

    /// The newest stream that says something about its PC's settings: findings are about that PC.
    pub fn newest(&self) -> Option<&Record> {
        self.records
            .iter()
            .rev()
            .find(|record| find::counts(record))
    }

    /// The last streams, oldest first.
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// When a finding was last shown, in Unix seconds; 0 for never. For whatever else wants the
    /// same place on Home and has to wait its turn.
    pub fn last_shown(&self) -> u64 {
        self.last_shown
    }

    /// The PC the change being checked was made for, and the change.
    pub fn checking(&self) -> Option<(&Place, Change)> {
        let trial = self.trial.as_ref()?;
        Some((&trial.finding.place, trial.finding.change))
    }

    /// The streams since the change that ran with it, and otherwise as before.
    fn since(&self, trial: &Trial) -> Vec<&Record> {
        let Finding {
            change,
            setup,
            place,
            ..
        } = &trial.finding;
        let setup = change.applied(*setup);
        self.records
            .iter()
            .filter(|record| {
                record.ended > trial.started
                    && find::counts(record)
                    && record.place.matches(place)
                    && alike(&record.setup, &setup)
            })
            .collect()
    }

    fn judge(&mut self, now: u64) {
        let Some(trial) = self.trial.clone().filter(|trial| trial.missed.is_none()) else {
            return;
        };
        let Finding { change, place, .. } = &trial.finding;
        // The player changed it back by hand: that is an answer, too.
        let gone_back = self.records.iter().any(|record| {
            record.ended > trial.started
                && record.place.matches(place)
                && !record.own_settings
                && change.taken(&record.setup) == Some(false)
        });
        if gone_back {
            self.trial = None;
            self.settle(&place.peer, change.back(), true, now);
            return;
        }
        let verdict = verdict::of(&trial.finding, &self.since(&trial));
        match verdict {
            None => {}
            Some(Ok(())) => {
                self.trial = None;
                self.quiet_until = now + QUIET_DAYS * DAY;
            }
            Some(Err(missed)) => {
                self.trial = Some(Trial {
                    missed: Some(missed),
                    ..trial
                });
            }
        }
    }

    fn settle(&mut self, peer: &str, change: Change, left: bool, now: u64) {
        self.settled.push(Settled {
            peer: peer.to_owned(),
            change,
            left,
            until: Some(now + SETTLED_DAYS * DAY),
            not_now: 0,
        });
        self.quiet_until = now + QUIET_DAYS * DAY;
    }

    fn blocked(&self, finding: &Finding, now: u64) -> bool {
        self.settled.iter().any(|settled| {
            settled.stands(now) && settled.covers(&finding.place.peer, finding.change)
        })
    }

    /// The finding on show was seen on enough days without an answer, and today is another one.
    fn ran_out(&self, now: u64) -> bool {
        self.offer
            .as_ref()
            .is_some_and(|offer| offer.days >= SHOWN_DAYS && offer.last_day != now / DAY)
    }

    /// Books that as a "Not now" of the day after the last one it was seen, whenever this runs.
    fn give_up_offer(&mut self, now: u64) {
        if let Some(offer) = self.offer.as_ref().filter(|_| self.ran_out(now)) {
            let since = offer
                .last_day
                .saturating_add(1)
                .saturating_mul(DAY)
                .min(now);
            let id = offer.finding.id.clone();
            self.answer(&id, Answer::NotNow, since);
        }
    }

    /// What is worth telling now, if anything: what [`show`](Self::show) would show. Reading
    /// changes nothing, so an assistant may ask.
    pub fn peek(&self, here: &Here, now: u64) -> Option<Finding> {
        if self.ran_out(now) {
            let mut after = self.clone();
            after.give_up_offer(now);
            return after.peek(here, now);
        }
        if let Some(trial) = &self.trial {
            let missed = trial.missed?;
            return Some(self.way_back(trial, missed));
        }
        let last = self.newest()?;
        if now.saturating_sub(last.ended) > CURRENT_DAYS * DAY {
            return None;
        }
        if let Some(offer) = &self.offer
            && !self.blocked(&offer.finding, now)
            && find::all(&self.records, here, now, Bar::OnShow)
                .iter()
                .any(|found| same_subject(found, &offer.finding))
        {
            return Some(offer.finding.clone());
        }
        if now < self.quiet_until {
            return None;
        }
        find::all(&self.records, here, now, Bar::New)
            .into_iter()
            .find(|found| !self.blocked(found, now))
    }

    /// [`peek`](Self::peek) for a player who sees it now: the finding stays on show until it is
    /// answered, is no longer true, or was seen on three days without an answer.
    pub fn show(&mut self, here: &Here, now: u64) -> Option<Finding> {
        self.tidy(now);
        self.give_up_offer(now);
        let day = now / DAY;
        let finding = self.peek(here, now)?;
        self.last_shown = now;
        match &mut self.offer {
            Some(offer) if offer.finding.id == finding.id => {
                if offer.last_day != day {
                    offer.last_day = day;
                    offer.days += 1;
                }
                // A missed promise's numbers grow with every stream.
                offer.finding = finding.clone();
            }
            _ => {
                self.offer = Some(Offer {
                    finding: finding.clone(),
                    days: 1,
                    last_day: day,
                });
            }
        }
        Some(finding)
    }

    /// The player's answer to the finding on show. False when it is no longer on show: then the
    /// client must not change anything.
    pub fn answer(&mut self, id: &str, answer: Answer, now: u64) -> bool {
        if self.offer.as_ref().is_none_or(|o| o.finding.id != id) {
            return false;
        }
        let Some(Offer { finding, .. }) = self.offer.take() else {
            return false;
        };
        let peer = finding.place.peer.clone();
        if finding.missed {
            // Kept or taken back: this change is answered for good, and `change` is the way back.
            self.trial = None;
            if answer == Answer::Accept {
                self.settle(&peer, finding.change, true, now);
            }
            self.quiet_until = now + QUIET_DAYS * DAY;
            return true;
        }
        match answer {
            // Read and understood: there is no change here to check.
            Answer::Accept if finding.change == Change::Router => {
                self.put_off(&peer, finding.change, now);
            }
            Answer::Accept => {
                self.settle(&peer, finding.change, true, now);
                self.trial = Some(Trial {
                    finding,
                    started: now,
                    missed: None,
                });
            }
            Answer::Never => {
                self.settle(&peer, finding.change, false, now);
                if let Some(settled) = self.settled.last_mut() {
                    settled.until = None;
                }
            }
            Answer::NotNow => self.put_off(&peer, finding.change, now),
        }
        true
    }

    /// "Not now", each time for longer; the third time for good.
    fn put_off(&mut self, peer: &str, change: Change, now: u64) {
        let before = self
            .settled
            .iter()
            .filter(|settled| settled.not_now > 0 && settled.covers(peer, change))
            .map(|settled| settled.not_now)
            .max()
            .unwrap_or(0);
        self.settled
            .retain(|settled| settled.not_now == 0 || !settled.covers(peer, change));
        let days = NOT_NOW_DAYS.get(before as usize);
        self.settle(peer, change, false, now);
        if let Some(settled) = self.settled.last_mut() {
            settled.not_now = before + 1;
            settled.until = days.map(|days| now + days * DAY);
        }
    }

    /// The player takes the last accepted change back before it was judged. Returns the way back.
    pub fn undo(&mut self, now: u64) -> Option<Change> {
        let trial = self.trial.take()?;
        let back = trial.finding.change.back();
        self.offer = None;
        self.settle(&trial.finding.place.peer, back, true, now);
        Some(back)
    }

    fn way_back(&self, trial: &Trial, missed: Missed) -> Finding {
        let promised = &trial.finding;
        let with = self.since(trial);
        Finding {
            id: format!("missed:{}", promised.id),
            kind: promised.kind,
            missed: true,
            change: promised.change.back(),
            setup: promised.change.applied(promised.setup),
            place: promised.place.clone(),
            now: compare::summary(&with, missed.troubled),
            other: Some(promised.now),
            gain: missed.gain,
        }
    }
}

/// Whether two findings are the same advice: a target bitrate may move a little with every stream.
fn same_subject(a: &Finding, b: &Finding) -> bool {
    a.kind == b.kind
        && a.place.matches(&b.place)
        && discriminant(&a.change) == discriminant(&b.change)
        && (matches!(a.change, Change::Bitrate { .. }) || a.change == b.change)
}
