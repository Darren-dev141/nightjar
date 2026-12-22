//! rav1d software AV1 decoding: the last-resort floor when FFmpeg has no AV1 software decoder
//! to open, behind the same `send`/`receive` seam as the FFmpeg `VideoDecoder`.
//!
//! rav1d is a pure-Rust port of dav1d exposing dav1d's C ABI (`dav1d_open`, `dav1d_send_data`,
//! `dav1d_get_picture`, ...), so this wrapper speaks that ABI directly: an access unit (the same
//! temporal-unit bytes the FFmpeg AV1 decoder is fed, `media::VideoDecoder::send_packet` passes
//! AV1 data through untrimmed) goes in with `dav1d_send_data`, and planar pictures come out of
//! `dav1d_get_picture` as read-only planes in pooled `AVFrame`s (`FRAME_YUV420P`/`FRAME_YUV420P10`,
//! and the 4:4:4 kinds), which the presenter already uploads.
//!
//! Only opened by `VideoDecoder::open_for` for the software rung (`Hardware::None`, AV1) when
//! FFmpeg cannot open its AV1 decoder at all: FFmpeg-first behaviour is unchanged wherever
//! FFmpeg's AV1 decoder opens (libdav1d builds included).

use std::collections::VecDeque;
use std::ffi::{c_int, c_void};
use std::ptr::{self, NonNull};
use std::sync::Arc;

use nightjar_core::video::FrameBytes;
use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::headers::{DAV1D_PIXEL_LAYOUT_I420, DAV1D_PIXEL_LAYOUT_I444};
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib::{
    dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_data_wrap, dav1d_default_settings,
    dav1d_flush, dav1d_get_picture, dav1d_open, dav1d_picture_unref, dav1d_send_data,
};

use rav1d::src::send_sync_non_null::SendSyncNonNull;

use super::decoder::Received;
use super::decoder_io::{BUFFER_READ_ONLY, av_buffer_create, packet_in};
use super::ffi::*;
use super::frame::{Frame, FramePool};

/// The rav1d decode thread count for the FFmpeg plumbing's `threads` (pipeline's
/// `software_threads`, capped there at 4): a non-positive count asks for this machine's
/// parallelism, capped so a many-core host does not drown in rav1d workers (its own default
/// is up to 256 task threads).
fn thread_count(threads: c_int) -> c_int {
    if threads > 0 {
        return threads.clamp(1, 256);
    }
    std::thread::available_parallelism().map_or(4, |n| n.get().min(8)) as c_int
}

/// The largest picture to decode, in pixels: 8192x8192, the most an AV1 encoder in a PC makes.
/// A header can claim 65536x65536, and rav1d aborts the app when it cannot allocate a picture.
const MAX_PICTURE_PIXELS: u32 = 8192 * 8192;

/// A rav1d AV1 decoder with the FFmpeg decoder's seam: [`Self::send`] an access unit with its
/// pts, then [`Self::receive`] pictures until `Received::None`. Synchronous (`max_frame_delay`
/// 1, as the libdav1d FFmpeg wrapper is opened): a sent frame's picture comes out of the
/// `receive` right after it, tiles still parallel across the task threads.
pub(crate) struct SwAv1 {
    /// The rav1d context (`dav1d_open`'s, an opaque reference count rav1d owns); `None` once
    /// closed.
    context: Option<Dav1dContext>,
    /// The empty frame structures pictures are made from, shared with the `VideoDecoder` this
    /// floor stands inside (its own pool for a standalone decoder).
    frames: Arc<FramePool>,
    /// Pts of frames sent whose picture has not come out, in order: a picture's own timestamp
    /// (the `Dav1dDataProps` set at send) is preferred, this is the fallback.
    pending_pts: VecDeque<i64>,
}

// SAFETY: As for `VideoDecoder` (media/decoder.rs): the rav1d context moves between threads
// but is only accessed by its decoder thread; pictures it made are the pool's `AVFrame`s.
unsafe impl Send for SwAv1 {}

/// The data reference belongs to rav1d until its final tile reader lets go.
unsafe extern "C" fn release_input(_: *const u8, owner: Option<SendSyncNonNull<c_void>>) {
    if let Some(owner) = owner {
        // SAFETY: the one Arc reference transferred to dav1d_data_wrap, returned once.
        drop(unsafe { FrameBytes::from_raw(owner.as_ptr().as_ptr()) });
    }
}

fn input_data(data: &[u8], owner: Option<&FrameBytes>) -> Result<Dav1dData, i32> {
    let mut input = Dav1dData::default();
    if let Some((bytes, slice)) = owner.and_then(|b| packet_in(b, data, 0).map(|s| (b, s))) {
        let raw = bytes.clone().into_raw();
        // SAFETY: an Arc to immutable, thread-safe storage. The callback may run on any
        // decoder thread. All arguments pass rav1d 1.1.0's validation (non-null, a slice
        // length <= isize::MAX and a callback), after which its CBox takes the reference.
        let result = unsafe {
            let cookie = SendSyncNonNull::new_unchecked(NonNull::new_unchecked(raw.cast_mut()));
            dav1d_data_wrap(
                Some(NonNull::from(&mut input)),
                NonNull::new(slice.as_ptr().cast_mut()),
                slice.len(),
                Some(release_input),
                Some(cookie),
            )
        };
        if result.0 != 0 {
            return Err(result.0);
        }
    } else {
        // An arbitrary borrowed sample cannot outlive this call. Copy it into rav1d storage.
        // SAFETY: input is empty, the created buffer holds data.len() disjoint writable bytes.
        unsafe {
            let buffer = dav1d_data_create(Some(NonNull::from(&mut input)), data.len());
            if buffer.is_null() {
                return Err(-12); // AVERROR(ENOMEM)
            }
            ptr::copy_nonoverlapping(data.as_ptr(), buffer, data.len());
        }
    }
    Ok(input)
}

#[derive(Default)]
struct OutputPicture(Dav1dPicture);

impl Drop for OutputPicture {
    fn drop(&mut self) {
        // SAFETY: the original reference returned by get_picture, or an empty picture.
        unsafe { dav1d_picture_unref(Some(NonNull::from(&mut self.0))) };
        // rav1d 1.1 converts its replacement *empty* picture back to the C
        // ABI with a fresh, owned T.35 RawArc. RawArc has no Drop, even on
        // the EAGAIN path. Release just that reset reference before discard.
        if let Some(empty) = self.0.itut_t35_ref.take() {
            // SAFETY: unref created this reference with RawArc::from_arc.
            drop(unsafe { empty.into_arc() });
        }
    }
}

unsafe extern "C" fn release_picture(opaque: *mut c_void, _: *mut u8) {
    // SAFETY: the Box transferred to av_buffer_create, returned on the last AVFrame unref.
    drop(unsafe { Box::from_raw(opaque.cast::<OutputPicture>()) });
}

impl SwAv1 {
    /// Opens a decoder with `threads` rav1d task threads (0 asks `thread_count`), making
    /// pictures from `frames` (the uniting `VideoDecoder`'s pool, so pictures recycle the
    /// same structures an FFmpeg decoder's do; a standalone decoder passes a pool of its own).
    pub(super) fn with_pool(threads: c_int, frames: Arc<FramePool>) -> Result<Self, String> {
        // SAFETY: `dav1d_default_settings` writes the whole settings struct; it starts zeroed
        // as the C API's uninitialised `Dav1dSettings` a caller declares.
        let mut settings: Dav1dSettings = unsafe { std::mem::zeroed() };
        // SAFETY: `settings` is a live, aligned `Dav1dSettings` to write the defaults into.
        unsafe { dav1d_default_settings(NonNull::new_unchecked(&mut settings)) };
        settings.n_threads = thread_count(threads);
        // One frame in flight, as FFmpeg's libdav1d wrapper (`max_frame_delay` 1 in
        // `VideoDecoder::open_for`): no frame threading, so no added latency.
        settings.max_frame_delay = 1;
        settings.frame_size_limit = MAX_PICTURE_PIXELS;
        let mut context: Option<Dav1dContext> = None;
        // SAFETY: `context` is a live `Option<Dav1dContext>` to write the opened context (or
        // `None` on failure) to; `settings` is a live `Dav1dSettings` read for this call.
        let result = unsafe { dav1d_open(NonNull::new(&mut context), NonNull::new(&mut settings)) };
        match (result.0, context) {
            (0, Some(context)) => Ok(Self {
                context: Some(context),
                frames,
                pending_pts: VecDeque::new(),
            }),
            (code, _) => Err(format!("rav1d did not open ({code})")),
        }
    }

    /// Whether pictures come out on their own time, not the frame they were sent with: never,
    /// as for the FFmpeg software decoders.
    pub(crate) fn asynchronous(&self) -> bool {
        false
    }

    /// Sends one access unit (a temporal unit, as the FFmpeg AV1 decoder receives it) with
    /// `pts`, in the FFmpeg seam's codes: 0 when rav1d took it, `AGAIN` when a picture still
    /// waits inside (read pictures, then send again), other negatives when refused. An empty
    /// unit takes nothing: pictures still held come out of `receive`'s drain.
    pub(crate) fn send(&mut self, data: &[u8], pts: i64, owner: Option<&FrameBytes>) -> i32 {
        if data.is_empty() {
            return 0;
        }
        let Some(context) = self.context else {
            return -1;
        };
        let mut input = match input_data(data, owner) {
            Ok(input) => input,
            Err(code) => return code,
        };
        input.m.timestamp = pts;
        // SAFETY: `context` is this decoder's, not closed; `input` is a live `Dav1dData` whose
        // buffer outlives the call. On success rav1d takes the data (the copy it keeps holds
        // its own reference) and zeroes `input`; on failure it is written back unchanged.
        let result = unsafe { dav1d_send_data(Some(context), NonNull::new(&mut input)) };
        match result.0 {
            0 => {
                self.pending_pts.push_back(pts);
                0
            }
            code => {
                // SAFETY: rav1d refused the data, so `input` is ours again: unref releases it.
                unsafe { dav1d_data_unref(NonNull::new(&mut input)) };
                code
            }
        }
    }

    /// The next picture rav1d has made, held by a pooled `Frame`: `Received::None` when
    /// none is ready (`AGAIN`), `Received::Error` on a decode failure or a picture shape
    /// nothing here can show (monochrome, 4:2:2, 12-bit).
    pub(crate) fn receive(&mut self) -> Received {
        let Some(context) = self.context else {
            return Received::Error;
        };
        let mut picture = OutputPicture::default();
        // SAFETY: the context is open and the empty picture owns whatever get_picture writes.
        let result =
            unsafe { dav1d_get_picture(Some(context), Some(NonNull::from(&mut picture.0))) };
        let frame = (result.0 == 0)
            .then(|| self.picture_frame(picture))
            .flatten();
        match (result.0, frame) {
            (0, Some(frame)) => Received::Frame(frame),
            // AGAIN (dav1d's -EAGAIN, the seam's `AGAIN`): no picture yet.
            (code, _) if code == super::AGAIN => Received::None,
            _ => Received::Error,
        }
    }

    /// Drops everything rav1d still holds (queued input and reference pictures), for a stream
    /// that starts over or a decoder reopened after a failure.
    pub(crate) fn flush(&mut self) {
        if let Some(context) = self.context {
            // SAFETY: `context` is this decoder's, not closed.
            unsafe { dav1d_flush(context) };
        }
        self.pending_pts.clear();
    }

    /// Expose the decoder's planes to the presenter. FFmpeg references the picture until
    /// the last frame (including any presenter copy) is done, even across a flush or close.
    fn picture_frame(&mut self, owner: OutputPicture) -> Option<Frame> {
        let picture = &owner.0;
        let (width, height) = (picture.p.w, picture.p.h);
        if width <= 0 || height <= 0 {
            return None;
        }
        let format = match (picture.p.layout, picture.p.bpc) {
            (layout, 8) if layout == DAV1D_PIXEL_LAYOUT_I420 => AV_PIX_FMT_YUV420P,
            (layout, 10) if layout == DAV1D_PIXEL_LAYOUT_I420 => AV_PIX_FMT_YUV420P10LE,
            (layout, 8) if layout == DAV1D_PIXEL_LAYOUT_I444 => AV_PIX_FMT_YUV444P,
            (layout, 10) if layout == DAV1D_PIXEL_LAYOUT_I444 => AV_PIX_FMT_YUV444P10LE,
            _ => return None,
        };
        // Width/height in samples of one plane; chroma is half-size (rounded up) unless 4:4:4.
        let chroma444 = picture.p.layout == DAV1D_PIXEL_LAYOUT_I444;
        let plane_size = |plane: usize| -> (usize, usize) {
            if plane == 0 || chroma444 {
                (width as usize, height as usize)
            } else {
                ((width as usize).div_ceil(2), (height as usize).div_ceil(2))
            }
        };
        let frame = Frame::pooled(&self.frames)?;
        let raw = frame.raw_ptr()?;
        // SAFETY: raw is an empty pooled frame, seq_hdr (when present) lives with owner.
        unsafe {
            let target = &mut *raw;
            target.width = width;
            target.height = height;
            target.format = format;
            let queued = self.pending_pts.pop_front();
            target.pts = if picture.m.timestamp != i64::MIN {
                picture.m.timestamp
            } else {
                queued.unwrap_or(0)
            };
            if let Some(seq) = picture.seq_hdr {
                let seq = seq.as_ref();
                if seq.color_description_present != 0 {
                    target.color_primaries = seq.pri as _;
                    target.color_trc = seq.trc as _;
                    target.colorspace = seq.mtrx as _;
                }
                // dav1d's 0/1 limited/full flag, as FFmpeg's colour ranges.
                target.color_range = if seq.color_range != 0 { 2 } else { 1 };
                // AV1's chroma position (CSP_VERTICAL 1, CSP_COLOCATED 2) as FFmpeg's
                // locations (TOP 2 counts centred, LEFT 1 does not; `centred_chroma`).
                target.chroma_location = match seq.chr {
                    1 => 2,
                    2 => 1,
                    _ => 0,
                };
            }
            let bytes = if picture.p.bpc == 8 { 1 } else { 2 };
            let strides = [picture.stride[0], picture.stride[1], picture.stride[1]];
            let planes = [picture.data[0]?, picture.data[1]?, picture.data[2]?]
                .map(|ptr| ptr.as_ptr().cast::<u8>());
            let sizes = [0, 1, 2].map(|i| {
                let (cols, rows) = plane_size(i);
                (cols * bytes, rows)
            });
            if let Some(len) = contiguous_len(planes, strides, sizes) {
                // rav1d 1.1.0's default allocator (the only allocator we install) keeps Y,U,V
                // together in one pooled allocation. No plane is writable while rav1d can
                // still use it for prediction. AVFrame references share this read-only owner.
                let opaque = Box::into_raw(Box::new(owner)).cast();
                let buffer = av_buffer_create(
                    planes[0],
                    len,
                    Some(release_picture),
                    opaque,
                    BUFFER_READ_ONLY,
                );
                if buffer.is_null() {
                    release_picture(opaque, planes[0]);
                    return None;
                }
                target.buf[0] = buffer;
                target.data[..3].copy_from_slice(&planes);
                target.linesize[..3].copy_from_slice(&strides.map(|s| s as c_int));
                target.extended_data = target.data.as_mut_ptr();
            } else {
                // Keep the copying path for nonstandard layouts such as negative strides.
                if av_frame_get_buffer(raw, 32) < 0 {
                    return None;
                }
                for i in 0..3 {
                    let (row_bytes, rows) = sizes[i];
                    copy_plane(
                        planes[i],
                        strides[i],
                        target.data[i],
                        target.linesize[i],
                        rows,
                        row_bytes,
                    )?;
                }
            }
        }
        Some(frame)
    }
}

impl Drop for SwAv1 {
    fn drop(&mut self) {
        if self.context.is_some() {
            // SAFETY: `context` holds this decoder's rav1d context, to be taken back and
            // closed once; rav1d writes `None` back into it.
            unsafe { dav1d_close(NonNull::new(&mut self.context)) };
        }
    }
}

/// Validate positive FFmpeg byte strides and non-overlapping rows, allowing the default
/// allocator's vertical alignment gaps between the planes. Only called for its allocation.
fn contiguous_len(
    planes: [*mut u8; 3],
    strides: [isize; 3],
    sizes: [(usize, usize); 3],
) -> Option<usize> {
    let start = planes[0].addr();
    let mut end = start;
    for i in 0..3 {
        let stride = usize::try_from(strides[i]).ok()?;
        let (width, rows) = sizes[i];
        if planes[i].addr() < end || stride < width || stride > c_int::MAX as usize {
            return None;
        }
        end = planes[i].addr().checked_add(stride.checked_mul(rows)?)?;
    }
    end.checked_sub(start)
        .filter(|len| *len <= isize::MAX as usize)
}

/// Copies `rows` rows of `row_bytes` from a dav1d plane (byte stride `stride`, possibly
/// negative, its data pointer then at the last row dav1d points from) into an `AVFrame`
/// plane. `None` when either stride cannot hold a row.
fn copy_plane(
    source: *const u8,
    stride: isize,
    target: *mut u8,
    target_stride: c_int,
    rows: usize,
    row_bytes: usize,
) -> Option<()> {
    if stride.unsigned_abs() < row_bytes {
        return None;
    }
    let target_stride = usize::try_from(target_stride)
        .ok()
        .filter(|&width| width >= row_bytes)?;
    if source.is_null() || target.is_null() {
        return None;
    }
    if let Some(last_row) = rows.checked_sub(1) {
        isize::try_from(last_row).ok()?.checked_mul(stride)?;
        let last_target_end = last_row
            .checked_mul(target_stride)?
            .checked_add(row_bytes)?;
        isize::try_from(last_target_end).ok()?;
    }
    // SAFETY: The caller checked the source plane holds `rows` rows of `row_bytes` at this
    // stride (dav1d's layout for the picture's size: `source` is row 0 even when `stride`
    // is negative, stepping by `row * stride` bytes per row) and the target is an `AVFrame`
    // plane of at least that row size, and all byte offsets fit in `isize`, so every copy
    // stays inside both planes.
    unsafe {
        for row in 0..rows {
            ptr::copy_nonoverlapping(
                source.offset(row as isize * stride),
                target.add(row * target_stride),
                row_bytes,
            );
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::super::AGAIN;
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn ffmpeg_cannot_bind_to_the_embedded_rav1d_symbols() {
        let process = libloading::os::unix::Library::this();
        // SAFETY: compare only the addresses. A build without libdav1d can
        // legitimately have no such symbol in its dynamic lookup scope.
        if let Ok(symbol) = unsafe { process.get::<*const ()>(b"dav1d_open\0") } {
            assert_ne!(*symbol, dav1d_open as *const ());
        }
    }

    /// iPhone, iPad and Apple TV link FFmpeg, dav1d and rav1d into one executable. rav1d's C names
    /// won there, so FFmpeg's libdav1d decoded without dav1d's ARM assembly (8.0.1's app).
    #[test]
    fn rav1d_keeps_its_c_names_private_where_dav1d_is_linked_in() {
        for source in [
            include_str!("../../../vendor/rav1d/src/lib.rs"),
            include_str!("../../../vendor/rav1d/src/cpu.rs"),
            include_str!("../../../vendor/rav1d/src/tables.rs"),
        ] {
            assert!(source.contains("#[cfg_attr(not(private_c_abi), no_mangle)]"));
            assert!(!source.contains("#[no_mangle]"));
        }
        let build = include_str!("../../../vendor/rav1d/build.rs");
        assert!(build.contains("cargo:rustc-cfg=private_c_abi"));
    }

    /// The bundled 1080p60 AV1 clip's samples (temporal units, as a stream's frames).
    fn clip() -> crate::mp4::Clip {
        crate::mp4::read(crate::latency_bench::AV1_CLIP).expect("the bundled AV1 clip")
    }

    /// Sends one sample and takes its picture, as the pipeline's `feed` does: `AGAIN` reads
    /// the ready pictures first, then the frame goes again.
    fn decode_one(decoder: &mut SwAv1, sample: &[u8], pts: i64) -> Option<Frame> {
        let mut status = decoder.send(sample, pts, None);
        if status == AGAIN {
            while matches!(decoder.receive(), Received::Frame(_)) {}
            status = decoder.send(sample, pts, None);
        }
        assert_eq!(status, 0, "rav1d refused frame {pts} ({status})");
        let mut picture = None;
        loop {
            match decoder.receive() {
                Received::Frame(frame) => picture = Some(frame),
                Received::None => return picture,
                Received::Error => panic!("rav1d failed frame {pts}"),
            }
        }
    }

    #[test]
    fn threads_plumbing_is_clamped_to_rav1ds_limits() {
        assert_eq!(
            thread_count(3),
            3,
            "the pipeline's software_threads pass through"
        );
        assert_eq!(thread_count(999), 256, "rav1d's own maximum");
        assert_eq!(thread_count(1), 1);
        let automatic = thread_count(0);
        assert!(
            (1..=8).contains(&automatic),
            "the automatic count is capped, got {automatic}"
        );
        assert!(
            (1..=8).contains(&thread_count(-2)),
            "a negative count asks automatic too"
        );
    }

    /// A still-picture sequence header of `side` x `side` pixels and the frame header of its
    /// one picture, without a tile, so nothing is allocated for it.
    fn headers_of_a_square_picture(side: u32) -> Vec<u8> {
        // Profile 0, still_picture, reduced_still_picture_header, level 0, 16-bit size fields,
        // then the tools and the 8-bit 4:2:0 colour, all 0.
        let bits = format!(
            "000_1_1_00000_1111_1111_{0:016b}_{0:016b}_{1:016b}",
            side - 1,
            0
        );
        let bits: Vec<u8> = bits
            .bytes()
            .filter(|&b| b != b'_')
            .map(|b| b - b'0')
            .collect();
        let sequence = bits
            .chunks(8)
            .map(|byte| byte.iter().fold(0, |value, bit| (value << 1) | bit) << (8 - byte.len()));
        let mut unit = vec![(1 << 3) | 2, bits.len().div_ceil(8) as u8];
        unit.extend(sequence);
        // Only uniform_tile_spacing_flag is set.
        unit.extend([(3 << 3) | 2, 16, 0b0001_0000]);
        unit.resize(unit.len() + 15, 0);
        unit
    }

    #[test]
    fn a_picture_too_large_to_allocate_is_refused_at_its_header() {
        let mut decoder = SwAv1::with_pool(1, Arc::new(FramePool::new())).unwrap();
        assert_eq!(decoder.send(&headers_of_a_square_picture(8192), 0, None), 0);
        assert!(decoder.send(&headers_of_a_square_picture(65_536), 1, None) < 0);
    }

    #[test]
    fn input_lends_only_matching_storage_and_releases_the_arc() {
        let bytes = FrameBytes::from(vec![3, 5, 7, 9]);
        let slice = &bytes.as_slice()[1..3];
        let mut lent = input_data(slice, Some(&bytes)).unwrap();
        assert_eq!(lent.data.unwrap().as_ptr().cast_const(), slice.as_ptr());
        assert_eq!(lent.sz, slice.len());
        assert!(!bytes.unshared());
        // SAFETY: this test owns both input references and returns each once.
        unsafe { dav1d_data_unref(Some(NonNull::from(&mut lent))) };
        assert!(bytes.unshared());
        let mut copied = input_data(&[5, 7], Some(&bytes)).unwrap();
        assert!(bytes.unshared());
        // SAFETY: the created input owns two readable bytes until unref.
        unsafe {
            assert_eq!(
                std::slice::from_raw_parts(copied.data.unwrap().as_ptr(), copied.sz),
                slice
            );
            dav1d_data_unref(Some(NonNull::from(&mut copied)));
        }
    }

    #[test]
    fn retained_picture_survives_pool_reuse_flush_and_close() {
        let mut decoder = SwAv1::with_pool(2, Arc::new(FramePool::new())).unwrap();
        let clip = clip();
        let bytes = FrameBytes::from(clip.samples[0].to_vec());
        assert_eq!(decoder.send(bytes.as_slice(), 123, Some(&bytes)), 0);
        let Received::Frame(first) = decoder.receive() else {
            panic!("no AV1 picture")
        };
        let held = first.reference().unwrap();
        let snapshot = |frame: &Frame| {
            let info = frame.info();
            // SAFETY: the bundled 1080p picture has at least 256 visible bytes on
            // each of these rows, and its AVFrame owns the planes for every read.
            std::array::from_fn::<_, 3, _>(|i| unsafe {
                std::slice::from_raw_parts(info.data[i].add(info.linesize[i] as usize * 120), 256)
                    .to_vec()
            })
        };
        let initial = snapshot(&first);
        assert_eq!(first.info().data, held.info().data);
        // SAFETY: a live software frame supplies the referenced buffer.
        assert_eq!(unsafe { av_frame_is_writable(first.raw_ptr().unwrap()) }, 0);
        drop(first);
        assert_eq!(unsafe { av_frame_is_writable(held.raw_ptr().unwrap()) }, 0);
        for (i, sample) in clip.samples.iter().enumerate().skip(1).take(4) {
            drop(decode_one(&mut decoder, sample, i as i64));
        }
        decoder.flush();
        drop(decoder);
        assert!(bytes.unshared());
        assert_eq!(held.info().pts, 123);
        assert_eq!(snapshot(&held), initial);
        std::thread::spawn(move || drop(held)).join().unwrap();
    }

    #[test]
    fn decodes_the_bundled_av1_clip_into_presentable_pictures() {
        let clip = clip();
        assert_eq!(
            (clip.codec, clip.width, clip.height),
            (crate::mp4::Codec::Av1, 1920, 1080)
        );
        let mut decoder = SwAv1::with_pool(0, Arc::new(FramePool::new())).expect("rav1d opens");
        assert!(!decoder.asynchronous());
        let mut first = None;
        for (index, sample) in clip.samples.iter().enumerate() {
            let picture = decode_one(&mut decoder, sample, index as i64)
                .unwrap_or_else(|| panic!("frame {index} made no picture"));
            let info = picture.info();
            assert_eq!((info.width, info.height), (1920, 1080), "frame {index}");
            assert_eq!(info.pts, index as i64, "frame {index} keeps its pts");
            assert!(
                info.kind == super::super::FRAME_YUV420P
                    || info.kind == super::super::FRAME_YUV420P10,
                "frame {index} is a presenter planar kind, got {} ten_bit {}",
                info.kind,
                info.ten_bit
            );
            if first.is_none() {
                first = Some(picture);
            } else {
                // Later pictures recycle the pool; this one only needs to exist.
                assert!(!picture.info().data[0].is_null());
            }
        }
        // The first picture really decoded (not a black plane): its luma varies. It stays
        // held while its planes are read (dropping it would unref the buffers).
        let first = first.expect("the key frame's picture");
        let info = first.info();
        let mut seen = [false; 256];
        // SAFETY: The picture is held by `first`, a live 1920-wide plane of the clip's size.
        unsafe {
            for row in 0..4 {
                let line = info.data[0].add(row * info.linesize[0] as usize);
                for &byte in std::slice::from_raw_parts(line, 256) {
                    seen[byte as usize] = true;
                }
            }
        }
        assert!(
            seen.iter().filter(|&&v| v).count() > 1,
            "the key frame's luma is not one flat colour"
        );
    }

    /// The `gpu_bench` pattern, for the CPU floor: decode the bundled 1080p60 AV1 clip in
    /// passes and report the median frame time (warmup pass excluded, key frames excluded),
    /// which is the 60 fps capability of the software rung. Release build.
    #[test]
    #[ignore = "cpu bench: run in release with --ignored --nocapture"]
    fn bench_sw_av1_decode_latency() {
        let clip = clip();
        let threads = thread_count(0);
        let mut decoder = SwAv1::with_pool(0, Arc::new(FramePool::new())).expect("rav1d opens");
        let mut times: Vec<u128> = Vec::new();
        let mut pictures = 0;
        for pass in 0..5 {
            // Each pass starts again at the key frame, as a stream's IDR would.
            decoder.flush();
            for (index, sample) in clip.samples.iter().enumerate() {
                let started = Instant::now();
                if decode_one(&mut decoder, sample, index as i64).is_some() {
                    pictures += 1;
                    if pass > 0 && index > 0 {
                        times.push(started.elapsed().as_nanos());
                    }
                }
            }
        }
        assert!(
            pictures >= clip.samples.len(),
            "every pass decoded the clip ({pictures} pictures)"
        );
        times.sort_unstable();
        let median_ns = times[times.len() / 2];
        let median_ms = median_ns as f64 / 1_000_000.0;
        eprintln!(
            "BENCH bench_sw_av1_decode_latency codec=av1 api=rav1d threads={} {}x{} median_us={} median_ms={median_ms:.3} fps_equiv={:.1}",
            threads,
            clip.width,
            clip.height,
            median_ns / 1000,
            1000.0 / median_ms,
        );
        assert!(
            median_ns < 16_666_667,
            "rav1d must decode 1080p60 (median {median_ms:.3} ms/frame); run in release"
        );
    }

    #[test]
    fn copy_plane_handles_negative_stride_and_isize_min_safely() {
        let mut src = vec![0xAAu8; 4];
        let mut dst = vec![0u8; 4];
        // Regression: `isize::MIN.abs()` panicked instead of succeeding cleanly for 1 row
        // and rejecting multi-row stride overflow cleanly.
        assert!(copy_plane(src.as_ptr(), isize::MIN, dst.as_mut_ptr(), 4, 1, 4).is_some());
        assert_eq!(dst, vec![0xAA; 4]);
        assert!(copy_plane(src.as_ptr(), isize::MIN, dst.as_mut_ptr(), 4, 3, 4).is_none());
        // Regression: `rows * stride` overflow and sub-row negative stride must return `None`.
        assert!(copy_plane(src.as_ptr(), isize::MAX, dst.as_mut_ptr(), 4, 3, 4).is_none());
        assert!(copy_plane(src.as_ptr(), -2, dst.as_mut_ptr(), 4, 2, 4).is_none());

        // Bottom-up dav1d plane: `source` points to row 0 at the highest row offset,
        // and each subsequent row steps backward by `stride = -6`.
        src = vec![
            30, 31, 32, 33, 0xff, 0xff, // row 2 (lowest address)
            20, 21, 22, 23, 0xff, 0xff, // row 1
            10, 11, 12, 13, 0xff, 0xff, // row 0 (highest address, `source`)
        ];
        dst = vec![0u8; 15];
        let row0_ptr = unsafe { src.as_ptr().add(12) };
        assert!(copy_plane(row0_ptr, -6, dst.as_mut_ptr(), 5, 3, 4).is_some());
        assert_eq!(
            dst,
            vec![
                10, 11, 12, 13, 0, // row 0
                20, 21, 22, 23, 0, // row 1
                30, 31, 32, 33, 0, // row 2
            ]
        );
    }
}
