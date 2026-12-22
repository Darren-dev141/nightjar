//! Decodes the first pictures of a bundled clip with a native decoder before a stream relies on
//! it, once for each device and codec. A driver can accept a codec and still get it wrong, and
//! then the user would be the first to see it; such a device stays with FFmpeg. The check runs on
//! a thread of its own, which a launch starts while it connects.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use nightjar_core::session;

use crate::latency_bench::{AV1_CLIP, H264_CLIP, HEVC_CLIP};
use crate::native_decode::Codec;

/// How long a stream's start waits for the answer, which takes about a tenth of a second. A driver
/// that hangs in the check must not keep the stream from starting: FFmpeg takes it then.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 60 } else { 2 });

/// A key frame and pictures that each predict from the one before, so the last one is right only
/// if all are.
const PICTURES: usize = 6;

/// The visible size of the clips.
pub(super) const SIZE: (usize, usize) = (1920, 1080);

/// The clip of `codec`, and what its picture number `PICTURES` hashes to as tight NV12.
pub(super) fn clip_of(codec: Codec) -> (&'static [u8], u64) {
    match codec {
        Codec::H264 => (H264_CLIP, 0x8ef9_a370_b126_2221),
        Codec::Hevc => (HEVC_CLIP, 0xd552_2ab7_8189_6ada),
        Codec::Av1 => (AV1_CLIP, 0xe2cc_2e45_8f31_11c8),
    }
}

/// FNV-1a.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// A native decoder by its name, the render node it decodes on and the codec.
pub(super) type Key = (&'static str, Option<u32>, Codec);

/// The answers so far, none for a check that is still running.
type Answers = Vec<(Key, Option<Result<(), String>>)>;

static ANSWERS: Mutex<Answers> = Mutex::new(Vec::new());
static ANSWERED: Condvar = Condvar::new();

fn answers() -> MutexGuard<'static, Answers> {
    ANSWERS.lock().unwrap_or_else(|error| error.into_inner())
}

/// What a stream said of the decoder in the meantime ([`refuse`]) stands.
fn settle(key: Key, answer: Result<(), String>) {
    if let Some((_, open)) = answers().iter_mut().find(|(asked, _)| *asked == key) {
        open.get_or_insert(answer);
    }
    ANSWERED.notify_all();
}

/// Takes back what the check said of `key`'s decoder: a stream had to leave it because of `reason`.
pub(super) fn refuse(key: Key, reason: &str) {
    let answer = Some(Err(format!("a stream had to leave it: {reason}")));
    let mut answers = answers();
    match answers.iter_mut().find(|(asked, _)| *asked == key) {
        Some((_, known)) => *known = answer,
        None => answers.push((key, answer)),
    }
}

/// Starts the check of `key`'s decoder in the background, unless it has been started before.
/// `decode` takes the clip's first access units and returns the last picture's [`SIZE`] as tight
/// NV12.
pub(super) fn start(
    key: Key,
    decode: impl FnOnce(&[Vec<u8>]) -> Result<Vec<u8>, String> + Send + 'static,
) {
    {
        let mut answers = answers();
        if answers.iter().any(|(asked, _)| *asked == key) {
            return;
        }
        answers.push((key, None));
    }
    let thread = std::thread::Builder::new().name("decoder-check".into());
    if let Err(error) = thread.spawn(move || settle(key, check(key, decode))) {
        settle(key, Err(format!("no thread for the check: {error}")));
    }
}

/// Whether `key`'s decoder gets the clip right, or why not. Waits `patience` for a check that is
/// running.
fn answer(key: Key, patience: Duration) -> Result<(), String> {
    let known = |answers: &Answers| {
        let known = answers.iter().find(|(asked, _)| *asked == key);
        known.and_then(|(_, answer)| answer.clone())
    };
    let (answers, _) = ANSWERED
        .wait_timeout_while(answers(), patience, |answers| known(answers).is_none())
        .unwrap_or_else(|error| error.into_inner());
    known(&answers).unwrap_or_else(|| {
        let (label, _, codec) = key;
        eprintln!("nightjar: {label}: FFmpeg decodes {codec:?} here, the check has not ended yet");
        Err("the driver has not answered yet".into())
    })
}

/// [`start`] and its answer. Streams after the first get the same one.
pub(super) fn passed(
    key: Key,
    decode: impl FnOnce(&[Vec<u8>]) -> Result<Vec<u8>, String> + Send + 'static,
) -> Result<(), String> {
    start(key, decode);
    answer(key, PATIENCE)
}

fn check(
    (label, _, codec): Key,
    decode: impl FnOnce(&[Vec<u8>]) -> Result<Vec<u8>, String>,
) -> Result<(), String> {
    let started = session::now_us();
    let (clip, expected) = clip_of(codec);
    let outcome = crate::mp4::read(clip)
        .and_then(|clip| decode(&clip.samples[..PICTURES]))
        .and_then(|picture| {
            if hash(&picture) == expected {
                Ok(())
            } else {
                Err("it decoded a wrong picture".to_owned())
            }
        });
    match &outcome {
        Ok(()) => eprintln!(
            "nightjar: {label}: decodes {codec:?} right, checked in {} ms",
            (session::now_us() - started) / 1000
        ),
        Err(why) => {
            eprintln!("nightjar: {label}: FFmpeg decodes {codec:?} here, the check failed: {why}");
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{self, Hardware, Received, VideoDecoder};

    /// The last of `samples` as FFmpeg's software decoder has it.
    fn software(codec: media::Codec, samples: &[Vec<u8>]) -> Vec<u8> {
        let mut decoder = VideoDecoder::open(codec, Hardware::None, 1, false).unwrap();
        let mut nv12 = Vec::new();
        for sample in samples.iter().map(Some).chain([None]) {
            let status = match sample {
                Some(sample) => decoder.send(sample, 0),
                None => decoder.drain(),
            };
            assert_eq!(status, 0);
            while let Received::Frame(picture) = decoder.receive() {
                let info = picture.info();
                assert_eq!(info.kind, media::FRAME_YUV420P);
                // SAFETY: a software picture's planes are its own memory, `linesize` bytes a row.
                let row = |plane: usize, row: usize, width: usize| unsafe {
                    let start = info.data[plane].add(row * info.linesize[plane] as usize);
                    std::slice::from_raw_parts(start, width)
                };
                nv12.clear();
                for y in 0..SIZE.1 {
                    nv12.extend_from_slice(row(0, y, SIZE.0));
                }
                for y in 0..SIZE.1 / 2 {
                    for (&cb, &cr) in row(1, y, SIZE.0 / 2).iter().zip(row(2, y, SIZE.0 / 2)) {
                        nv12.extend([cb, cr]);
                    }
                }
            }
        }
        nv12
    }

    #[test]
    fn the_check_expects_what_software_decodes_and_nothing_else() {
        for (codec, ffmpeg) in [
            (Codec::H264, media::Codec::H264),
            (Codec::Hevc, media::Codec::Hevc),
            (Codec::Av1, media::Codec::Av1),
        ] {
            let right = move |samples: &[Vec<u8>]| Ok(software(ffmpeg, samples));
            let key = ("software", None, codec);
            assert_eq!(passed(key, right), Ok(()), "{codec:?}");
            let wrong = move |samples: &[Vec<u8>]| {
                let mut picture = software(ffmpeg, samples);
                picture[0] ^= 1;
                Ok(picture)
            };
            let key = ("one wrong sample", None, codec);
            assert!(passed(key, wrong).is_err());
            // The first answer stands.
            assert!(passed(key, right).is_err());
            let none = passed(("none", None, codec), |_| Err("no device".into()));
            assert_eq!(none, Err("no device".into()));
        }
    }

    #[test]
    fn a_decoder_a_stream_had_to_leave_stays_out() {
        let key = ("left", None, Codec::Hevc);
        let right = |samples: &[Vec<u8>]| Ok(software(media::Codec::Hevc, samples));
        assert_eq!(passed(key, right), Ok(()));
        refuse(key, "it kept failing frames");
        let why = passed(key, right).unwrap_err();
        assert!(why.contains("it kept failing frames"), "{why}");
        // Another codec of the device is not touched, and one never checked can be refused.
        refuse(("left", None, Codec::Av1), "no picture");
        assert!(passed(("left", None, Codec::Av1), right).is_err());
    }

    #[test]
    fn a_stream_does_not_wait_for_a_driver_that_hangs() {
        let key = ("slow", None, Codec::H264);
        let (go, wait) = std::sync::mpsc::channel::<()>();
        start(key, move |_| {
            wait.recv().unwrap();
            Err("an answer after all".into())
        });
        let early = answer(key, Duration::from_millis(10));
        assert_eq!(early, Err("the driver has not answered yet".into()));
        go.send(()).unwrap();
        let late = answer(key, PATIENCE);
        assert_eq!(late, Err("an answer after all".into()));
    }
}
