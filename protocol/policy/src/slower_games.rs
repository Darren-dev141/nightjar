//! What the PC does about a game that runs steadily at a half, a third or a quarter of the
//! stream's rate: sends its latest picture again on each beat of the stream between two new ones,
//! or not ([`SlowerGames`], in the host timing request).
//!
//! A display that takes one picture per refresh from a queue shows such a game unevenly: the queue
//! runs dry between two pictures, and one that arrives a little early or late moves by a whole
//! refresh. With the pictures between it stays filled, as with a game at the stream's rate. They
//! cost the stream's full bitrate, so a display without such a queue asks for none.

pub use rubylight_protocol::control::SlowerGames;

use crate::video_pacing::FramePacingMode;

/// Where a client's pictures go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PicturePath {
    Android,
    Windows,
    X11,
    Wayland,
    /// Straight to the display, without a desktop (`--kms`).
    Kms,
    /// Mac, iPhone, iPad and Apple TV.
    Apple,
}

/// What a client asks for. `waits` is whether a picture waits for the display's refresh: not where
/// the display follows the pictures (variable refresh rate), nor without V-Sync. `keeps_rhythm` is
/// whether the client evens out this stream's slower game by itself ([`OwnRhythm`]): only on a path
/// where a device showed that to be more even than the PC's pictures between, which is Android.
pub fn slower_games(
    path: PicturePath,
    mode: FramePacingMode,
    waits: bool,
    keeps_rhythm: bool,
) -> SlowerGames {
    use FramePacingMode::*;
    use PicturePath::*;
    if !waits || keeps_rhythm {
        return SlowerGames::Even;
    }
    match (path, mode) {
        // The newest picture at each refresh. Where the compositor, the display plane or the layer
        // queues even then, the pictures between would make the default of these paths slower.
        (Android | Windows | X11 | Wayland | Kms | Apple, MinLatency) => SlowerGames::Even,
        (_, Balanced | CapFps | MaxSmoothness) => SlowerGames::Repeat,
    }
}

/// Whether a client whose own rule can keep a slower game's rhythm
/// ([`SourceBeat`](crate::source_beat::SourceBeat)) goes on doing so, or leaves the game to the PC.
///
/// The rule learns a rhythm only from pictures without repeats between them, so the client starts
/// with it. A game it doesn't follow, an uneven emulator for one, goes to the PC after a while: its
/// repeats help there too. That isn't for good, because a steady game also has uneven stretches
/// (loading, a new scene). The client tries again, later each time.
#[derive(Clone, Debug)]
pub struct OwnRhythm {
    last_ns: Option<i64>,
    /// The distance between pictures, evened out over about 16 of them. 0 without one.
    apart_ns: i64,
    left_to_pc: bool,
    /// How long the rule has followed on end.
    followed_ns: i64,
    /// How long a slower game has run without the rule, less the time the rule followed since. Once left
    /// to the PC, how long ago that was.
    since_ns: i64,
    /// How long the PC keeps the game before the next try.
    wait_ns: i64,
}

/// Of 16 recorded streams of a steady 30 fps game, the rule kept it for 72 % of the time with 5 s
/// here, for 80 % with 10 s. It needs 3.2 s to learn a 30 fps game and 6.4 s for one at 15 fps.
const PATIENCE_NS: i64 = 10_000_000_000;
const FIRST_WAIT_NS: i64 = 30_000_000_000;
const LAST_WAIT_NS: i64 = 240_000_000_000;
/// Pictures further apart are a pause, not a rate.
const PAUSE_NS: i64 = 250_000_000;

impl Default for OwnRhythm {
    fn default() -> Self {
        Self {
            last_ns: None,
            apart_ns: 0,
            left_to_pc: false,
            followed_ns: 0,
            since_ns: 0,
            wait_ns: FIRST_WAIT_NS,
        }
    }
}

impl OwnRhythm {
    pub fn new() -> Self {
        Self::default()
    }

    /// What [`slower_games`] takes for `keeps_rhythm`, as long as the rule can be used at all.
    pub fn keeps(&self) -> bool {
        !self.left_to_pc
    }

    /// A picture came, with the PC's time of it. `follows` is whether the rule placed it. To be called
    /// for every picture in order, the PC's repeats too.
    pub fn picture(&mut self, source_ns: i64, stream_interval_ns: i64, follows: bool) {
        let step = self
            .last_ns
            .replace(source_ns)
            .map_or(0, |last| source_ns.saturating_sub(last));
        if self.left_to_pc {
            self.since_ns += step.clamp(0, PAUSE_NS);
            if self.since_ns >= self.wait_ns {
                let wait_ns = (2 * self.wait_ns).min(LAST_WAIT_NS);
                *self = Self {
                    last_ns: self.last_ns,
                    wait_ns,
                    ..Self::default()
                };
            }
            return;
        }
        if !(1..=PAUSE_NS).contains(&step) {
            return;
        }
        self.apart_ns = match self.apart_ns {
            0 => step,
            apart => apart + (step - apart) / 16,
        };
        if follows {
            // Not back to 0: a game that hitches every few seconds is followed for a moment each time,
            // and most of it would be evened out by nobody.
            self.since_ns = (self.since_ns - step).max(0);
            self.followed_ns += step;
            if self.followed_ns >= FIRST_WAIT_NS {
                self.wait_ns = FIRST_WAIT_NS;
            }
            return;
        }
        self.followed_ns = 0;
        // The PC repeats at a half, a third and a quarter of the stream's rate. At any other rate it
        // could do nothing for the game either.
        let slower =
            (stream_interval_ns * 7 / 4..=stream_interval_ns * 17 / 4).contains(&self.apart_ns);
        self.since_ns = if slower { self.since_ns + step } else { 0 };
        if self.since_ns >= PATIENCE_NS {
            (self.left_to_pc, self.since_ns) = (true, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source_beat::{BeatPicture, BeatScreen, Hold, SourceBeat};

    #[test]
    fn every_path_and_mode_has_its_answer() {
        use FramePacingMode::*;
        use PicturePath::*;
        use SlowerGames::{Even, Repeat};
        //            Lowest latency, Balanced, frame rate limit, Smoothest.
        for (path, answers) in [
            (Android, [Even, Repeat, Repeat, Repeat]),
            (Windows, [Even, Repeat, Repeat, Repeat]),
            (X11, [Even, Repeat, Repeat, Repeat]),
            (Wayland, [Even, Repeat, Repeat, Repeat]),
            (Kms, [Even, Repeat, Repeat, Repeat]),
            (Apple, [Even, Repeat, Repeat, Repeat]),
        ] {
            for (mode, answer) in [MinLatency, Balanced, CapFps, MaxSmoothness]
                .into_iter()
                .zip(answers)
            {
                assert_eq!(
                    slower_games(path, mode, true, false),
                    answer,
                    "{path:?} {mode:?}"
                );
                for (waits, keeps_rhythm) in [(false, false), (false, true), (true, true)] {
                    assert_eq!(
                        slower_games(path, mode, waits, keeps_rhythm),
                        Even,
                        "{path:?} {mode:?}, waits: {waits}, keeps the rhythm: {keeps_rhythm}"
                    );
                }
            }
        }
    }

    const STREAM_NS: i64 = 16_666_667;

    /// A 60 fps stream to a 60 Hz screen, from the game to the client's answer and back to the PC.
    #[derive(Default)]
    struct Stream {
        beat: SourceBeat,
        own: OwnRhythm,
        at_ns: i64,
        /// When the client changed its answer, and to what.
        answers: Vec<(i64, bool)>,
        kept_ns: i64,
    }

    impl Stream {
        /// Plays pictures `steps` apart in turn for some seconds. `repeats`: the PC fills up a game left to it.
        fn play(&mut self, seconds: i64, steps: &[f64], repeats: bool) -> &mut Self {
            let end = self.at_ns + seconds * 1_000_000_000;
            for step in steps.iter().cycle() {
                if self.at_ns >= end {
                    break;
                }
                let (from, step_ns) = (self.at_ns, (step * 1e6) as i64);
                let between = if repeats && !self.own.keeps() {
                    (step_ns + STREAM_NS / 2) / STREAM_NS - 1
                } else {
                    0
                };
                for repeat in 1..=between {
                    self.picture(from + repeat * STREAM_NS);
                }
                self.picture(from + step_ns);
            }
            self
        }

        fn picture(&mut self, at_ns: i64) {
            let before = self.own.keeps();
            let picture = BeatPicture {
                source_ns: at_ns,
                ready_ns: at_ns + 1_000_008_000_000,
                stream_interval_ns: STREAM_NS,
            };
            let screen = BeatScreen {
                vsync_ns: 1_000_000_000_000,
                interval_ns: STREAM_NS,
                lead_ns: 0,
                taken_ns: 0,
            };
            let follows = self.beat.plan(picture, screen, Hold::Firm).is_some();
            self.own.picture(at_ns, STREAM_NS, follows);
            if follows {
                self.kept_ns += at_ns - self.at_ns;
            }
            self.at_ns = at_ns;
            if self.own.keeps() != before {
                self.answers.push((at_ns, !before));
            }
        }

        /// The answers so far: after how many seconds each came, up to a second more, and what it was.
        fn answered(&self, expected: &[(i64, bool)]) {
            assert_eq!(self.answers.len(), expected.len(), "{:?}", self.answers);
            let mut last = 0;
            for (&(at, keeps), &(after, wanted)) in self.answers.iter().zip(expected) {
                assert_eq!(keeps, wanted, "{:?}", self.answers);
                let waited = (at - last) / 1_000_000;
                assert!(
                    (after * 1000..after * 1000 + 1000).contains(&waited),
                    "{:?}",
                    self.answers
                );
                last = at;
            }
        }
    }

    const EMULATOR: [f64; 3] = [25.0, 41.667, 33.333];
    const HALF: [f64; 1] = [33.333_334];
    const FULL: [f64; 1] = [16.666_667];

    #[test]
    fn an_even_game_stays_with_the_client() {
        // At 15 fps the rule needs the longest to learn a rhythm: 96 pictures are 6.4 s.
        for refreshes in [2.0, 3.0, 4.0] {
            let mut stream = Stream::default();
            stream.play(60, &[refreshes * FULL[0]], true).answered(&[]);
            assert!(
                stream.kept_ns > 53_000_000_000,
                "{refreshes}: {}",
                stream.kept_ns
            );
        }
    }

    #[test]
    fn an_uneven_game_goes_to_the_pc_with_new_tries_further_and_further_apart() {
        let mut stream = Stream::default();
        let mut expected = Vec::new();
        for wait in [30, 60, 120, 240, 240] {
            expected.extend([(10, false), (wait, true)]);
        }
        expected.push((10, false));
        stream.play(800, &EMULATOR, true).answered(&expected);
        assert_eq!(stream.kept_ns, 0);
        assert!(!stream.own.keeps(), "ends with the PC");
    }

    #[test]
    fn a_steady_game_comes_back_after_an_uneven_stretch_and_the_wait_starts_anew() {
        let mut stream = Stream::default();
        stream.play(20, &HALF, true).play(12, &EMULATOR, true);
        stream.answered(&[(30, false)]);
        // Even again at once, but the PC has it until the next try.
        stream.play(98, &HALF, true);
        stream.answered(&[(30, false), (30, true)]);
        assert_eq!(
            stream.own.wait_ns, FIRST_WAIT_NS,
            "followed for long enough"
        );
        assert!(stream.kept_ns > 80_000_000_000, "{}", stream.kept_ns);
    }

    #[test]
    fn a_wait_grows_until_the_rule_followed_for_30_seconds() {
        let mut stream = Stream::default();
        stream.play(41, &EMULATOR, true);
        assert_eq!(stream.own.wait_ns, 2 * FIRST_WAIT_NS);
        stream.play(25, &HALF, true);
        assert!(stream.kept_ns > 15_000_000_000, "{}", stream.kept_ns);
        assert_eq!(stream.own.wait_ns, 2 * FIRST_WAIT_NS);
        stream.play(15, &HALF, true);
        assert_eq!(stream.own.wait_ns, FIRST_WAIT_NS);
    }

    #[test]
    fn full_rate_other_rates_and_pauses_are_no_reason_to_give_up() {
        for (what, steps) in [
            ("full rate", vec![16.0, 17.333]),
            ("45 fps", vec![16.667, 16.667, 33.333]),
            ("10 fps", vec![90.0, 110.0]),
            ("a still picture", vec![1000.0]),
            (
                "9 s of an uneven game between menus",
                [EMULATOR.repeat(90), vec![16.667; 120]].concat(),
            ),
        ] {
            let mut stream = Stream::default();
            stream.play(120, &steps, true);
            assert!(stream.answers.is_empty(), "{what}: {:?}", stream.answers);
        }
    }

    #[test]
    fn a_game_with_a_hitch_every_few_seconds_goes_to_the_pc() {
        for (what, steps) in [
            // The rule finds the rhythm again only shortly before the next one.
            (
                "even, a picture late every 4 s",
                [HALF.repeat(119), vec![50.0]].concat(),
            ),
            (
                "uneven, a longer hitch every 9 s",
                [EMULATOR.repeat(90), vec![300.0]].concat(),
            ),
        ] {
            let mut stream = Stream::default();
            stream.play(40, &steps, true);
            assert!(
                matches!(stream.answers[..], [(at, false)] if at < 25_000_000_000),
                "{what}: {:?}",
                stream.answers
            );
        }
    }

    #[test]
    fn a_pc_that_never_repeats_leaves_the_rule_at_work() {
        // Rubylight before 8.1 doesn't know the answer. The rule goes on by itself, whatever it is.
        let mut stream = Stream::default();
        stream.play(12, &EMULATOR, false).play(20, &HALF, false);
        assert!(!stream.own.keeps());
        assert!(stream.kept_ns > 16_000_000_000, "{}", stream.kept_ns);
    }

    #[test]
    fn times_that_jump_do_no_harm() {
        let mut own = OwnRhythm::new();
        for source_ns in [0, i64::MAX, i64::MIN, -1, 5, 5, i64::MAX, 0] {
            own.picture(source_ns, STREAM_NS, false);
            assert!(own.keeps());
        }
    }
}
