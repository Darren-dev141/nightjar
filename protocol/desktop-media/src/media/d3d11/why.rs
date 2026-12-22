//! Why D3D11VA did not decode a stream, for the log and with it the problem report. FFmpeg answers
//! "Invalid data" whatever went wrong while it set the decoder up: it says that no decoder profile
//! or configuration fits only below the level it prints at, and a failed Direct3D call without its
//! error code (dxva2.c). So its last lines are kept, and after a failure the same steps are asked
//! of the same device once more, up to the first that fails.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::sync::Once;
use std::time::Instant;

use windows::core::{Interface, GUID};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::ffi::{
    av_pix_fmt_desc_get, AV_CODEC_ID_AV1, AV_CODEC_ID_H264, AV_CODEC_ID_HEVC, AV_PIX_FMT_YUV420P10LE,
};
use super::super::{Codec, VideoDecoder};
use super::device_removed_reason;
use crate::gpu_adapters;

/// `AV_LOG_VERBOSE`: the level FFmpeg says at that no profile or configuration fits.
const VERBOSE: c_int = 40;
/// DXVA's "the bitstream is not encrypted" (dxva.h, `DXVA_NoEncrypt`).
const NO_ENCRYPT: GUID = GUID::from_u128(0x1b81bed0_a0c7_11d3_b984_00c04f2e73c5);
/// Intel's own H.264 profile, which FFmpeg tries last.
const INTEL_H264: GUID = GUID::from_u128(0x604f8e68_4951_4c54_88fe_abd25c15b3d6);
/// `AV_PROFILE_UNKNOWN`: no header was read.
const UNKNOWN_PROFILE: c_int = -99;
/// The lines kept per thread; what stopped the decoder is among the last.
const KEPT: usize = 8;

/// `va_list` on Windows, x86_64 and ARM64: a plain pointer, which a callee's reading leaves alone.
type VaList = *mut c_char;
type Callback = unsafe extern "C" fn(*mut c_void, c_int, *const c_char, VaList);

unsafe extern "C" {
    // libavutil/log.h; not in the bindings.
    fn av_log_set_callback(callback: Option<Callback>);
    fn av_log_default_callback(context: *mut c_void, level: c_int, format: *const c_char, arguments: VaList);
    fn av_log_format_line2(
        context: *mut c_void,
        level: c_int,
        format: *const c_char,
        arguments: VaList,
        line: *mut c_char,
        size: c_int,
        prefix: *mut c_int,
    ) -> c_int;
}

thread_local! {
    static LINES: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
}

/// Keeps FFmpeg's lines from here on, and forgets this thread's earlier ones, which were another
/// decoder's. A hardware decoder runs on the thread that feeds it, so its lines are that thread's.
pub(super) fn listen() {
    static LISTENING: Once = Once::new();
    // SAFETY: `keep` lives as long as the process and takes calls from any thread.
    LISTENING.call_once(|| unsafe { av_log_set_callback(Some(keep)) });
    let _ = lines();
}

/// This thread's kept lines, oldest first, which are then forgotten.
fn lines() -> Vec<String> {
    LINES.with_borrow_mut(|lines| lines.drain(..).collect())
}

unsafe extern "C" fn keep(context: *mut c_void, level: c_int, format: *const c_char, arguments: VaList) {
    // SAFETY: FFmpeg's own arguments, passed on unchanged to what it would have called.
    unsafe { av_log_default_callback(context, level, format, arguments) };
    // The bits above the level are a colour.
    if !(0..=VERBOSE).contains(&(level & 0xff)) {
        return;
    }
    let mut line = [0 as c_char; 256];
    let mut prefix = 0;
    // SAFETY: as above; the line ends in a zero within the size given.
    let text = unsafe {
        av_log_format_line2(context, level, format, arguments, line.as_mut_ptr(), line.len() as c_int, &mut prefix);
        CStr::from_ptr(line.as_ptr()).to_string_lossy()
    };
    // The list of the profiles comes in pieces, which would push out the line that matters.
    let Some(text) = text.strip_suffix('\n').map(str::trim).filter(|text| !text.is_empty()) else { return };
    // A thread that is ending has no list any more.
    let _ = LINES.try_with(|lines| {
        if let Ok(mut lines) = lines.try_borrow_mut() {
            if lines.len() == KEPT {
                lines.pop_front();
            }
            lines.push_back(text.to_owned());
        }
    });
}

/// What FFmpeg asks the device for.
struct Asked {
    codec: Codec,
    /// The stream's profile as FFmpeg numbers it; None before a header was read.
    profile: Option<c_int>,
    ten_bit: bool,
    width: u32,
    height: u32,
    /// The decoder's pictures, one texture array.
    surfaces: u32,
    /// The pictures are asked for as shader-readable first (`bind_frames`), then without.
    readable: bool,
    /// The failed decoder still has its pictures, so making them worked. A second set beside them
    /// would take as much video memory again (about 550 MB at 4K in 10 bits).
    pictures_made: bool,
}

impl Asked {
    /// What `decoder` asked for; None for a codec or 4:4:4 pictures this does not check.
    fn of(decoder: &VideoDecoder) -> Option<Self> {
        // SAFETY: the decoder's own context, on the thread that uses it.
        let context = unsafe { decoder.context.as_ref() }?;
        let codec = match context.codec_id {
            AV_CODEC_ID_H264 => Codec::H264,
            AV_CODEC_ID_HEVC => Codec::Hevc,
            AV_CODEC_ID_AV1 => Codec::Av1,
            _ => return None,
        };
        // SAFETY: a plain lookup; null for no format, as before a picture's header was read.
        if let Some(format) = unsafe { av_pix_fmt_desc_get(context.sw_pix_fmt).as_ref() }
            && (format.log2_chroma_w, format.log2_chroma_h) != (1, 1)
        {
            return None;
        }
        let references = if codec == Codec::Av1 { 8 } else { 16 };
        Some(Self {
            codec,
            profile: (context.profile != UNKNOWN_PROFILE).then_some(context.profile),
            ten_bit: context.sw_pix_fmt == AV_PIX_FMT_YUV420P10LE,
            // FFmpeg's smallest probe picture where no header was read.
            width: u32::try_from(context.coded_width).ok().filter(|&width| width > 0).unwrap_or(256),
            height: u32::try_from(context.coded_height).ok().filter(|&height| height > 0).unwrap_or(256),
            // ff_dxva2_common_frame_params, and the 3 of ff_decode_get_hw_frames_ctx.
            surfaces: 1 + references + 3 + u32::try_from(context.extra_hw_frames).unwrap_or(0),
            readable: decoder._format.bind_textures,
            pictures_made: !context.hw_frames_ctx.is_null(),
        })
    }

    fn name(&self) -> String {
        let codec = match self.codec {
            Codec::H264 => "H.264",
            Codec::Hevc => "HEVC",
            Codec::Av1 => "AV1",
        };
        let profile = self.profile.map_or_else(|| "unknown".to_owned(), |profile| profile.to_string());
        format!("{codec} profile {profile} {}-bit {}x{}", if self.ten_bit { 10 } else { 8 }, self.width, self.height)
    }

    /// The decoder profiles FFmpeg tries for it, in its order (`dxva_modes` in dxva2.c), by the
    /// names dxva.h gives them. It goes by the stream's profile, never by the bit depth; where no
    /// header was read, by what the bit depth suggests. None for a profile it has no decoder for.
    fn profiles(&self) -> &'static [(GUID, &'static str)] {
        const H264: &[(GUID, &str)] = &[
            (D3D11_DECODER_PROFILE_H264_VLD_FGT, "H264_VLD_FGT"),
            (D3D11_DECODER_PROFILE_H264_VLD_NOFGT, "H264_VLD_NOFGT"),
            (INTEL_H264, "Intel's H264_VLD_NOFGT"),
        ];
        const MAIN: &[(GUID, &str)] = &[(D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, "HEVC_VLD_MAIN")];
        const MAIN10: &[(GUID, &str)] = &[(D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, "HEVC_VLD_MAIN10")];
        const AV1: &[(GUID, &str)] = &[(D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0, "AV1_VLD_PROFILE0")];
        match (self.codec, self.profile) {
            // Constrained Baseline, Main and High.
            (Codec::H264, None | Some(578 | 77 | 100)) => H264,
            (Codec::Hevc, Some(1)) => MAIN,
            (Codec::Hevc, Some(2)) => MAIN10,
            (Codec::Hevc, None) => if self.ten_bit { MAIN10 } else { MAIN },
            (Codec::Av1, None | Some(0)) => AV1,
            _ => &[],
        }
    }

    /// FFmpeg's choice among a profile's configurations (`dxva_get_decoder_configuration`): one
    /// that takes the whole bitstream, unencrypted before others, the first of equals.
    fn configuration(&self, offered: &[D3D11_VIDEO_DECODER_CONFIG]) -> Option<D3D11_VIDEO_DECODER_CONFIG> {
        let score = |config: &D3D11_VIDEO_DECODER_CONFIG| {
            let raw = match config.ConfigBitstreamRaw {
                1 => 1,
                2 if self.codec == Codec::H264 => 2,
                _ => return 0,
            };
            raw + if config.guidConfigBitstreamEncryption == NO_ENCRYPT { 16 } else { 0 }
        };
        let best = offered.iter().map(score).max().filter(|&best| best > 0)?;
        offered.iter().find(|config| score(config) == best).copied()
    }
}

/// Sets a decoder for `asked` up on `device` as FFmpeg does: how far that went, or the first step
/// that fails, with its error code. The profiles come first here, as the rest follows from them.
fn set_up(device: &ID3D11Device, asked: &Asked) -> Result<String, String> {
    if let Some(reason) = device_removed_reason(device) {
        return Err(format!("the device was removed ({reason})"));
    }
    let video: ID3D11VideoDevice = device.cast().map_err(|e| format!("the device has no ID3D11VideoDevice: {e}"))?;
    let output = if asked.ten_bit { DXGI_FORMAT_P010 } else { DXGI_FORMAT_NV12 };
    // SAFETY: Direct3D calls on a live device, with descriptions that outlive them; what is made
    // here is dropped here.
    unsafe {
        let count = video.GetVideoDecoderProfileCount();
        let listed: Vec<GUID> = (0..count).filter_map(|index| video.GetVideoDecoderProfile(index).ok()).collect();
        if asked.profiles().is_empty() {
            return Err("FFmpeg has no D3D11VA decoder for this profile".to_owned());
        }
        let mut refused = Vec::new();
        let mut taken = None;
        for &(profile, name) in asked.profiles() {
            if !listed.contains(&profile) {
                refused.push(format!("{name} is not among the device's {count} decoder profiles"));
                continue;
            }
            match video.CheckVideoDecoderFormat(&profile, output) {
                Ok(yes) if yes.as_bool() => {
                    taken = Some((profile, name));
                    break;
                }
                Ok(_) => refused.push(format!("{name} does not decode into DXGI format {}", output.0)),
                Err(e) => refused.push(format!("CheckVideoDecoderFormat for {name}: {e}")),
            }
        }
        let (profile, name) = taken.ok_or_else(|| refused.join(", "))?;

        let desc = D3D11_VIDEO_DECODER_DESC {
            Guid: profile,
            SampleWidth: asked.width,
            SampleHeight: asked.height,
            OutputFormat: output,
        };
        let count = video.GetVideoDecoderConfigCount(&desc).map_err(|e| format!("GetVideoDecoderConfigCount for {name}: {e}"))?;
        let mut offered = Vec::new();
        for index in 0..count {
            let mut found = D3D11_VIDEO_DECODER_CONFIG::default();
            video.GetVideoDecoderConfig(&desc, index, &mut found).map_err(|e| format!("GetVideoDecoderConfig {index} for {name}: {e}"))?;
            offered.push(found);
        }
        let config = asked.configuration(&offered).ok_or_else(|| {
            let raw: Vec<u32> = offered.iter().map(|config| config.ConfigBitstreamRaw).collect();
            format!("none of {name}'s {count} configurations takes the whole bitstream (ConfigBitstreamRaw {raw:?})")
        })?;
        if asked.pictures_made {
            return Ok(format!("{name} and its configuration are offered now, and the decoder's pictures were made; the steps after them were not tried again"));
        }

        let alignment = if asked.codec == Codec::H264 { 16 } else { 128 };
        let mut array = D3D11_TEXTURE2D_DESC {
            Width: asked.width.next_multiple_of(alignment),
            Height: asked.height.next_multiple_of(alignment),
            MipLevels: 1,
            ArraySize: asked.surfaces,
            Format: output,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_DECODER.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut texture = None;
        let mut note = String::new();
        if asked.readable {
            array.BindFlags |= D3D11_BIND_SHADER_RESOURCE.0 as u32;
            if let Err(e) = device.CreateTexture2D(&array, None, Some(&mut texture)) {
                note = format!(" (not with shader-readable pictures: {e})");
                array.BindFlags = D3D11_BIND_DECODER.0 as u32;
                texture = None;
            }
        }
        if texture.is_none() {
            device
                .CreateTexture2D(&array, None, Some(&mut texture))
                .map_err(|e| format!("CreateTexture2D for {} pictures of {}x{}: {e}{note}", array.ArraySize, array.Width, array.Height))?;
        }
        let texture = texture.ok_or("CreateTexture2D gave no texture")?;
        for slice in 0..array.ArraySize {
            let view = D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC {
                DecodeProfile: profile,
                ViewDimension: D3D11_VDOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VDOV { ArraySlice: slice } },
            };
            let mut made = None;
            video
                .CreateVideoDecoderOutputView(&texture, &view, Some(&mut made))
                .map_err(|e| format!("CreateVideoDecoderOutputView {slice} of {} for {name}: {e}", array.ArraySize))?;
        }
        video.CreateVideoDecoder(&desc, &config).map_err(|e| format!("CreateVideoDecoder for {name}: {e}"))?;
        Ok(format!("the same setup works now, with {name}{note}"))
    }
}

/// What stopped `decoder`, a D3D11VA one, a line each: FFmpeg's own last lines, its GPU and that
/// GPU's driver, and what its device answers to the same steps now.
fn describe(decoder: &VideoDecoder) -> Vec<String> {
    let mut told = Vec::new();
    let said = lines();
    if !said.is_empty() {
        told.push(format!("FFmpeg said: {}", said.join(" | ")));
    }
    let bridged = decoder.d3d11_bridge.as_ref().map(|bridge| bridge.decode_device());
    let Some(device) = bridged.or(decoder.d3d11_device.as_ref()) else { return told };
    let gpu = gpu_adapters::renderer_gpu(device.as_raw()).unwrap_or_else(|| "an unknown GPU".to_owned());
    let driver = gpu_adapters::renderer_driver(device.as_raw()).unwrap_or_else(|| "no driver version".to_owned());
    told.push(format!("on {gpu} ({driver})"));
    let Some(asked) = Asked::of(decoder) else { return told };
    let started = Instant::now();
    let (Ok(answer) | Err(answer)) = set_up(device, &asked);
    told.push(format!("{}: {answer} (asked in {} ms)", asked.name(), started.elapsed().as_millis()));
    told
}

/// Logs what stopped `decoder` (`describe`).
pub(in crate::media) fn log(decoder: &VideoDecoder) {
    for line in describe(decoder) {
        eprintln!("nightjar: D3D11VA: {line}");
    }
}

#[cfg(test)]
mod tests;
