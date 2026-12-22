//! Reads the keyboard and the mouse on a thread of its own while the main loop waits in the
//! present, on Linux.
//!
//! SDL reads both on the main thread there, inside `SDL_PumpEvents`, so a key, a click or a move
//! waited until V-Sync gave the present back: up to a refresh, half of one on average. SDL's
//! patch `input-thread.patch` lets another thread take them for that time. Their events go through
//! the filter on it, like those of the controllers' thread.
//!
//! The main thread opens the devices with what it lends the filter and closes them before it
//! takes that back. Between the two it is inside the present and touches no input state. A focus
//! change needs more than that: it moves grabs, the cursor and the text input, which belong to the
//! main thread. Its handler parks until the present is over and the main thread stands in
//! [`InputThread::close`], and runs then, so the order of events stays the compositor's.

use std::cell::Cell;
use std::sync::{Arc, Condvar, Mutex};

use super::lock;

/// The devices whose events the two threads take in turn.
pub(super) trait Devices: Send + Sync + 'static {
    /// Main thread: later events are the input thread's. False when it has to keep them this time.
    fn open(&self) -> bool;
    /// Main thread, with the input thread out of [`Self::dispatch`]: the events are its own again.
    fn close(&self);
    /// Input thread: returns when there may be an event, after a while at the latest. Runs no
    /// handler and may outlast [`Self::close`].
    fn wait(&self);
    /// Input thread: handles what is there. False when the main thread has to go first.
    fn dispatch(&self) -> bool;
}

#[derive(Default)]
struct State {
    /// The input thread may dispatch.
    open: bool,
    dispatching: bool,
    /// The main thread stands in [`Gate::close`].
    closing: bool,
    quit: bool,
}

/// Who runs the event handlers.
#[derive(Default)]
pub(super) struct Gate {
    state: Mutex<State>,
    changed: Condvar,
}

impl Gate {
    fn open(&self) {
        lock(&self.state).open = true;
        self.changed.notify_all();
    }

    /// Ends the input thread's turn and returns once it is out of its handlers. One that parked
    /// runs meanwhile.
    fn close(&self) {
        let mut state = lock(&self.state);
        state.open = false;
        state.closing = true;
        self.changed.notify_all();
        while state.dispatching {
            state = self.changed.wait(state).unwrap_or_else(|p| p.into_inner());
        }
        state.closing = false;
    }

    /// Input thread: sleeps until its turn. False: the stream is over.
    fn turn(&self) -> bool {
        let mut state = lock(&self.state);
        while !state.open && !state.quit {
            state = self.changed.wait(state).unwrap_or_else(|p| p.into_inner());
        }
        !state.quit
    }

    /// Input thread: runs the handlers if it still is its turn, which ends when they say so.
    fn dispatch(&self, handlers: impl FnOnce() -> bool) {
        {
            let mut state = lock(&self.state);
            if !state.open {
                return;
            }
            state.dispatching = true;
        }
        let more = handlers();
        let mut state = lock(&self.state);
        state.dispatching = false;
        state.open &= more;
        self.changed.notify_all();
    }

    /// Input thread, inside a handler: returns once the main thread stands still.
    pub(super) fn park(&self) {
        let mut state = lock(&self.state);
        while !state.closing {
            state = self.changed.wait(state).unwrap_or_else(|p| p.into_inner());
        }
    }

    fn quit(&self) {
        lock(&self.state).quit = true;
        self.changed.notify_all();
    }
}

/// The thread, asleep except between [`Self::open`] and [`Self::close`].
pub(super) struct InputThread<D: Devices> {
    gate: Arc<Gate>,
    devices: Arc<D>,
    opened: Cell<bool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl<D: Devices> InputThread<D> {
    pub(super) fn start(gate: Arc<Gate>, devices: D) -> std::io::Result<Self> {
        let devices = Arc::new(devices);
        let (shared_gate, shared_devices) = (gate.clone(), devices.clone());
        let thread = std::thread::Builder::new()
            .name("nightjar-input".into())
            .spawn(move || {
                super::raise_current_thread("input");
                while shared_gate.turn() {
                    shared_devices.wait();
                    shared_gate.dispatch(|| shared_devices.dispatch());
                }
            })?;
        Ok(Self {
            gate,
            devices,
            opened: Cell::new(false),
            thread: Some(thread),
        })
    }

    /// Main thread, before it waits in the present.
    pub(super) fn open(&self) {
        if !self.opened.get() && self.devices.open() {
            self.opened.set(true);
            self.gate.open();
        }
    }

    /// Main thread, after the present: no handler runs on the input thread once this returns.
    pub(super) fn close(&self) {
        if self.opened.replace(false) {
            self.gate.close();
            self.devices.close();
        }
    }
}

impl<D: Devices> Drop for InputThread<D> {
    fn drop(&mut self) {
        self.close();
        self.gate.quit();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("nightjar: the input thread panicked");
        }
    }
}

#[cfg(target_os = "linux")]
pub(super) use sdl::{SdlDevices, start};

#[cfg(target_os = "linux")]
mod sdl {
    use std::ffi::{c_int, c_void};
    use std::sync::Arc;

    use sdl3_sys::everything::*;

    use super::{Devices, Gate, InputThread};

    /// How long a wait for the compositor lasts at most, so the end of a stream does not wait for
    /// the next event. X11 and KMS look every millisecond by themselves.
    const WAIT_NS: i64 = 50_000_000;

    /// `SDL_InputThreadInterface` in SDL_video.c (`patches/input-thread.patch`).
    #[repr(C)]
    pub(in super::super) struct Interface {
        version: c_int,
        open: unsafe extern "C" fn() -> bool,
        close: unsafe extern "C" fn(),
        wait: unsafe extern "C" fn(i64),
        dispatch: unsafe extern "C" fn() -> bool,
        set_park: unsafe extern "C" fn(Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void),
    }

    /// SDL's keyboard and mouse, and the gate their handlers park at.
    pub(in super::super) struct SdlDevices {
        interface: &'static Interface,
        gate: Arc<Gate>,
    }

    unsafe extern "C" fn park(gate: *mut c_void) {
        // SAFETY: the gate of `SdlDevices`, which takes this callback back before it goes.
        unsafe { &*(gate as *const Gate) }.park();
    }

    /// The input thread, or why there is none: the reason goes to the log.
    pub(in super::super) fn start() -> Result<InputThread<SdlDevices>, String> {
        // SAFETY: SDL's video is up while a stream runs; the property is a static table or unset.
        let interface = unsafe {
            (SDL_GetPointerProperty(
                SDL_GetGlobalProperties(),
                c"SDL.video.input_thread".as_ptr(),
                std::ptr::null_mut(),
            ) as *const Interface)
                .as_ref()
        }
        .filter(|interface| interface.version == 1)
        .ok_or("this SDL cannot read them on a thread of ours")?;
        let gate = Arc::new(Gate::default());
        let devices = SdlDevices {
            interface,
            gate: gate.clone(),
        };
        // SAFETY: SDL calls it in `dispatch` only, while `devices` is there.
        unsafe { (interface.set_park)(Some(park), Arc::as_ptr(&devices.gate) as *mut c_void) };
        InputThread::start(gate, devices).map_err(|e| e.to_string())
    }

    impl Drop for SdlDevices {
        fn drop(&mut self) {
            // SAFETY: the input thread has ended, so SDL is not in the callback.
            unsafe { (self.interface.set_park)(None, std::ptr::null_mut()) };
        }
    }

    impl Devices for SdlDevices {
        fn open(&self) -> bool {
            // SAFETY: on the main thread (`InputThread::open`).
            unsafe { (self.interface.open)() }
        }
        fn close(&self) {
            // SAFETY: on the main thread, with no dispatch running (`Gate::close`).
            unsafe { (self.interface.close)() }
        }
        fn wait(&self) {
            // SAFETY: on the input thread, which ends before SDL's video does (`DirectMotion`).
            unsafe { (self.interface.wait)(WAIT_NS) }
        }
        fn dispatch(&self) -> bool {
            // SAFETY: on the input thread, between `open` and `close` (`Gate::dispatch`).
            unsafe { (self.interface.dispatch)() }
        }
    }
}

#[cfg(test)]
mod tests;
