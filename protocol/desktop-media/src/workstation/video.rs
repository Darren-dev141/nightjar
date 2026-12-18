//! Work video surface presentation adapter bridging `nightjar_core::work_video`
//! tracks and decoded frames into per-surface presentation buffers keyed by
//! [`SurfaceKey`].
//!
//! Includes [`DecodingWorkVideoSink`], which decodes incoming whole-frame
//! H.264 / HEVC / AV1 pictures via Nightjar Desktop's `media::VideoDecoder`
//! into tightly bounded, zero-on-clear [`DecodedWorkFrame`] buffers ready for
//! SDL3 multi-window texture presentation.
//!
//! Receiving a frame never grants input; only presenting a frame for an exact
//! surface key advances its presented revision, and `clear_surface` / `clear_all`
//! immediately wipes every buffered frame and decoder context so stale pixels
//! are never left visible on focus loss, detach, handoff, or revocation.

use std::collections::{BTreeMap, BTreeSet};

use nightjar_core::video::{
    COLORSPACE_REC_601, COLORSPACE_REC_2020, Frame, FrameType, VIDEO_FORMAT_MASK_AV1,
    VIDEO_FORMAT_MASK_H264, VIDEO_FORMAT_MASK_H265,
};
use nightjar_core::work_video::{Error as VideoError, Picture, Track, Video};
use nightjar_policy::workstation::windows::{SurfaceKey, WindowController};

use super::volatile_zero_bytes;
use crate::media::{
    AGAIN, Codec, FRAME_NV12, FRAME_P010, FRAME_YUV420P, FRAME_YUV420P10, FRAME_YUV444P,
    FRAME_YUV444P10, FRAME_YUV444P16, Frame as DecodedMediaFrame, Hardware, Received, VideoDecoder,
};

/// Maximum decoded frame payload retained per surface (32 MiB ceiling).
pub const MAX_SURFACE_FRAME_BYTES: usize = 32 * 1024 * 1024;

/// Maps a negotiated `rubylight-work/1` `VIDEO_FORMAT_*` mask into Nightjar's decoder codec.
pub fn codec_for_work_format(format: u32) -> Option<Codec> {
    if format & VIDEO_FORMAT_MASK_H264 != 0 {
        Some(Codec::H264)
    } else if format & VIDEO_FORMAT_MASK_H265 != 0 {
        Some(Codec::Hevc)
    } else if format & VIDEO_FORMAT_MASK_AV1 != 0 {
        Some(Codec::Av1)
    } else {
        None
    }
}

/// Decoded CPU pixel planes staged for SDL3 texture upload on one Work surface.
///
/// Every byte buffer is explicitly zeroed on `wipe()` and on `Drop` so no sensitive
/// workstation pixels linger in heap memory after clear, focus loss, or teardown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodedWorkPixels {
    /// Tightly packed 8-bit 4:2:0 planar Y, U, V (`SDL_PIXELFORMAT_IYUV`).
    Yuv420p {
        y: Vec<u8>,
        u: Vec<u8>,
        v: Vec<u8>,
        y_pitch: usize,
        uv_pitch: usize,
        full_range: bool,
        colorspace: u8,
    },
    /// Tightly packed 8-bit 4:2:0 semi-planar Y + interleaved UV (`SDL_PIXELFORMAT_NV12`).
    Nv12 {
        y: Vec<u8>,
        uv: Vec<u8>,
        y_pitch: usize,
        uv_pitch: usize,
        full_range: bool,
        colorspace: u8,
    },
    /// Packed 8-bit sRGB RGBA32 (`SDL_PIXELFORMAT_RGBA32`), used for 4:4:4 and 10-bit pictures.
    Rgba32 { bytes: Vec<u8>, pitch: usize },
}

impl DecodedWorkPixels {
    /// Total pixel bytes currently allocated.
    pub fn byte_len(&self) -> usize {
        match self {
            Self::Yuv420p { y, u, v, .. } => y.len() + u.len() + v.len(),
            Self::Nv12 { y, uv, .. } => y.len() + uv.len(),
            Self::Rgba32 { bytes, .. } => bytes.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.byte_len() == 0
    }

    /// Immediately overwrites every pixel byte with zero and clears the vectors.
    pub fn wipe(&mut self) {
        match self {
            Self::Yuv420p { y, u, v, .. } => {
                volatile_zero_bytes(y);
                y.clear();
                volatile_zero_bytes(u);
                u.clear();
                volatile_zero_bytes(v);
                v.clear();
            }
            Self::Nv12 { y, uv, .. } => {
                volatile_zero_bytes(y);
                y.clear();
                volatile_zero_bytes(uv);
                uv.clear();
            }
            Self::Rgba32 { bytes, .. } => {
                volatile_zero_bytes(bytes);
                bytes.clear();
            }
        }
    }
}

impl Drop for DecodedWorkPixels {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// One decoded workstation video frame ready to upload to a surface's SDL3 window texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedWorkFrame {
    pub surface: SurfaceKey,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub hdr: bool,
    pub full_range: bool,
    pub colorspace: u8,
    pub frame_number: u32,
    pub is_idr: bool,
    pub pixels: DecodedWorkPixels,
}

impl DecodedWorkFrame {
    /// Immediately zeroes all pixel bytes and clears frame dimensions.
    pub fn wipe(&mut self) {
        self.pixels.wipe();
        self.width = 0;
        self.height = 0;
    }
}

struct SurfaceDecoderSlot {
    codec: Codec,
    decoder: VideoDecoder,
}

/// Real per-surface H.264 / HEVC / AV1 software-decoding [`WorkVideoSink`].
///
/// Decodes incoming whole-frame `rubylight-work/1` pictures via Nightjar Desktop's
/// `media::VideoDecoder` (FFmpeg with rav1d / libde265 / openh264 software floors),
/// stages bounded zero-on-clear [`DecodedWorkFrame`]s per [`SurfaceKey`], and tracks
/// dirty/cleared surfaces so the SDL3 multi-window presenter uploads or blanks each
/// window immediately.
#[derive(Default)]
pub struct DecodingWorkVideoSink {
    decoders: BTreeMap<SurfaceKey, SurfaceDecoderSlot>,
    frames: BTreeMap<SurfaceKey, DecodedWorkFrame>,
    dirty_surfaces: BTreeSet<SurfaceKey>,
    pending_clears: BTreeSet<SurfaceKey>,
    clear_all_pending: bool,
    presented_count: u64,
    decode_failure_count: u64,
    clear_count: u64,
}

impl DecodingWorkVideoSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn decoded_frame(&self, surface: SurfaceKey) -> Option<&DecodedWorkFrame> {
        self.frames.get(&surface)
    }

    pub fn decoded_surface_count(&self) -> usize {
        self.frames.len()
    }

    pub fn active_decoder_count(&self) -> usize {
        self.decoders.len()
    }

    pub fn presented_count(&self) -> u64 {
        self.presented_count
    }

    pub fn decode_failure_count(&self) -> u64 {
        self.decode_failure_count
    }

    pub fn clear_count(&self) -> u64 {
        self.clear_count
    }

    /// Returns and clears the list of surfaces with newly decoded frames waiting
    /// to be uploaded and presented onto their SDL3 windows.
    pub fn take_dirty_surfaces(&mut self) -> Vec<SurfaceKey> {
        std::mem::take(&mut self.dirty_surfaces)
            .into_iter()
            .collect()
    }

    /// Returns and clears pending window clear directives: `(clear_all, surfaces)`.
    pub fn take_pending_clears(&mut self) -> (bool, Vec<SurfaceKey>) {
        let all = std::mem::replace(&mut self.clear_all_pending, false);
        let surfaces = std::mem::take(&mut self.pending_clears)
            .into_iter()
            .collect();
        (all, surfaces)
    }

    fn ensure_decoder(
        &mut self,
        surface: SurfaceKey,
        codec: Codec,
    ) -> Result<&mut VideoDecoder, String> {
        let needs_open = self
            .decoders
            .get(&surface)
            .is_none_or(|slot| slot.codec != codec);
        if needs_open {
            // Drop any previous codec's decoder before opening the new one so old
            // reference pictures never survive a codec switch.
            self.decoders.remove(&surface);
            let decoder = VideoDecoder::open(codec, Hardware::None, 2, false)?;
            self.decoders
                .insert(surface, SurfaceDecoderSlot { codec, decoder });
        }
        Ok(&mut self
            .decoders
            .get_mut(&surface)
            .expect("inserted slot")
            .decoder)
    }

    /// Decodes one whole-frame H.264 / HEVC / AV1 bitstream picture for `surface` and
    /// stages the decoded pixel buffer for SDL3 presentation. Returns `false` on any
    /// decode or format error so the caller requests an IDR.
    pub fn decode_bitstream(
        &mut self,
        surface: SurfaceKey,
        track: Track,
        frame_number: u32,
        is_idr: bool,
        bitstream: &[u8],
    ) -> bool {
        let Some(codec) = codec_for_work_format(track.format) else {
            self.decode_failure_count += 1;
            return false;
        };
        if bitstream.is_empty() || track.video_width == 0 || track.video_height == 0 {
            self.decode_failure_count += 1;
            return false;
        }
        let Ok(decoder) = self.ensure_decoder(surface, codec) else {
            self.decode_failure_count += 1;
            return false;
        };

        let pts = i64::from(frame_number);
        let mut status = decoder.send(bitstream, pts);
        if status == AGAIN {
            // Drain any held picture and retry the packet once.
            while matches!(decoder.receive(), Received::Frame(_)) {}
            status = decoder.send(bitstream, pts);
        }
        if status < 0 {
            // Drop decoder context on stream/decode error so next IDR starts clean.
            self.decoders.remove(&surface);
            self.decode_failure_count += 1;
            return false;
        }

        let mut latest: Option<DecodedMediaFrame> = None;
        loop {
            match decoder.receive() {
                Received::Frame(pic) => latest = Some(pic),
                Received::None => break,
                Received::Error => {
                    self.decoders.remove(&surface);
                    self.decode_failure_count += 1;
                    return false;
                }
            }
        }

        let Some(decoded_pic) = latest else {
            self.decode_failure_count += 1;
            return false;
        };

        let Some(decoded_frame) =
            extract_decoded_frame(surface, track, frame_number, is_idr, &decoded_pic)
        else {
            self.decode_failure_count += 1;
            return false;
        };

        if let Some(mut old) = self.frames.insert(surface, decoded_frame) {
            old.wipe();
        }
        self.pending_clears.remove(&surface);
        self.dirty_surfaces.insert(surface);
        self.presented_count += 1;
        true
    }
}

impl WorkVideoSink for DecodingWorkVideoSink {
    fn present_frame(&mut self, surface: SurfaceKey, track: Track, frame: &Frame) -> bool {
        self.decode_bitstream(
            surface,
            track,
            frame.number,
            frame.frame_type == FrameType::Idr,
            frame.data(),
        )
    }

    fn clear_surface(&mut self, surface: SurfaceKey) {
        if let Some(mut old) = self.frames.remove(&surface) {
            old.wipe();
        }
        self.decoders.remove(&surface);
        self.dirty_surfaces.remove(&surface);
        self.pending_clears.insert(surface);
        self.clear_count += 1;
    }

    fn clear_all(&mut self) {
        for (_, mut old) in std::mem::take(&mut self.frames) {
            old.wipe();
        }
        self.decoders.clear();
        self.dirty_surfaces.clear();
        self.pending_clears.clear();
        self.clear_all_pending = true;
        self.clear_count += 1;
    }
}

impl Drop for DecodingWorkVideoSink {
    fn drop(&mut self) {
        self.clear_all();
    }
}

fn copy_plane_rows(
    src: *const u8,
    stride: i32,
    row_bytes: usize,
    height: usize,
) -> Option<Vec<u8>> {
    if src.is_null() || stride <= 0 || row_bytes == 0 || height == 0 {
        return None;
    }
    let stride = stride as usize;
    if stride < row_bytes {
        return None;
    }
    let total = row_bytes.checked_mul(height)?;
    if total > MAX_SURFACE_FRAME_BYTES {
        return None;
    }
    let mut out = vec![0u8; total];
    for row in 0..height {
        // SAFETY: FFmpeg guarantees `src` holds at least `height * stride` readable bytes.
        let src_row = unsafe { std::slice::from_raw_parts(src.add(row * stride), row_bytes) };
        let dst_start = row * row_bytes;
        out[dst_start..dst_start + row_bytes].copy_from_slice(src_row);
    }
    Some(out)
}

#[inline]
fn ycbcr_to_rgba(y_norm: f32, cb_norm: f32, cr_norm: f32, colorspace: u8) -> [u8; 4] {
    let (kr, kb) = match colorspace {
        COLORSPACE_REC_601 => (0.299f32, 0.114f32),
        COLORSPACE_REC_2020 => (0.2627f32, 0.0593f32),
        _ => (0.2126f32, 0.0722f32), // Rec. 709 default
    };
    let kg = 1.0 - kr - kb;
    let r = y_norm + 2.0 * (1.0 - kr) * cr_norm;
    let b = y_norm + 2.0 * (1.0 - kb) * cb_norm;
    let g =
        y_norm - (2.0 * kb * (1.0 - kb) / kg) * cb_norm - (2.0 * kr * (1.0 - kr) / kg) * cr_norm;
    [
        (r.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (g.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (b.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        255,
    ]
}

#[inline]
fn normalize_8bit(y: u8, u: u8, v: u8, full_range: bool) -> (f32, f32, f32) {
    if full_range {
        (
            f32::from(y) / 255.0,
            (f32::from(u) - 128.0) / 255.0,
            (f32::from(v) - 128.0) / 255.0,
        )
    } else {
        (
            (f32::from(y) - 16.0) / 219.0,
            (f32::from(u) - 128.0) / 224.0,
            (f32::from(v) - 128.0) / 224.0,
        )
    }
}

#[inline]
fn normalize_10bit(y: u16, u: u16, v: u16, full_range: bool) -> (f32, f32, f32) {
    if full_range {
        (
            f32::from(y) / 1023.0,
            (f32::from(u) - 512.0) / 1023.0,
            (f32::from(v) - 512.0) / 1023.0,
        )
    } else {
        (
            (f32::from(y) - 64.0) / 876.0,
            (f32::from(u) - 512.0) / 896.0,
            (f32::from(v) - 512.0) / 896.0,
        )
    }
}

struct PlanarSpec {
    width: usize,
    height: usize,
    chroma444: bool,
    ten_bit: bool,
    high_bits_16: bool,
    full_range: bool,
    colorspace: u8,
}

fn convert_planar_to_rgba32(
    spec: PlanarSpec,
    data: [*mut u8; 3],
    linesize: [i32; 3],
) -> Option<DecodedWorkPixels> {
    let PlanarSpec {
        width,
        height,
        chroma444,
        ten_bit,
        high_bits_16,
        full_range,
        colorspace,
    } = spec;
    if data[0].is_null()
        || data[1].is_null()
        || data[2].is_null()
        || linesize[0] <= 0
        || linesize[1] <= 0
        || linesize[2] <= 0
    {
        return None;
    }
    let pitch = width.checked_mul(4)?;
    let total = pitch.checked_mul(height)?;
    if total > MAX_SURFACE_FRAME_BYTES {
        return None;
    }
    let y_stride = linesize[0] as usize;
    let u_stride = linesize[1] as usize;
    let v_stride = linesize[2] as usize;
    let sample_bytes = if ten_bit { 2 } else { 1 };
    let chroma_w = if chroma444 { width } else { width.div_ceil(2) };
    if y_stride < width * sample_bytes
        || u_stride < chroma_w * sample_bytes
        || v_stride < chroma_w * sample_bytes
    {
        return None;
    }

    let mut rgba = vec![0u8; total];
    let shift = if high_bits_16 { 6 } else { 0 };
    for y in 0..height {
        let cy = if chroma444 { y } else { y / 2 };
        let dst_row = &mut rgba[y * pitch..(y + 1) * pitch];
        if ten_bit {
            // SAFETY: FFmpeg guarantees plane 0 (`data[0]`) holds at least `height * y_stride` readable bytes,
            // and `y_stride >= width * 2` was checked above.
            let y_row = unsafe { std::slice::from_raw_parts(data[0].add(y * y_stride), width * 2) };
            // SAFETY: FFmpeg guarantees plane 1 (`data[1]`) holds at least `chroma_h * u_stride` readable bytes,
            // and `u_stride >= chroma_w * 2` was checked above.
            let u_row =
                unsafe { std::slice::from_raw_parts(data[1].add(cy * u_stride), chroma_w * 2) };
            // SAFETY: FFmpeg guarantees plane 2 (`data[2]`) holds at least `chroma_h * v_stride` readable bytes,
            // and `v_stride >= chroma_w * 2` was checked above.
            let v_row =
                unsafe { std::slice::from_raw_parts(data[2].add(cy * v_stride), chroma_w * 2) };
            for x in 0..width {
                let cx = if chroma444 { x } else { x / 2 };
                let yv = u16::from_le_bytes([y_row[x * 2], y_row[x * 2 + 1]]) >> shift;
                let uv = u16::from_le_bytes([u_row[cx * 2], u_row[cx * 2 + 1]]) >> shift;
                let vv = u16::from_le_bytes([v_row[cx * 2], v_row[cx * 2 + 1]]) >> shift;
                let (yn, cb, cr) = normalize_10bit(yv & 0x3FF, uv & 0x3FF, vv & 0x3FF, full_range);
                let px = ycbcr_to_rgba(yn, cb, cr, colorspace);
                dst_row[x * 4..x * 4 + 4].copy_from_slice(&px);
            }
        } else {
            // SAFETY: FFmpeg guarantees plane 0 (`data[0]`) holds at least `height * y_stride` readable bytes,
            // and `y_stride >= width` was checked above.
            let y_row = unsafe { std::slice::from_raw_parts(data[0].add(y * y_stride), width) };
            // SAFETY: FFmpeg guarantees plane 1 (`data[1]`) holds at least `chroma_h * u_stride` readable bytes,
            // and `u_stride >= chroma_w` was checked above.
            let u_row = unsafe { std::slice::from_raw_parts(data[1].add(cy * u_stride), chroma_w) };
            // SAFETY: FFmpeg guarantees plane 2 (`data[2]`) holds at least `chroma_h * v_stride` readable bytes,
            // and `v_stride >= chroma_w` was checked above.
            let v_row = unsafe { std::slice::from_raw_parts(data[2].add(cy * v_stride), chroma_w) };
            for x in 0..width {
                let cx = if chroma444 { x } else { x / 2 };
                let (yn, cb, cr) = normalize_8bit(y_row[x], u_row[cx], v_row[cx], full_range);
                let px = ycbcr_to_rgba(yn, cb, cr, colorspace);
                dst_row[x * 4..x * 4 + 4].copy_from_slice(&px);
            }
        }
    }
    Some(DecodedWorkPixels::Rgba32 { bytes: rgba, pitch })
}

fn convert_p010_to_rgba32(
    width: usize,
    height: usize,
    data: [*mut u8; 3],
    linesize: [i32; 3],
    full_range: bool,
    colorspace: u8,
) -> Option<DecodedWorkPixels> {
    if data[0].is_null() || data[1].is_null() || linesize[0] <= 0 || linesize[1] <= 0 {
        return None;
    }
    let pitch = width.checked_mul(4)?;
    let total = pitch.checked_mul(height)?;
    if total > MAX_SURFACE_FRAME_BYTES {
        return None;
    }
    let y_stride = linesize[0] as usize;
    let uv_stride = linesize[1] as usize;
    let chroma_w = width.div_ceil(2);
    if y_stride < width * 2 || uv_stride < chroma_w * 4 {
        return None;
    }
    let mut rgba = vec![0u8; total];
    for y in 0..height {
        let cy = y / 2;
        let dst_row = &mut rgba[y * pitch..(y + 1) * pitch];
        // SAFETY: FFmpeg guarantees P010 luma plane (`data[0]`) holds at least `height * y_stride` readable bytes,
        // and `y_stride >= width * 2` was checked above.
        let y_row = unsafe { std::slice::from_raw_parts(data[0].add(y * y_stride), width * 2) };
        // SAFETY: FFmpeg guarantees P010 interleaved chroma plane (`data[1]`) holds at least `(height / 2) * uv_stride`
        // readable bytes, and `uv_stride >= chroma_w * 4` was checked above.
        let uv_row =
            unsafe { std::slice::from_raw_parts(data[1].add(cy * uv_stride), chroma_w * 4) };
        for x in 0..width {
            let cx = x / 2;
            let yv = u16::from_le_bytes([y_row[x * 2], y_row[x * 2 + 1]]) >> 6;
            let uv = u16::from_le_bytes([uv_row[cx * 4], uv_row[cx * 4 + 1]]) >> 6;
            let vv = u16::from_le_bytes([uv_row[cx * 4 + 2], uv_row[cx * 4 + 3]]) >> 6;
            let (yn, cb, cr) = normalize_10bit(yv, uv, vv, full_range);
            let px = ycbcr_to_rgba(yn, cb, cr, colorspace);
            dst_row[x * 4..x * 4 + 4].copy_from_slice(&px);
        }
    }
    Some(DecodedWorkPixels::Rgba32 { bytes: rgba, pitch })
}

fn extract_decoded_frame(
    surface: SurfaceKey,
    track: Track,
    frame_number: u32,
    is_idr: bool,
    decoded: &DecodedMediaFrame,
) -> Option<DecodedWorkFrame> {
    let info = decoded.info();
    if info.width <= 0 || info.height <= 0 {
        return None;
    }
    let width = info.width as usize;
    let height = info.height as usize;
    let full_range = track.full_range || info.color_range == 2;
    let colorspace = track.colorspace;

    let pixels = match info.kind {
        FRAME_YUV420P => {
            let cw = width.div_ceil(2);
            let ch = height.div_ceil(2);
            let total = width
                .checked_mul(height)?
                .checked_add(cw.checked_mul(ch)?.checked_mul(2)?)?;
            if total > MAX_SURFACE_FRAME_BYTES {
                return None;
            }
            let y = copy_plane_rows(info.data[0], info.linesize[0], width, height)?;
            let u = copy_plane_rows(info.data[1], info.linesize[1], cw, ch)?;
            let v = copy_plane_rows(info.data[2], info.linesize[2], cw, ch)?;
            DecodedWorkPixels::Yuv420p {
                y,
                u,
                v,
                y_pitch: width,
                uv_pitch: cw,
                full_range,
                colorspace,
            }
        }
        FRAME_NV12 => {
            let ch = height.div_ceil(2);
            let uv_row_bytes = width.div_ceil(2).checked_mul(2)?;
            let total = width
                .checked_mul(height)?
                .checked_add(uv_row_bytes.checked_mul(ch)?)?;
            if total > MAX_SURFACE_FRAME_BYTES {
                return None;
            }
            let y = copy_plane_rows(info.data[0], info.linesize[0], width, height)?;
            let uv = copy_plane_rows(info.data[1], info.linesize[1], uv_row_bytes, ch)?;
            DecodedWorkPixels::Nv12 {
                y,
                uv,
                y_pitch: width,
                uv_pitch: uv_row_bytes,
                full_range,
                colorspace,
            }
        }
        FRAME_P010 => convert_p010_to_rgba32(
            width,
            height,
            info.data,
            info.linesize,
            full_range,
            colorspace,
        )?,
        FRAME_YUV444P => convert_planar_to_rgba32(
            PlanarSpec {
                width,
                height,
                chroma444: true,
                ten_bit: false,
                high_bits_16: false,
                full_range,
                colorspace,
            },
            info.data,
            info.linesize,
        )?,
        FRAME_YUV420P10 => convert_planar_to_rgba32(
            PlanarSpec {
                width,
                height,
                chroma444: false,
                ten_bit: true,
                high_bits_16: false,
                full_range,
                colorspace,
            },
            info.data,
            info.linesize,
        )?,
        FRAME_YUV444P10 => convert_planar_to_rgba32(
            PlanarSpec {
                width,
                height,
                chroma444: true,
                ten_bit: true,
                high_bits_16: false,
                full_range,
                colorspace,
            },
            info.data,
            info.linesize,
        )?,
        FRAME_YUV444P16 => convert_planar_to_rgba32(
            PlanarSpec {
                width,
                height,
                chroma444: true,
                ten_bit: true,
                high_bits_16: true,
                full_range,
                colorspace,
            },
            info.data,
            info.linesize,
        )?,
        _ => return None,
    };

    Some(DecodedWorkFrame {
        surface,
        width: info.width as u32,
        height: info.height as u32,
        format: track.format,
        hdr: track.hdr,
        full_range,
        colorspace,
        frame_number,
        is_idr,
        pixels,
    })
}

/// Metadata and pixel/bitstream state for one presented workstation surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresentedSurfaceFrame {
    pub surface: SurfaceKey,
    pub revision: u64,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub hdr: bool,
    pub full_range: bool,
    pub frame_number: u32,
    pub is_idr: bool,
    /// Last decoded/staged frame payload bytes; wiped immediately on clear/detach.
    pub payload: Vec<u8>,
}

/// Sink notified when a workstation video frame is presented or cleared on a surface.
pub trait WorkVideoSink {
    /// Decodes/uploads a frame for `surface` with negotiated `track` parameters.
    /// Returning `false` reports decode/present failure so the caller requests an IDR.
    fn present_frame(&mut self, surface: SurfaceKey, track: Track, frame: &Frame) -> bool;

    /// Immediately clears any presented pixels on `surface` (e.g. black/blank frame).
    fn clear_surface(&mut self, surface: SurfaceKey);

    /// Immediately clears every managed surface.
    fn clear_all(&mut self);
}

/// Default in-memory sink used when no GPU/SDL3 texture backend is attached (and in unit tests).
#[derive(Default)]
pub struct NoopVideoSink {
    pub presented_count: u64,
    pub cleared_surfaces: Vec<SurfaceKey>,
    pub clear_all_count: u64,
}

impl WorkVideoSink for NoopVideoSink {
    fn present_frame(&mut self, _surface: SurfaceKey, _track: Track, _frame: &Frame) -> bool {
        self.presented_count += 1;
        true
    }

    fn clear_surface(&mut self, surface: SurfaceKey) {
        self.cleared_surfaces.push(surface);
    }

    fn clear_all(&mut self) {
        self.clear_all_count += 1;
    }
}

/// Per-surface Work video adapter tracking active surface frames and enforcing immediate wipe
/// on detach, focus loss, handoff, or revocation.
#[derive(Default)]
pub struct WorkVideoAdapter {
    surfaces: BTreeMap<SurfaceKey, PresentedSurfaceFrame>,
    idr_requested: BTreeMap<SurfaceKey, bool>,
}

impl WorkVideoAdapter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Presents one authenticated [`Picture`] from [`Video`] through `sink` and updates the
    /// [`WindowController`]'s presented frame state. On sink failure, marks the surface as needing
    /// an independent keyframe and never retains partial pixels.
    pub fn present_picture<S: WorkVideoSink>(
        &mut self,
        video: &mut Video,
        controller: &mut WindowController,
        picture: Picture,
        sink: &mut S,
    ) -> Result<(), VideoError> {
        let surface = picture.surface();
        let revision = picture.revision();
        let mut staged: Option<PresentedSurfaceFrame> = None;

        let needs_idr = self.needs_idr(surface);
        let result = video.present(controller, picture, |track, frame| {
            // H2: When a keyframe was requested (e.g. after focus-loss clearing), reject
            // non-IDR delta frames until an independent IDR frame arrives cleanly.
            if needs_idr && frame.frame_type != FrameType::Idr {
                return false;
            }
            if !sink.present_frame(surface, track, frame) {
                return false;
            }
            let data = frame.data();
            let payload = if data.len() <= MAX_SURFACE_FRAME_BYTES {
                data.to_vec()
            } else {
                Vec::new()
            };
            staged = Some(PresentedSurfaceFrame {
                surface,
                revision,
                width: track.video_width,
                height: track.video_height,
                format: track.format,
                hdr: track.hdr,
                full_range: track.full_range,
                frame_number: frame.number,
                is_idr: frame.frame_type == FrameType::Idr,
                payload,
            });
            true
        });

        match result {
            Ok(()) => {
                if let Some(frame) = staged {
                    self.surfaces.insert(surface, frame);
                    self.idr_requested.remove(&surface);
                }
                Ok(())
            }
            Err(err) => {
                self.idr_requested.insert(surface, true);
                Err(err)
            }
        }
    }

    /// Records a directly decoded frame (used by local presentation tests and
    /// monitor/window surface bridges). Returns `false` if dimensions are zero or
    /// `payload` exceeds the bounded ceiling.
    pub fn record_presented_frame(&mut self, frame: PresentedSurfaceFrame) -> bool {
        if frame.width == 0 || frame.height == 0 || frame.payload.len() > MAX_SURFACE_FRAME_BYTES {
            return false;
        }
        let surface = frame.surface;
        self.surfaces.insert(surface, frame);
        self.idr_requested.remove(&surface);
        true
    }

    /// Returns the last presented frame for `surface`, if not cleared.
    pub fn frame(&self, surface: SurfaceKey) -> Option<&PresentedSurfaceFrame> {
        self.surfaces.get(&surface)
    }

    /// Number of surfaces currently holding a presented frame.
    pub fn presented_surface_count(&self) -> usize {
        self.surfaces.len()
    }

    /// Whether `surface` currently needs a keyframe refresh.
    pub fn needs_idr(&self, surface: SurfaceKey) -> bool {
        self.idr_requested.get(&surface).copied().unwrap_or(false)
    }

    /// Marks `surface` as needing a keyframe.
    pub fn mark_idr_needed(&mut self, surface: SurfaceKey) {
        self.idr_requested.insert(surface, true);
    }

    /// Immediately wipes and drops the buffered frame for `surface` and notifies `sink`.
    pub fn clear_surface<S: WorkVideoSink>(&mut self, surface: SurfaceKey, sink: &mut S) {
        if let Some(mut frame) = self.surfaces.remove(&surface) {
            volatile_zero_bytes(&mut frame.payload);
            frame.payload.clear();
        }
        self.idr_requested.remove(&surface);
        sink.clear_surface(surface);
    }

    /// Immediately wipes and drops all buffered frames across every surface and notifies `sink`.
    /// Must run on focus loss, ReleaseInput, detach, disconnect, handoff, or revocation.
    pub fn clear_all<S: WorkVideoSink>(&mut self, sink: &mut S) {
        for (_, mut frame) in std::mem::take(&mut self.surfaces) {
            volatile_zero_bytes(&mut frame.payload);
            frame.payload.clear();
        }
        self.idr_requested.clear();
        sink.clear_all();
    }

    /// Retains only surfaces present in `live`, wiping and clearing any removed/re-incarnated ones.
    pub fn retain_surfaces<S: WorkVideoSink>(
        &mut self,
        live: &[SurfaceKey],
        sink: &mut S,
    ) -> usize {
        let stale: Vec<SurfaceKey> = self
            .surfaces
            .keys()
            .copied()
            .filter(|key| !live.contains(key))
            .collect();
        let removed = stale.len();
        for key in stale {
            self.clear_surface(key, sink);
        }
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightjar_policy::workstation::windows::{Incarnation, WindowId};

    fn key(window: u64, incarnation: u64) -> SurfaceKey {
        SurfaceKey::new(WindowId::new(window), Incarnation::new(incarnation))
    }

    fn sample_frame(
        surface: SurfaceKey,
        revision: u64,
        width: u32,
        height: u32,
        payload: Vec<u8>,
    ) -> PresentedSurfaceFrame {
        PresentedSurfaceFrame {
            surface,
            revision,
            width,
            height,
            format: 0x0100,
            hdr: false,
            full_range: false,
            frame_number: revision as u32,
            is_idr: revision == 1,
            payload,
        }
    }

    #[test]
    fn clear_all_wipes_frames_immediately_on_detach_or_revocation() {
        let mut adapter = WorkVideoAdapter::new();
        let mut sink = NoopVideoSink::default();
        let k1 = key(1, 1);
        let k2 = key(2, 1);

        assert!(adapter.record_presented_frame(sample_frame(k1, 1, 1280, 720, vec![0xAA; 64])));
        assert!(adapter.record_presented_frame(sample_frame(k2, 2, 800, 600, vec![0xBB; 32])));
        assert_eq!(adapter.presented_surface_count(), 2);
        assert_eq!(adapter.frame(k1).unwrap().revision, 1);

        adapter.clear_surface(k1, &mut sink);
        assert!(adapter.frame(k1).is_none());
        assert_eq!(adapter.presented_surface_count(), 1);
        assert_eq!(sink.cleared_surfaces, vec![k1]);

        adapter.clear_all(&mut sink);
        assert_eq!(adapter.presented_surface_count(), 0);
        assert!(adapter.frame(k2).is_none());
        assert_eq!(sink.clear_all_count, 1);
    }

    #[test]
    fn retain_surfaces_drops_reincarnated_and_removed_windows() {
        let mut adapter = WorkVideoAdapter::new();
        let mut sink = NoopVideoSink::default();
        let k1 = key(1, 1);
        let k2_old = key(2, 1);
        let k2_new = key(2, 2);

        adapter.record_presented_frame(sample_frame(k1, 1, 1280, 720, vec![1; 16]));
        adapter.record_presented_frame(sample_frame(k2_old, 1, 640, 480, vec![2; 16]));

        let removed = adapter.retain_surfaces(&[k1, k2_new], &mut sink);
        assert_eq!(removed, 1);
        assert!(adapter.frame(k1).is_some());
        assert!(adapter.frame(k2_old).is_none());
        assert_eq!(sink.cleared_surfaces, vec![k2_old]);
    }

    #[test]
    fn oversize_frame_payload_is_rejected() {
        let mut adapter = WorkVideoAdapter::new();
        let k1 = key(1, 1);
        assert!(!adapter.record_presented_frame(sample_frame(k1, 1, 0, 720, vec![])));
        assert!(!adapter.record_presented_frame(sample_frame(
            k1,
            1,
            1920,
            1080,
            vec![0; MAX_SURFACE_FRAME_BYTES + 1],
        )));
        assert_eq!(adapter.presented_surface_count(), 0);
    }

    fn test_track(surface: SurfaceKey, format: u32, width: u32, height: u32) -> Track {
        Track {
            window: surface.window.raw(),
            incarnation: surface.incarnation.raw(),
            base: 1,
            x: 0,
            y: 0,
            width,
            height,
            scale_pct: 100,
            video_width: width,
            video_height: height,
            format,
            colorspace: 1, // Rec. 709
            hdr: false,
            packing: 0,
            full_range: false,
        }
    }

    #[test]
    fn decoding_sink_decodes_real_h264_hevc_and_av1_pictures_and_wipes_on_clear() {
        let mut sink = DecodingWorkVideoSink::new();
        let h264_key = key(10, 1);
        let hevc_key = key(20, 1);
        let av1_key = key(30, 1);

        // H.264 4:4:4 8-bit -> decoded to RGBA32.
        let h264_bytes = include_bytes!("../../tests/fixtures/h264-444-8.bin");
        assert!(sink.decode_bitstream(
            h264_key,
            test_track(h264_key, 0x0001, 256, 256),
            1,
            true,
            h264_bytes,
        ));
        let h264_frame = sink.decoded_frame(h264_key).expect("decoded H.264 frame");
        assert!(h264_frame.width > 0 && h264_frame.height > 0);
        assert!(!h264_frame.pixels.is_empty());

        // HEVC 4:2:0 8-bit -> decoded to YUV420p/NV12/RGBA32.
        let hevc_bytes = include_bytes!("../../tests/fixtures/hevc-420-8.bin");
        assert!(sink.decode_bitstream(
            hevc_key,
            test_track(hevc_key, 0x0100, 256, 256),
            1,
            true,
            hevc_bytes,
        ));
        let hevc_frame = sink.decoded_frame(hevc_key).expect("decoded HEVC frame");
        assert!(hevc_frame.width > 0 && hevc_frame.height > 0);
        assert!(!hevc_frame.pixels.is_empty());

        // AV1 4:2:0 8-bit -> decoded via FFmpeg/rav1d software floor.
        let av1_bytes = include_bytes!("../../tests/fixtures/av1-420-8.bin");
        assert!(sink.decode_bitstream(
            av1_key,
            test_track(av1_key, 0x1000, 256, 256),
            1,
            true,
            av1_bytes,
        ));
        let av1_frame = sink.decoded_frame(av1_key).expect("decoded AV1 frame");
        assert!(av1_frame.width > 0 && av1_frame.height > 0);
        assert!(!av1_frame.pixels.is_empty());

        assert_eq!(sink.decoded_surface_count(), 3);
        assert_eq!(sink.active_decoder_count(), 3);
        assert_eq!(sink.presented_count(), 3);
        assert_eq!(sink.take_dirty_surfaces().len(), 3);

        // Single-surface clear immediately wipes buffer + drops decoder for that surface only.
        sink.clear_surface(hevc_key);
        assert!(sink.decoded_frame(hevc_key).is_none());
        assert_eq!(sink.decoded_surface_count(), 2);
        assert_eq!(sink.active_decoder_count(), 2);
        let (all, cleared) = sink.take_pending_clears();
        assert!(!all);
        assert_eq!(cleared, vec![hevc_key]);

        // clear_all immediately wipes every remaining surface and decoder context.
        sink.clear_all();
        assert_eq!(sink.decoded_surface_count(), 0);
        assert_eq!(sink.active_decoder_count(), 0);
        let (all, cleared) = sink.take_pending_clears();
        assert!(all);
        assert!(cleared.is_empty());
    }

    #[test]
    fn decoding_sink_returns_false_on_corrupt_or_unsupported_bitstream_so_idr_is_requested() {
        let mut sink = DecodingWorkVideoSink::new();
        let surf = key(99, 1);

        // Unsupported codec format mask.
        assert!(!sink.decode_bitstream(
            surf,
            test_track(surf, 0x0000, 640, 360),
            1,
            true,
            &[0x00, 0x00, 0x01, 0x65],
        ));
        assert_eq!(sink.decode_failure_count(), 1);
        assert_eq!(sink.decoded_surface_count(), 0);

        // Empty bitstream.
        assert!(!sink.decode_bitstream(surf, test_track(surf, 0x0001, 640, 360), 2, false, &[],));
        assert_eq!(sink.decode_failure_count(), 2);

        // Corrupt garbage H.264 bytes -> cleanly returns false and leaves no stale pixels.
        assert!(!sink.decode_bitstream(
            surf,
            test_track(surf, 0x0001, 640, 360),
            3,
            false,
            &[0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02],
        ));
        assert_eq!(sink.decode_failure_count(), 3);
        assert!(sink.decoded_frame(surf).is_none());
        assert!(sink.take_dirty_surfaces().is_empty());
    }
}
