//! Folders of streams for the hardware tests, and native Vulkan video and D3D12VA against FFmpeg's
//! software decoder on them.

use std::panic::{RefUnwindSafe, catch_unwind};
use std::path::Path;

use sha2::{Digest, Sha256};

#[cfg(windows)]
use super::d3d12_decode;
use super::vk_common::test_helpers::vk10_luma_code_bytes;
use super::{
    Av1Parser, Av1PictureInfo, Codec, HevcParser, HevcPictureInfo, Parser, PictureInfo, vk_decode,
    vk_decode_av1, vk_decode_hevc,
};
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

/// A parsed picture.
enum Picture<'a> {
    H264(&'a PictureInfo),
    Hevc(&'a HevcPictureInfo),
    Av1(&'a Av1PictureInfo),
}

/// A decoded luma plane and the bytes of one of its rows, or None for a picture not shown.
type Decoded = Result<Option<(Vec<u8>, usize)>, String>;

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// The luma of every picture `decode`, a native decoder, shows of `clip`, in display order.
fn native_luma(
    clip: &Clip,
    mut decode: impl FnMut(&[u8], Picture<'_>) -> Decoded,
) -> Result<Vec<Hash>, String> {
    // Each picture with its place: the group it belongs to and its order in that.
    let mut shown: Vec<((usize, i32), Hash)> = Vec::new();
    let mut show = |place, ten_bit: bool, decoded: Option<(Vec<u8>, usize)>| {
        let Some((plane, row)) = decoded else { return };
        let width = usize::from(clip.width) * if ten_bit { 2 } else { 1 };
        let rows = plane.chunks_exact(row).take(usize::from(clip.height));
        let mut luma: Vec<u8> = rows.flat_map(|row| &row[..width]).copied().collect();
        if ten_bit {
            luma = vk10_luma_code_bytes(&luma);
        }
        shown.push((place, Sha256::digest(&luma).into()));
    };
    let (mut group, mut order) = (0, 0);
    match clip.codec {
        mp4::Codec::H264 => {
            let mut parser = Parser::new();
            for au in &clip.samples {
                let info = parser.parse_access_unit(Codec::H264, au).map_err(text)?;
                group += usize::from(info.is_idr);
                let ten_bit = info.params.bit_depth_luma > 8;
                let decoded = decode(au, Picture::H264(&info))?;
                show((group, info.poc), ten_bit, decoded);
            }
        }
        mp4::Codec::Hevc => {
            let mut parser = HevcParser::new();
            for au in &clip.samples {
                let info = parser.parse_access_unit(au).map_err(text)?;
                group += usize::from(info.is_idr);
                let ten_bit = info.params.bit_depth_luma_minus8 > 0;
                let decoded = decode(au, Picture::Hevc(&info))?;
                show((group, info.poc), ten_bit, decoded);
            }
        }
        mp4::Codec::Av1 => {
            let mut parser = Av1Parser::new();
            for au in &clip.samples {
                for info in parser.parse_access_unit_multi(au).map_err(text)? {
                    let ten_bit = info.params.bit_depth > 8;
                    let decoded = decode(au, Picture::Av1(&info))?;
                    // AV1 shows pictures in stream order.
                    order += 1;
                    show((0, order), ten_bit, decoded);
                }
            }
        }
    }
    shown.sort_by_key(|&(place, _)| place);
    Ok(shown.into_iter().map(|(_, hash)| hash).collect())
}

/// Compares the luma of every picture. A stream the decoder refuses is FFmpeg's, not a failure.
fn compare(
    clip: &Clip,
    expected: &Clip,
    decode: impl FnMut(&[u8], Picture<'_>) -> Decoded,
) -> Result<String, String> {
    let software = software_luma(expected);
    let native = match native_luma(clip, decode) {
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
}

enum Vulkan {
    H264(Box<vk_decode::Session>),
    Hevc(Box<vk_decode_hevc::Session>),
    Av1(Box<vk_decode_av1::Session>),
}

/// Decodes with native Vulkan video, whose readback has the display's rows only.
fn vulkan(height: usize) -> impl FnMut(&[u8], Picture<'_>) -> Decoded {
    const CAPACITY: usize = 8 << 20;
    let mut session = None;
    move |au, picture| {
        if session.is_none() {
            session = Some(match &picture {
                Picture::H264(info) => {
                    let opened = vk_decode::Session::open(&info.params, CAPACITY);
                    Vulkan::H264(Box::new(opened.map_err(text)?))
                }
                Picture::Hevc(info) => {
                    let opened = vk_decode_hevc::Session::open(&info.params, CAPACITY);
                    Vulkan::Hevc(Box::new(opened.map_err(text)?))
                }
                Picture::Av1(info) => {
                    let opened = vk_decode_av1::Session::open(&info.params, CAPACITY);
                    Vulkan::Av1(Box::new(opened.map_err(text)?))
                }
            });
        }
        let plane = match (session.as_mut().unwrap(), picture) {
            (Vulkan::H264(session), Picture::H264(info)) => {
                let decoded = session.decode_picture(au, info).map_err(text)?;
                session
                    .copy_plane0_to_host(decoded.output_image)
                    .map_err(text)?
            }
            (Vulkan::Hevc(session), Picture::Hevc(info)) => {
                let Some(decoded) = session.decode_picture(au, info).map_err(text)? else {
                    return Ok(None);
                };
                session
                    .copy_plane0_to_host(decoded.output_image)
                    .map_err(text)?
            }
            (Vulkan::Av1(session), Picture::Av1(info)) => {
                let decoded = session.decode_picture(au, info).map_err(text)?;
                if !(info.frame.show_frame || info.frame.show_existing_frame) {
                    return Ok(None);
                }
                session
                    .copy_plane0_to_host(decoded.output_image)
                    .map_err(text)?
            }
            _ => return Err("the codec changed".into()),
        };
        let row = plane.len() / height;
        Ok(Some((plane, row)))
    }
}

#[test]
#[ignore = "needs a Vulkan video device and a folder of streams, never the AMD Windows build host"]
fn vk_decode_streams_luma_matches_software() {
    check_folder(|clip, expected| compare(clip, expected, vulkan(clip.height.into())));
}

/// Decodes with native D3D12VA and reads the texture the presenter would get.
#[cfg(windows)]
fn d3d12() -> impl FnMut(&[u8], Picture<'_>) -> Decoded {
    let mut session: Option<d3d12_decode::Session> = None;
    move |au, picture| {
        if session.is_none() {
            let opened = match &picture {
                Picture::H264(info) => d3d12_decode::Session::open(&info.params),
                Picture::Hevc(info) => d3d12_decode::Session::open_hevc(&info.params),
                Picture::Av1(info) => d3d12_decode::Session::open_av1(&info.params),
            };
            session = Some(opened.map_err(text)?);
        }
        let session = session.as_mut().unwrap();
        let lease = match picture {
            Picture::H264(info) => session.decode_picture_h264(au, info).map(Some),
            Picture::Hevc(info) => session.decode_picture_hevc(au, info),
            Picture::Av1(info) => session.decode_picture_av1(au, info),
        };
        let Some(lease) = lease.map_err(text)? else {
            return Ok(None);
        };
        session.wait(lease.fence_value()).map_err(text)?;
        let luma = d3d12_decode::read_planes(session, lease.resource()).swap_remove(0);
        let row = luma.len() / lease.height() as usize;
        Ok(Some((luma, row)))
    }
}

#[cfg(windows)]
#[test]
#[ignore = "needs a Direct3D 12 video device and a folder of streams, never the AMD Windows build host"]
fn d3d12_decode_streams_luma_matches_software() {
    check_folder(|clip, expected| compare(clip, expected, d3d12()));
}
