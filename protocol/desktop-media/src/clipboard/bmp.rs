//! Windows' bitmaps on the clipboard: where SDL's BMP file of a DIB has its pixels, their alpha,
//! and the bitmap Windows' apps read. The stream's clipboard, its live sync and Work share it.

use std::borrow::Cow;

use image::RgbaImage;

pub(crate) const FILE_HEADER: usize = 14;
pub(crate) const BI_RGB: u32 = 0;
pub(crate) const BI_BITFIELDS: u32 = 3;
/// The smallest header with an alpha mask.
const V3_HEADER: usize = 56;
/// A BITMAPV4HEADER, the smallest header that holds its colour masks itself.
pub(crate) const V4_HEADER: usize = 108;

pub(crate) fn u32_at(bmp: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bmp.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// `bmp` with its file header pointing at the pixels. SDL makes a BMP file of a Windows DIB by
/// putting the pixels 12 bytes after any BI_BITFIELDS header, for the three masks that follow a
/// BITMAPINFOHEADER. A V4 or V5 header holds its masks itself, and apps differ on whether they
/// repeat them after it: when those 12 bytes are not the header's masks again, they are the
/// first pixels.
pub(crate) fn pixels_where_they_are(bmp: &[u8]) -> Cow<'_, [u8]> {
    let Some(header_end) = pixels_right_after_header(bmp) else {
        return bmp.into();
    };
    let mut moved = bmp.to_vec();
    moved[10..14].copy_from_slice(&header_end.to_le_bytes());
    moved.into()
}

/// The end of the header, if the pixels start there and not 12 bytes later as the file says.
fn pixels_right_after_header(bmp: &[u8]) -> Option<u32> {
    let offset = u32_at(bmp, 10)?;
    let header = u32_at(bmp, FILE_HEADER)?;
    let header_end = header.checked_add(FILE_HEADER as u32)?;
    if u32_at(bmp, FILE_HEADER + 16)? != BI_BITFIELDS
        || (header as usize) < V4_HEADER
        || header_end.checked_add(12)? != offset
    {
        return None;
    }
    // A file cut short inside its header has no masks to compare; the decoder refuses it.
    let masks = bmp.get(FILE_HEADER + 40..FILE_HEADER + 52)?;
    (bmp.get(header_end as usize..offset as usize) != Some(masks)).then_some(header_end)
}

/// Whether the header has an alpha mask (`bV3AlphaMask`, `bV4AlphaMask`).
pub(crate) fn declares_alpha(bmp: &[u8]) -> bool {
    u32_at(bmp, FILE_HEADER).is_some_and(|header| header as usize >= V3_HEADER)
        && u32_at(bmp, FILE_HEADER + 52).is_some_and(|mask| mask != 0)
}

/// Settles the alpha of `image`, decoded from `bmp`. A 32-bit BI_RGB bitmap has it in the fourth
/// byte of its pixels, which Windows calls reserved and the decoder drops: an app that writes
/// alpha there (as `encode` does) means it, and one that does not leaves it 0.
///
/// A picture without any alpha is opaque: a 32-bit DIB that Windows made from an opaque bitmap (a
/// screenshot) may say it has alpha and leave every alpha byte 0, and read as written it would
/// arrive fully transparent. With `trusted`, it stays transparent.
pub(crate) fn settle_alpha(bmp: &[u8], image: &mut RgbaImage, trusted: bool) {
    let (width, rows) = image.dimensions();
    if let Some(pixels) = reserved_byte_pixels(bmp, width, rows)
        && (trusted || pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0))
    {
        let top_down = u32_at(bmp, FILE_HEADER + 8).is_some_and(|height| (height as i32) < 0);
        for (n, row) in pixels.chunks_exact(width as usize * 4).enumerate() {
            let y = if top_down { n } else { rows as usize - 1 - n };
            for (x, p) in row.as_chunks::<4>().0.iter().enumerate() {
                image.get_pixel_mut(x as u32, y as u32)[3] = p[3];
            }
        }
    }
    if !trusted && image.pixels().all(|p| p[3] == 0) {
        image.pixels_mut().for_each(|p| p[3] = 255);
    }
}

/// The pixels of a 32-bit BI_RGB bitmap of this size, if it is one.
fn reserved_byte_pixels(bmp: &[u8], width: u32, rows: u32) -> Option<&[u8]> {
    let bits = bmp.get(FILE_HEADER + 14..FILE_HEADER + 16)?;
    if *bits != 32u16.to_le_bytes() || u32_at(bmp, FILE_HEADER + 16)? != BI_RGB {
        return None;
    }
    let len = (width as usize)
        .checked_mul(4)?
        .checked_mul(rows as usize)?;
    bmp.get(u32_at(bmp, 10)? as usize..)?
        .get(..len)
        .filter(|pixels| !pixels.is_empty())
}

/// A BMP file of the RGBA8 pixels `rgba` with a BITMAPV5HEADER: 32 bits per pixel, bottom-up,
/// sRGB, which SDL hands Windows as CF_DIBV5 (Windows makes CF_DIB and CF_BITMAP of it). The size
/// is one the caller has checked.
///
/// BI_RGB, not BI_BITFIELDS: SDL 3.4 reads a BI_BITFIELDS DIB back (WIN_ConvertDIBtoBMP) as if
/// three masks followed every header, which a V5 header's own masks do not, so the image would
/// fail as "Invalid BMP data" or come back three pixels off. Each pixel's fourth byte carries
/// its alpha, not premultiplied, and the header's alpha mask says so; Windows calls that byte
/// reserved in BI_RGB. Apps that go by Windows paste the image opaque, transparent pixels in
/// whatever colour they hold; apps that read the byte as alpha, this one included, keep the
/// transparency.
pub(crate) fn encode(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    const V5_HEADER: u32 = 124;
    let header_total = FILE_HEADER as u32 + V5_HEADER;
    let (pixels, total) = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        .and_then(|pixels| Some((pixels, pixels.checked_add(header_total)?)))
        .expect("a checked clipboard image fits a BMP");
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&header_total.to_le_bytes());
    out.extend_from_slice(&V5_HEADER.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&BI_RGB.to_le_bytes());
    out.extend_from_slice(&pixels.to_le_bytes());
    out.extend_from_slice(&[0; 16]); // resolution, palette
    // The colour masks count only with BI_BITFIELDS; the alpha mask names the fourth byte.
    for mask in [0u32, 0, 0, 0xff00_0000] {
        out.extend_from_slice(&mask.to_le_bytes());
    }
    out.extend_from_slice(b"BGRs"); // LCS_sRGB, little-endian
    out.extend_from_slice(&[0; 36 + 12]); // endpoints, gamma
    out.extend_from_slice(&4u32.to_le_bytes()); // LCS_GM_IMAGES
    out.extend_from_slice(&[0; 12]); // profile, reserved
    for row in rgba.chunks_exact((width as usize * 4).max(1)).rev() {
        for p in row.as_chunks::<4>().0 {
            out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }
    out
}
