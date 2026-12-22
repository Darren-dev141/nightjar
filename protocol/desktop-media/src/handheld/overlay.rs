//! Steam's sidebar, menus and on-screen keyboard over Nightjar in Game Mode (`nightjar#429`).
//!
//! Nightjar's window is not always told that it lost the input focus to them. On a Deck they run on
//! Steam's own X display, and gamescope only moves the pointer there: the X server Nightjar talks
//! to then has it on no window at all, even while a stream captures the mouse. A gamescope with one
//! display for both names the app that has the input on that display's root window.
//!
//! Only controllers need to know. Gamescope routes the keyboard and mouse itself, and Steam's
//! keyboard types into Nightjar.
//!
//! A thread with its own X connection looks, so the stream never waits for the X server. It uses
//! libxcb, because libX11 ends the process when the X server goes away, and Nightjar may still be
//! telling the PC goodbye then.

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
    #[cfg(any(test, feature = "test-support"))]
    if OPENED_FOR_TEST.replace(false) {
        return true;
    }
    OPENED.load(Ordering::Relaxed) && OPENED.swap(false, Ordering::Relaxed)
}

/// Whether gamescope showed where the input goes, without which nothing is noticed.
pub fn watching() -> bool {
    SEEN.load(Ordering::Relaxed)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static FOR_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static OPENED_FOR_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Opens or closes an overlay for the tests on this thread.
#[cfg(any(test, feature = "test-support"))]
pub fn set_for_test(open: bool) {
    let before = FOR_TEST.replace(open);
    OPENED_FOR_TEST.set(open && !before);
}

/// Where the input goes, as far as Nightjar's X display shows it.
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Input {
    Nightjar,
    /// To another window of this display, which SDL tells.
    AnotherWindow,
    /// To no window here: gamescope moved the pointer to another display.
    Nowhere,
    /// To another app than the one gamescope shows, as it says itself.
    Overlay,
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Default)]
struct Watch {
    /// Gamescope showed before that the input goes to Nightjar, or said where it goes. A session
    /// that never does keeps its controllers, as does one whose X server gives no answer.
    seen: bool,
    taken: bool,
}

#[cfg(any(target_os = "linux", test))]
impl Watch {
    /// True when an overlay has just taken the controllers.
    fn saw(&mut self, input: Option<Input>) -> bool {
        self.seen |= matches!(input, Some(Input::Nightjar | Input::Overlay));
        let before = self.taken;
        self.taken = self.seen && matches!(input, Some(Input::Nowhere | Input::Overlay));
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
        let Some(display) = xcb::Display::open() else {
            return;
        };
        let mut watch = Watch::default();
        let mut told = false;
        while display.is_up() {
            let opened = watch.saw(display.input(own as u32));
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
        HAS_CONTROLLERS.store(false, Ordering::Relaxed);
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
mod xcb {
    use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
    use std::ops::Deref;
    use std::ptr::{self, NonNull};

    use super::Input;

    type Connection = *mut c_void;

    /// Names a request's reply (`xcb_*_cookie_t`).
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Cookie(c_uint);

    /// `xcb_screen_iterator_t`. A screen starts with its root window.
    #[repr(C)]
    struct Screens {
        first: *const u32,
        left: c_int,
        _index: c_int,
    }

    #[repr(C)]
    struct AtomReply {
        _header: [u32; 2],
        atom: u32,
    }

    #[repr(C)]
    struct PointerReply {
        _kind: u8,
        same_screen: u8,
        _sequence: u16,
        _length: u32,
        _root: u32,
        child: u32,
        _position: [i16; 4],
        _mask: [u16; 2],
    }

    /// The value follows it.
    #[repr(C)]
    struct PropertyReply {
        _kind: u8,
        format: u8,
        _sequence: u16,
        _length: u32,
        value_type: u32,
        _bytes_after: u32,
        value_len: u32,
        _pad: [u32; 3],
    }

    /// A reply from libxcb, which leaves freeing it to its caller.
    struct Reply<T>(NonNull<T>);

    impl<T> Reply<T> {
        /// None without an answer.
        fn new(reply: *mut T) -> Option<Self> {
            NonNull::new(reply).map(Self)
        }
    }

    impl<T> Deref for Reply<T> {
        type Target = T;
        fn deref(&self) -> &T {
            // SAFETY: libxcb filled it in, and only this owns it.
            unsafe { self.0.as_ref() }
        }
    }

    impl<T> Drop for Reply<T> {
        fn drop(&mut self) {
            // SAFETY: allocated with malloc by libxcb, freed once.
            unsafe { libc::free(self.0.as_ptr().cast()) }
        }
    }

    type InternAtom = unsafe extern "C" fn(Connection, u8, u16, *const c_char) -> Cookie;
    type GetProperty = unsafe extern "C" fn(Connection, u8, u32, u32, u32, u32, u32) -> Cookie;
    type QueryPointer = unsafe extern "C" fn(Connection, u32) -> Cookie;
    type ReplyTo<T> = unsafe extern "C" fn(Connection, Cookie, *mut *mut c_void) -> *mut T;

    /// The watching thread's own connection to the display SDL uses.
    pub(super) struct Display {
        connection: Connection,
        root: u32,
        /// Gamescope's names for the app that has the input and the one it shows.
        apps: [u32; 2],
        has_error: unsafe extern "C" fn(Connection) -> c_int,
        disconnect: unsafe extern "C" fn(Connection),
        get_property: GetProperty,
        property: ReplyTo<PropertyReply>,
        query_pointer: QueryPointer,
        pointer: ReplyTo<PointerReply>,
        _library: libloading::Library,
    }

    impl Drop for Display {
        fn drop(&mut self) {
            // SAFETY: this connection, closed once, with its library still loaded.
            unsafe { (self.disconnect)(self.connection) }
        }
    }

    impl Display {
        pub(super) fn open() -> Option<Self> {
            // SAFETY: libxcb's exported functions, with their xcb.h and xproto.h signatures. A
            // connection is never null, and one that failed only takes `has_error` and
            // `disconnect`.
            unsafe {
                let library = libloading::Library::new("libxcb.so.1").ok()?;
                let connect: unsafe extern "C" fn(*const c_char, *mut c_int) -> Connection =
                    *library.get(b"xcb_connect\0").ok()?;
                let setup: unsafe extern "C" fn(Connection) -> *const c_void =
                    *library.get(b"xcb_get_setup\0").ok()?;
                let screens: unsafe extern "C" fn(*const c_void) -> Screens =
                    *library.get(b"xcb_setup_roots_iterator\0").ok()?;
                let intern: InternAtom = *library.get(b"xcb_intern_atom\0").ok()?;
                let atom: ReplyTo<AtomReply> = *library.get(b"xcb_intern_atom_reply\0").ok()?;
                let has_error = *library.get(b"xcb_connection_has_error\0").ok()?;
                let disconnect = *library.get(b"xcb_disconnect\0").ok()?;
                let get_property = *library.get(b"xcb_get_property\0").ok()?;
                let property = *library.get(b"xcb_get_property_reply\0").ok()?;
                let query_pointer = *library.get(b"xcb_query_pointer\0").ok()?;
                let pointer = *library.get(b"xcb_query_pointer_reply\0").ok()?;
                let mut display = Self {
                    connection: connect(ptr::null(), ptr::null_mut()),
                    root: 0,
                    apps: [0; 2],
                    has_error,
                    disconnect,
                    get_property,
                    property,
                    query_pointer,
                    pointer,
                    _library: library,
                };
                if !display.is_up() {
                    return None;
                }
                let screens = screens(setup(display.connection));
                if screens.left < 1 {
                    return None;
                }
                display.root = *screens.first;
                let names = [c"GAMESCOPE_FOCUSED_APP", c"GAMESCOPE_FOCUSED_APP_GFX"];
                for (app, name) in display.apps.iter_mut().zip(names) {
                    let length = CStr::count_bytes(name) as u16;
                    let asked = intern(display.connection, 0, length, name.as_ptr());
                    let reply = atom(display.connection, asked, ptr::null_mut());
                    *app = Reply::new(reply)?.atom;
                }
                Some(display)
            }
        }

        /// Whether the X server still answers.
        pub(super) fn is_up(&self) -> bool {
            // SAFETY: this thread's connection.
            unsafe { (self.has_error)(self.connection) == 0 }
        }

        /// Where the input goes, seen from Nightjar's window `own`. None without an answer.
        pub(super) fn input(&self, own: u32) -> Option<Input> {
            const ANY_TYPE: u32 = 0;
            // SAFETY: this thread's live connection and its root window. All three questions go
            // out together, so the wait is one round trip.
            let (apps, pointer) = unsafe {
                let apps = self.apps.map(|app| {
                    (self.get_property)(self.connection, 0, self.root, app, ANY_TYPE, 0, 1)
                });
                let pointer = (self.query_pointer)(self.connection, self.root);
                (
                    apps.map(|app| (self.property)(self.connection, app, ptr::null_mut())),
                    (self.pointer)(self.connection, pointer, ptr::null_mut()),
                )
            };
            let [focused, shown] = apps.map(|reply| Reply::new(reply).and_then(|r| app_id(&r)));
            let pointer = Reply::new(pointer)?;
            if let (Some(focused), Some(shown)) = (focused, shown) {
                return Some(if focused == shown {
                    Input::Nightjar
                } else {
                    Input::Overlay
                });
            }
            (pointer.same_screen != 0).then_some(match pointer.child {
                0 => Input::Nowhere,
                child if child == own => Input::Nightjar,
                _ => Input::AnotherWindow,
            })
        }
    }

    /// The Steam app ID in a property, 0 for an app without one. None where gamescope sets none:
    /// on every display but its first, and outside Steam's mode.
    fn app_id(reply: &Reply<PropertyReply>) -> Option<u32> {
        if reply.value_type == 0 {
            return None;
        }
        if reply.format != 32 || reply.value_len == 0 {
            return Some(0);
        }
        // SAFETY: libxcb puts the value right after the reply, here at least one u32.
        Some(unsafe { reply.0.as_ptr().add(1).cast::<u32>().read() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overlay_takes_the_controllers_once_and_gives_them_back() {
        let mut watch = Watch::default();
        for _ in 0..2 {
            assert!(!watch.saw(Some(Input::Nightjar)) && !watch.taken);
            assert!(watch.saw(Some(Input::Nowhere)) && watch.taken);
            // Still open: what was held is let go once.
            assert!(!watch.saw(Some(Input::Nowhere)) && watch.taken);
        }
        // Another window of this display has the real input focus: SDL tells.
        assert!(!watch.saw(Some(Input::AnotherWindow)) && !watch.taken);
        // One display for both, where gamescope says it itself, from the first look on.
        let mut watch = Watch::default();
        assert!(watch.saw(Some(Input::Overlay)) && watch.taken && watch.seen);
        assert!(!watch.saw(Some(Input::Nightjar)) && !watch.taken);
    }

    #[test]
    fn a_gamescope_without_the_signal_keeps_the_controllers() {
        let mut watch = Watch::default();
        // The input never went to Nightjar's window.
        for input in [
            Some(Input::Nowhere),
            None,
            Some(Input::AnotherWindow),
            Some(Input::Nowhere),
        ] {
            assert!(!watch.saw(input) && !watch.taken, "{input:?}");
        }
        // The X server stops answering while one is open.
        watch.saw(Some(Input::Nightjar));
        assert!(watch.saw(Some(Input::Nowhere)));
        assert!(!watch.saw(None) && !watch.taken);
    }
}
