//! Patched SDL GPU renderer present-mode, Wayland scanout, window-target, and PQ/scanout shader properties.

use std::ffi::CStr;

use sdl3_sys::everything::*;

/// The GPU renderer's present-mode properties (`vendor/sdl3-src/patches/tearing-present.patch`).
#[cfg(target_os = "linux")]
const PREFER_IMMEDIATE_PROPERTY: &CStr = c"SDL.renderer.gpu.prefer_immediate";
#[cfg(target_os = "linux")]
const PRESENT_MODE_PROPERTY: &CStr = c"SDL.renderer.gpu.present_mode";

/// Asks the GPU renderer to try IMMEDIATE before MAILBOX the next time V-Sync turns off. Other
/// renderers ignore it. A stream that accepts tearing under VRR ([`stream_begins`]) always asks, and
/// in a window that left tearing ([`leave_tearing`]) none does.
#[cfg(target_os = "linux")]
pub fn prefer_immediate(renderer: *mut SDL_Renderer, prefer: bool) {
    let prefer = (prefer || VRR_TEARING.load(std::sync::atomic::Ordering::Relaxed)) && !left_tearing(renderer);
    // SAFETY: a live renderer and a property name constant.
    unsafe { SDL_SetBooleanProperty(SDL_GetRendererProperties(renderer), PREFER_IMMEDIATE_PROPERTY.as_ptr(), prefer) };
}

/// Asks the GPU renderer for MAILBOX before IMMEDIATE the next time V-Sync turns off, whatever
/// [`stream_begins`] says: a V-Sync stream under gamescope that presents MAILBOX instead of
/// gamescope's FIFO once that held it back (`stream::present::FifoWatch`) must not tear.
#[cfg(target_os = "linux")]
pub fn prefer_mailbox(renderer: *mut SDL_Renderer) {
    // SAFETY: a live renderer and a property name constant.
    unsafe { SDL_SetBooleanProperty(SDL_GetRendererProperties(renderer), PREFER_IMMEDIATE_PROPERTY.as_ptr(), false) };
}

/// Whether a sync interval of 0 after [`prefer_mailbox`] shows the newest picture at each refresh,
/// without tearing: the GPU renderer where the display takes MAILBOX, and OpenGL on Wayland, which
/// never tears and only waits for the compositor with an interval of 1.
#[cfg(target_os = "linux")]
pub fn shows_newest(renderer: *mut SDL_Renderer) -> bool {
    let device = super::renderer_pointer(renderer, SDL_PROP_RENDERER_GPU_DEVICE_POINTER).cast::<SDL_GPUDevice>();
    if device.is_null() {
        return video_driver_is("wayland") && (super::renderer_is(renderer, "opengl") || super::renderer_is(renderer, "opengles2"));
    }
    // SAFETY: the live renderer's own window and device.
    unsafe { SDL_WindowSupportsGPUPresentMode(device, SDL_GetRenderWindow(renderer), SDL_GPU_PRESENTMODE_MAILBOX) }
}

/// The coming stream presents IMMEDIATE under VRR too (`stream::wl_scanout::vrr_tearing`: without
/// Tear-free VRR), where `present::prefers_immediate` keeps MAILBOX for a Wayland desktop's VRR.
#[cfg(target_os = "linux")]
static VRR_TEARING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// On a window whose streams present without tearing ([`leave_tearing`]). The present mode belongs to
/// the window, so what was found out about it does too: split screen's two streams share both.
#[cfg(target_os = "linux")]
const LEFT_TEARING_PROPERTY: &CStr = c"nightjar.window.left_tearing";

/// The streams that live in the window ([`InWindow`]).
#[cfg(target_os = "linux")]
static STREAMS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A stream's place in the window, for as long as the stream lives.
#[cfg(target_os = "linux")]
pub(crate) struct InWindow(());

#[cfg(target_os = "linux")]
impl InWindow {
    pub(crate) fn enter() -> Self {
        STREAMS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self(())
    }
}

#[cfg(target_os = "linux")]
impl Drop for InWindow {
    fn drop(&mut self) {
        STREAMS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// A stream is about to begin in the renderer's window, before its first [`prefer_immediate`];
/// `vrr_tearing` when it presents IMMEDIATE under VRR too. It finds the window as the streams in it
/// left it, and one that is alone there may tear again: another picture, maybe another screen.
#[cfg(target_os = "linux")]
pub fn stream_begins(renderer: *mut SDL_Renderer, vrr_tearing: bool) {
    VRR_TEARING.store(vrr_tearing, std::sync::atomic::Ordering::Relaxed);
    if STREAMS.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        // SAFETY: a live renderer's window and a property name constant.
        unsafe { SDL_ClearProperty(window_properties(renderer), LEFT_TEARING_PROPERTY.as_ptr()) };
    }
}

/// Keeps every stream in the renderer's window from tearing for as long as one lives there, and has
/// `pick` give the renderer its sync interval again, which is when SDL chooses the present mode.
/// Returns whether the window is out of tearing: a device on its way out picks nothing, and a display
/// may have no other mode.
#[cfg(target_os = "linux")]
pub(crate) fn leave_tearing(renderer: *mut SDL_Renderer, pick: impl FnOnce()) -> bool {
    // SAFETY: a live renderer's window and a property name constant.
    unsafe { SDL_SetBooleanProperty(window_properties(renderer), LEFT_TEARING_PROPERTY.as_ptr(), true) };
    pick();
    !tears(renderer)
}

#[cfg(target_os = "linux")]
fn left_tearing(renderer: *mut SDL_Renderer) -> bool {
    // SAFETY: a live renderer's window and a property name constant.
    unsafe { SDL_GetBooleanProperty(window_properties(renderer), LEFT_TEARING_PROPERTY.as_ptr(), false) }
}

#[cfg(target_os = "linux")]
fn window_properties(renderer: *mut SDL_Renderer) -> SDL_PropertiesID {
    // SAFETY: a live renderer and its window.
    unsafe { SDL_GetWindowProperties(SDL_GetRenderWindow(renderer)) }
}

/// Whether the GPU renderer presents IMMEDIATE.
#[cfg(target_os = "linux")]
pub(crate) fn tears(renderer: *mut SDL_Renderer) -> bool {
    present_mode(renderer) == Some(i64::from(SDL_GPU_PRESENTMODE_IMMEDIATE.0))
}

/// Two streams in one window have one present mode: what the first found out about tearing holds when
/// the second begins or comes back with Fastest, and whichever of them presents next.
#[cfg(all(test, target_os = "linux"))]
#[test]
fn a_window_that_left_tearing_stays_out_of_it_while_a_stream_lives_in_it() {
    // SDL's choice with V-Sync off on a display that takes every mode (`ChoosePresentMode` in
    // tearing-present.patch): the software renderer makes none of its own.
    fn choose(renderer: *mut SDL_Renderer) {
        // SAFETY: a live renderer and property name constants.
        unsafe {
            let props = SDL_GetRendererProperties(renderer);
            let mode = if SDL_GetBooleanProperty(props, PREFER_IMMEDIATE_PROPERTY.as_ptr(), false) {
                SDL_GPU_PRESENTMODE_IMMEDIATE
            } else {
                SDL_GPU_PRESENTMODE_MAILBOX
            };
            SDL_SetNumberProperty(props, PRESENT_MODE_PROPERTY.as_ptr(), i64::from(mode.0));
        }
    }
    // `Streaming::sync_vrr` of a VRR stream on a Wayland desktop.
    let sync = |renderer| {
        prefer_immediate(renderer, false);
        choose(renderer);
    };
    // `App::begin_stream` with Variable refresh rate on Fastest.
    let begin = |renderer| {
        stream_begins(renderer, true);
        sync(renderer);
        InWindow::enter()
    };
    let _sdl = super::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: on one thread under the lock; the dummy driver opens no device or window.
    unsafe {
        SDL_SetHint(SDL_HINT_VIDEO_DRIVER, c"dummy".as_ptr());
        assert!(SDL_InitSubSystem(SDL_INIT_VIDEO), "{}", super::error());
        let window = SDL_CreateWindow(c"two streams".as_ptr(), 64, 64, SDL_WINDOW_HIDDEN);
        let renderer = SDL_CreateRenderer(window, c"software".as_ptr());
        assert!(!renderer.is_null(), "{}", super::error());

        let first = begin(renderer);
        assert!(tears(renderer), "Fastest");
        // A device on its way out, or a display with no other mode: nothing is claimed.
        assert!(!leave_tearing(renderer, || {}));
        assert!(leave_tearing(renderer, || sync(renderer)));
        let second = begin(renderer);
        assert!(!tears(renderer), "the second side begins");
        sync(renderer);
        assert!(!tears(renderer), "the first side presents");
        // The first side reconnects beside the second, which found nothing itself.
        drop(first);
        let first = begin(renderer);
        assert!(!tears(renderer), "a side comes back");
        // V-Sync off without VRR asks for tearing on its own.
        prefer_immediate(renderer, true);
        choose(renderer);
        assert!(!tears(renderer));
        drop((first, second));
        let alone = begin(renderer);
        assert!(tears(renderer), "a new stream in an empty window finds out for itself");
        drop(alone);

        stream_begins(renderer, false);
        SDL_DestroyRenderer(renderer);
        SDL_DestroyWindow(window);
        SDL_QuitSubSystem(SDL_INIT_VIDEO);
        SDL_ResetHint(SDL_HINT_VIDEO_DRIVER);
    }
}

/// The window properties of `vendor/sdl3-src/patches/wayland-scanout.patch`.
#[cfg(target_os = "linux")]
const PASS_THROUGH_PROPERTY: &CStr = c"SDL.window.gpu.vulkan.hdr10_pass_through";
#[cfg(target_os = "linux")]
const PASS_THROUGH_ACTIVE_PROPERTY: &CStr = c"SDL.window.gpu.vulkan.hdr10_pass_through_active";
#[cfg(target_os = "linux")]
const RECREATE_ON_SUBOPTIMAL_PROPERTY: &CStr = c"SDL.window.gpu.vulkan.recreate_on_suboptimal";
#[cfg(target_os = "linux")]
const SUBOPTIMAL_RECREATES_PROPERTY: &CStr = c"SDL.window.gpu.vulkan.suboptimal_recreates";

/// The swapchain of `window`'s GPU renderer, for the end-of-stream scanout line: Mesa's DRM
/// format for it, its present mode, how often the patched SDL made it again for the compositor's
/// dmabuf feedback, and whether its HDR10 is pass-through. Empty without a GPU renderer.
#[cfg(target_os = "linux")]
pub fn swap_facts(window: *mut SDL_Window) -> crate::stream::wl_scanout::SwapFacts {
    use crate::stream::wl_scanout::{drm_fourcc, SwapFacts, SwapFormat};
    if window.is_null() {
        return SwapFacts::default();
    }
    // SAFETY: a live window; its renderer and device, if any, too.
    unsafe {
        let renderer = SDL_GetRenderer(window);
        if renderer.is_null() {
            return SwapFacts::default();
        }
        let window_props = SDL_GetWindowProperties(window);
        let device: *mut SDL_GPUDevice = super::renderer_pointer(renderer, SDL_PROP_RENDERER_GPU_DEVICE_POINTER).cast();
        let format = (!device.is_null()).then(|| SDL_GetGPUSwapchainTextureFormat(device, window)).and_then(|format| {
            if format == SDL_GPU_TEXTUREFORMAT_B8G8R8A8_UNORM || format == SDL_GPU_TEXTUREFORMAT_B8G8R8A8_UNORM_SRGB {
                Some(SwapFormat::Bgra8)
            } else if format == SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM || format == SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM_SRGB {
                Some(SwapFormat::Rgba8)
            } else if format == SDL_GPU_TEXTUREFORMAT_R10G10B10A2_UNORM {
                Some(SwapFormat::Rgb10a2)
            } else if format == SDL_GPU_TEXTUREFORMAT_R16G16B16A16_FLOAT {
                Some(SwapFormat::Rgba16f)
            } else {
                None
            }
        });
        SwapFacts {
            // SDL's swapchains are VK_COMPOSITE_ALPHA_OPAQUE, which Mesa gives a format without alpha.
            fourcc: format.map(|format| drm_fourcc(format, true)),
            present_mode: present_mode(renderer),
            recreates: SDL_GetNumberProperty(window_props, SUBOPTIMAL_RECREATES_PROPERTY.as_ptr(), 0),
            pass_through: SDL_GetBooleanProperty(window_props, PASS_THROUGH_ACTIVE_PROPERTY.as_ptr(), false),
        }
    }
}

/// Draws the launcher on a PQ renderer at the white the compositor shows as its own SDR white
/// (`stream::wl_scanout::launcher_color_scale`; `launcher`: no stream on screen, which keeps 1.0,
/// or one that lost HDR, [`stream_white`]),
/// and lets Nightjar's HDR description follow the output. Whether the scale changed, so the frame
/// is drawn again.
#[cfg(target_os = "linux")]
pub fn launcher_white(renderer: *mut SDL_Renderer, launcher: bool) -> bool {
    use crate::stream::wl_scanout as scanout;
    if renderer.is_null() {
        return false;
    }
    scanout::pump_installed();
    let pq_output = matches!(super::output_decision(), Some(Ok(crate::handheld::Output::Pq)));
    // SAFETY: a live renderer on the thread that draws with it.
    unsafe {
        let window = SDL_GetRenderWindow(renderer);
        let white = SDL_GetFloatProperty(SDL_GetRendererProperties(renderer), SDL_PROP_RENDERER_SDR_WHITE_POINT_FLOAT, 1.0);
        // The reference white the surface's description declares: Nightjar's, else the driver's;
        // while the stream's thread holds the description, the scale stays as it is.
        let described = if window.is_null() { Some(None) } else { scanout::installed_reference(window) };
        let Some(described) = described else { return false };
        let described = described.unwrap_or(scanout::PQ_DEFAULT_REFERENCE_NITS);
        let want = scanout::launcher_color_scale(pq_output, crate::handheld::gamescope(), described, launcher, scanout::env_on(scanout::LAUNCHER_WHITE_ENV), white);
        let mut have = 1.0;
        if !SDL_GetRenderColorScale(renderer, &mut have) || (have - want).abs() < 1e-4 {
            return false;
        }
        SDL_SetRenderColorScale(renderer, want)
    }
}

/// Draws an HDR stream whose output stopped showing HDR (`lost`) at the white the launcher is
/// drawn at ([`launcher_white`]): its PQ swapchain stays, where the window's SDR white is not the
/// one the surface declares, and the picture came out darker or brighter than the desktop. Back
/// at 1.0 once HDR is back. Whether the scale changed.
#[cfg(target_os = "linux")]
pub fn stream_white(renderer: *mut SDL_Renderer, lost: bool) -> bool {
    let mut have = 1.0;
    // SAFETY: a live renderer on the thread that draws with it, or null, which SDL refuses.
    if !lost && (unsafe { !SDL_GetRenderColorScale(renderer, &mut have) } || have == 1.0) {
        return false;
    }
    launcher_white(renderer, lost)
}

/// The stream kept 1.0 on the PQ swapchain when its display stopped showing HDR.
#[cfg(all(test, target_os = "linux"))]
#[test]
fn a_stream_that_lost_hdr_has_the_launchers_white_until_hdr_is_back() {
    use super::renderer::set_output_decision;
    use crate::handheld::Output;
    let _sdl = super::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: SDL calls on a surface and renderer made and used on this thread.
    unsafe {
        let surface = SDL_CreateSurface(8, 8, SDL_PIXELFORMAT_RGBA32);
        let renderer = SDL_CreateSoftwareRenderer(surface);
        assert!(!renderer.is_null(), "{}", super::error());
        let scale = || {
            let mut scale = 0.0;
            assert!(SDL_GetRenderColorScale(renderer, &mut scale));
            scale
        };
        set_output_decision(Some(Ok(Output::Pq)));
        assert!(!stream_white(renderer, false), "an HDR stream draws at 1.0");
        assert!(stream_white(renderer, true), "drawn again");
        // The surface declares white at 203 nits, and the renderer draws it at 80.
        assert!((scale() - 203.0 / 80.0).abs() < 1e-4, "{}", scale());
        assert!(!stream_white(renderer, true), "only once");
        assert!(stream_white(renderer, false), "drawn again with HDR back");
        assert_eq!(scale(), 1.0);
        // Without a PQ output the stream's white is right already.
        set_output_decision(Some(Ok(Output::Scrgb)));
        assert!(!stream_white(renderer, true));
        assert_eq!(scale(), 1.0);
        set_output_decision(None);
        SDL_DestroyRenderer(renderer);
        SDL_DestroySurface(surface);
    }
}

/// Drops Nightjar's HDR description of `window` and its pass-through ask, before any renderer is
/// made for it: a swapchain the driver describes must find no description of Nightjar's there.
///
/// # Safety
/// `window` is live.
#[cfg(target_os = "linux")]
pub(super) unsafe fn forget_pass_through(window: *mut SDL_Window) {
    // SAFETY: caller guarantees `window` is live.
    unsafe {
        crate::stream::wl_scanout::uninstall(window);
        SDL_ClearProperty(SDL_GetWindowProperties(window), PASS_THROUGH_PROPERTY.as_ptr());
        crate::stream::wl_scanout::set_label(None);
    }
}

/// Resets per-renderer Wayland scanout properties on `window` before a new renderer is created.
///
/// # Safety
/// `window` is live.
#[cfg(target_os = "linux")]
pub(super) unsafe fn prepare_window_scanout(window: *mut SDL_Window, gpu: bool) {
    // SAFETY: caller guarantees `window` is live.
    unsafe {
        // The renderer before this one may have left the window Nightjar's HDR description.
        forget_pass_through(window);
        // A Wayland desktop's swapchain is made again when the compositor's dmabuf feedback asks
        // for other modifiers (a scanout tranche), counted afresh for each renderer.
        use crate::stream::wl_scanout::{env_on, DMABUF_REALLOC_ENV};
        let window_props = SDL_GetWindowProperties(window);
        let realloc = gpu && video_driver() == "wayland" && !crate::handheld::gamescope() && env_on(DMABUF_REALLOC_ENV);
        SDL_SetBooleanProperty(window_props, RECREATE_ON_SUBOPTIMAL_PROPERTY.as_ptr(), realloc);
        SDL_SetNumberProperty(window_props, SUBOPTIMAL_RECREATES_PROPERTY.as_ptr(), 0);
    }
}

/// The PQ renderer for `window` from `props` (with the PQ present set). On a Wayland desktop it
/// asks for a pass-through HDR10 swapchain (Mesa's driver) and describes the surface itself
/// (`stream::wl_scanout::HdrDescription`), matched to the output; where that cannot be, the driver
/// describes it as before, and the end-of-stream line says why.
///
/// # Safety
/// `window` is live, `props` the renderer's create properties.
#[cfg(any(
    not(any(target_os = "macos", target_os = "ios", target_os = "tvos")),
    test
))]
pub(super) unsafe fn pq_renderer(
    window: *mut SDL_Window,
    props: SDL_PropertiesID,
) -> *mut SDL_Renderer {
    #[cfg(target_os = "linux")]
    // SAFETY: caller guarantees `window` is live and `props` is a live property set.
    unsafe {
        use crate::stream::wl_scanout::{self as scanout, HdrDescription, Label};
        let refused = scanout::description_refused(
            video_driver() == "wayland",
            crate::handheld::gamescope(),
            scanout::env_on(scanout::HDR_DESCRIPTION_ENV),
            scanout::hdr_wsi_layer(std::env::var("ENABLE_HDR_WSI").ok().as_deref()),
        );
        let why = match refused.map_or_else(|| HdrDescription::prepare(window), |why| Err(why.to_owned())) {
            Ok(mut description) => {
                let window_props = SDL_GetWindowProperties(window);
                // Kept while the description lives: a swapchain made again (a resize) stays pass-through.
                SDL_SetBooleanProperty(window_props, PASS_THROUGH_PROPERTY.as_ptr(), true);
                // The present that can also draw in the compositor's blending space; PQ until
                // the description says otherwise (attach).
                set_scanout_present(props, true);
                let renderer = SDL_CreateRendererWithProperties(props);
                set_scanout_present(props, false);
                if !renderer.is_null() && SDL_GetBooleanProperty(window_props, PASS_THROUGH_ACTIVE_PROPERTY.as_ptr(), false) {
                    description.attach();
                    scanout::set_label(Some(description.log_label()));
                    scanout::install(description);
                    return renderer;
                }
                let why = if renderer.is_null() { super::error() } else { "the swapchain is not HDR10".to_owned() };
                if !renderer.is_null() {
                    let _ = crate::sdl::destroy_renderer(renderer);
                }
                SDL_ClearProperty(window_props, PASS_THROUGH_PROPERTY.as_ptr());
                why
            }
            Err(why) => why,
        };
        let renderer = SDL_CreateRendererWithProperties(props);
        scanout::set_label(Some(Label::Driver(why)));
        renderer
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = window;
        // SAFETY: caller guarantees `props` is a live renderer property set.
        unsafe { SDL_CreateRendererWithProperties(props) }
    }
}

/// The GPU renderer's present mode in use, as SDL_GPUPresentMode's number; None on other
/// renderers, which never set it.
#[cfg(target_os = "linux")]
pub fn present_mode(renderer: *mut SDL_Renderer) -> Option<i64> {
    // SAFETY: a live renderer and a property name constant.
    let mode = unsafe { SDL_GetNumberProperty(SDL_GetRendererProperties(renderer), PRESENT_MODE_PROPERTY.as_ptr(), -1) };
    (mode >= 0).then_some(mode)
}

/// The GPU renderer's window-target properties (`vendor/sdl3-src/patches/window-target.patch`):
/// a frame draws straight into its swapchain image unless the back buffer is asked for.
const READ_BACK_PROPERTY: &CStr = c"SDL.renderer.gpu.read_back";
#[cfg(target_os = "linux")]
const WINDOW_TARGET_FRAMES_PROPERTY: &CStr = c"SDL.renderer.gpu.window_target_frames";

/// Keeps the GPU renderer's next frames in its back buffer (`read_back`), so that
/// `SDL_RenderReadPixels` can read the window's target (a screenshot); set before the frame draws.
/// Other renderers, and Windows' unpatched SDL, ignore it.
pub fn read_back_frames(renderer: *mut SDL_Renderer, read_back: bool) {
    // SAFETY: a live renderer and a property name constant.
    unsafe { SDL_SetBooleanProperty(SDL_GetRendererProperties(renderer), READ_BACK_PROPERTY.as_ptr(), read_back) };
}

/// How many frames the GPU renderer has drawn straight into the swapchain; 0 on other renderers.
#[cfg(target_os = "linux")]
pub fn window_target_frames(renderer: *mut SDL_Renderer) -> i64 {
    // SAFETY: a live renderer and a property name constant.
    unsafe { SDL_GetNumberProperty(SDL_GetRendererProperties(renderer), WINDOW_TARGET_FRAMES_PROPERTY.as_ptr(), 0) }
}

/// Whether SDL's current video driver is `name`, without [`video_driver`]'s String allocation.
#[cfg(target_os = "linux")]
pub fn video_driver_is(name: &str) -> bool {
    // SAFETY: SDL returns a static string or null.
    unsafe {
        let driver = SDL_GetCurrentVideoDriver();
        !driver.is_null() && CStr::from_ptr(driver).to_bytes() == name.as_bytes()
    }
}

/// SDL's video driver ("wayland", "x11", ...), empty before SDL_Init.
#[cfg(target_os = "linux")]
pub fn video_driver() -> String {
    // SAFETY: SDL returns a static string or null.
    unsafe {
        let name = SDL_GetCurrentVideoDriver();
        if name.is_null() { String::new() } else { CStr::from_ptr(name).to_string_lossy().into_owned() }
    }
}

/// SDL_GPUPresentMode's name, with what it means for tearing.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn present_mode_name(mode: Option<i64>) -> &'static str {
    match mode {
        Some(0) => "V-Sync (FIFO)",
        Some(1) => "Immediate (tears)",
        Some(2) => "Mailbox (no tearing)",
        Some(_) => "unknown",
        None => "set by the renderer",
    }
}

/// The PQ present pass's shaders (`pq_present.hlsl`), handed to the patched SDL.
#[cfg(any(
    not(any(target_os = "macos", target_os = "ios", target_os = "tvos")),
    test
))]
pub(super) const PQ_VERTEX_SPIRV: &[u8] = include_bytes!("../pq_present_vertex.spv");
#[cfg(any(
    not(any(target_os = "macos", target_os = "ios", target_os = "tvos")),
    test
))]
pub(super) const PQ_FRAGMENT_SPIRV: &[u8] = include_bytes!("../pq_present_fragment.spv");

/// Sets (or with `on` false clears) the PQ present's create properties of the patched SDL.
///
/// # Safety
/// `props` is a live property set.
#[cfg(any(
    not(any(target_os = "macos", target_os = "ios", target_os = "tvos")),
    test
))]
pub(super) unsafe fn set_pq_present(props: SDL_PropertiesID, on: bool) {
    let shaders = [(c"SDL.renderer.create.gpu.pq_vertex_spirv", c"SDL.renderer.create.gpu.pq_vertex_spirv_size", PQ_VERTEX_SPIRV),
        (c"SDL.renderer.create.gpu.pq_fragment_spirv", c"SDL.renderer.create.gpu.pq_fragment_spirv_size", PQ_FRAGMENT_SPIRV)];
    // SAFETY: caller guarantees `props` is a live property set; shader SPIR-V slices are `'static`.
    unsafe {
        for (code, size, spirv) in shaders {
            if on {
                SDL_SetPointerProperty(props, code.as_ptr(), spirv.as_ptr().cast_mut().cast());
                SDL_SetNumberProperty(props, size.as_ptr(), spirv.len() as i64);
            } else {
                SDL_ClearProperty(props, code.as_ptr());
                SDL_ClearProperty(props, size.as_ptr());
            }
        }
    }
}

/// The present of a pass-through HDR10 swapchain (`scanout_present.hlsl`): PQ as
/// `pq_present.hlsl`, or gamma 2.2 in the compositor's blending space, as the renderer properties
/// of [`set_present_encoding`] say on each present.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(super) const SCANOUT_FRAGMENT_SPIRV: &[u8] = include_bytes!("../scanout_present_fragment.spv");

/// The patched SDL's properties of the present's encoding (`pq-present.patch`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const PRESENT_ENCODING_PROPERTY: &CStr = c"SDL.renderer.gpu.present_encoding";
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const PRESENT_MIN_NITS_PROPERTY: &CStr = c"SDL.renderer.gpu.present_min_nits";
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const PRESENT_MAX_NITS_PROPERTY: &CStr = c"SDL.renderer.gpu.present_max_nits";

/// Swaps the PQ present's fragment shader for the scanout one (with its constant buffer), or with
/// `on` false back; set with [`set_pq_present`] on.
///
/// # Safety
/// `props` is a live property set.
#[cfg(target_os = "linux")]
unsafe fn set_scanout_present(props: SDL_PropertiesID, on: bool) {
    let fragment = if on { SCANOUT_FRAGMENT_SPIRV } else { PQ_FRAGMENT_SPIRV };
    // SAFETY: caller guarantees `props` is a live property set; SPIR-V slices are `'static`.
    unsafe {
        SDL_SetPointerProperty(props, c"SDL.renderer.create.gpu.pq_fragment_spirv".as_ptr(), fragment.as_ptr().cast_mut().cast());
        SDL_SetNumberProperty(props, c"SDL.renderer.create.gpu.pq_fragment_spirv_size".as_ptr(), fragment.len() as i64);
        SDL_SetNumberProperty(props, c"SDL.renderer.create.gpu.pq_fragment_uniform_buffers".as_ptr(), i64::from(on));
    }
}

/// What the present of `renderer` writes into its pass-through swapchain from its next present
/// (the scanout present and a video-only frame read it); other renderers ignore it.
#[cfg(target_os = "linux")]
pub fn set_present_encoding(renderer: *mut SDL_Renderer, encoding: crate::stream::wl_scanout::Encoding) {
    if renderer.is_null() {
        return;
    }
    let (mode, min_nits, max_nits) = encoding.properties();
    // SAFETY: a live renderer and property name constants; SDL's properties take any thread.
    unsafe {
        let props = SDL_GetRendererProperties(renderer);
        SDL_SetNumberProperty(props, PRESENT_ENCODING_PROPERTY.as_ptr(), mode);
        SDL_SetFloatProperty(props, PRESENT_MIN_NITS_PROPERTY.as_ptr(), min_nits);
        SDL_SetFloatProperty(props, PRESENT_MAX_NITS_PROPERTY.as_ptr(), max_nits);
    }
}

/// The constants the scanout present gets for `renderer` ([`set_present_encoding`],
/// `wl_scanout::Encoding::constants`): all 0 (PQ) without them, and off Linux.
#[cfg_attr(windows, allow(dead_code))]
pub fn present_encoding(renderer: *mut SDL_Renderer) -> [f32; 4] {
    #[cfg(target_os = "linux")]
    if !renderer.is_null() {
        // SAFETY: a live renderer and property name constants.
        let (mode, min_nits, max_nits) = unsafe {
            let props = SDL_GetRendererProperties(renderer);
            (
                SDL_GetNumberProperty(props, PRESENT_ENCODING_PROPERTY.as_ptr(), 0),
                SDL_GetFloatProperty(props, PRESENT_MIN_NITS_PROPERTY.as_ptr(), 0.0),
                SDL_GetFloatProperty(props, PRESENT_MAX_NITS_PROPERTY.as_ptr(), 0.0),
            )
        };
        return crate::stream::wl_scanout::Encoding::constants(mode, min_nits, max_nits);
    }
    let _ = renderer;
    [0.0; 4]
}
