//! The few questions [`super::clipboard::SdlWorkClipboard`] asks the computer's clipboard, answered
//! by SDL on the main thread. On Windows, text from Work is written past SDL, which can't mark it.

use std::ffi::CStr;

use sdl3_sys::everything::*;

use super::clipboard::validate_utf8_text_within_utf16_limit;
use super::volatile_zero_bytes;

/// The computer's clipboard as SDL shows it.
pub trait OsClipboard {
    fn ready(&self) -> bool;
    fn has_text(&self) -> bool;
    /// The text, `None` when Work can't take it. Empty, and no error, while another program has the
    /// clipboard open: SDL doesn't tell the two apart.
    fn text(&self) -> Result<Option<String>, String>;
    fn has_image(&self) -> bool;
    fn set_text(&mut self, text: &str) -> Result<(), String>;
    /// Empties it, whoever filled it. False while another program has it open.
    fn clear(&mut self) -> bool;
}

#[derive(Default)]
pub struct Sdl;

impl OsClipboard for Sdl {
    fn ready(&self) -> bool {
        // SAFETY: a query without conditions.
        unsafe { SDL_WasInit(SDL_INIT_VIDEO) != 0 }
    }

    fn has_text(&self) -> bool {
        // SAFETY: main thread, with SDL's video subsystem running (`ready`).
        unsafe { SDL_HasClipboardText() }
    }

    fn text(&self) -> Result<Option<String>, String> {
        // SAFETY: as `has_text`; SDL returns a NUL-terminated buffer that is ours to wipe and free.
        unsafe {
            let ptr = SDL_GetClipboardText();
            if ptr.is_null() {
                return Err(crate::sdl::error());
            }
            // M4: enforce the 1 MiB UTF-16 byte cap BEFORE cloning the SDL text buffer,
            // and volatile-zeroize the SDL-owned copy BEFORE calling `SDL_free`.
            let len = CStr::from_ptr(ptr).to_bytes().len();
            let raw = std::slice::from_raw_parts_mut(ptr.cast::<u8>(), len);
            let owned = validate_utf8_text_within_utf16_limit(raw)
                .ok()
                .map(str::to_owned);
            volatile_zero_bytes(raw);
            SDL_free(ptr.cast());
            Ok(owned)
        }
    }

    fn has_image(&self) -> bool {
        // SAFETY: as `has_text`, with static NUL-terminated MIME types.
        unsafe {
            SDL_HasClipboardData(c"image/png".as_ptr())
                || SDL_HasClipboardData(c"image/bmp".as_ptr())
        }
    }

    #[cfg(windows)]
    fn set_text(&mut self, text: &str) -> Result<(), String> {
        set_private_text(text)
    }

    #[cfg(not(windows))]
    fn set_text(&mut self, text: &str) -> Result<(), String> {
        let mut text = nul_terminated(text);
        // SAFETY: as `has_text`; the caller's check found no NUL inside, and SDL copies the text.
        let set = unsafe { SDL_SetClipboardText(text.as_ptr().cast()) };
        super::volatile_zero_bytes_vec_full(&mut text);
        if set {
            Ok(())
        } else {
            Err(crate::sdl::error())
        }
    }

    fn clear(&mut self) -> bool {
        // SAFETY: as `has_text`.
        !self.ready() || unsafe { SDL_ClearClipboardData() }
    }
}

/// `text` in a buffer that can be zeroized, unlike a `CString` (M4).
#[cfg(any(not(windows), test))]
pub(super) fn nul_terminated(text: &str) -> Vec<u8> {
    let mut buf = Vec::with_capacity(text.len() + 1);
    buf.extend_from_slice(text.as_bytes());
    buf.push(0);
    buf
}

/// `text` as Windows' clipboard takes it: UTF-16 with a NUL at the end, each line ending in CRLF.
#[cfg(any(windows, test))]
fn windows_text(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 2 + 2);
    let mut before = 0;
    for unit in text.encode_utf16() {
        if unit == u16::from(b'\n') && before != u16::from(b'\r') {
            out.extend_from_slice(&u16::from(b'\r').to_le_bytes());
        }
        out.extend_from_slice(&unit.to_le_bytes());
        before = unit;
    }
    out.extend_from_slice(&[0; 2]);
    out
}

/// Text that Windows leaves out of its clipboard history and doesn't send to the account's other
/// devices. The marks come first, in the same opening: whoever watches never sees it without them.
#[cfg(windows)]
fn set_private_text(text: &str) -> Result<(), String> {
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows::core::w;
    const CF_UNICODETEXT: u32 = 13;
    let mut text = windows_text(text);
    let written = crate::clipboard_files::WinClipboardOpen::open().and_then(|clipboard| {
        clipboard.empty()?;
        for name in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("CanIncludeInClipboardHistory"),
            w!("CanUploadToCloudClipboard"),
        ] {
            // SAFETY: a static NUL-terminated name. A failure is format 0, which `put` refuses.
            clipboard.put(unsafe { RegisterClipboardFormatW(name) }, &[0; 4])?;
        }
        clipboard.put(CF_UNICODETEXT, &text)
    });
    super::volatile_zero_bytes_vec_full(&mut text);
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_gets_whole_line_ends_and_a_nul() {
        let units: Vec<u16> = windows_text("a\nb\r\n\n\u{1f600}")
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit))
            .collect();
        assert_eq!(
            String::from_utf16(&units).unwrap(),
            "a\r\nb\r\n\r\n\u{1f600}\0"
        );
        assert_eq!(windows_text(""), [0, 0]);
    }

    /// In a window station of its own, which has its own clipboard: nobody's copy is touched.
    #[cfg(windows)]
    #[test]
    fn windows_leaves_text_from_work_out_of_its_history_and_cloud() {
        use windows::Win32::System::DataExchange::*;
        use windows::Win32::System::StationsAndDesktops::*;
        use windows::core::{PCWSTR, w};
        const ALL: u32 = 0x1000_0000;
        let error = std::thread::spawn(|| {
            // SAFETY: the station and its desktop live until this test's process ends. The names are
            // NUL-terminated, and `GetClipboardData`'s memory is read while the clipboard is open.
            unsafe {
                let station = CreateWindowStationW(PCWSTR::null(), 0, ALL, None).unwrap();
                SetProcessWindowStation(station).unwrap();
                let desktop = CreateDesktopW(
                    w!("test"),
                    PCWSTR::null(),
                    None,
                    DESKTOP_CONTROL_FLAGS(0),
                    ALL,
                    None,
                );
                SetThreadDesktop(desktop.unwrap()).unwrap();
                set_private_text("from\nWork").unwrap();
                let clipboard = crate::clipboard_files::WinClipboardOpen::open().unwrap();
                let read = |format: u32| {
                    use windows::Win32::Foundation::HGLOBAL;
                    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
                    let memory = HGLOBAL(GetClipboardData(format).unwrap().0);
                    let bytes = GlobalLock(memory).cast::<u8>();
                    let copy = std::slice::from_raw_parts(bytes, GlobalSize(memory)).to_vec();
                    let _ = GlobalUnlock(memory);
                    copy
                };
                assert!(read(13).starts_with(&windows_text("from\nWork")));
                for name in [
                    w!("ExcludeClipboardContentFromMonitorProcessing"),
                    w!("CanIncludeInClipboardHistory"),
                    w!("CanUploadToCloudClipboard"),
                ] {
                    assert!(read(RegisterClipboardFormatW(name)).starts_with(&[0; 4]));
                }
                drop(clipboard);
            }
        })
        .join();
        assert!(error.is_ok());
    }
}
