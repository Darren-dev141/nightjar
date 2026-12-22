//! Decodes the first pictures of a bundled clip with a native decoder before a stream relies on
//! it, once for each device and codec. A driver can accept a codec and still get it wrong, and
//! then the user would be the first to see it; such a device stays with FFmpeg.

use std::sync::Mutex;

use nightjar_core::session;

use crate::latency_bench::{AV1_CLIP, H264_CLIP, HEVC_CLIP};
use crate::native_decode::Codec;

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

/// Whether the native decoder `label` gets `codec` right on `device`, or why not. `decode` takes
/// the clip's first access units and returns the last picture's [`SIZE`] as tight NV12. Asked
/// once: the streams after the first get the same answer.
pub(super) fn passed(
    label: &'static str,
    device: Option<u32>,
    codec: Codec,
    decode: impl FnOnce(&[Vec<u8>]) -> Result<Vec<u8>, String>,
) -> Result<(), String> {
    type Known = Vec<((&'static str, Option<u32>, Codec), Result<(), String>)>;
    static KNOWN: Mutex<Known> = Mutex::new(Vec::new());
    let mut known = KNOWN.lock().unwrap_or_else(|error| error.into_inner());
    let key = (label, device, codec);
    if let Some((_, outcome)) = known.iter().find(|(asked, _)| *asked == key) {
        return outcome.clone();
    }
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
    known.push((key, outcome.clone()));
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
            let right = |samples: &[Vec<u8>]| Ok(software(ffmpeg, samples));
            assert_eq!(passed("software", None, codec, right), Ok(()), "{codec:?}");
            let wrong = |samples: &[Vec<u8>]| {
                let mut picture = software(ffmpeg, samples);
                picture[0] ^= 1;
                Ok(picture)
            };
            assert!(passed("one wrong sample", None, codec, wrong).is_err());
            let none = passed("none", None, codec, |_| Err("no device".into()));
            assert_eq!(none, Err("no device".into()));
            // The first answer stands.
            let right = |samples: &[Vec<u8>]| Ok(software(ffmpeg, samples));
            assert!(passed("one wrong sample", None, codec, right).is_err());
        }
    }
}
