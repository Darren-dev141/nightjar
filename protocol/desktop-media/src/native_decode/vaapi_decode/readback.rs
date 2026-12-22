//! Reads a decoded surface back through libva: what the check before the first stream
//! (`stream::pipeline::native_check`) and the hardware tests look at.

use std::ffi::{c_int, c_uint, c_void};

use super::{OutputLease, VA_CORE_LIBRARY, VA_FOURCC_NV12};

/// `VAImageFormat` (va.h).
#[repr(C)]
#[derive(Default)]
struct ImageFormat {
    fourcc: u32,
    byte_order: u32,
    bits_per_pixel: u32,
    depth: u32,
    masks: [u32; 4],
    va_reserved: [u32; 4],
}

/// `VAImage` (va.h).
#[repr(C)]
#[derive(Default)]
struct Image {
    image_id: u32,
    format: ImageFormat,
    buf: u32,
    width: u16,
    height: u16,
    data_size: u32,
    num_planes: u32,
    pitches: [u32; 3],
    offsets: [u32; 3],
    num_palette_entries: i32,
    entry_bytes: i32,
    component_order: [i8; 4],
    va_reserved: [u32; 4],
}

const _: () = assert!(size_of::<Image>() == 120, "VAImage");

type Display = *mut c_void;
type CreateImage =
    unsafe extern "C" fn(Display, *mut ImageFormat, c_int, c_int, *mut Image) -> c_int;
type GetImage = unsafe extern "C" fn(Display, u32, c_int, c_int, c_uint, c_uint, u32) -> c_int;
type MapBuffer = unsafe extern "C" fn(Display, u32, *mut *mut c_void) -> c_int;
type WithId = unsafe extern "C" fn(Display, u32) -> c_int;

fn check(status: c_int, call: &str) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("{call} failed: {status:#x}"))
    }
}

/// The top left `width` x `height` of the picture in `lease` as tight NV12.
pub(crate) fn read_nv12(
    lease: &OutputLease,
    width: usize,
    height: usize,
) -> Result<Vec<u8>, String> {
    let display = lease.display();
    let (coded_width, coded_height) = lease.coded_size();
    if width > coded_width as usize || height > coded_height as usize {
        return Err("the picture is smaller than what is read".into());
    }
    // SAFETY: the signatures and layouts are `va.h`'s, and the display and surface are live while
    // `lease` is. The image is destroyed once, after its buffer is read and unmapped.
    unsafe {
        let va = libloading::Library::new(VA_CORE_LIBRARY).map_err(|error| error.to_string())?;
        let missing = |error: libloading::Error| error.to_string();
        let create = va.get::<CreateImage>(b"vaCreateImage\0").map_err(missing)?;
        let get = va.get::<GetImage>(b"vaGetImage\0").map_err(missing)?;
        let map = va.get::<MapBuffer>(b"vaMapBuffer\0").map_err(missing)?;
        let unmap = va.get::<WithId>(b"vaUnmapBuffer\0").map_err(missing)?;
        let destroy = va.get::<WithId>(b"vaDestroyImage\0").map_err(missing)?;
        let mut format = ImageFormat {
            fourcc: VA_FOURCC_NV12,
            byte_order: 1,
            bits_per_pixel: 12,
            ..ImageFormat::default()
        };
        let mut image = Image::default();
        let (image_width, image_height) = (coded_width as c_int, coded_height as c_int);
        check(
            create(display, &mut format, image_width, image_height, &mut image),
            "vaCreateImage",
        )?;
        let copy = || {
            let (surface, id) = (lease.surface(), image.image_id);
            check(
                get(display, surface, 0, 0, coded_width, coded_height, id),
                "vaGetImage",
            )?;
            let mut mapped = std::ptr::null_mut();
            check(map(display, image.buf, &mut mapped), "vaMapBuffer")?;
            let mut nv12 = Vec::with_capacity(width * height * 3 / 2);
            for (plane, rows) in [(0, height), (1, height / 2)] {
                for row in 0..rows {
                    let start = image.offsets[plane] as usize + row * image.pitches[plane] as usize;
                    if start + width > image.data_size as usize {
                        break;
                    }
                    let row = mapped.cast::<u8>().add(start);
                    nv12.extend_from_slice(std::slice::from_raw_parts(row, width));
                }
            }
            check(unmap(display, image.buf), "vaUnmapBuffer")?;
            if nv12.len() == width * height * 3 / 2 {
                Ok(nv12)
            } else {
                Err("the image is smaller than the picture".into())
            }
        };
        let nv12 = copy();
        check(destroy(display, image.image_id), "vaDestroyImage")?;
        nv12
    }
}
