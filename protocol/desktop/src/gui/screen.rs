//! The screen a window is on: the system's scale, how far a compositor enlarges a smaller picture
//! to it, its size in points and, where the system knows it, in inches.

use egui::Vec2;
use sdl3_sys::everything::*;

/// The system's scale of the window's screen: its pixels in one point.
pub(super) fn system_scale(window: *mut SDL_Window) -> f32 {
    // SAFETY: a live window.
    let (display, density) = unsafe {
        (
            SDL_GetWindowDisplayScale(window),
            SDL_GetWindowPixelDensity(window),
        )
    };
    let known = |scale: f32| Some(scale).filter(|scale| *scale > 0.0);
    known(display).or(known(density)).unwrap_or(1.0)
}

/// How many of the screen's pixels one of the window's covers along an edge. Wayland switches no
/// screen to a fullscreen mode: the window draws the mode's pixels, the compositor enlarges them, and
/// SDL goes on telling the screen's own scale. Drawn by that alone, everything over a 1080p stream on
/// a 4K desktop at 200 % was twice as large as in a window.
pub(super) fn enlarged(window: *mut SDL_Window) -> f32 {
    if !cfg!(target_os = "linux") {
        return 1.0;
    }
    let (mut w, mut h) = (0, 0);
    // SAFETY: a live window, on SDL's thread; the names and modes are SDL's own.
    let mode = unsafe {
        let driver = SDL_GetCurrentVideoDriver();
        if driver.is_null()
            || std::ffi::CStr::from_ptr(driver) != c"wayland"
            || SDL_GetWindowFlags(window) & SDL_WINDOW_FULLSCREEN == 0
            || SDL_GetWindowFullscreenMode(window).is_null()
        {
            return 1.0;
        }
        SDL_GetWindowSizeInPixels(window, &mut w, &mut h);
        SDL_GetDesktopDisplayMode(SDL_GetDisplayForWindow(window)).as_ref()
    };
    mode.map_or(1.0, |mode| enlargement(pixels(mode), (w, h)))
}

/// A mode's size in pixels.
fn pixels(mode: &SDL_DisplayMode) -> Vec2 {
    let density = if mode.pixel_density > 0.0 {
        mode.pixel_density
    } else {
        1.0
    };
    Vec2::new(mode.w.max(0) as f32, mode.h.max(0) as f32) * density
}

/// How far a picture of `drawn` pixels grows to fill a screen of `screen` in its own shape.
fn enlargement(screen: Vec2, drawn: (i32, i32)) -> f32 {
    let screen = screen.round();
    let by = (screen.x / drawn.0 as f32).min(screen.y / drawn.1 as f32);
    if by.is_finite() && by > 0.0 { by } else { 1.0 }
}

/// The monitor's size in egui points (the system's scale divided out): Auto's zoom follows it, and it
/// is read every frame, so docking or undocking changes the zoom without a restart.
pub(super) fn monitor_size(window: *mut SDL_Window) -> Option<Vec2> {
    // SAFETY: a live window; the mode pointer is owned by SDL.
    let mode = unsafe { SDL_GetCurrentDisplayMode(SDL_GetDisplayForWindow(window)).as_ref() };
    mode.map(|mode| pixels(mode) / system_scale(window))
}

/// A diagonal in inches from a width and a height in millimetres; None for a size not told.
#[cfg(any(windows, target_os = "linux", test))]
fn inches(width: f32, height: f32) -> Option<f32> {
    (width > 0.0 && height > 0.0).then(|| width.hypot(height) / 25.4)
}

/// The same from a screen's own description (EDID 1.4, 3.6.2), which has both in centimetres.
#[cfg(any(target_os = "linux", test))]
fn edid_inches(edid: &[u8]) -> Option<f32> {
    if !edid.starts_with(&[0, 255, 255, 255, 255, 255, 255, 0]) {
        return None;
    }
    let cm = |at: usize| edid.get(at).map(|cm| f32::from(*cm) * 10.0);
    inches(cm(21)?, cm(22)?)
}

/// The diagonal of the window's screen in inches as far as the system knows it, which tells a
/// handheld from a laptop whose screen has as many points.
#[cfg(windows)]
pub(super) fn diagonal(window: *mut SDL_Window) -> Option<f32> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::*;
    use windows::core::PCWSTR;
    // SAFETY: a live window; `info` says its size and its name ends with a zero; the DC is given back.
    unsafe {
        let hwnd = SDL_GetPointerProperty(
            SDL_GetWindowProperties(window),
            SDL_PROP_WINDOW_WIN32_HWND_POINTER,
            std::ptr::null_mut(),
        );
        let monitor = MonitorFromWindow(HWND(hwnd), MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(monitor, (&mut info as *mut MONITORINFOEXW).cast()).as_bool() {
            return None;
        }
        let name = PCWSTR(info.szDevice.as_ptr());
        let dc = CreateDCW(name, name, PCWSTR::null(), None);
        if dc.is_invalid() {
            return None;
        }
        let [width, height] = [HORZSIZE, VERTSIZE].map(|edge| GetDeviceCaps(Some(dc), edge) as f32);
        let _ = DeleteDC(dc);
        inches(width, height)
    }
}

/// The same on Linux: the device's own panel. SDL doesn't tell which connector a window is on.
#[cfg(target_os = "linux")]
pub(super) fn diagonal(_window: *mut SDL_Window) -> Option<f32> {
    let own = |name: &str| {
        ["-eDP-", "-LVDS-", "-DSI-"]
            .iter()
            .any(|kind| name.contains(kind))
    };
    std::fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .filter(|entry| own(&entry.file_name().to_string_lossy()))
        .find_map(|entry| edid_inches(&std::fs::read(entry.path().join("edid")).ok()?))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn diagonal(_window: *mut SDL_Window) -> Option<f32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4K screen at 200 %, whose fullscreen window has the stream's pixels or all of the screen's.
    #[test]
    fn a_smaller_fullscreen_picture_is_enlarged_to_the_screen() {
        let on = |drawn| enlargement(Vec2::new(3840.0, 2160.0), drawn);
        assert_eq!(on((1920, 1080)), 2.0);
        assert_eq!(on((2560, 1440)), 1.5);
        assert_eq!(on((3840, 2160)), 1.0);
        assert_eq!(on((2560, 1080)), 1.5, "bars above and below");
        assert_eq!(on((0, 0)), 1.0, "not known yet");
        // At 175 % the desktop is 2194x1234 points, 3839.5 pixels wide.
        let scaled = Vec2::new(2194.0, 1234.0) * 1.75;
        assert_eq!(enlargement(scaled, (3840, 2160)), 1.0);
    }

    #[test]
    fn a_panel_tells_its_size() {
        let mut edid = [0u8; 128];
        assert_eq!(edid_inches(&edid), None, "no description");
        edid[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        assert_eq!(edid_inches(&edid), None, "a projector tells none");
        (edid[21], edid[22]) = (34, 19);
        let laptop = edid_inches(&edid).unwrap();
        assert!((laptop - 15.3).abs() < 0.1, "{laptop}");
        (edid[21], edid[22]) = (10, 16);
        let deck = edid_inches(&edid).unwrap();
        assert!((deck - 7.4).abs() < 0.1, "{deck}");
        assert_eq!(edid_inches(&edid[..21]), None);
    }
}
