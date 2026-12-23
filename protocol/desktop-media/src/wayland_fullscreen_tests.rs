//! Fullscreen's surface on a real Wayland desktop. It opens a window over the whole screen, so it is
//! ignored and meant for a compositor of its own, `kwin_wayland --virtual` with a scaled output:
//! `cargo test -p nightjar-desktop-media --lib -- --ignored --nocapture wayland_fullscreen`.

use std::time::{Duration, Instant};

use super::*;

/// Draws for `time`, as a stream does: the compositor answers a surface that has pictures.
unsafe fn run(renderer: *mut SDL_Renderer, time: Duration) {
    let end = Instant::now() + time;
    // SAFETY: the caller's live renderer, on its thread.
    unsafe {
        let mut event: SDL_Event = std::mem::zeroed();
        while Instant::now() < end {
            while SDL_PollEvent(&mut event) {}
            SDL_RenderClear(renderer);
            SDL_RenderPresent(renderer);
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

/// The surface's pixels and the scale Nightjar's menus are drawn at.
unsafe fn surface(window: *mut SDL_Window, renderer: *mut SDL_Renderer) -> ((i32, i32), f32) {
    let (mut w, mut h) = (0, 0);
    // SAFETY: the caller's live window and renderer.
    unsafe {
        SDL_GetCurrentRenderOutputSize(renderer, &mut w, &mut h);
        ((w, h), SDL_GetWindowDisplayScale(window))
    }
}

#[test]
#[ignore = "covers the screen: run it in a Wayland compositor of its own"]
fn wayland_fullscreen_has_the_screens_pixels_and_the_desktops_scale() {
    let _sdl = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: plain SDL calls on objects made here, on one thread.
    unsafe {
        SDL_SetHint(SDL_HINT_VIDEO_DRIVER, c"wayland".as_ptr());
        assert!(SDL_Init(SDL_INIT_VIDEO), "{}", error());
        let flags = SDL_WINDOW_RESIZABLE | SDL_WINDOW_HIGH_PIXEL_DENSITY;
        let window = SDL_CreateWindow(c"Fullscreen".as_ptr(), 1280, 720, flags);
        let renderer = SDL_CreateRenderer(window, std::ptr::null());
        assert!(!renderer.is_null(), "{}", error());
        let settle = Duration::from_millis(500);
        run(renderer, settle);
        let windowed = surface(window, renderer);

        let desktop = &*SDL_GetDesktopDisplayMode(SDL_GetDisplayForWindow(window));
        let mode = FullscreenModeCandidate {
            w: desktop.w,
            h: desktop.h,
            pixel_density: desktop.pixel_density,
            refresh_rate: desktop.refresh_rate,
        };
        let screen = mode.backing_pixels();
        let half = (screen.0 / 2, screen.1 / 2);
        println!(
            "screen {screen:?} at density {}, windowed {windowed:?}",
            mode.pixel_density
        );

        // In, back out as with the key, in again, and a smaller stream after the large one.
        for (stream, wanted) in [
            (screen, screen),
            (screen, screen),
            (half, half),
            (screen, screen),
        ] {
            enter_exclusive_fullscreen(window, stream.0, stream.1, mode.refresh_rate);
            run(renderer, settle);
            let (pixels, scale) = surface(window, renderer);
            println!("stream {stream:?}: surface {pixels:?}, menus at {scale}");
            assert_eq!(pixels, wanted, "the surface of a {stream:?} stream");
            if stream == screen {
                assert!(
                    (scale - mode.pixel_density).abs() < 0.01,
                    "menus at {scale}"
                );
            }
            set_window_fullscreen(window, false);
            sync_window(window);
            run(renderer, settle);
            assert_eq!(surface(window, renderer), windowed, "back in the window");
        }
        SDL_DestroyRenderer(renderer);
        SDL_DestroyWindow(window);
        SDL_QuitSubSystem(SDL_INIT_VIDEO);
    }
}
