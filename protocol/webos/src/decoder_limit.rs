//! How much picture the TV's decoder takes on the older path (NDL v1, webOS 4 and earlier). The
//! chips of one webOS generation differ, so Nightjar asks the TV: `MRCGetMaxVideoResolution` in
//! LG's media resource calculator, which webOS has had since 4.4, reads the chip's own table of
//! codecs. SS4S, the media library of moonlight-tv, asks the same way
//! (`modules/webos/utils/max_res.c`).
//!
//! An answer raises what a player may choose; what Nightjar chooses by itself on these TVs stays
//! 1080p60 ([`crate::settings::tv_display`]). Without a believable answer 1080p60 is the limit too:
//! LG documents H.264 at 1920x1080 and 60 fps for every model of webOS 4.0 and 4.5.
//!
//! The table speaks of LG's own player, not of a game stream, so above 1080p60 [`PictureWatch`]
//! looks whether the TV really takes and shows pictures. If it doesn't, the stream ends with the
//! reason and the TV gets a smaller picture from then on ([`REFUSED_FILE`]).

use std::ffi::c_int;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use libloading::Library;
use nightjar_core::session::VideoSetup;

use crate::logf;

/// `kVideoH264` of the calculator's `resource_calculator_c.h` (LG, Apache-2.0).
const H264: c_int = 1 << 1;

/// Every time this TV showed no picture in a mode, one `3840x2160@60` per line. The reason may
/// have passed since, such as another app with the decoder, so a mode is ruled out for good only
/// the second time.
const REFUSED_FILE: &str = "decoder-refused.txt";
const RULED_OUT_AFTER: usize = 2;
/// The modes since Nightjar started; each is ruled out at once until it is closed.
static REFUSED: Mutex<Vec<Mode>> = Mutex::new(Vec::new());
/// A large picture stayed black or fell behind at more than [`LARGE_PICTURE_KBPS`] since Nightjar
/// started: a bitrate chosen by hand is held to that figure until it is closed.
static BITRATE_REFUSED: AtomicBool = AtomicBool::new(false);

/// The rate LG documents for 4K H.264 on every 4K model of webOS 4.5 and later, for a table that
/// names no rate.
const UNSTATED_FPS: u32 = 30;

/// The highest bitrate LG documents for 4K H.264 (webOS 4.0 to 6.0).
pub const LARGE_PICTURE_KBPS: u32 = 50_000;

/// A stream only a bitrate chosen by hand can be: a large picture at more than LG documents.
pub fn beyond_documented(picture: Mode, kbps: u32) -> bool {
    picture.above_safe() && kbps > LARGE_PICTURE_KBPS
}

/// What was too much for the TV, so that the next stream asks for less.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Picture(Mode),
    /// More than [`LARGE_PICTURE_KBPS`]: the same picture may do with less.
    Bitrate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// What every TV of the older generation decodes.
pub const SAFE: Mode = Mode {
    width: 1920,
    height: 1080,
    fps: 60,
};

impl Mode {
    fn pixels(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    fn pixel_rate(self) -> u64 {
        self.pixels() * u64::from(self.fps)
    }

    /// Larger or faster than [`SAFE`], so that only the TV's own word speaks for it.
    pub fn above_safe(self) -> bool {
        self.width > SAFE.width || self.height > SAFE.height || self.fps > SAFE.fps
    }

    /// Shrunk into `width` x `height` with its shape kept, in the even sizes encoders need.
    fn shrunk_into(self, width: u32, height: u32) -> Self {
        if self.width <= width && self.height <= height {
            return self;
        }
        let scale = (f64::from(width) / f64::from(self.width.max(1)))
            .min(f64::from(height) / f64::from(self.height.max(1)));
        let even = |v: u32| ((f64::from(v) * scale) as u32 & !1).max(2);
        Self {
            width: even(self.width),
            height: even(self.height),
            ..self
        }
    }

    /// The mode a host's stream has; `None` for a size no stream has.
    pub fn of(setup: &VideoSetup) -> Option<Self> {
        let positive = |v: i32| u32::try_from(v).ok().filter(|&v| v > 0);
        Some(Self {
            width: positive(setup.width)?,
            height: positive(setup.height)?,
            fps: u32::try_from(setup.fps).unwrap_or(0),
        })
    }

    fn parse(line: &str) -> Option<Self> {
        let (size, fps) = line.trim().split_once('@')?;
        let (width, height) = size.split_once('x')?;
        Some(Self {
            width: width.parse().ok()?,
            height: height.parse().ok()?,
            fps: fps.parse().ok()?,
        })
    }
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}@{}", self.width, self.height, self.fps)
    }
}

/// What a TV's decoder takes, never less than [`SAFE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    width: u32,
    height: u32,
    fps: u32,
    /// The table names a rate for its largest picture only; smaller ones may be faster within
    /// the same pixels per second.
    pixel_rate: u64,
    /// For each frame rate up to 60, the pixels of the smallest picture above [`SAFE`] that stayed
    /// black at that rate or a lower one.
    black_from: [u64; SAFE.fps as usize + 1],
    /// The most a bitrate chosen by hand gets above [`SAFE`].
    pub chosen_kbps: u32,
}

impl Limit {
    /// From the TV's answer; a rate of 0 is one the table doesn't name.
    pub fn from_answer(answer: Option<Mode>) -> Self {
        let largest = answer.unwrap_or(SAFE);
        let stated = if largest.fps == 0 {
            UNSTATED_FPS
        } else {
            largest.fps
        };
        let budget = Mode {
            fps: stated,
            ..largest
        };
        Self {
            width: largest.width.max(SAFE.width),
            height: largest.height.max(SAFE.height),
            fps: stated.max(SAFE.fps),
            pixel_rate: budget.pixel_rate().max(SAFE.pixel_rate()),
            black_from: [u64::MAX; SAFE.fps as usize + 1],
            chosen_kbps: u32::MAX,
        }
    }

    /// Without the modes the TV showed no picture in, nor any above [`SAFE`] that has at least their
    /// pixels and frame rate: 4K30 may do where 1440p60 stays black. A refusal above 60 fps
    /// speaks against the frame rate alone.
    fn without(mut self, refused: &[Mode]) -> Self {
        for mode in refused.iter().filter(|mode| mode.above_safe()) {
            if mode.fps > SAFE.fps {
                self.fps = SAFE.fps;
            } else {
                for black_from in &mut self.black_from[mode.fps as usize..] {
                    *black_from = mode.pixels().min(*black_from);
                }
            }
        }
        self
    }

    /// With a bitrate chosen by hand held to LG's figure, once more than that was too much.
    fn with_bitrate_refused(mut self, refused: bool) -> Self {
        if refused {
            self.chosen_kbps = LARGE_PICTURE_KBPS;
        }
        self
    }

    /// Whether the decoder has the speed for `mode`, whose size and rate are within the limit.
    fn keeps_up_with(&self, mode: Mode) -> bool {
        let black_from = self.black_from[mode.fps.min(SAFE.fps) as usize];
        !mode.above_safe() || (mode.pixel_rate() <= self.pixel_rate && mode.pixels() < black_from)
    }

    /// Whether the decoder takes this picture size at all.
    pub fn holds(&self, picture: Mode) -> bool {
        picture.width <= self.width && picture.height <= self.height
    }

    /// The mode to stream for what was asked. Where the decoder can't have both, the picture gets
    /// smaller and the frame rate stays.
    pub fn fit(&self, asked: Mode) -> Mode {
        let asked = Mode {
            fps: asked.fps.min(self.fps),
            ..asked
        };
        for (width, height) in [(self.width, self.height), (2560, 1440)] {
            let mode = asked.shrunk_into(width.min(self.width), height.min(self.height));
            if self.keeps_up_with(mode) {
                return mode;
            }
        }
        let mut mode = asked.shrunk_into(SAFE.width, SAFE.height);
        if !self.keeps_up_with(mode) {
            mode.fps = mode.fps.min(SAFE.fps);
        }
        mode
    }
}

/// The answer in what the call wrote. Its return value is only logged: SS4S reads 0 as success of
/// a function it declares `bool`, and a call that fails writes nothing.
fn believable(width: c_int, height: c_int, fps: c_int) -> Option<Mode> {
    let within = |v: c_int, least: u32, most: u32| {
        u32::try_from(v).ok().filter(|v| (least..=most).contains(v))
    };
    Some(Mode {
        width: within(width, 640, 8192)?,
        height: within(height, 480, 4608)?,
        fps: within(fps, 0, 240)?,
    })
}

type GetMaxVideoResolution =
    unsafe extern "C" fn(c_int, *mut c_int, *mut c_int, *mut c_int) -> c_int;

fn calculator() -> Result<GetMaxVideoResolution, String> {
    static OPENED: OnceLock<Result<(GetMaxVideoResolution, Library), String>> = OnceLock::new();
    OPENED
        .get_or_init(|| {
            // SAFETY: loading LG's calculator runs only its initialisers; the library stays loaded.
            let lib = unsafe { Library::new("libmedia-resource-calculator.so.1") }
                .map_err(|e| e.to_string())?;
            // SAFETY: the export with the signature SS4S calls it with on webOS 4 and later.
            let get = *unsafe { lib.get::<GetMaxVideoResolution>(b"MRCGetMaxVideoResolution\0") }
                .map_err(|e| e.to_string())?;
            Ok((get, lib))
        })
        .as_ref()
        .map(|(get, _)| *get)
        .map_err(Clone::clone)
}

fn ask() -> Option<Mode> {
    let get = calculator()
        .inspect_err(|e| logf!("decoder: the TV can't be asked for its limit: {e}"))
        .ok()?;
    let (mut width, mut height, mut fps) = (-1, -1, -1);
    // SAFETY: three writable ints; called from the main thread only, as the calculator sets
    // itself up without a lock.
    let rc = unsafe { get(H264, &mut width, &mut height, &mut fps) };
    let answer = believable(width, height, fps);
    logf!(
        "decoder: the TV's H.264 limit is {width}x{height}@{fps} (rc={rc}){}",
        if answer.is_some() { "" } else { ", not used" }
    );
    answer
}

static H264_LIMIT: OnceLock<Limit> = OnceLock::new();

/// Asks a TV on the older path once, at the start, and logs its answer. Newer TVs aren't asked:
/// nothing there depends on it, and they needn't load one more of LG's libraries.
pub fn ask_the_tv() {
    H264_LIMIT.get_or_init(|| Limit::from_answer(ask()));
}

/// What a stream on the older path may use now. Without a way to see whether pictures appear
/// nothing above [`SAFE`] is tried.
pub fn older_path(tells_shown_pictures: bool) -> Limit {
    let answered = H264_LIMIT.get().copied().filter(|_| tells_shown_pictures);
    answered
        .unwrap_or_else(|| Limit::from_answer(None))
        .without(&refused_in(&crate::paths::data_dir()))
        .without(&REFUSED.lock().unwrap_or_else(PoisonError::into_inner))
        .with_bitrate_refused(BITRATE_REFUSED.load(Ordering::Relaxed))
}

fn refused_in(dir: &Path) -> Vec<Mode> {
    let text = std::fs::read_to_string(dir.join(REFUSED_FILE)).unwrap_or_default();
    let mut modes: Vec<Mode> = text.lines().filter_map(Mode::parse).collect();
    let all = modes.clone();
    modes.retain(|mode| all.iter().filter(|other| *other == mode).count() >= RULED_OUT_AFTER);
    modes
}

/// Remembers what was too much for the TV. A bitrate says nothing about the picture's size, so it
/// never gets into [`REFUSED_FILE`].
pub fn refuse(refused: Refused) {
    let mode = match refused {
        Refused::Picture(mode) => mode,
        Refused::Bitrate => {
            logf!(
                "decoder: large pictures get at most {LARGE_PICTURE_KBPS} kbps until Nightjar is closed"
            );
            return BITRATE_REFUSED.store(true, Ordering::Relaxed);
        }
    };
    REFUSED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(mode);
    if let Err(e) = refuse_in(&crate::paths::data_dir(), mode) {
        logf!("decoder: {REFUSED_FILE} could not be written: {e}");
    }
}

fn refuse_in(dir: &Path, mode: Mode) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(REFUSED_FILE))?;
    file.write_all(format!("{mode}\n").as_bytes())
}

/// Pictures the TV was given over this long without showing one: the screen is black. A decoder's
/// start takes well under a second.
const NO_PICTURE_US: u64 = 5_000_000;
/// A still desktop sends few pictures; too few to judge by.
const ENOUGH_PICTURES: u32 = 30;

/// What a picture given to the TV says about its screen.
#[derive(Debug, PartialEq, Eq)]
pub enum Screen {
    /// Nothing new, or too early to tell.
    Unchanged,
    /// The TV has reported a picture, so many microseconds after it was given the first one.
    Lit(u64),
    /// It has stayed black for too long.
    Black,
}

/// Whether the TV shows the pictures it is given.
#[derive(Default)]
pub struct PictureWatch {
    since_us: Option<u64>,
    given: u32,
    any_taken: bool,
    settled: bool,
}

impl PictureWatch {
    /// The TV was given a picture at `now_us` and took or refused it. `shows` says whether it has
    /// reported one yet, `None` where it can't: then every picture it takes counts as shown.
    pub fn given(&mut self, taken: bool, shows: Option<bool>, now_us: u64) -> Screen {
        if self.settled {
            return Screen::Unchanged;
        }
        self.any_taken |= taken;
        self.given = self.given.saturating_add(1);
        let waited = now_us.saturating_sub(*self.since_us.get_or_insert(now_us));
        if self.any_taken && shows != Some(false) {
            self.settled = true;
            return shows.map_or(Screen::Unchanged, |_| Screen::Lit(waited));
        }
        let enough = !self.any_taken || self.given >= ENOUGH_PICTURES;
        if enough && waited >= NO_PICTURE_US {
            Screen::Black
        } else {
            Screen::Unchanged
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(width: u32, height: u32, fps: u32) -> Mode {
        Mode { width, height, fps }
    }

    fn fitted(limit: Limit, width: u32, height: u32, fps: u32) -> (u32, u32, u32) {
        let fitted = limit.fit(mode(width, height, fps));
        assert_eq!(limit.fit(fitted), fitted, "a second pass changes nothing");
        (fitted.width, fitted.height, fitted.fps)
    }

    /// LG's documents for H.264 (webostv.developer.lge.com, "AV Format on webOS TV 4.0" and
    /// "4.5"), as the TV's table gives them.
    #[test]
    fn every_documented_tv_gets_what_its_decoder_takes() {
        // Full HD models: 1920x1080@60.
        let full_hd = Limit::from_answer(Some(mode(1920, 1080, 60)));
        assert_eq!(fitted(full_hd, 3840, 2160, 60), (1920, 1080, 60));
        assert_eq!(fitted(full_hd, 1920, 1080, 120), (1920, 1080, 60));
        // 4K models of webOS 4.0, and some of 4.5: 3840x2160@60.
        let uhd60 = Limit::from_answer(Some(mode(3840, 2160, 60)));
        assert_eq!(fitted(uhd60, 3840, 2160, 60), (3840, 2160, 60));
        assert_eq!(fitted(uhd60, 3840, 2160, 120), (3840, 2160, 60));
        assert_eq!(fitted(uhd60, 7680, 4320, 60), (3840, 2160, 60));
        // The other 4K models of webOS 4.5: 3840x2160@30. 60 fps stays, the picture shrinks.
        let uhd30 = Limit::from_answer(Some(mode(3840, 2160, 30)));
        assert_eq!(fitted(uhd30, 3840, 2160, 30), (3840, 2160, 30));
        assert_eq!(fitted(uhd30, 3840, 2160, 60), (2560, 1440, 60));
        assert_eq!(fitted(uhd30, 1920, 1080, 60), (1920, 1080, 60));
        // LG's tables also know 4096 wide pictures, and rows without a rate.
        let wide = Limit::from_answer(Some(mode(4096, 2160, 0)));
        assert_eq!(fitted(wide, 3840, 2160, 60), (2560, 1440, 60));
        assert_eq!(fitted(wide, 3840, 2160, 30), (3840, 2160, 30));
        // A largest picture that is slow says little about the ones below it.
        let slow = Limit::from_answer(Some(mode(4096, 2304, 15)));
        assert_eq!(fitted(slow, 3840, 2160, 60), (1920, 1080, 60));
    }

    #[test]
    fn a_tv_without_an_answer_keeps_1080p60() {
        let silent = Limit::from_answer(None);
        for asked in [(3840, 2160, 60), (3840, 2160, 30), (2560, 1440, 60)] {
            let (width, height, fps) = fitted(silent, asked.0, asked.1, asked.2);
            assert_eq!((width, height, fps), (1920, 1080, asked.2));
        }
        assert_eq!(fitted(silent, 1920, 1080, 120), (1920, 1080, 60));
        // Smaller pictures stay as they are, ultrawide ones keep their shape in even sizes.
        assert_eq!(fitted(silent, 1280, 720, 30), (1280, 720, 30));
        assert_eq!(fitted(silent, 3440, 1440, 60), (1920, 802, 60));
        assert!(silent.holds(SAFE) && !silent.holds(mode(2560, 1080, 60)));
        // An answer below what LG documents for every model doesn't lower it.
        assert_eq!(Limit::from_answer(Some(mode(1280, 720, 30))), silent);
    }

    #[test]
    fn only_a_believable_answer_counts() {
        assert_eq!(believable(3840, 2160, 60), Some(mode(3840, 2160, 60)));
        assert_eq!(believable(4096, 2304, 0), Some(mode(4096, 2304, 0)));
        // Nothing written, half written, and numbers no decoder has.
        for (width, height, fps) in [
            (-1, -1, -1),
            (3840, -1, -1),
            (0, 0, 0),
            (3840, 2160, 1000),
            (0x3FFF_FFFF, 2160, 60),
        ] {
            assert_eq!(believable(width, height, fps), None);
        }
    }

    #[test]
    fn a_mode_without_a_picture_twice_is_not_tried_again() {
        let dir = std::env::temp_dir().join(format!("nightjar-refused-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        let uhd60 = Limit::from_answer(Some(mode(3840, 2160, 60)));
        assert_eq!(uhd60.without(&refused_in(&dir)), uhd60);
        // Once may have been another app's doing.
        refuse_in(&dir, mode(3840, 2160, 60)).expect("written");
        refuse_in(&dir, mode(2560, 1440, 60)).expect("written");
        assert_eq!(uhd60.without(&refused_in(&dir)), uhd60);
        refuse_in(&dir, mode(3840, 2160, 60)).expect("written");
        let left = uhd60.without(&refused_in(&dir));
        assert_eq!(fitted(left, 3840, 2160, 60), (2560, 1440, 60));
        assert_eq!(fitted(left, 3840, 2160, 30), (3840, 2160, 30));
        refuse_in(&dir, mode(2560, 1440, 60)).expect("written");
        let left = uhd60.without(&refused_in(&dir));
        assert_eq!(fitted(left, 3840, 2160, 60), (1920, 1080, 60));
        assert_eq!(
            std::fs::read_to_string(dir.join(REFUSED_FILE)).expect("read"),
            "3840x2160@60\n2560x1440@60\n3840x2160@60\n2560x1440@60\n"
        );
        // 1080p60 can't be lost, whatever the file says.
        let junk = "junk\n1920x1080@60\n1x\n@\n".repeat(2);
        std::fs::write(dir.join(REFUSED_FILE), junk).expect("written");
        assert_eq!(uhd60.without(&refused_in(&dir)), uhd60);
        std::fs::remove_dir_all(&dir).expect("removed");
    }

    /// Whatever somebody chose, starting again after each black picture ends at 1080p60 or below.
    #[test]
    fn a_tv_that_shows_nothing_large_soon_gets_a_picture_every_tv_shows() {
        let answers = [
            Some(mode(3840, 2160, 60)),
            Some(mode(3840, 2160, 30)),
            Some(mode(4096, 2304, 0)),
            Some(mode(3840, 2160, 120)),
            Some(mode(1920, 1080, 120)),
            Some(mode(2560, 1440, 60)),
            None,
        ];
        let sizes = [
            (7680, 4320),
            (3840, 2160),
            (3840, 1600),
            (3440, 1440),
            (2560, 1440),
            (2560, 1080),
            (1920, 1200),
            (1080, 1920),
            (1920, 1080),
            (1280, 720),
        ];
        for answer in answers {
            for (width, height) in sizes {
                for fps in [24, 30, 60, 90, 120] {
                    let asked = mode(width, height, fps);
                    let mut refused = Vec::new();
                    loop {
                        let limit = Limit::from_answer(answer).without(&refused);
                        let next = limit.fit(asked);
                        assert_eq!(limit.fit(next), next, "a second pass changes nothing");
                        if !next.above_safe() {
                            break;
                        }
                        assert!(!refused.contains(&next), "{next} again after {refused:?}");
                        refused.push(next);
                        assert!(refused.len() <= 3, "{asked} with {answer:?}: {refused:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_bitrate_that_was_too_much_leaves_the_picture_alone() {
        let uhd60 = Limit::from_answer(Some(mode(3840, 2160, 60)));
        assert_eq!(uhd60.chosen_kbps, u32::MAX);
        let held = uhd60.with_bitrate_refused(true);
        assert_eq!(held.chosen_kbps, LARGE_PICTURE_KBPS);
        assert_eq!(held.fit(mode(3840, 2160, 60)), mode(3840, 2160, 60));
        assert_eq!(uhd60.with_bitrate_refused(false), uhd60);

        assert!(beyond_documented(mode(3840, 2160, 60), 50_001));
        assert!(!beyond_documented(mode(3840, 2160, 60), 50_000));
        assert!(!beyond_documented(mode(1920, 1080, 60), 200_000));
    }

    #[test]
    fn a_refused_mode_rules_out_what_is_as_demanding_and_nothing_else() {
        let uhd60 = Limit::from_answer(Some(mode(3840, 2160, 60)));
        let slow = uhd60.without(&[mode(2560, 1440, 30)]);
        assert_eq!(fitted(slow, 2560, 1440, 30), (1920, 1080, 30));
        assert_eq!(fitted(slow, 3840, 2160, 30), (1920, 1080, 30));
        assert_eq!(fitted(slow, 3840, 2160, 24), (3840, 2160, 24));
        assert_eq!(fitted(slow, 1920, 1080, 60), (1920, 1080, 60));
        // The one large mode this TV names stays, whatever happened to a faster, smaller one.
        let uhd30 = Limit::from_answer(Some(mode(3840, 2160, 30)));
        let uhd30 = uhd30.without(&[mode(2560, 1440, 60)]);
        assert_eq!(fitted(uhd30, 3840, 2160, 30), (3840, 2160, 30));
        assert_eq!(fitted(uhd30, 3840, 2160, 60), (1920, 1080, 60));
        // Black at 120 fps: the size may still do at 60.
        let fast = Limit::from_answer(Some(mode(3840, 2160, 120)));
        let fast = fast.without(&[mode(1920, 1080, 120)]);
        assert_eq!(fitted(fast, 1920, 1080, 120), (1920, 1080, 60));
        assert_eq!(fitted(fast, 3840, 2160, 60), (3840, 2160, 60));
    }

    #[test]
    fn a_black_screen_is_noticed_and_a_slow_start_is_not() {
        let at = |frame: u64| 1_000 + frame * 16_667;
        let mut black = PictureWatch::default();
        for frame in 0..300 {
            assert_eq!(black.given(true, Some(false), at(frame)), Screen::Unchanged);
        }
        assert_eq!(black.given(true, Some(false), at(301)), Screen::Black);
        // The first picture after a second settles it for the whole stream.
        let mut slow = PictureWatch::default();
        for frame in 0..60 {
            assert_eq!(slow.given(true, Some(false), at(frame)), Screen::Unchanged);
        }
        assert_eq!(
            slow.given(true, Some(true), at(60)),
            Screen::Lit(60 * 16_667)
        );
        for frame in 61..2_000 {
            assert_eq!(slow.given(false, Some(false), at(frame)), Screen::Unchanged);
        }
        // Few pictures of a still desktop prove nothing yet.
        let mut still = PictureWatch::default();
        for second in 0..29 {
            let now = second * 1_000_000;
            assert_eq!(still.given(true, Some(false), now), Screen::Unchanged);
        }
        assert_eq!(still.given(true, Some(false), 29_000_000), Screen::Black);
    }

    #[test]
    fn a_tv_that_refuses_every_picture_has_a_black_screen_too() {
        // Whether it could report a picture or not.
        for shows in [Some(false), None] {
            let mut watch = PictureWatch::default();
            assert_eq!(watch.given(false, shows, 0), Screen::Unchanged);
            assert_eq!(watch.given(false, shows, 4_900_000), Screen::Unchanged);
            assert_eq!(watch.given(false, shows, 5_000_000), Screen::Black);
        }
        // One it takes counts where nothing can be reported, and says nothing where it can.
        let mut silent = PictureWatch::default();
        assert_eq!(silent.given(false, None, 0), Screen::Unchanged);
        assert_eq!(silent.given(true, None, 4_000_000), Screen::Unchanged);
        assert_eq!(silent.given(false, None, 9_000_000), Screen::Unchanged);
        let mut one_taken = PictureWatch::default();
        assert_eq!(one_taken.given(true, Some(false), 0), Screen::Unchanged);
        for picture in 1..29 {
            let now = 5_000_000 + picture;
            assert_eq!(one_taken.given(false, Some(false), now), Screen::Unchanged);
        }
        assert_eq!(
            one_taken.given(false, Some(false), 6_000_000),
            Screen::Black
        );
    }
}
