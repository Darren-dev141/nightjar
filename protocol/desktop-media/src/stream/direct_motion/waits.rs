//! The main thread's waits around a present, reading its keys and clicks meanwhile on Windows.
//!
//! Windows hands a window's input to the thread that made it, the main loop's: keys unless the
//! system keys hook takes them, and the desktop pointer's moves and clicks (a captured mouse has
//! SDL's raw input thread). It took none while V-Sync held it, so they waited up to a refresh.
//! Most of that time Nightjar waits by itself, for the scan, the picture's turn or the swap
//! chain, and [`delay_ns`] reads the input there: SDL makes its events of it and the filter sends
//! them, on this thread.
//!
//! It takes keys and the pointer's messages from the front of the queue, and stops at the first
//! other one for the rest of the wait. So input keeps its order, a click on the window's frame
//! starts no move or resize loop inside the present, and the rest is the main loop's as before.
//! Messages other threads send (a focus change among them) are not taken here either.

use sdl3_sys::everything::SDL_DelayNS;

use super::Rules;

/// Waits `ns` as `SDL_DelayNS` does, reading input that comes to this thread meanwhile while the
/// main loop has lent the filter what it needs ([`super::DirectMotion::presenting`]).
pub(in crate::stream) fn delay_ns(ns: u64) {
    #[cfg(windows)]
    if queue::delay(ns) {
        return;
    }
    // SAFETY: a plain high-resolution timer sleep.
    unsafe { SDL_DelayNS(ns) };
}

/// Whether [`delay_ns`] reads input now, so a wait in it serves the player better than one in the
/// system's present. Metal's present asks nothing of the kind.
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "tvos")))]
pub(in crate::stream) fn reads_input() -> bool {
    #[cfg(windows)]
    let reads = queue::is_open();
    #[cfg(not(windows))]
    let reads = false;
    reads
}

/// Whether input the filter would send comes through the main thread on Windows: keys without this
/// stream's hook on the keyboard (`keys_hooked`), and the desktop pointer. The value says whether
/// the pointer's messages may be taken: with a captured mouse too, where SDL makes nothing of a
/// move, so none keeps the keys behind it waiting; not while the touchpad's contacts go to the PC,
/// which the main loop tells from its pointer.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn through_main_thread(rules: Rules, keys_hooked: bool, touchpad: bool) -> Option<bool> {
    rules.keys?;
    let clicks = rules.clicks.filter(|_| !touchpad);
    let desktop_pointer = clicks.is_some_and(|clicks| clicks.pointer.is_some());
    (!keys_hooked || desktop_pointer).then_some(clicks.is_some())
}

/// Whether a window message is input to take during a wait. WM_SYSCHAR is not: Alt+Space opens the
/// window's menu there. Neither are touch and pens, nor the frame's mouse messages.
#[cfg_attr(not(windows), allow(dead_code))]
fn takes(message: u32, pointer: bool) -> bool {
    match message {
        // WM_KEYDOWN, WM_KEYUP, WM_CHAR, WM_DEADCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP.
        0x0100..=0x0105 => true,
        // WM_MOUSEMOVE to WM_MOUSEHWHEEL.
        0x0200..=0x020E => pointer,
        _ => false,
    }
}

#[cfg(windows)]
pub(super) mod queue {
    use std::cell::Cell;

    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, SetWaitableTimer,
        TIMER_ALL_ACCESS, WaitForSingleObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
        PEEK_MESSAGE_REMOVE_TYPE, PM_NOREMOVE, PM_REMOVE, PeekMessageW, QS_HOTKEY, QS_INPUT,
        QS_POINTER, QS_POSTMESSAGE, QS_TIMER, QS_TOUCH, QUEUE_STATUS_FLAGS, TranslateMessage,
    };
    use windows::core::PCWSTR;

    /// All that waits in the queue but what other threads send and painting. Taking input needs to
    /// see whatever is ahead of it.
    const WAITING: QUEUE_STATUS_FLAGS = QUEUE_STATUS_FLAGS(
        QS_INPUT.0 | QS_TOUCH | QS_POINTER | QS_POSTMESSAGE.0 | QS_HOTKEY.0 | QS_TIMER.0,
    );
    /// The same for `PeekMessageW` (the PM_QS_ flags).
    const PEEKED: PEEK_MESSAGE_REMOVE_TYPE = PEEK_MESSAGE_REMOVE_TYPE(WAITING.0 << 16);
    /// Messages taken before the wait looks at its time again.
    const AT_ONCE: usize = 32;
    /// Wakes in a row that found nothing to take before the wait leaves the queue alone.
    const IDLE_WAKES: u32 = 8;
    /// Past its time by this much, a wait ends without its timer.
    const OVERDUE_MS: u64 = 100;

    /// The window whose input is read, and whether the pointer's is.
    #[derive(Clone, Copy)]
    struct Window {
        hwnd: HWND,
        pointer: bool,
    }

    /// This thread's timer, of the kind `SDL_DelayNS` waits on.
    struct Timer(HANDLE);

    impl Timer {
        fn new() -> Option<Self> {
            // SAFETY: an unnamed timer; the handle is this struct's.
            match unsafe {
                CreateWaitableTimerExW(
                    None,
                    PCWSTR::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS.0,
                )
            } {
                Ok(handle) => Some(Self(handle)),
                Err(error) => {
                    eprintln!(
                        "nightjar: keys and clicks through the window wait out V-Sync: no timer ({error})"
                    );
                    None
                }
            }
        }

        fn start(&self, ns: u64) -> bool {
            // Negative: from now on, in 100 ns.
            let due = -i64::try_from(ns / 100).unwrap_or(i64::MAX).max(1);
            // SAFETY: this struct's timer.
            unsafe { SetWaitableTimer(self.0, &due, 0, None, None, false) }.is_ok()
        }
    }

    impl Drop for Timer {
        fn drop(&mut self) {
            // SAFETY: this struct's handle, used no more.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    thread_local! {
        static OPEN: Cell<Option<Window>> = const { Cell::new(None) };
        static TIMER: Option<Timer> = Timer::new();
    }

    /// From now on this thread's waits read the input of `hwnd`, a window of its own.
    pub(in super::super) fn open(hwnd: isize, pointer: bool) {
        let hwnd = HWND(hwnd as *mut _);
        OPEN.set((!hwnd.is_invalid()).then_some(Window { hwnd, pointer }));
    }

    pub(in super::super) fn close() {
        OPEN.set(None);
    }

    pub(super) fn is_open() -> bool {
        OPEN.get().is_some()
    }

    /// False when this thread reads no input now: nothing waited yet.
    pub(super) fn delay(ns: u64) -> bool {
        OPEN.get().is_some_and(|window| {
            TIMER.with(|timer| {
                timer
                    .as_ref()
                    .filter(|timer| timer.start(ns))
                    .inspect(|timer| wait(timer.0, ns, window))
                    .is_some()
            })
        })
    }

    enum Took {
        Input,
        Nothing,
        /// Something the main loop has to handle first.
        Other,
    }

    fn wait(timer: HANDLE, ns: u64, window: Window) {
        let limit_ms = u32::try_from(ns / 1_000_000 + OVERDUE_MS).unwrap_or(u32::MAX - 1);
        let mut idle = 0;
        while idle < IDLE_WAKES {
            // The timer comes first when both are ready.
            // SAFETY: a live timer of this thread.
            let woke = unsafe {
                MsgWaitForMultipleObjectsEx(Some(&[timer]), limit_ms, WAITING, MWMO_INPUTAVAILABLE)
            };
            if woke.0 != WAIT_OBJECT_0.0 + 1 {
                if woke == WAIT_OBJECT_0 || woke == WAIT_TIMEOUT {
                    return;
                }
                break;
            }
            match take_input(window) {
                Took::Input => idle = 0,
                Took::Nothing => idle += 1,
                Took::Other => break,
            }
        }
        // The rest of the wait, without the queue.
        // SAFETY: the same timer.
        unsafe { WaitForSingleObject(timer, limit_ms) };
    }

    /// Hands the input at the front of this thread's queue to its window, oldest first.
    fn take_input(window: Window) -> Took {
        for taken in 0..AT_ONCE {
            let mut next = MSG::default();
            // SAFETY: this thread's own queue; `next` is a live MSG.
            let waits =
                unsafe { PeekMessageW(&mut next, None, 0, 0, PM_NOREMOVE | PEEKED) }.as_bool();
            if !waits {
                return if taken == 0 {
                    Took::Nothing
                } else {
                    Took::Input
                };
            }
            let kind = next.message;
            if next.hwnd != window.hwnd || !super::takes(kind, window.pointer) {
                return Took::Other;
            }
            // SAFETY: as above; the message goes to this thread's own window.
            unsafe {
                if PeekMessageW(&mut next, Some(window.hwnd), kind, kind, PM_REMOVE | PEEKED)
                    .as_bool()
                {
                    let _ = TranslateMessage(&next);
                    DispatchMessageW(&next);
                }
            }
        }
        Took::Input
    }
}

#[cfg(test)]
mod tests;
