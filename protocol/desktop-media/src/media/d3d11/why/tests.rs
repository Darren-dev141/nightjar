//! Tests for what the log says when D3D11VA does not decode a stream (nightjar#437).

use super::super::tests::make_device;
use super::*;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};

unsafe extern "C" {
    fn av_log(context: *mut c_void, level: c_int, format: *const c_char, ...);
}

fn asked(codec: Codec, ten_bit: bool) -> Asked {
    Asked { codec, ten_bit, width: 1280, height: 720, surfaces: 22 }
}

/// FFmpeg says that no profile or configuration fits below the level it prints at, after a list of
/// the device's profiles that comes in pieces.
#[test]
fn ffmpegs_reason_is_kept_and_its_profile_list_does_not_push_it_out() {
    listen();
    // SAFETY: printf arguments that match their formats.
    unsafe {
        av_log(std::ptr::null_mut(), VERBOSE, c"Decoder GUIDs reported as supported:\n".as_ptr());
        for format in 0..50 as c_int {
            av_log(std::ptr::null_mut(), VERBOSE, c" %d".as_ptr(), format);
        }
        av_log(std::ptr::null_mut(), VERBOSE, c"\n".as_ptr());
        av_log(std::ptr::null_mut(), VERBOSE + 8, c"a debug line\n".as_ptr());
        av_log(std::ptr::null_mut(), 16, c"Could not create the texture (%lx)\n".as_ptr(), 0x8007_0057_u32);
    }
    assert_eq!(lines(), ["Decoder GUIDs reported as supported:", "Could not create the texture (80070057)"]);
    assert!(lines().is_empty(), "said once");
}

#[test]
fn only_the_last_lines_are_kept_and_a_new_decoder_starts_without_them() {
    listen();
    // SAFETY: a printf argument that matches its format.
    let say = |line: c_int| unsafe { av_log(std::ptr::null_mut(), VERBOSE, c"line %d\n".as_ptr(), line) };
    (0..KEPT as c_int + 2).for_each(say);
    let kept = lines();
    assert_eq!((kept.len(), kept[0].as_str()), (KEPT, "line 2"));
    say(1);
    listen();
    assert!(lines().is_empty());
}

/// Windows's software device has no video decoder: the answer names what is missing.
#[test]
fn a_device_without_a_video_decoder_names_the_step_that_fails() {
    let (device, _) = make_device(D3D_DRIVER_TYPE_WARP).expect("WARP device");
    for (codec, ten_bit) in [(Codec::H264, false), (Codec::Hevc, false), (Codec::Hevc, true), (Codec::Av1, false)] {
        let asked = asked(codec, ten_bit);
        let step = set_up(&device, &asked).expect_err("a software device decodes no video");
        eprintln!("{}: {step}", asked.name());
        assert!(step.contains("ID3D11VideoDevice") || asked.profiles().iter().all(|(_, name)| step.contains(name)), "{step}");
    }
}

/// The steps are FFmpeg's: on a graphics card that decodes H.264 and HEVC none of them fails.
#[test]
fn a_graphics_card_that_decodes_passes_every_step() {
    let Ok((device, _)) = make_device(D3D_DRIVER_TYPE_HARDWARE) else {
        eprintln!("SKIPPED, no graphics card here");
        return;
    };
    for codec in [Codec::H264, Codec::Hevc] {
        let asked = asked(codec, false);
        assert_eq!(set_up(&device, &asked).map(|_| ()), Ok(()), "{}", asked.name());
    }
}
