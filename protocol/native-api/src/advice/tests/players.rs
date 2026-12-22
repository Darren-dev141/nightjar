//! Simulated players. Every stream is noisy: games differ, evenings differ, some streams are odd.
//! The numbers here are the design's promise (docs/designs/39-stream-advice.md).
use super::*;

/// xorshift64*: the same players on every run.
struct Dice(u64);

impl Dice {
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as f32 / (1u64 << 24) as f32
    }

    fn chance(&mut self, share: f32) -> bool {
        self.unit() < share
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + self.unit() * (high - low)
    }

    /// Roughly normal.
    fn normal(&mut self, spread: f32) -> f32 {
        ((0..12).map(|_| self.unit()).sum::<f32>() - 6.) * spread
    }

    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[(self.unit() * values.len() as f32) as usize % values.len()]
    }
}

/// What is true about a player's device and network.
#[derive(Clone, Copy)]
struct Truth {
    /// The usual time to the screen with H.264, HEVC and AV1.
    delay: [f32; 3],
    /// The bitrate above which pictures get lost.
    carries_kbps: f32,
    /// Chance that a long stream at 120 fps gets the device hot; half of it at 90, none at 60.
    heat: f32,
}

const ALIKE: Truth = Truth {
    delay: [14.; 3],
    carries_kbps: 1e9,
    heat: 0.,
};

const HEVC_SOONER: Truth = Truth {
    delay: [14., 11., 14.],
    ..ALIKE
};

struct Player {
    dice: Dice,
    /// The most streams on one evening.
    streams: f32,
    truth: Truth,
    now: u64,
    day_shift: f32,
    bad_evening: bool,
}

impl Player {
    fn new(seed: u64, truth: Truth) -> Self {
        Self {
            dice: Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1),
            streams: if seed % 2 == 0 { 2. } else { 4. },
            truth,
            now: START,
            day_shift: 0.,
            bad_evening: false,
        }
    }

    fn next_day(&mut self) {
        self.now += DAY;
        self.day_shift = self.dice.normal(0.8);
        self.bad_evening = self.dice.chance(0.05);
    }

    fn evening(&mut self, book: &mut Book, setup: Setup) {
        for _ in 0..(1. + self.dice.unit() * self.streams) as u32 {
            let record = self.play(setup);
            book.add(record, self.now);
        }
    }

    fn play(&mut self, setup: Setup) -> Record {
        self.now += 3600;
        let minutes = self.dice.between(3., 100.);
        let codec = match setup.codec {
            Codec::H264 => 0,
            Codec::Hevc => 1,
            _ => 2,
        };
        let odd = if self.dice.chance(0.05) {
            self.dice.between(3., 10.)
        } else {
            0.
        };
        let over = setup.bitrate_kbps as f32 > self.truth.carries_kbps;
        let lossy = match (over, self.bad_evening) {
            (true, _) => self.dice.between(15., 90.),
            (_, true) => self.dice.between(5., 60.),
            _ => self.dice.between(0., 4.),
        };
        let heat = match setup.fps {
            120 => self.truth.heat,
            90 => self.truth.heat / 2.,
            _ => 0.,
        };
        let hot_after = self.dice.between(14., 26.);
        let hot = hot_after < minutes && self.dice.chance(heat);
        let noise = self.dice.normal(1.);
        Record {
            ended: self.now,
            seconds: (minutes * 60.) as u32,
            shown_ms: Some((self.truth.delay[codec] + self.day_shift + noise + odd).max(1.)),
            decode_ms: Some(self.dice.between(4., 7.)),
            uneven: Some((self.dice.between(1., 14.) + odd * 4.) as u16),
            lossy: Some(lossy as u16),
            room_kbps: Some(
                (self.truth.carries_kbps.min(60_000.) * self.dice.between(0.9, 1.2)) as u32,
            ),
            heat: Some(Heat {
                hot_after: hot.then_some((hot_after * 60.) as u32),
            }),
            ..stream(0, setup)
        }
    }
}

const PLAYERS: u64 = 400;

/// Lets a player who tries things alone play until told something, for at most `days` days.
fn until_told(
    seed: u64,
    truth: Truth,
    days: u64,
    try_setups: &[Setup],
) -> (Player, Book, Option<Finding>) {
    let mut player = Player::new(seed, truth);
    let mut book = Book::default();
    let mut setup = try_setups[0];
    for _ in 0..days {
        player.next_day();
        if player.dice.chance(0.3) {
            setup = player.dice.pick(try_setups);
        }
        player.evening(&mut book, setup);
        if let Some(finding) = book.show(&here(), player.now) {
            return (player, book, Some(finding));
        }
    }
    (player, book, None)
}

/// What each of the [`PLAYERS`] was told first, if anything.
fn told(truth: Truth, days: u64, try_setups: &[Setup]) -> Vec<Option<Finding>> {
    (1..=PLAYERS)
        .map(|seed| until_told(seed, truth, days, try_setups).2)
        .collect()
}

fn count(told: &[Option<Finding>], right: impl Fn(&Finding) -> bool) -> usize {
    told.iter()
        .flatten()
        .filter(|finding| right(finding))
        .count()
}

fn av1_and_hevc() -> [Setup; 2] {
    [setup(), hevc()].map(|setup| Setup {
        bitrate_kbps: 36_000,
        ..setup
    })
}

fn all_setups() -> Vec<Setup> {
    let mut setups = Vec::new();
    for codec in [Codec::Hevc, Codec::Av1] {
        for pacing in [Pacing::Latency, Pacing::Balanced] {
            setups.push(Setup {
                codec,
                pacing,
                bitrate_kbps: 36_000,
                ..setup()
            });
        }
    }
    setups
}

#[test]
fn hardly_anyone_is_told_something_untrue() {
    let told = told(ALIKE, 90, &all_setups());
    let wrong = count(&told, |_| true);
    eprintln!("simulated: {wrong} of {PLAYERS} players told something untrue in 90 days");
    assert!(
        wrong <= 4,
        "{wrong} of {PLAYERS}: {:?}",
        told.iter().flatten().next()
    );
}

#[test]
fn almost_everyone_learns_of_a_codec_three_milliseconds_sooner() {
    let told = told(HEVC_SOONER, 60, &av1_and_hevc());
    let right = count(&told, |finding| finding.change == TO_HEVC);
    let wrong = count(&told, |finding| finding.change != TO_HEVC);
    eprintln!("simulated: {right} of {PLAYERS} told of 3 ms, {wrong} told otherwise");
    assert!(right >= 360 && wrong <= 4, "right {right}, wrong {wrong}");
}

/// Players who follow the advice, in a world where it stays true or turns out to be nothing.
#[test]
fn a_promise_is_judged_right_by_nearly_everyone() {
    let judged = |after: f32| {
        let (mut missed, mut all) = (0, 0);
        for seed in 1..=PLAYERS {
            let (mut player, mut book, finding) =
                until_told(seed, HEVC_SOONER, 60, &av1_and_hevc());
            let Some(finding) = finding.filter(|finding| finding.change == TO_HEVC) else {
                continue;
            };
            assert!(book.answer(&finding.id, Answer::Accept, player.now));
            player.truth.delay[1] = after;
            let mut told = None;
            while book.checking().is_some() && told.is_none() {
                player.next_day();
                player.evening(&mut book, finding.change.applied(finding.setup));
                told = book.show(&here(), player.now);
            }
            all += 1;
            missed += u32::from(told.is_some_and(|finding| finding.missed));
        }
        (missed, all)
    };
    let (wrong, all) = judged(11.);
    eprintln!("simulated: {wrong} of {all} kept promises called missed");
    assert!(wrong * 20 <= all, "{wrong} of {all}");
    let (noticed, all) = judged(14.);
    eprintln!("simulated: {noticed} of {all} empty promises noticed");
    assert!(noticed * 10 >= all * 8, "{noticed} of {all}");
}

#[test]
fn heat_loss_and_room_are_found_with_one_setting_only() {
    let cases = [
        (
            Kind::Heat,
            Truth { heat: 0.9, ..ALIKE },
            Setup {
                fps: 120,
                bitrate_kbps: 36_000,
                ..setup()
            },
        ),
        (
            Kind::Loss,
            Truth {
                carries_kbps: 50_000.,
                ..ALIKE
            },
            Setup {
                bitrate_kbps: 60_000,
                ..setup()
            },
        ),
        (Kind::Room, ALIKE, setup()),
    ];
    for (kind, truth, setup) in cases {
        let told = told(truth, 45, &[setup]);
        let right = count(&told, |finding| finding.kind == kind);
        let wrong = count(&told, |finding| finding.kind != kind);
        eprintln!("simulated: {right} of {PLAYERS} told of {kind:?}, {wrong} told otherwise");
        assert!(
            right >= 360 && wrong <= 4,
            "{kind:?}: right {right}, wrong {wrong}"
        );
    }
}

/// Players who do whatever they are told for two years, while device and network keep changing.
#[test]
fn whoever_follows_every_advice_is_never_led_in_circles() {
    let mut changes = 0;
    let mut back = 0;
    for seed in 1..=60 {
        let mut player = Player::new(seed, ALIKE);
        let mut book = Book::default();
        let mut setup = Setup {
            fps: 120,
            bitrate_kbps: 60_000,
            ..setup()
        };
        // Changes made on advice in the last half year: when, and which.
        let mut made: Vec<(u64, Change)> = Vec::new();
        for day in 0..730 {
            player.next_day();
            if day % 40 == 0 {
                let mut delay = || player.dice.between(8., 20.);
                player.truth.delay = [delay(), delay(), delay()];
                player.truth.carries_kbps = player.dice.between(10_000., 200_000.);
                player.truth.heat = player.dice.unit();
            }
            // Tries something else for one evening, as players do.
            let tonight = if player.dice.chance(0.3) {
                let codec = player.dice.pick(&[Codec::H264, Codec::Hevc, Codec::Av1]);
                Setup { codec, ..setup }
            } else {
                setup
            };
            let mut record = player.play(tonight);
            // An evening's try is a game with settings of its own while a promise is checked.
            record.own_settings = tonight != setup && book.checking().is_some();
            book.add(record, player.now);
            let record = player.play(setup);
            book.add(record, player.now);
            let Some(finding) = book.show(&here(), player.now) else {
                continue;
            };
            let now = player.now;
            made.retain(|(at, _)| now - at < SETTLED_DAYS * DAY);
            let change = finding.change;
            if finding.missed {
                back += 1;
                assert_eq!(made.last().map(|(_, change)| change.back()), Some(change));
            } else {
                for (_, before) in &made {
                    assert_ne!(change, before.back(), "seed {seed}: back again");
                    let (left, _) = before.values().unwrap();
                    let (_, to) = change.values().unwrap();
                    assert_ne!(to, left, "seed {seed}: back to {left:?} after {made:?}");
                }
            }
            made.push((now, change));
            changes += 1;
            setup = change.applied(setup);
            assert!(book.answer(&finding.id, Answer::Accept, now));
        }
    }
    eprintln!("simulated: {changes} changes in 120 years of play, {back} of them the way back");
    assert!(changes > 60, "{changes}: the simulation shows nothing");
    // Two years, 60 players: hardly more than one change in two months each.
    assert!(changes < 60 * 12, "{changes}");
}

#[test]
fn no_record_however_odd_breaks_the_book() {
    let mut dice = Dice(7);
    let odd = [0., -1., 1e9, f32::NAN, f32::INFINITY, 12.];
    for _ in 0..300 {
        let mut book = Book::default();
        for _ in 0..30 {
            let setup = Setup {
                codec: dice.pick(&[Codec::H264, Codec::Hevc, Codec::Pyrowave, Codec::Unknown]),
                width: dice.pick(&[0, 1920, u32::MAX]),
                height: dice.pick(&[0, 1080, u32::MAX]),
                fps: dice.pick(&[0, 60, 120, u32::MAX]),
                hdr: dice.chance(0.5),
                bitrate_kbps: dice.pick(&[0, 20_000, u32::MAX]),
                pacing: dice.pick(&[Pacing::Latency, Pacing::Balanced, Pacing::Other]),
            };
            let now = dice.pick(&[0, START, u64::MAX / 2]);
            let record = Record {
                ended: dice.pick(&[0, START, START + DAY, u64::MAX]),
                seconds: dice.pick(&[0, 1800, u32::MAX]),
                shown_ms: Some(dice.pick(&odd)),
                decode_ms: Some(dice.pick(&odd)),
                uneven: Some(dice.pick(&[0, 1000, u16::MAX])),
                lossy: Some(dice.pick(&[0, 1000, u16::MAX])),
                room_kbps: Some(dice.pick(&[0, 60_000, u32::MAX])),
                heat: Some(Heat {
                    hot_after: Some(dice.pick(&[0, 1200, u32::MAX])),
                }),
                ..stream(0, setup)
            };
            book.add(record, now);
            let peeked = book.peek(&here(), now);
            assert_eq!(peeked, book.peek(&here(), now), "reading changes nothing");
            if let Some(finding) = book.show(&here(), now) {
                let _ = finding.in_english();
                let answer = dice.pick(&[Answer::Accept, Answer::NotNow, Answer::Never]);
                assert!(book.answer(&finding.id, answer, now));
            }
        }
    }
}
