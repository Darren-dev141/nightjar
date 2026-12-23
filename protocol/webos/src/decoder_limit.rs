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
//! looks whether the TV really shows pictures. If it doesn't, the stream ends with the reason and
//! the TV gets a smaller picture from then on ([`REFUSED_FILE`]).

use std::ffi::c_int;
use std::path::Path;
use std::sync::OnceLock;

use libloading::Library;
use nightjar_core::session::VideoSetup;

use crate::logf;

/// `kVideoH264` and `kVideoH265` of the calculator's `resource_calculator_c.h` (LG, Apache-2.0).
const H264: c_int = 1 << 1;
const H265: c_int = 1 << 2;

/// The modes this TV showed no picture in, one `3840x2160@60` per line.
const REFUSED_FILE: &str = "decoder-refused.txt";

/// The rate LG documents for 4K H.264 on every 4K model of webOS 4.5 and later, for a table that
/// names no rate.
const UNSTATED_FPS: u32 = 30;

/// The highest bitrate LG documents for 4K H.264 (webOS 4.0 to 6.0).
pub const LARGE_PICTURE_KBPS: u32 = 50_000;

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
    fn pixel_rate(self) -> u64 {
        u64::from(self.width) * u64::from(self.height) * u64::from(self.fps)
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
        }
    }

    /// Without the modes the TV showed no picture in, nor anything as demanding.
    fn without(mut self, refused: &[Mode]) -> Self {
        for mode in refused.iter().filter(|mode| mode.above_safe()) {
            let below = mode.pixel_rate().saturating_sub(1);
            self.pixel_rate = self.pixel_rate.min(below).max(SAFE.pixel_rate());
        }
        self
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
            if mode.pixel_rate() <= self.pixel_rate {
                return mode;
            }
        }
        let mut mode = asked.shrunk_into(SAFE.width, SAFE.height);
        if mode.pixel_rate() > self.pixel_rate {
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

fn ask(name: &str, codec: c_int) -> Option<Mode> {
    let get = calculator()
        .inspect_err(|e| logf!("decoder: the TV can't be asked for its limit: {e}"))
        .ok()?;
    let (mut width, mut height, mut fps) = (-1, -1, -1);
    // SAFETY: three writable ints; called from the main thread only, as the calculator sets
    // itself up without a lock.
    let rc = unsafe { get(codec, &mut width, &mut height, &mut fps) };
    let answer = believable(width, height, fps);
    logf!(
        "decoder: the TV's {name} limit is {width}x{height}@{fps} (rc={rc}){}",
        if answer.is_some() { "" } else { ", not used" }
    );
    answer
}

static H264_LIMIT: OnceLock<Limit> = OnceLock::new();

/// Asks the TV once, at the start, and logs its answers. Newer TVs are asked for the log alone.
pub fn ask_the_tv() {
    H264_LIMIT.get_or_init(|| Limit::from_answer(ask("H.264", H264)));
    ask("HEVC", H265);
}

/// What a stream on the older path may use now. Without a way to see whether pictures appear
/// nothing above [`SAFE`] is tried.
pub fn older_path(tells_shown_pictures: bool) -> Limit {
    let answered = H264_LIMIT.get().copied().filter(|_| tells_shown_pictures);
    answered
        .unwrap_or_else(|| Limit::from_answer(None))
        .without(&refused_in(&crate::paths::data_dir()))
}

fn refused_in(dir: &Path) -> Vec<Mode> {
    std::fs::read_to_string(dir.join(REFUSED_FILE))
        .map(|text| text.lines().filter_map(Mode::parse).collect())
        .unwrap_or_default()
}

/// Remembers that the TV showed no picture in `mode`.
pub fn refuse(mode: Mode) {
    if let Err(e) = refuse_in(&crate::paths::data_dir(), mode) {
        logf!("decoder: {REFUSED_FILE} could not be written: {e}");
    }
}

fn refuse_in(dir: &Path, mode: Mode) -> std::io::Result<()> {
    let mut modes = refused_in(dir);
    if !modes.contains(&mode) {
        modes.push(mode);
    }
    let text: String = modes.iter().map(|mode| format!("{mode}\n")).collect();
    std::fs::write(dir.join(REFUSED_FILE), text)
}

/// Pictures the TV took over this long without showing one: the screen is black. A decoder's
/// start takes well under a second.
const NO_PICTURE_US: u64 = 5_000_000;
/// A still desktop sends few pictures; too few to judge by.
const ENOUGH_PICTURES: u32 = 30;

/// Whether the TV shows the pictures it takes.
#[derive(Default)]
pub struct PictureWatch {
    since_us: Option<u64>,
    taken: u32,
    seen: bool,
}

impl PictureWatch {
    /// The TV took a picture at `now_us`; `shows` says whether it has shown one yet. True once
    /// the screen has stayed black for too long.
    pub fn stays_black(&mut self, shows: bool, now_us: u64) -> bool {
        self.seen |= shows;
        if self.seen {
            return false;
        }
        self.taken = self.taken.saturating_add(1);
        let since = *self.since_us.get_or_insert(now_us);
        self.taken >= ENOUGH_PICTURES && now_us.saturating_sub(since) >= NO_PICTURE_US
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
    fn a_mode_without_a_picture_is_not_tried_again() {
        let dir = std::env::temp_dir().join(format!("nightjar-refused-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        let uhd60 = Limit::from_answer(Some(mode(3840, 2160, 60)));
        assert_eq!(uhd60.without(&refused_in(&dir)), uhd60);
        refuse_in(&dir, mode(3840, 2160, 60)).expect("written");
        let left = uhd60.without(&refused_in(&dir));
        assert_eq!(fitted(left, 3840, 2160, 60), (2560, 1440, 60));
        assert_eq!(fitted(left, 3840, 2160, 30), (3840, 2160, 30));
        refuse_in(&dir, mode(2560, 1440, 60)).expect("written");
        refuse_in(&dir, mode(2560, 1440, 60)).expect("written");
        let left = uhd60.without(&refused_in(&dir));
        assert_eq!(fitted(left, 3840, 2160, 60), (1920, 1080, 60));
        assert_eq!(
            std::fs::read_to_string(dir.join(REFUSED_FILE)).expect("read"),
            "3840x2160@60\n2560x1440@60\n"
        );
        // 1080p60 can't be lost, whatever the file says.
        std::fs::write(dir.join(REFUSED_FILE), "junk\n1920x1080@60\n1x\n@\n").expect("written");
        assert_eq!(uhd60.without(&refused_in(&dir)), uhd60);
        std::fs::remove_dir_all(&dir).expect("removed");
    }

    #[test]
    fn a_black_screen_is_noticed_and_a_slow_start_is_not() {
        let mut black = PictureWatch::default();
        let at = |frame: u64| 1_000 + frame * 16_667;
        assert!((0..300).all(|frame| !black.stays_black(false, at(frame))));
        assert!(black.stays_black(false, at(301)));
        // The first picture after a second settles it for the whole stream.
        let mut slow = PictureWatch::default();
        assert!((0..60).all(|frame| !slow.stays_black(false, at(frame))));
        assert!(!slow.stays_black(true, at(60)));
        assert!((61..2_000).all(|frame| !slow.stays_black(false, at(frame))));
        // Few pictures of a still desktop prove nothing yet.
        let mut still = PictureWatch::default();
        assert!((0..29).all(|frame| !still.stays_black(false, frame * 1_000_000)));
        assert!(still.stays_black(false, 29_000_000));
    }
}
