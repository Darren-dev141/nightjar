//! iPhone and iPad: a window of our own on a connected monitor or TV (`monitor.m`). Nothing here on
//! other systems. Main thread only, as all of UIKit. What to do with a monitor is decided in
//! `nightjar_policy::monitor_output`, and done in `stream/render/monitor.rs`.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use nightjar_policy::monitor_output::Monitor;

/// What iOS says about the monitor's scene.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scene {
    /// Counts the scenes seen.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub max_fps: f32,
    pub edr_current: f32,
    pub edr_potential: f32,
    pub foreground: bool,
    /// Our window is in it.
    pub attached: bool,
    /// The app's own window stands on this monitor (Stage Manager).
    pub app_window_on_it: bool,
}

impl Scene {
    pub fn monitor(&self) -> Monitor {
        Monitor {
            id: self.id,
            width: self.width,
            height: self.height,
            refresh_hz: if self.max_fps.is_finite() && self.max_fps >= 1.0 {
                self.max_fps
            } else {
                60.0
            },
        }
    }

    pub fn headroom(&self) -> f32 {
        nightjar_policy::monitor_output::headroom(self.edr_current, self.edr_potential)
    }
}

/// Runs the app's loop at a refresh of the monitor.
pub type Tick = unsafe extern "C" fn(*mut c_void);

#[cfg(target_os = "ios")]
mod ffi {
    use super::{Scene, Tick};
    use std::ffi::c_void;

    unsafe extern "C" {
        pub fn nj_ios_monitor_want(ui_window: *mut c_void, want: bool);
        pub fn nj_ios_monitor_available() -> bool;
        pub fn nj_ios_monitor_read(ui_window: *mut c_void, out: *mut Scene) -> bool;
        pub fn nj_ios_monitor_show() -> bool;
        pub fn nj_ios_monitor_renew(most: u32) -> bool;
        pub fn nj_ios_monitor_hide();
        pub fn nj_ios_monitor_window() -> *mut c_void;
        pub fn nj_ios_monitor_set_tick(tick: Option<Tick>, context: *mut c_void);
        pub fn nj_ios_monitor_waiting() -> u32;
        pub fn nj_ios_monitor_present(
            queue: *mut c_void,
            texture: *mut c_void,
            linear: bool,
        ) -> bool;
    }
}

/// Whether a stream is coming or running that may use the monitor.
static WANTED: AtomicBool = AtomicBool::new(false);

/// Whether the monitor with the picture shows HDR: 0 without one, 1 no, 2 yes.
static HDR: AtomicU8 = AtomicU8::new(0);

/// `Some` while the picture is on a monitor: whether HDR shows there.
pub fn note_hdr(shown: Option<bool>) {
    HDR.store(shown.map_or(0, |hdr| 1 + u8::from(hdr)), Ordering::Relaxed);
}

/// The answer in place of the device's own (`sdl::hdr_available`), None without a monitor in use.
pub fn hdr() -> Option<bool> {
    match HDR.load(Ordering::Relaxed) {
        0 => None,
        shown => Some(shown == 2),
    }
}

/// Asks iOS for the monitor's scene, or gives it back.
pub fn want(ui_window: *mut c_void, wanted: bool) {
    WANTED.store(wanted, Ordering::Relaxed);
    #[cfg(target_os = "ios")]
    if !ui_window.is_null() {
        // SAFETY: the app's live window, on the main thread.
        unsafe { ffi::nj_ios_monitor_want(ui_window, wanted) };
    }
    #[cfg(not(target_os = "ios"))]
    let _ = ui_window;
}

/// The monitor is wanted and there, but iOS has not given its scene yet.
pub fn may_come() -> bool {
    WANTED.load(Ordering::Relaxed) && available() && scene(std::ptr::null_mut()).is_none()
}

/// iOS could show our content on a monitor, wanted or not (iOS 27; before it the scene says so).
pub fn available() -> bool {
    #[cfg(target_os = "ios")]
    {
        // SAFETY: a UIKit query on the main thread.
        unsafe { ffi::nj_ios_monitor_available() }
    }
    #[cfg(not(target_os = "ios"))]
    {
        false
    }
}

/// The monitor's scene as it is now, None without one.
pub fn scene(ui_window: *mut c_void) -> Option<Scene> {
    #[cfg(target_os = "ios")]
    {
        let mut scene = Scene::default();
        // SAFETY: `scene` has the C struct's layout; the window is null or live, on the main thread.
        unsafe { ffi::nj_ios_monitor_read(ui_window, &mut scene) }.then_some(scene)
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = ui_window;
        None
    }
}

/// The monitor's scene a stream that starts now would show its picture on.
pub fn for_next_stream(ui_window: *mut c_void) -> Option<Scene> {
    if !WANTED.load(Ordering::Relaxed) {
        return None;
    }
    scene(ui_window).filter(|scene| {
        nightjar_policy::monitor_output::takes_picture(true, true, scene.app_window_on_it)
    })
}

/// Puts our black window on the monitor, or fits it to a new size. False when iOS took the scene away.
pub fn show() -> bool {
    #[cfg(target_os = "ios")]
    {
        // SAFETY: UIKit on the main thread.
        unsafe { ffi::nj_ios_monitor_show() }
    }
    #[cfg(not(target_os = "ios"))]
    {
        false
    }
}

/// Gives our window a new layer, whose pictures are all free: the monitor keeps those of the old one.
/// False while the system keeps the pictures of as many layers as it may: then the layer stays.
pub fn renew() -> bool {
    #[cfg(target_os = "ios")]
    {
        // SAFETY: UIKit on the main thread; does nothing without the window.
        unsafe { ffi::nj_ios_monitor_renew(nightjar_policy::monitor_output::MOST_LAYERS) }
    }
    #[cfg(not(target_os = "ios"))]
    {
        false
    }
}

/// Takes our window away, so iOS mirrors the device again. Does nothing without one.
pub fn hide() {
    note_hdr(None);
    #[cfg(target_os = "ios")]
    // SAFETY: UIKit on the main thread.
    unsafe {
        ffi::nj_ios_monitor_hide();
    }
}

/// Our `UIWindow` on the monitor, or null.
pub fn window() -> *mut c_void {
    #[cfg(target_os = "ios")]
    {
        // SAFETY: reads a pointer the bridge keeps; main thread.
        unsafe { ffi::nj_ios_monitor_window() }
    }
    #[cfg(not(target_os = "ios"))]
    {
        std::ptr::null_mut()
    }
}

/// What to call at each refresh of the monitor while our window is on it.
///
/// # Safety
/// `context` must stay valid for `tick` until this is called again with None.
pub unsafe fn set_tick(tick: Option<Tick>, context: *mut c_void) {
    #[cfg(target_os = "ios")]
    // SAFETY: the caller's promise.
    unsafe {
        ffi::nj_ios_monitor_set_tick(tick, context);
    }
    #[cfg(not(target_os = "ios"))]
    let _ = (tick, context);
}

/// Pictures handed over that the monitor has not shown yet.
pub fn waiting() -> u32 {
    #[cfg(target_os = "ios")]
    {
        // SAFETY: a counter of the bridge; main thread.
        unsafe { ffi::nj_ios_monitor_waiting() }
    }
    #[cfg(not(target_os = "ios"))]
    {
        0
    }
}

/// Copies an `MTLTexture` to the monitor, behind everything committed to the `MTLCommandQueue`.
/// `linear`: it holds extended linear sRGB, for HDR.
///
/// # Safety
/// Both must be null or live Metal objects of one device.
pub unsafe fn present(queue: *mut c_void, texture: *mut c_void, linear: bool) -> bool {
    #[cfg(target_os = "ios")]
    {
        // SAFETY: the caller's promise; the bridge checks for null. Main thread.
        unsafe { ffi::nj_ios_monitor_present(queue, texture, linear) }
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (queue, texture, linear);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_without_a_rate_counts_as_60_hz() {
        for (max_fps, hz) in [(120.0, 120.0), (30.0, 30.0), (0.0, 60.0), (f32::NAN, 60.0)] {
            let scene = Scene {
                id: 3,
                width: 3840,
                height: 2160,
                max_fps,
                ..Default::default()
            };
            assert_eq!(
                scene.monitor(),
                Monitor {
                    id: 3,
                    width: 3840,
                    height: 2160,
                    refresh_hz: hz
                }
            );
        }
    }

    /// The C side writes this struct: both have to name the same fields in the same order.
    #[test]
    fn the_scene_has_the_bridges_layout() {
        let c = include_str!("monitor.m");
        let body = &c[c.find("typedef struct {").unwrap()..c.find("} NJIosMonitorInfo;").unwrap()];
        let fields: Vec<_> = body
            .lines()
            .filter_map(|l| l.trim().strip_suffix(';'))
            .collect();
        assert_eq!(
            fields,
            [
                "uint64_t scene",
                "uint32_t width",
                "uint32_t height",
                "float max_fps",
                "float edr_current",
                "float edr_potential",
                "bool foreground",
                "bool attached",
                "bool app_window_on_it",
            ]
        );
    }

    /// The system versions the bridge's calls need, against the app's minimum of iOS 16.
    #[test]
    fn calls_newer_than_the_app_supports_are_guarded() {
        let c = include_str!("monitor.m");
        for name in [
            "registerSceneAccessory",
            "externalNonInteractiveSceneAccessoryWithConfiguration",
            "[scene displayLinkWithTarget",
        ] {
            let at = c.find(name).unwrap_or_else(|| panic!("{name}"));
            let guard = c[..at].rfind("@available(iOS 27.0, *)").expect("a guard");
            let sdk = c[..guard]
                .rfind("__IPHONE_OS_VERSION_MAX_ALLOWED >= 270000")
                .expect("an SDK check");
            assert!(!c[sdk..at].contains("#endif"), "{name}");
        }
    }
}
