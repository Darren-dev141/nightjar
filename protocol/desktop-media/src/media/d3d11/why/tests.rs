//! Tests for what the log says when D3D11VA does not decode a stream (nightjar#437).

use super::super::super::{Hardware, Pictures};
use super::super::tests::make_device;
use super::*;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};

unsafe extern "C" {
    fn av_log(context: *mut c_void, level: c_int, format: *const c_char, ...);
}

fn asked(codec: Codec, ten_bit: bool) -> Asked {
    Asked { codec, profile: None, ten_bit, width: 1280, height: 720, surfaces: 22, readable: false, pictures_made: false }
}

/// The names of the decoder profiles tried for `profile`.
fn tried(codec: Codec, profile: Option<c_int>, ten_bit: bool) -> Vec<&'static str> {
    Asked { profile, ..asked(codec, ten_bit) }.profiles().iter().map(|&(_, name)| name).collect()
}

/// The HEVC decoder of a graphics card after one 8-bit key frame, or None where there is no card
/// or it does not take it.
fn decoded(device: &ID3D11Device) -> Option<VideoDecoder> {
    let pictures = Pictures { waiting: 2, width: 256, height: 256, ..Pictures::default() };
    let mut decoder = VideoDecoder::open_for(Codec::Hevc, pictures, Hardware::D3d11(device.as_raw()), 1, true).ok()?;
    let sent = decoder.send(include_bytes!("../../../../tests/fixtures/hevc-420-8.bin"), 1);
    (sent >= 0 && !decoder.refused()).then_some(decoder)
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

/// Which codecs a driver does decode, in words the log keeps: it blanks GUIDs and long words out.
#[test]
fn the_profiles_a_driver_offers_are_named() {
    let unnamed = GUID::from_u128(0xd79be8da_0cf1_4c81_b82a_69a4e236f43d);
    let listed = [D3D11_DECODER_PROFILE_VP9_VLD_PROFILE0, D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0, INTEL_H264, unnamed];
    assert_eq!(offers(&listed), "it offers VP9_VLD_PROFILE0, AV1_VLD_PROFILE0, Intel's H264_VLD_NOFGT, D79BE8DA-0CF1");
    assert_eq!(offers(&[]), "it offers none");
    let all: Vec<GUID> = NAMED.iter().map(|&(guid, _)| guid).chain(listed).collect();
    let said = offers(&all);
    assert_eq!(nightjar_core::report::redact::scrub(&said), said);
}

/// The line for a codec the driver has no profile for says what it has instead.
#[test]
fn a_missing_profile_is_said_with_what_the_driver_offers_instead() {
    let listed = [D3D11_DECODER_PROFILE_VP9_VLD_PROFILE0, D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0];
    let said = |codec| asked(codec, false).choose(&listed, DXGI_FORMAT_NV12, |_| Ok(true)).map(|(_, name)| name);
    assert_eq!(said(Codec::Av1), Ok("AV1_VLD_PROFILE0"));
    assert_eq!(
        said(Codec::Hevc).unwrap_err(),
        "HEVC_VLD_MAIN is not among the device's 2 decoder profiles; it offers VP9_VLD_PROFILE0, AV1_VLD_PROFILE0"
    );
    let h264 = said(Codec::H264).unwrap_err();
    assert_eq!((h264.matches("not among").count(), h264.matches("it offers").count()), (3, 1), "{h264}");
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

/// FFmpeg goes by the stream's profile, whatever its bit depth, and has no decoder for some.
#[test]
fn the_decoder_profiles_follow_the_streams_profile() {
    assert_eq!(tried(Codec::Hevc, Some(1), false), ["HEVC_VLD_MAIN"]);
    assert_eq!(tried(Codec::Hevc, Some(2), false), ["HEVC_VLD_MAIN10"], "a Main 10 stream of 8 bits");
    assert_eq!(tried(Codec::Hevc, None, true), ["HEVC_VLD_MAIN10"]);
    assert_eq!(tried(Codec::H264, Some(100), false).len(), 3);
    // H.264 High 4:4:4, HEVC range extensions and AV1 High.
    for (codec, profile) in [(Codec::H264, 244), (Codec::Hevc, 4), (Codec::Av1, 1)] {
        assert!(tried(codec, Some(profile), false).is_empty(), "{codec:?} {profile}");
    }
}

#[test]
fn the_configuration_is_the_one_ffmpeg_takes() {
    let config = |raw, encryption| D3D11_VIDEO_DECODER_CONFIG {
        ConfigBitstreamRaw: raw,
        guidConfigBitstreamEncryption: encryption,
        ..Default::default()
    };
    let encrypted = GUID::from_u128(1);
    let offered = [config(0, NO_ENCRYPT), config(2, encrypted), config(1, NO_ENCRYPT), config(2, NO_ENCRYPT)];
    let taken = |codec| {
        let config = asked(codec, false).configuration(&offered)?;
        Some((config.ConfigBitstreamRaw, config.guidConfigBitstreamEncryption))
    };
    assert_eq!(taken(Codec::H264), Some((2, NO_ENCRYPT)));
    assert_eq!(taken(Codec::Hevc), Some((1, NO_ENCRYPT)), "only H.264 has the second kind");
    assert!(asked(Codec::Hevc, false).configuration(&offered[..2]).is_none());
}

/// Direct3D's own error code reaches the answer.
#[test]
fn a_failed_call_is_named_with_its_error_code() {
    let Ok((device, _)) = make_device(D3D_DRIVER_TYPE_HARDWARE) else {
        eprintln!("SKIPPED, no graphics card here");
        return;
    };
    if gpu_adapters::skips_without_a_gpu(&device) {
        return;
    }
    // More slices than a texture array may have.
    let step = set_up(&device, &Asked { surfaces: 4096, readable: true, ..asked(Codec::H264, false) }).expect_err("too many pictures");
    eprintln!("{step}");
    assert!(step.starts_with("CreateTexture2D for 4096 pictures of 1280x720: "), "{step}");
    assert_eq!(step.matches("0x80070057").count(), 2, "both tries say why: {step}");
}

/// What is asked is what the decoder was opened with; its pictures are not made a second time.
#[test]
fn the_log_describes_the_decoder_that_failed() {
    let Ok((device, _)) = make_device(D3D_DRIVER_TYPE_HARDWARE) else {
        eprintln!("SKIPPED, no graphics card here");
        return;
    };
    let Some(decoder) = decoded(&device) else {
        eprintln!("SKIPPED, no HEVC decoder here");
        return;
    };
    let asked = Asked::of(&decoder).expect("an HEVC decoder");
    assert_eq!((asked.codec, asked.profile, asked.ten_bit), (Codec::Hevc, Some(1), false));
    assert!(asked.width >= 256 && asked.height >= 256 && asked.surfaces >= 20);
    assert_eq!(asked.readable, decoder._format.bind_textures);
    assert!(asked.pictures_made);
    let told = describe(&decoder);
    eprintln!("{told:#?}");
    let [.., gpu, answer] = &told[..] else { panic!("{told:?}") };
    assert!(gpu.starts_with("on ") && gpu.contains("driver"), "{gpu}");
    assert!(answer.starts_with("HEVC profile 1 8-bit") && answer.contains("were not tried again"), "{answer}");
}
