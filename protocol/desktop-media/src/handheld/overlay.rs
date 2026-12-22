//! Steam's sidebar, menus and on-screen keyboard over Nightjar in Game Mode (`nightjar#429`).
//!
//! They run on Steam's own X display, so Nightjar's window is never told that it lost the input
//! focus. Gamescope does move the pointer to them: the X server Nightjar talks to then has it on
//! no window at all, even while a stream captures the mouse. Only controllers need to know.
//! Gamescope routes the keyboard and mouse itself, and Steam's keyboard types into Nightjar.
//!
//! A thread with its own X connection looks, so the stream never waits for the X server.

use std::sync::atomic::{AtomicBool, Ordering};

static HAS_CONTROLLERS: AtomicBool = AtomicBool::new(false);
static OPENED: AtomicBool = AtomicBool::new(false);
static SEEN: AtomicBool = AtomicBool::new(false);

/// Whether one of them has the controllers.
pub fn has_controllers() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    if FOR_TEST.get() {
        return true;
    }
    HAS_CONTROLLERS.load(Ordering::Relaxed)
}

/// Whether the controllers are Nightjar's while its window is `focused` or not.
pub fn controllers_here(focused: bool) -> bool {
    focused && !has_controllers()
}

/// True once for each one that opened: what the controllers held then has to be let go.
pub fn take_opened() -> bool {
    OPENED.load(Ordering::Relaxed) && OPENED.swap(false, Ordering::Relaxed)
}

/// Whether gamescope showed the pointer on Nightjar's window, without which nothing is noticed.
pub fn watching() -> bool {
    SEEN.load(Ordering::Relaxed)
}

#[cfg(any(test, feature = "test-support"))]
thread_local!(static FOR_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// Opens or closes an overlay for the tests on this thread.
#[cfg(any(test, feature = "test-support"))]
pub fn set_for_test(open: bool) {
    FOR_TEST.set(open);
}

/// Where the pointer is on Nightjar's X display.
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pointer {
    OnNightjar,
    OnAnotherWindow,
    Nowhere,
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Default)]
struct Watch {
    /// The pointer was on Nightjar's window before. A session that never puts it there keeps its
    /// controllers, as does one whose X server gives no answer.
    seen: bool,
    taken: bool,
}

#[cfg(any(target_os = "linux", test))]
impl Watch {
    /// True when an overlay has just taken the controllers.
    fn saw(&mut self, pointer: Option<Pointer>) -> bool {
        self.seen |= pointer == Some(Pointer::OnNightjar);
        let before = self.taken;
        self.taken = self.seen && pointer == Some(Pointer::Nowhere);
        self.taken && !before
    }
}

/// Starts watching once `window` is there, in Game Mode only. Cheap to call on every pass.
#[cfg(target_os = "linux")]
pub fn watch(window: *mut sdl3_sys::everything::SDL_Window) {
    use sdl3_sys::everything::*;
    use std::time::Duration;

    const LOOK_EVERY: Duration = Duration::from_millis(100);
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !super::gamescope() || window.is_null() || STARTED.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: a live window on the main thread. Zero for a window that is not X11's.
    let own = unsafe {
        SDL_GetNumberProperty(
            SDL_GetWindowProperties(window),
            SDL_PROP_WINDOW_X11_WINDOW_NUMBER,
            0,
        )
    };
    if own <= 0 || STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let looking = move || {
        let Some(display) = x11::Display::open() else {
            return;
        };
        let mut watch = Watch::default();
        let mut told = false;
        loop {
            let opened = watch.saw(display.pointer(own as std::ffi::c_ulong));
            SEEN.store(watch.seen, Ordering::Relaxed);
            HAS_CONTROLLERS.store(watch.taken, Ordering::Relaxed);
            if opened {
                OPENED.store(true, Ordering::Relaxed);
                if !std::mem::replace(&mut told, true) {
                    eprintln!("nightjar: a Steam overlay has the controllers until it closes");
                }
            }
            std::thread::sleep(LOOK_EVERY);
        }
    };
    if let Err(why) = std::thread::Builder::new()
        .name("steam-overlay".into())
        .spawn(looking)
    {
        eprintln!("nightjar: Steam's overlays go unnoticed: {why}");
    }
}

#[cfg(not(target_os = "linux"))]
pub fn watch(_: *mut sdl3_sys::everything::SDL_Window) {}

#[cfg(target_os = "linux")]
mod x11 {
    use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
    use std::ptr;

    use super::Pointer;

    type OpenDisplay = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    type DefaultRootWindow = unsafe extern "C" fn(*mut c_void) -> c_ulong;
    type QueryPointer = unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        *mut c_ulong,
        *mut c_ulong,
        *mut c_int,
        *mut c_int,
        *mut c_int,
        *mut c_int,
        *mut c_uint,
    ) -> c_int;

    /// The watching thread's own connection to the display SDL uses, open until Nightjar ends.
    pub(super) struct Display {
        connection: *mut c_void,
        root: c_ulong,
        query: QueryPointer,
        _library: libloading::Library,
    }

    impl Display {
        pub(super) fn open() -> Option<Self> {
            // SAFETY: libX11's exported functions, with their Xlib.h signatures.
            unsafe {
                let library = libloading::Library::new("libX11.so.6").ok()?;
                let open: OpenDisplay = *library.get(b"XOpenDisplay\0").ok()?;
                let root: DefaultRootWindow = *library.get(b"XDefaultRootWindow\0").ok()?;
                let query: QueryPointer = *library.get(b"XQueryPointer\0").ok()?;
                let connection = open(ptr::null());
                (!connection.is_null()).then(|| Self {
                    connection,
                    root: root(connection),
                    query,
                    _library: library,
                })
            }
        }

        /// Where the pointer is, seen from Nightjar's window `own`. `None` without an answer.
        pub(super) fn pointer(&self, own: c_ulong) -> Option<Pointer> {
            let (mut root, mut child) = (0, 0);
            let (mut root_x, mut root_y, mut x, mut y, mut mask) = (0, 0, 0, 0, 0);
            // SAFETY: this thread's live connection, its root window and live out-parameters.
            let same_screen = unsafe {
                (self.query)(
                    self.connection,
                    self.root,
                    &mut root,
                    &mut child,
                    &mut root_x,
                    &mut root_y,
                    &mut x,
                    &mut y,
                    &mut mask,
                )
            };
            (same_screen != 0).then_some(match child {
                0 => Pointer::Nowhere,
                child if child == own => Pointer::OnNightjar,
                _ => Pointer::OnAnotherWindow,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overlay_takes_the_controllers_once_and_gives_them_back() {
        let mut watch = Watch::default();
        for _ in 0..2 {
            assert!(!watch.saw(Some(Pointer::OnNightjar)) && !watch.taken);
            assert!(watch.saw(Some(Pointer::Nowhere)) && watch.taken);
            // Still open: what was held is let go once.
            assert!(!watch.saw(Some(Pointer::Nowhere)) && watch.taken);
        }
        // Another window of this display has the real input focus: SDL tells.
        assert!(!watch.saw(Some(Pointer::OnAnotherWindow)) && !watch.taken);
    }

    #[test]
    fn a_gamescope_without_the_signal_keeps_the_controllers() {
        let mut watch = Watch::default();
        // The pointer was never on Nightjar's window.
        for pointer in [
            Some(Pointer::Nowhere),
            None,
            Some(Pointer::OnAnotherWindow),
            Some(Pointer::Nowhere),
        ] {
            assert!(!watch.saw(pointer) && !watch.taken, "{pointer:?}");
        }
        // The X server stops answering while one is open.
        watch.saw(Some(Pointer::OnNightjar));
        assert!(watch.saw(Some(Pointer::Nowhere)));
        assert!(!watch.saw(None) && !watch.taken);
    }
}
