//! What a player away from home waits for after Nightjar starts, on a simulated clock: when the
//! path over the internet starts, and when the PC reads as offline or online.

use super::*;

/// As long as a path looks for a PC whose details are saved before it gives up (without them it is
/// up to `rubylight_traverse::client::CONNECT_WAIT`), and how long it is then left alone
/// (`nightjar_core::internet::RETRY_AFTER`).
const PATH_LOOKS: u64 = 74_000;
const PATH_RESTS: u64 = 60_000;

/// Who asks: `HostManager` (Android, webOS) or desktop's own poll (Windows, Linux, Apple).
#[derive(Clone, Copy, PartialEq)]
enum Poller {
    Rounds,
    Desktop,
}

#[derive(Clone, Copy)]
struct Pc {
    at: Whereabouts,
    /// How long the addresses saved for it take to fail, all asked at once.
    ask: u64,
    /// The same for those that only its reply names (Android and TVs): asked after the saved ones,
    /// and with them where the path runs beside.
    named: u64,
    /// When one of its own addresses begins to answer.
    answers_from: Option<u64>,
    /// How long that answer takes, and how long the round takes to go with it: Android and TVs
    /// first wait for the silent addresses before it.
    answer: (u64, u64),
    /// How long after its start the path comes through.
    path: Option<u64>,
}

/// Silent addresses, and a PC that is off.
const OFF: Pc = Pc {
    at: Whereabouts::Away,
    ask: 3_000,
    named: 0,
    answers_from: None,
    answer: (0, 0),
    path: None,
};

#[derive(Debug, Default, PartialEq)]
struct Seen {
    paths: Vec<u64>,
    offline: Option<u64>,
    online: Option<u64>,
}

impl Seen {
    fn first(&self) -> (Option<u64>, Option<u64>, Option<u64>) {
        (self.paths.first().copied(), self.offline, self.online)
    }
}

/// `early` false is the rule before 8.0.3: a path only starts where a round waits for it.
fn watch(poller: Poller, pc: Pc, early: bool, until: u64) -> Seen {
    let mut state = PollTupleState::default();
    let mut seen = Seen::default();
    let mut now = 0;
    while now < until && seen.online.is_none() {
        let round = now;
        let failed = match poller {
            Poller::Rounds => state.failed_rounds,
            Poller::Desktop => 0,
        };
        let plan = path_plan(state.state, failed, false, || pc.at);
        let rested = |seen: &Seen, now: u64| {
            let last = seen.paths.last();
            last.is_none_or(|start| now >= start + PATH_LOOKS + PATH_RESTS)
        };
        let through = |seen: &Seen| Some(seen.paths.last()? + pc.path?);
        if early && plan.beside && rested(&seen, now) {
            seen.paths.push(now + PATH_HEAD_START_MS);
        }
        if through(&seen).is_some_and(|at| at <= now) {
            seen.online = Some(now);
            break;
        }
        if pc.answers_from.is_some_and(|from| from <= now) {
            // The first answer ends the path, before the round is over.
            seen.paths.retain(|start| *start <= now + pc.answer.0);
            seen.online = Some(now + pc.answer.1);
            break;
        }
        now += if early && plan.beside {
            pc.ask.max(pc.named)
        } else {
            pc.ask + pc.named
        };
        if plan.waits {
            if rested(&seen, now) {
                seen.paths.push(now);
            }
            if let Some(at) = through(&seen) {
                seen.online = Some(at.max(now));
            }
            now = now.max(seen.paths.last().unwrap() + PATH_LOOKS);
        } else if through(&seen).is_some_and(|at| at <= now) {
            seen.online = Some(now);
        }
        match poller {
            Poller::Rounds => {
                let offline = state.record_poll_failure(true);
                if offline && seen.online.is_none() {
                    seen.offline.get_or_insert(now);
                }
                now += SERVERINFO_POLL_PERIOD_MS;
            }
            Poller::Desktop => {
                state.state = HostReachState::Offline;
                if seen.online.is_none() {
                    seen.offline.get_or_insert(now);
                }
                now = now.max(round + 4_000);
            }
        }
    }
    seen
}

type Times = (Option<u64>, Option<u64>, Option<u64>);

/// The path's start, Offline and Online, before and after.
fn table(rows: &[(&str, Poller, Pc, Times, Times)]) {
    for (what, poller, pc, before, after) in rows {
        let first = |early| watch(*poller, *pc, early, 60_000).first();
        assert_eq!(first(false), *before, "before: {what}");
        assert_eq!(first(true), *after, "after: {what}");
    }
}

#[test]
fn away_the_path_starts_with_the_first_round_and_a_pc_that_is_off_reads_offline_as_soon_as_before()
{
    use Poller::{Desktop, Rounds};
    let refusing = Pc { ask: 0, ..OFF };
    let desktop = Pc { ask: 3_250, ..OFF };
    table(&[
        (
            "silent",
            Rounds,
            OFF,
            (Some(16_500), Some(12_000), None),
            (Some(1_000), Some(12_000), None),
        ),
        (
            "silent, with a silent public address",
            Rounds,
            Pc {
                named: 3_000,
                ..OFF
            },
            (Some(28_500), Some(21_000), None),
            (Some(1_000), Some(12_000), None),
        ),
        (
            "refusing at once",
            Rounds,
            refusing,
            (Some(4_500), Some(3_000), None),
            (Some(1_000), Some(3_000), None),
        ),
        (
            "silent, desktop",
            Desktop,
            desktop,
            (Some(7_250), Some(3_250), None),
            (Some(1_000), Some(3_250), None),
        ),
        (
            "refusing at once, desktop",
            Desktop,
            refusing,
            (Some(4_000), Some(0), None),
            (Some(1_000), Some(0), None),
        ),
    ]);
}

#[test]
fn a_pc_away_is_back_as_soon_as_its_path_or_an_address_answers() {
    use Poller::{Desktop, Rounds};
    let path = |ask| Pc {
        ask,
        path: Some(5_000),
        ..OFF
    };
    let booting = Pc {
        answers_from: Some(5_000),
        ..OFF
    };
    table(&[
        (
            "the path takes 5 s",
            Rounds,
            path(3_000),
            (Some(16_500), Some(12_000), Some(21_500)),
            (Some(1_000), None, Some(7_500)),
        ),
        (
            "the path takes 5 s, refusing",
            Rounds,
            path(0),
            (Some(4_500), Some(3_000), Some(9_500)),
            (Some(1_000), Some(3_000), Some(6_000)),
        ),
        (
            "the path takes 5 s, desktop",
            Desktop,
            path(3_250),
            (Some(7_250), Some(3_250), Some(12_250)),
            (Some(1_000), Some(3_250), Some(7_250)),
        ),
        (
            "an address answers after 5 s",
            Rounds,
            booting,
            (None, None, Some(9_000)),
            (Some(1_000), None, Some(9_000)),
        ),
    ]);
}

/// Where this device may be at home, one round goes by first; without a network nothing starts.
#[test]
fn at_home_the_path_waits_for_the_first_failed_round() {
    let first = |at| watch(Poller::Rounds, Pc { at, ..OFF }, true, 60_000).first();
    let offline = Some(12_000);
    assert_eq!(first(Whereabouts::MaybeHome), (Some(5_500), offline, None));
    assert_eq!(first(Whereabouts::NoNetwork), (Some(16_500), offline, None));
    // A PC that answers at once is reached without any of it.
    let on = Pc {
        answers_from: Some(0),
        ..OFF
    };
    assert_eq!(
        watch(Poller::Rounds, on, true, 60_000).first(),
        (None, None, Some(0))
    );
}

/// Away from home, with a home address that stays silent: a PC reached at its IPv6 address or a
/// forwarded port is there as soon as before, and only a slow answer has the servers asked.
#[test]
fn a_direct_answer_ends_the_path_while_the_home_address_stays_silent() {
    use Poller::{Desktop, Rounds};
    let direct = |answer| Pc {
        answers_from: Some(0),
        answer,
        ..OFF
    };
    let unasked = |online| (None, None, Some(online));
    table(&[
        (
            "a forwarded port",
            Rounds,
            direct((200, 3_000)),
            unasked(3_000),
            unasked(3_000),
        ),
        (
            "a forwarded port, desktop",
            Desktop,
            direct((450, 450)),
            unasked(450),
            unasked(450),
        ),
        (
            "a slow one",
            Rounds,
            direct((1_500, 3_000)),
            unasked(3_000),
            (Some(1_000), None, Some(3_000)),
        ),
    ]);
}

/// What failed before this start, or on another network, is no failed round of this one: where the
/// device may be at home, the first one still goes by without a path.
#[test]
fn an_earlier_outage_does_not_count_for_a_new_start() {
    let plan = |state: &PollTupleState| {
        path_plan(state.state, state.failed_rounds, false, || {
            Whereabouts::MaybeHome
        })
    };
    let mut state = PollTupleState::default();
    for _ in 0..5 {
        state.record_poll_failure(true);
    }
    assert!(plan(&state).waits);
    state.enforce_ttl(POLL_DATA_TTL_MS + 1);
    assert_eq!(state.state, HostReachState::Unknown);
    assert_eq!(plan(&state), PathPlan::default());
    // The VPN's own rule still goes by all of them, and one more is enough to read as offline.
    assert_eq!(state.consecutive_poll_failures, 5);
    assert!(state.record_poll_failure(true) && plan(&state).waits);
}

/// What a PC that stays off costs a phone: as many looks an hour as before, one more at most. That
/// a path rests after each is tested where it starts (`nightjar_core::internet`).
#[test]
fn a_pc_that_stays_off_is_looked_for_no_more_often() {
    for poller in [Poller::Rounds, Poller::Desktop] {
        for ask in [0, 3_000, 6_000] {
            let looks = |early| watch(poller, Pc { ask, ..OFF }, early, 3_600_000).paths;
            let (before, after) = (looks(false), looks(true));
            assert!(after.len() <= before.len() + 1, "{before:?} {after:?}");
            assert!((26..=27).contains(&after.len()), "{after:?}");
        }
    }
}
