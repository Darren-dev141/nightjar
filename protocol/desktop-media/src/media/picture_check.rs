//! Whether VA-API gets the decoder probe's check pictures right. A driver can take a codec, answer
//! without an error and still show black or garbled pictures; VA-API is then left out for that
//! codec and depth until Nightjar restarts, and the next decoder of the order takes it.

use super::{Codec, FRAME_NV12, FRAME_P010, FrameInfo};
#[cfg(test)]
use super::{FRAME_YUV420P, FRAME_YUV420P10};

/// The size of the check pictures.
const SIZE: usize = 256;
/// Every fourth sample of every fourth row is looked at.
const STEP: usize = 4;
/// How far a block's average may be off, in 8-bit steps. The four check pictures, lossy each in
/// its own way, are within 2 of the averages below.
const TOLERANCE: u32 = 10;

/// The averages of the 4:2:0 check pictures (`color_probe::BASE_FIXTURES`), all four of FFmpeg's
/// `testsrc2`, in 8-bit steps: 4x4 blocks of Y, then 2x2 of Cb and of Cr.
const LUMA: [u8; 16] = [
    76, 144, 66, 145, 100, 182, 69, 137, 100, 185, 65, 142, 100, 185, 66, 148,
];
const CB: [u8; 4] = [67, 202, 56, 198];
const CR: [u8; 4] = [141, 114, 146, 110];

/// How a plane's samples of one component lie in memory.
struct Component {
    name: &'static str,
    plane: usize,
    /// Bytes from one sample to the next, and from a row's start to its first.
    pixel: usize,
    first: usize,
    /// For 16-bit samples, how far the top eight bits are up.
    shift: Option<u32>,
}

/// The components of a picture of `kind` in memory; none for one that is not.
fn components(kind: std::ffi::c_int) -> Option<[Component; 3]> {
    let component = |name, plane, pixel, first, shift| Component {
        name,
        plane,
        pixel,
        first,
        shift,
    };
    Some(match kind {
        FRAME_NV12 => [
            component("Y", 0, 1, 0, None),
            component("Cb", 1, 2, 0, None),
            component("Cr", 1, 2, 1, None),
        ],
        FRAME_P010 => [
            component("Y", 0, 2, 0, Some(8)),
            component("Cb", 1, 4, 0, Some(8)),
            component("Cr", 1, 4, 2, Some(8)),
        ],
        #[cfg(test)]
        FRAME_YUV420P => [
            component("Y", 0, 1, 0, None),
            component("Cb", 1, 1, 0, None),
            component("Cr", 2, 1, 0, None),
        ],
        #[cfg(test)]
        FRAME_YUV420P10 => [
            component("Y", 0, 2, 0, Some(2)),
            component("Cb", 1, 2, 0, Some(2)),
            component("Cr", 2, 2, 0, Some(2)),
        ],
        _ => return None,
    })
}

/// Why the decoded check picture `info` is not the one that was encoded; none when it is, or when
/// it is not in memory to be looked at.
///
/// # Safety
/// `info` is of a live picture, whose planes hold `linesize` bytes for each of their rows.
pub(crate) unsafe fn wrong(info: &FrameInfo) -> Option<String> {
    let components = components(info.kind)?;
    if (info.width as usize) < SIZE || (info.height as usize) < SIZE {
        return Some(format!("a {}x{} picture", info.width, info.height));
    }
    for (component, expected) in components.iter().zip([&LUMA[..], &CB, &CR]) {
        let data = info.data[component.plane];
        let linesize = usize::try_from(info.linesize[component.plane]).ok()?;
        let size = if component.name == "Y" {
            SIZE
        } else {
            SIZE / 2
        };
        if data.is_null() || linesize < size * component.pixel {
            return None;
        }
        let blocks = expected.len().isqrt();
        let block = size / blocks;
        for (index, &expected) in expected.iter().enumerate() {
            let (left, top) = (index % blocks * block, index / blocks * block);
            let mut sum = 0;
            for y in (top..top + block).step_by(STEP) {
                for x in (left..left + block).step_by(STEP) {
                    // SAFETY: inside the plane's `size` rows of at least `size` samples.
                    sum += unsafe {
                        let at = data.add(y * linesize + x * component.pixel + component.first);
                        match component.shift {
                            None => u32::from(*at),
                            Some(shift) => u32::from(at.cast::<u16>().read_unaligned()) >> shift,
                        }
                    };
                }
            }
            let found = sum / (block / STEP).pow(2) as u32;
            if found.abs_diff(u32::from(expected)) > TOLERANCE {
                return Some(format!(
                    "a wrong picture ({} {found} instead of {expected} in block {index})",
                    component.name
                ));
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
pub(crate) use left_out::{leave_out, left_out};

#[cfg(target_os = "linux")]
mod left_out {
    use std::sync::{Mutex, MutexGuard};

    use super::Codec;
    use crate::media::Pictures;

    /// A render node (none for FFmpeg's default device), a codec, and whether it is 10-bit.
    type Key = (Option<u32>, Codec, bool);

    static LEFT_OUT: Mutex<Vec<Key>> = Mutex::new(Vec::new());

    fn keys() -> MutexGuard<'static, Vec<Key>> {
        LEFT_OUT.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn key(codec: Codec, pictures: Pictures) -> Key {
        (pictures.vaapi_node.minor(), codec, pictures.ten_bit)
    }

    /// VA-API decodes no more streams of `codec` like `pictures` on their node.
    pub(crate) fn leave_out(codec: Codec, pictures: Pictures) {
        let key = key(codec, pictures);
        let mut keys = keys();
        if !keys.contains(&key) {
            keys.push(key);
        }
    }

    /// Whether [`leave_out`] was said of them. 4:4:4 has check pictures of its own.
    pub(crate) fn left_out(codec: Codec, pictures: Pictures) -> bool {
        !pictures.chroma444 && keys().contains(&key(codec, pictures))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{Hardware, Received, VideoDecoder};

    fn info(kind: i32, ten_bit: bool, planes: &mut [Vec<u8>], linesize: [i32; 3]) -> FrameInfo {
        let mut data = [std::ptr::null_mut(); 3];
        for (to, plane) in data.iter_mut().zip(planes) {
            *to = plane.as_mut_ptr();
        }
        FrameInfo {
            width: SIZE as i32,
            height: SIZE as i32,
            kind,
            ten_bit: i32::from(ten_bit),
            pts: 0,
            data,
            linesize,
            color_space: 0,
            color_range: 0,
            color_trc: 0,
            centred_chroma: false,
        }
    }

    /// NV12 or P010 of the expected blocks, `off` added to every Y and `chroma` in place of Cb and
    /// Cr where it is given.
    fn surface(ten_bit: bool, off: u8, chroma: Option<u8>) -> Option<String> {
        let depth = if ten_bit { 2 } else { 1 };
        let stride = SIZE * depth + 64;
        let mut planes = [vec![0; stride * SIZE], vec![0; stride * SIZE / 2]];
        let mut put = |plane: usize, x: usize, y: usize, value: u8| {
            planes[plane][y * stride + x * depth + depth - 1] = value;
        };
        for y in 0..SIZE {
            for x in 0..SIZE {
                put(0, x, y, LUMA[y / 64 * 4 + x / 64] + off);
                let block = y / 128 * 2 + x / 128;
                let colour = if x % 2 == 0 { CB[block] } else { CR[block] };
                put(1, x / 2 * 2 + x % 2, y / 2, chroma.unwrap_or(colour));
            }
        }
        let kind = if ten_bit { FRAME_P010 } else { FRAME_NV12 };
        let info = info(
            kind,
            ten_bit,
            &mut planes,
            [stride as i32, stride as i32, 0],
        );
        // SAFETY: the planes above outlive the call.
        unsafe { wrong(&info) }
    }

    #[test]
    fn black_green_and_grey_pictures_are_wrong_and_the_right_one_is_not() {
        for ten_bit in [false, true] {
            assert_eq!(surface(ten_bit, 0, None), None);
            // A little off is a decoder's rounding, not a broken one.
            assert_eq!(surface(ten_bit, 3, None), None);
            assert!(surface(ten_bit, 40, None).unwrap().contains("Y"));
            // Without colour, and green.
            assert!(surface(ten_bit, 0, Some(128)).unwrap().contains("Cb"));
            assert!(surface(ten_bit, 0, Some(0)).unwrap().contains("Cb"));
        }
        for (kind, black) in [(FRAME_NV12, 0), (FRAME_NV12, 16)] {
            let mut planes = [vec![black; SIZE * SIZE], vec![128; SIZE * SIZE / 2]];
            let info = info(kind, false, &mut planes, [SIZE as i32, SIZE as i32, 0]);
            // SAFETY: the planes above outlive the call.
            assert!(unsafe { wrong(&info) }.unwrap().contains("Y"));
        }
    }

    #[test]
    fn a_picture_that_is_not_in_memory_is_not_judged() {
        let info = info(crate::media::FRAME_DMABUF, false, &mut [], [0; 3]);
        // SAFETY: no plane is read.
        assert_eq!(unsafe { wrong(&info) }, None);
    }

    #[test]
    fn software_decodes_every_check_picture_to_the_expected_blocks() {
        for (codec, data) in [
            (
                Codec::Hevc,
                &include_bytes!("../../tests/fixtures/hevc-420-8.bin")[..],
            ),
            (
                Codec::Hevc,
                &include_bytes!("../../tests/fixtures/hevc-420-10.bin")[..],
            ),
            (
                Codec::Av1,
                &include_bytes!("../../tests/fixtures/av1-420-8.bin")[..],
            ),
            (
                Codec::Av1,
                &include_bytes!("../../tests/fixtures/av1-420-10.bin")[..],
            ),
        ] {
            let mut decoder = VideoDecoder::open(codec, Hardware::None, 1, false).unwrap();
            assert_eq!(decoder.send(data, 0), 0);
            let mut received = decoder.receive();
            if matches!(received, Received::None) {
                assert_eq!(decoder.drain(), 0);
                received = decoder.receive();
            }
            let Received::Frame(picture) = received else {
                panic!("{codec:?}: no picture");
            };
            let info = picture.info();
            assert!(components(info.kind).is_some(), "{codec:?}: {}", info.kind);
            // SAFETY: a software picture's planes are its own memory while it lives.
            assert_eq!(unsafe { wrong(&info) }, None, "{codec:?}");
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn vaapi_is_left_out_for_what_it_got_wrong_and_nothing_else() {
        use crate::media::{Pictures, VaapiNode};
        // A node no device has, so that no other test's decoder is left out.
        let pictures = Pictures {
            vaapi_node: VaapiNode::Display(9_999),
            ..Pictures::default()
        };
        let ten_bit = Pictures {
            ten_bit: true,
            ..pictures
        };
        let open = |codec, pictures| {
            let order = vec![Hardware::Vaapi];
            // A computer with VAAPI opens its default device in place of the missing one.
            VideoDecoder::open_any(codec, pictures, order, true, |_, _| {})
                .err()
                .unwrap_or_default()
        };
        let why = "wrong picture";
        assert!(!open(Codec::Hevc, pictures).contains(why));
        leave_out(Codec::Hevc, pictures);
        assert!(open(Codec::Hevc, pictures).contains(why));
        assert!(!open(Codec::Hevc, ten_bit).contains(why));
        assert!(!open(Codec::H264, pictures).contains(why));
        let elsewhere = Pictures {
            vaapi_node: VaapiNode::Display(9_998),
            ..pictures
        };
        assert!(!left_out(Codec::Hevc, elsewhere));
        let chroma444 = Pictures {
            chroma444: true,
            ..pictures
        };
        assert!(!left_out(Codec::Hevc, chroma444));
    }
}
