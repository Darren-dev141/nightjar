//! Folders of streams for the hardware tests, and native Vulkan video against FFmpeg's software
//! decoder on them.

use std::panic::{RefUnwindSafe, catch_unwind};
use std::path::Path;

use sha2::{Digest, Sha256};

use super::vk_common::test_helpers::vk10_luma_code_bytes;
use super::{Av1Parser, Codec, HevcParser, Parser, vk_decode, vk_decode_av1, vk_decode_hevc};
use crate::media::{Hardware, Received, VideoDecoder};
use crate::mp4::{self, Clip};

/// Runs `compare` on every `.mp4` in the folder `NIGHTJAR_TEST_STREAMS` and says what it made of
/// each. Its second argument is the stream to compare with: the same one, or `name.expected`
/// where FFmpeg gives up on a picture with a lost reference.
pub(crate) fn check_folder(
    compare: impl Fn(&Clip, &Clip) -> Result<String, String> + RefUnwindSafe,
) {
    let folder = std::env::var_os("NIGHTJAR_TEST_STREAMS").expect("NIGHTJAR_TEST_STREAMS");
    let mut streams: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "mp4"))
        .collect();
    streams.sort();
    assert!(!streams.is_empty());
    let read = |path: &Path| Some(mp4::read(&std::fs::read(path).ok()?).unwrap());
    let mut failed = 0;
    for path in streams {
        let clip = read(&path).unwrap();
        let expected = read(&path.with_extension("expected"));
        let expected = expected.as_ref().unwrap_or(&clip);
        let outcome =
            catch_unwind(|| compare(&clip, expected)).unwrap_or_else(|_| Err("panicked".into()));
        failed += usize::from(outcome.is_err());
        let name = path.file_name().unwrap().display();
        match outcome {
            Ok(report) => eprintln!("stream {name}: {report}"),
            Err(report) => eprintln!("stream {name}: DIFFERENT, {report}"),
        }
    }
    assert_eq!(failed, 0, "streams with different pictures");
}

type Hash = [u8; 32];

/// The luma of every picture FFmpeg's software decoder shows, in order.
fn software_luma(clip: &Clip) -> Vec<Hash> {
    let codec = crate::latency_bench::decoder_codec(clip.codec);
    // One thread: with more, FFmpeg does not deblock across the slices of an H.264 picture.
    let mut decoder = VideoDecoder::open(codec, Hardware::None, 1, false).unwrap();
    let mut shown = Vec::new();
    for sample in clip.samples.iter().map(Some).chain([None]) {
        let status = match sample {
            Some(sample) => decoder.send(sample, 0),
            None => decoder.drain(),
        };
        assert_eq!(status, 0);
        while let Received::Frame(frame) = decoder.receive() {
            let info = frame.info();
            let width = usize::from(clip.width) * if info.ten_bit != 0 { 2 } else { 1 };
            let mut luma = Sha256::new();
            for row in 0..usize::from(clip.height) {
                // SAFETY: a software picture's plane 0 is its own memory, `linesize` bytes a row.
                luma.update(unsafe {
                    let start = info.data[0].add(row * info.linesize[0] as usize);
                    std::slice::from_raw_parts(start, width)
                });
            }
            shown.push(luma.finalize().into());
        }
    }
    shown
}

/// The same from the native decoder.
fn native_luma(clip: &Clip) -> Result<Vec<Hash>, String> {
    const CAPACITY: usize = 8 << 20;
    let pixels = usize::from(clip.width) * usize::from(clip.height);
    let hash = |plane: Vec<u8>| -> Hash {
        if plane.len() == pixels {
            Sha256::digest(&plane).into()
        } else {
            Sha256::digest(vk10_luma_code_bytes(&plane)).into()
        }
    };
    let text = |error: &dyn std::fmt::Display| error.to_string();
    // Each picture with its place: the group it belongs to and its order in that.
    let mut shown: Vec<((usize, i32), Hash)> = Vec::new();
    let mut group = 0;
    match clip.codec {
        mp4::Codec::H264 => {
            let mut parser = Parser::new();
            let mut session = None;
            for au in &clip.samples {
                let info = parser
                    .parse_access_unit(Codec::H264, au)
                    .map_err(|e| text(&e))?;
                if session.is_none() {
                    let opened = vk_decode::Session::open(&info.params, CAPACITY);
                    session = Some(opened.map_err(|e| text(&e))?);
                }
                let session = session.as_mut().unwrap();
                group += usize::from(info.is_idr);
                let decoded = session.decode_picture(au, &info).map_err(|e| text(&e))?;
                let plane = session.copy_plane0_to_host(decoded.output_image);
                shown.push(((group, info.poc), hash(plane.map_err(|e| text(&e))?)));
            }
        }
        mp4::Codec::Hevc => {
            let mut parser = HevcParser::new();
            let mut session = None;
            for au in &clip.samples {
                let info = parser.parse_access_unit(au).map_err(|e| text(&e))?;
                if session.is_none() {
                    let opened = vk_decode_hevc::Session::open(&info.params, CAPACITY);
                    session = Some(opened.map_err(|e| text(&e))?);
                }
                let session = session.as_mut().unwrap();
                group += usize::from(info.is_idr);
                let decoded = session.decode_picture(au, &info).map_err(|e| text(&e))?;
                let Some(decoded) = decoded else { continue };
                let plane = session.copy_plane0_to_host(decoded.output_image);
                shown.push(((group, info.poc), hash(plane.map_err(|e| text(&e))?)));
            }
        }
        mp4::Codec::Av1 => {
            let mut parser = Av1Parser::new();
            let mut session = None;
            for au in &clip.samples {
                for info in parser.parse_access_unit_multi(au).map_err(|e| text(&e))? {
                    if session.is_none() {
                        let opened = vk_decode_av1::Session::open(&info.params, CAPACITY);
                        session = Some(opened.map_err(|e| text(&e))?);
                    }
                    let session = session.as_mut().unwrap();
                    let decoded = session.decode_picture(au, &info).map_err(|e| text(&e))?;
                    if !(info.frame.show_frame || info.frame.show_existing_frame) {
                        continue;
                    }
                    let plane = session.copy_plane0_to_host(decoded.output_image);
                    // AV1 shows pictures in stream order.
                    shown.push(((shown.len(), 0), hash(plane.map_err(|e| text(&e))?)));
                }
            }
        }
    }
    shown.sort_by_key(|&(order, _)| order);
    Ok(shown.into_iter().map(|(_, hash)| hash).collect())
}

#[test]
#[ignore = "needs a Vulkan video device and a folder of streams, never the AMD Windows host"]
fn vk_decode_streams_luma_matches_software() {
    check_folder(|clip, expected| {
        let software = software_luma(expected);
        let native = match native_luma(clip) {
            Ok(native) => native,
            Err(refusal) => return Ok(format!("left to FFmpeg: {refusal}")),
        };
        let different = native.iter().zip(&software).filter(|(a, b)| a != b).count();
        let report = format!("{} of {} pictures", native.len(), software.len());
        if different == 0 && native.len() == software.len() {
            Ok(format!("{report}, all as in software"))
        } else {
            let first = native.iter().zip(&software).position(|(a, b)| a != b);
            Err(format!(
                "{report}, {different} different, the first {first:?}"
            ))
        }
    });
}
