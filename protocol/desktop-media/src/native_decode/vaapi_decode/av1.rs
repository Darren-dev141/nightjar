//! AV1 for the VA-API session: the surface behind each reference slot, and the picture and
//! tile parameters of `va/va_dec_av1.h` (libva 2.24), whose layout the tests pin to the C
//! compiler's.
//!
//! 8-bit 4:2:0 without film grain. The structs keep the header's order; a C bit field is one
//! word that [`pack`] fills from its lowest bit up.
#![cfg_attr(
    not(target_os = "linux"),
    allow(
        dead_code,
        reason = "the session is Linux-only; builders and struct layouts test on every host"
    )
)]

use super::super::types::{Av1FrameInfo, Av1FrameType, Av1PictureInfo, Av1TileGroupInfo};
use super::super::vk_decode_av1::Av1SlotMirror;
use super::{
    Result, SurfacePool, VA_INVALID_SURFACE, VA_SLICE_DATA_FLAG_ALL, VaapiDecodeError, bad_params,
};

/// The pictures an AV1 stream can refer back to.
pub(super) const REFERENCE_SLOTS: usize = 8;

/// `VASegmentationStructAV1`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Segmentation {
    info: u32,
    feature_data: [[i16; 8]; 8],
    feature_mask: [u8; 8],
    reserved: [u32; 4],
}

/// `VAWarpedMotionParamsAV1`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WarpedMotion {
    wmtype: i32,
    wmmat: [i32; 8],
    invalid: u8,
    reserved: [u32; 4],
}

/// `VADecPictureParameterBufferAV1`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct PictureParams {
    profile: u8,
    order_hint_bits_minus_1: u8,
    bit_depth_idx: u8,
    matrix_coefficients: u8,
    seq_info: u32,
    current_frame: u32,
    current_display_picture: u32,
    anchor_frames_num: u8,
    anchor_frames_list: *mut u32,
    frame_width_minus1: u16,
    frame_height_minus1: u16,
    output_frame_width_in_tiles_minus_1: u16,
    output_frame_height_in_tiles_minus_1: u16,
    ref_frame_map: [u32; REFERENCE_SLOTS],
    ref_frame_idx: [u8; 7],
    primary_ref_frame: u8,
    order_hint: u8,
    segmentation: Segmentation,
    /// `VAFilmGrainStructAV1`, always off.
    film_grain: [u32; 44],
    tile_cols: u8,
    tile_rows: u8,
    width_in_sbs_minus_1: [u16; 63],
    height_in_sbs_minus_1: [u16; 63],
    tile_count_minus_1: u16,
    context_update_tile_id: u16,
    pic_info: u32,
    superres_scale_denominator: u8,
    interp_filter: u8,
    filter_level: [u8; 2],
    filter_level_u: u8,
    filter_level_v: u8,
    loop_filter_info: u8,
    ref_deltas: [i8; 8],
    mode_deltas: [i8; 2],
    base_qindex: u8,
    y_dc_delta_q: i8,
    u_dc_delta_q: i8,
    u_ac_delta_q: i8,
    v_dc_delta_q: i8,
    v_ac_delta_q: i8,
    qmatrix: u16,
    mode_control: u32,
    cdef_damping_minus_3: u8,
    cdef_bits: u8,
    cdef_y_strengths: [u8; 8],
    cdef_uv_strengths: [u8; 8],
    loop_restoration: u16,
    wm: [WarpedMotion; 7],
    reserved: [u32; 8],
}

/// `VASliceParameterBufferAV1`: one tile.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct TileParams {
    slice_data_size: u32,
    slice_data_offset: u32,
    slice_data_flag: u32,
    tile_row: u16,
    tile_column: u16,
    tg_start: u16,
    tg_end: u16,
    anchor_frame_idx: u8,
    tile_idx_in_tile_list: u16,
    reserved: [u32; 4],
}

/// The tiles of one tile group.
pub(super) type Tiles = smallvec::SmallVec<[TileParams; 4]>;

/// Where a picture is decoded, and the surface behind each reference slot.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Picture {
    pub(super) target: usize,
    pub(super) map: [u32; REFERENCE_SLOTS],
}

/// A free surface for `frame` and the surfaces its references are in. Nothing changes: the
/// caller refreshes `slots` once the picture is decoded.
pub(super) fn prepare(
    pool: &SurfacePool,
    slots: &Av1SlotMirror,
    surfaces: &[u32],
    frame: &Av1FrameInfo,
) -> Result<Picture> {
    if matches!(
        frame.frame_type,
        Av1FrameType::InterFrame | Av1FrameType::SwitchFrame
    ) {
        for &slot in &frame.ref_frame_indices {
            if slots.dpb_of(usize::from(slot)).is_none() {
                return Err(VaapiDecodeError::MissingReference(i32::from(slot)));
            }
        }
    }
    let target = (0..surfaces.len())
        .find(|&slot| !pool.is_leased(slot) && !slots.names_dpb(slot))
        .ok_or(VaapiDecodeError::PipelineFull)?;
    let starts_over = frame.frame_type == Av1FrameType::KeyFrame && frame.show_frame;
    let map = std::array::from_fn(|slot| match slots.dpb_of(slot) {
        Some(held) if !starts_over => surfaces[held],
        _ => VA_INVALID_SURFACE,
    });
    Ok(Picture { target, map })
}

/// The pool slot a `show_existing_frame` header shows again. A key frame shown this way
/// becomes every reference.
pub(super) fn show_existing(slots: &mut Av1SlotMirror, frame: &Av1FrameInfo) -> Result<usize> {
    let slot = usize::from(frame.frame_to_show_map_idx);
    let shown = slots
        .dpb_of(slot)
        .ok_or(VaapiDecodeError::MissingReference(slot as i32))?;
    slots.apply_show_existing_keyframe(slot);
    Ok(shown)
}

/// A C bit field: each value takes as many bits as its second number says, from bit 0 up.
fn pack(fields: &[(u32, u32)]) -> u32 {
    let mut word = 0;
    let mut shift = 0;
    for &(value, width) in fields {
        word |= (value & ((1 << width) - 1)) << shift;
        shift += width;
    }
    word
}

fn bit(value: bool) -> (u32, u32) {
    (u32::from(value), 1)
}

fn narrow<T, U: TryFrom<T>>(value: T) -> Result<U> {
    U::try_from(value).map_err(|_| VaapiDecodeError::Overflow)
}

/// The picture parameters of a coded frame that is decoded into surface `target`.
pub(super) fn build_picture_params(
    info: &Av1PictureInfo,
    target: u32,
    ref_frame_map: [u32; REFERENCE_SLOTS],
) -> Result<PictureParams> {
    let (seq, frame) = (&info.params, &info.frame);
    if frame.film_grain.apply_grain {
        return bad_params("AV1 film grain is not decoded over VA-API");
    }
    if frame.upscaled_width > seq.max_frame_width || frame.frame_height > seq.max_frame_height {
        return bad_params("AV1 frame is larger than its sequence allows");
    }
    let (tiles, filter, cdef) = (&frame.tile_info, &frame.loop_filter, &frame.cdef);
    let (segments, restoration) = (&frame.segmentation, &frame.loop_restoration);
    let mut width_in_sbs_minus_1 = [0; 63];
    let mut height_in_sbs_minus_1 = [0; 63];
    for (to, &from) in width_in_sbs_minus_1
        .iter_mut()
        .zip(&tiles.width_in_sbs_minus_1)
    {
        *to = narrow(from)?;
    }
    for (to, &from) in height_in_sbs_minus_1
        .iter_mut()
        .zip(&tiles.height_in_sbs_minus_1)
    {
        *to = narrow(from)?;
    }
    let mut cdef_y_strengths = [0; 8];
    let mut cdef_uv_strengths = [0; 8];
    for index in 0..8 {
        // The parser turns the coded secondary strength 3 into the 4 it stands for.
        let strength = |primary: u32, secondary: u32| narrow(primary << 2 | secondary.min(3));
        cdef_y_strengths[index] = strength(
            cdef.cdef_y_pri_strength[index],
            cdef.cdef_y_sec_strength[index],
        )?;
        cdef_uv_strengths[index] = strength(
            cdef.cdef_uv_pri_strength[index],
            cdef.cdef_uv_sec_strength[index],
        )?;
    }
    let [luma_unit, cb_unit, _] = restoration.loop_restoration_size;
    Ok(PictureParams {
        profile: seq.seq_profile,
        order_hint_bits_minus_1: narrow(seq.order_hint_bits_minus_1.max(0))?,
        bit_depth_idx: 0,
        matrix_coefficients: seq.matrix_coefficients,
        seq_info: pack(&[
            bit(seq.still_picture),
            bit(seq.use_128x128_superblock),
            bit(seq.enable_filter_intra),
            bit(seq.enable_intra_edge_filter),
            bit(seq.enable_interintra_compound),
            bit(seq.enable_masked_compound),
            bit(seq.enable_dual_filter),
            bit(seq.enable_order_hint),
            bit(seq.enable_jnt_comp),
            bit(seq.enable_cdef),
            bit(seq.mono_chrome),
            bit(seq.color_range),
            bit(seq.chroma_subsampling_x),
            bit(seq.chroma_subsampling_y),
            (u32::from(seq.chroma_sample_position), 1),
            bit(seq.film_grain_params_present),
        ]),
        current_frame: target,
        current_display_picture: target,
        anchor_frames_num: 0,
        anchor_frames_list: std::ptr::null_mut(),
        frame_width_minus1: narrow(frame.upscaled_width.saturating_sub(1))?,
        frame_height_minus1: narrow(frame.frame_height.saturating_sub(1))?,
        output_frame_width_in_tiles_minus_1: 0,
        output_frame_height_in_tiles_minus_1: 0,
        ref_frame_map,
        ref_frame_idx: frame.ref_frame_indices,
        primary_ref_frame: narrow(frame.primary_ref_frame)?,
        order_hint: narrow(frame.order_hint)?,
        segmentation: Segmentation {
            info: pack(&[
                bit(segments.segmentation_enabled),
                bit(segments.segmentation_update_map),
                bit(segments.segmentation_temporal_update),
                bit(segments.segmentation_update_data),
            ]),
            feature_data: segments.feature_data,
            feature_mask: segments
                .feature_enabled
                .map(|features| pack(&features.map(bit)) as u8),
            reserved: [0; 4],
        },
        film_grain: [0; 44],
        tile_cols: narrow(tiles.tile_cols)?,
        tile_rows: narrow(tiles.tile_rows)?,
        width_in_sbs_minus_1,
        height_in_sbs_minus_1,
        tile_count_minus_1: 0,
        context_update_tile_id: narrow(tiles.context_update_tile_id)?,
        pic_info: pack(&[
            (frame.frame_type as u32, 2),
            bit(frame.show_frame),
            bit(frame.showable_frame),
            bit(frame.error_resilient_mode),
            bit(frame.disable_cdf_update),
            (frame.allow_screen_content_tools, 1),
            (frame.force_integer_mv, 1),
            bit(frame.allow_intrabc),
            bit(frame.use_superres),
            bit(frame.allow_high_precision_mv),
            bit(frame.is_motion_mode_switchable),
            bit(frame.use_ref_frame_mvs),
            bit(frame.disable_frame_end_update_cdf),
            bit(tiles.uniform_tile_spacing_flag),
            bit(frame.allow_warped_motion),
        ]),
        superres_scale_denominator: if frame.use_superres {
            narrow(frame.superres_denom)?
        } else {
            8
        },
        interp_filter: narrow(frame.interpolation_filter)?,
        filter_level: [filter.loop_filter_level[0], filter.loop_filter_level[1]],
        filter_level_u: filter.loop_filter_level[2],
        filter_level_v: filter.loop_filter_level[3],
        loop_filter_info: pack(&[
            (u32::from(filter.loop_filter_sharpness), 3),
            bit(filter.loop_filter_delta_enabled),
            bit(filter.loop_filter_delta_update),
        ]) as u8,
        ref_deltas: filter.loop_filter_ref_deltas,
        mode_deltas: filter.loop_filter_mode_deltas,
        base_qindex: narrow(frame.base_q_idx)?,
        y_dc_delta_q: narrow(frame.delta_q_y_dc)?,
        u_dc_delta_q: narrow(frame.delta_q_u_dc)?,
        u_ac_delta_q: narrow(frame.delta_q_u_ac)?,
        v_dc_delta_q: narrow(frame.delta_q_v_dc)?,
        v_ac_delta_q: narrow(frame.delta_q_v_ac)?,
        qmatrix: pack(&[
            bit(frame.using_qmatrix),
            (frame.qm_y, 4),
            (frame.qm_u, 4),
            (frame.qm_v, 4),
        ]) as u16,
        mode_control: pack(&[
            bit(frame.delta_q_present),
            (frame.delta_q_res, 2),
            bit(filter.delta_lf_present),
            (u32::from(filter.delta_lf_res), 2),
            bit(filter.delta_lf_multi),
            (frame.tx_mode, 2),
            bit(frame.reference_select),
            bit(frame.reduced_tx_set),
            bit(frame.skip_mode_present),
        ]),
        cdef_damping_minus_3: narrow(cdef.cdef_damping.saturating_sub(3))?,
        cdef_bits: narrow(cdef.cdef_bits)?,
        cdef_y_strengths,
        cdef_uv_strengths,
        loop_restoration: pack(&[
            (restoration.frame_restoration_type[0], 2),
            (restoration.frame_restoration_type[1], 2),
            (restoration.frame_restoration_type[2], 2),
            // Units of 64, 128 and 256 samples; chroma's may be half the size of luma's.
            (u32::from(luma_unit / 128), 2),
            bit(restoration.uses_chroma_lr && cb_unit < luma_unit),
        ]) as u16,
        wm: std::array::from_fn(|name| {
            let params = frame.global_motion.gm_params[name + 1];
            let mut wmmat = [0; 8];
            wmmat[..6].copy_from_slice(&params);
            WarpedMotion {
                wmtype: frame.global_motion.gm_type[name + 1] as i32,
                wmmat,
                invalid: u8::from(!warp_is_valid(params)),
                reserved: [0; 4],
            }
        }),
        reserved: [0; 8],
    })
}

/// The tiles of `group`, placed in a buffer that holds the bytes of its `obu_range`.
pub(super) fn build_tile_params(group: &Av1TileGroupInfo) -> Result<Tiles> {
    group
        .tiles
        .iter()
        .map(|tile| {
            let offset = tile
                .range
                .start
                .checked_sub(group.obu_range.start)
                .filter(|_| tile.range.end <= group.obu_range.end)
                .ok_or(VaapiDecodeError::BadParams("tile outside its tile group"))?;
            Ok(TileParams {
                slice_data_size: narrow(tile.range.len())?,
                slice_data_offset: narrow(offset)?,
                slice_data_flag: VA_SLICE_DATA_FLAG_ALL,
                tile_row: narrow(tile.tile_row)?,
                tile_column: narrow(tile.tile_col)?,
                tg_start: narrow(group.tg_start)?,
                tg_end: narrow(group.tg_end)?,
                anchor_frame_idx: 0,
                tile_idx_in_tile_list: 0,
                reserved: [0; 4],
            })
        })
        .collect()
}

/// Whether blocks can be warped by global motion `params` (AV1 7.11.3.6); a driver only moves
/// them otherwise.
fn warp_is_valid(params: [i32; 6]) -> bool {
    const ONE: i64 = 1 << 16;
    let params = params.map(i64::from);
    if params[2] <= 0 {
        return false;
    }
    // Dividing by `params[2]` is multiplying by `inverse` and dropping `shift` bits
    // (7.11.3.7, whose table holds 2^22 / (256 + index)).
    let log2 = params[2].ilog2();
    let rest = params[2] - (1 << log2);
    let index = if log2 > 8 {
        round_shift(rest, log2 - 8)
    } else {
        rest << (8 - log2)
    };
    let inverse = ((1 << 22) + (256 + index) / 2) / (256 + index);
    let shift = log2 + 14;
    let reduce =
        |value: i64| round_shift(value.clamp(i64::from(i16::MIN), i64::from(i16::MAX)), 6) << 6;
    let alpha = reduce(params[2] - ONE);
    let beta = reduce(params[3]);
    let gamma = reduce(round_shift(params[4] * ONE * inverse, shift));
    let delta = reduce(params[5] - round_shift(params[3] * params[4] * inverse, shift) - ONE);
    4 * alpha.abs() + 7 * beta.abs() < ONE && 4 * gamma.abs() + 4 * delta.abs() < ONE
}

/// `value / 2^bits` to the nearest integer, halves away from zero.
fn round_shift(value: i64, bits: u32) -> i64 {
    let magnitude = (value.abs() + ((1 << bits) >> 1)) >> bits;
    if value < 0 { -magnitude } else { magnitude }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_decode::Av1Parser;
    use std::mem::{offset_of, size_of};

    fn pictures() -> Vec<Av1PictureInfo> {
        let clip = crate::mp4::read(crate::latency_bench::AV1_CLIP).unwrap();
        let mut parser = Av1Parser::new();
        clip.samples
            .iter()
            .flat_map(|sample| parser.parse_access_unit_multi(sample).unwrap())
            .collect()
    }

    /// Sizes and offsets from gcc and libva 2.24.1's header on x86-64.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn structs_are_laid_out_as_the_header_says() {
        assert_eq!(size_of::<Segmentation>(), 156);
        assert_eq!(offset_of!(Segmentation, feature_mask), 132);
        assert_eq!(size_of::<WarpedMotion>(), 56);
        assert_eq!(offset_of!(WarpedMotion, invalid), 36);
        assert_eq!(size_of::<TileParams>(), 40);
        assert_eq!(offset_of!(TileParams, tile_idx_in_tile_list), 22);
        assert_eq!(size_of::<PictureParams>(), 1160);
        assert_eq!(offset_of!(PictureParams, anchor_frames_list), 24);
        assert_eq!(offset_of!(PictureParams, ref_frame_map), 40);
        assert_eq!(offset_of!(PictureParams, order_hint), 80);
        assert_eq!(offset_of!(PictureParams, segmentation), 84);
        assert_eq!(offset_of!(PictureParams, film_grain), 240);
        assert_eq!(offset_of!(PictureParams, tile_cols), 416);
        assert_eq!(offset_of!(PictureParams, pic_info), 676);
        assert_eq!(offset_of!(PictureParams, loop_filter_info), 686);
        assert_eq!(offset_of!(PictureParams, qmatrix), 704);
        assert_eq!(offset_of!(PictureParams, mode_control), 708);
        assert_eq!(offset_of!(PictureParams, loop_restoration), 730);
        assert_eq!(offset_of!(PictureParams, wm), 732);
        assert_eq!(offset_of!(PictureParams, reserved), 1124);
    }

    #[test]
    fn picture_params_carry_the_frame_header() {
        let mut picture = pictures().swap_remove(0);
        let map = [VA_INVALID_SURFACE; REFERENCE_SLOTS];
        let first = build_picture_params(&picture, 7, map).unwrap();
        assert_eq!((first.current_frame, first.current_display_picture), (7, 7));
        assert_eq!(
            (first.frame_width_minus1, first.frame_height_minus1),
            (1919, 1079)
        );
        assert_eq!(first.pic_info & 7, 4, "a key frame that is shown");
        assert_eq!(first.seq_info >> 12 & 3, 3, "4:2:0");
        assert_eq!(first.superres_scale_denominator, 8, "no scaling");
        assert_eq!(first.wm.map(|motion| motion.invalid), [0; 7]);

        // The highest field of each word, which only sits right when all below it do.
        let frame = &mut picture.frame;
        frame.allow_warped_motion = true;
        frame.skip_mode_present = true;
        frame.qm_v = 0xf;
        frame.loop_filter.loop_filter_delta_update = true;
        frame.loop_restoration.uses_chroma_lr = true;
        frame.loop_restoration.loop_restoration_size = [256, 128, 128];
        frame.segmentation.feature_enabled[2][7] = true;
        frame.cdef.cdef_y_pri_strength[1] = 15;
        frame.cdef.cdef_y_sec_strength[1] = 4;
        picture.params.film_grain_params_present = true;
        let edited = build_picture_params(&picture, 7, map).unwrap();
        assert_eq!(edited.pic_info & 0x8000, 0x8000);
        assert_eq!(edited.mode_control & 0x800, 0x800);
        assert_eq!(edited.qmatrix & 0x1e00, 0x1e00);
        assert_eq!(edited.loop_filter_info & 0x10, 0x10);
        assert_eq!(edited.loop_restoration & 0x1c0, 0x180);
        assert_eq!(edited.segmentation.feature_mask[2], 0x80);
        assert_eq!(edited.cdef_y_strengths[1], 0x3f);
        assert_eq!(edited.seq_info & 0x8000, 0x8000);

        picture.frame.film_grain.apply_grain = true;
        assert!(build_picture_params(&picture, 7, map).is_err());
        picture.frame.film_grain.apply_grain = false;
        picture.frame.upscaled_width = 1921;
        assert!(build_picture_params(&picture, 7, map).is_err());
    }

    #[test]
    fn tiles_are_placed_in_their_groups_buffer() {
        for picture in pictures() {
            for group in &picture.tile_groups {
                let tiles = build_tile_params(group).unwrap();
                assert_eq!(tiles.len(), group.tiles.len());
                for (params, tile) in tiles.iter().zip(&group.tiles) {
                    let start = group.obu_range.start + params.slice_data_offset as usize;
                    assert_eq!(start..start + params.slice_data_size as usize, tile.range);
                }
            }
        }
        let mut group = pictures()[0].tile_groups[0].clone();
        group.obu_range.end = group.tiles[0].range.end - 1;
        assert!(build_tile_params(&group).is_err());
    }

    #[test]
    fn a_picture_needs_its_references_and_a_free_surface() {
        let pictures = pictures();
        let surfaces: Vec<u32> = (100..100 + REFERENCE_SLOTS as u32 + 2).collect();
        let mut pool = SurfacePool::new(surfaces.len());
        let mut slots = Av1SlotMirror::new(surfaces.len());
        let inter = pictures
            .iter()
            .find(|picture| picture.frame.frame_type == Av1FrameType::InterFrame)
            .unwrap();
        assert!(matches!(
            prepare(&pool, &slots, &surfaces, &inter.frame),
            Err(VaapiDecodeError::MissingReference(_))
        ));

        let key = prepare(&pool, &slots, &surfaces, &pictures[0].frame).unwrap();
        assert_eq!(key.map, [VA_INVALID_SURFACE; REFERENCE_SLOTS]);
        slots.apply_refresh(&pictures[0].frame, key.target);
        pool.acquire_lease(key.target);
        let next = prepare(&pool, &slots, &surfaces, &inter.frame).unwrap();
        assert_ne!(next.target, key.target);
        assert_eq!(next.map, [surfaces[key.target]; REFERENCE_SLOTS]);

        // A surface on the screen is not decoded into, though nothing refers to it any more.
        let mut again = Av1SlotMirror::new(surfaces.len());
        again.apply_refresh(&pictures[0].frame, next.target);
        assert_ne!(
            prepare(&pool, &again, &surfaces, &inter.frame)
                .unwrap()
                .target,
            key.target
        );
        for slot in 0..surfaces.len() {
            pool.acquire_lease(slot);
        }
        assert!(matches!(
            prepare(&pool, &slots, &surfaces, &inter.frame),
            Err(VaapiDecodeError::PipelineFull)
        ));
    }

    #[test]
    fn a_warp_is_valid_within_the_filters_range() {
        const ONE: i32 = 1 << 16;
        let zoom = |by: i32| [0, 0, ONE + by, 0, 0, ONE + by];
        assert!(warp_is_valid(zoom(0)), "no warp at all");
        assert!(warp_is_valid(zoom(8_000)));
        assert!(!warp_is_valid(zoom(20_000)), "alpha past a quarter");
        assert!(!warp_is_valid([0, 0, 0, 0, 0, ONE]), "nothing to divide by");
        let rotate = |by: i32| [0, 0, ONE, by, -by, ONE];
        assert!(warp_is_valid(rotate(9_000)));
        assert!(!warp_is_valid(rotate(9_500)), "seven times beta");
        assert!(!warp_is_valid([0, 0, ONE, 0, i32::MIN, ONE]), "no overflow");
    }
}
