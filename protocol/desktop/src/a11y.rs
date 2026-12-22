//! Screen readers: egui's AccessKit tree reaches UI Automation on Windows (Narrator, NVDA, JAWS)
//! and AT-SPI on Linux (Orca), and VoiceOver on macOS, iPhone and iPad, on our SDL window instead of a
//! winit one. It follows egui-winit's
//! AccessKit integration: the tree is built only once a screen reader asks for it (the activation
//! handler wakes the loop, which turns egui's AccessKit output on), every egui pass then sends a
//! full update, and the reader's actions come back as egui events. A stream's frames build no tree
//! unless its menu is open, and the output goes off again once no reader is there.
//!
//! On iPhone and iPad the adapter is on SDL's view only while a reader runs and there is something to
//! read ([`Accessibility::follow`]): SDL replaces that view with each renderer, and a stream's picture
//! must not keep the launcher's buttons for VoiceOver to find.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use egui::accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use sdl3_sys::everything::*;

use crate::hosts::Waker;

/// What the platform adapter's handlers hand to the UI thread.
#[derive(Default)]
struct Shared {
    /// A screen reader asked for the tree; egui's AccessKit output goes on.
    activated: AtomicBool,
    /// The last screen reader went away (AT-SPI only); the output goes off again.
    deactivated: AtomicBool,
    actions: Mutex<Vec<ActionRequest>>,
}

struct Activation {
    shared: Arc<Shared>,
    wake: Waker,
}

impl ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        // The tree comes with the next egui pass, which the wake starts.
        self.shared.activated.store(true, Ordering::SeqCst);
        (self.wake)();
        None
    }
}

struct Actions {
    shared: Arc<Shared>,
    wake: Waker,
}

impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        self.shared
            .actions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(request);
        (self.wake)();
    }
}

#[cfg(any(target_os = "linux", target_os = "ios"))]
struct Deactivation {
    shared: Arc<Shared>,
}

#[cfg(any(target_os = "linux", target_os = "ios"))]
impl egui::accesskit::DeactivationHandler for Deactivation {
    fn deactivate_accessibility(&mut self) {
        self.shared.deactivated.store(true, Ordering::SeqCst);
    }
}

/// Whether egui builds its AccessKit tree: only while a reader is there and the pass has something
/// to read (not a stream's frames without the menu, which run at the stream's rate).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Switch {
    reader: bool,
    on: bool,
}

impl Switch {
    /// The output for the coming pass: Some(true) turns it on, Some(false) off, None keeps it.
    fn pass(&mut self, activated: bool, deactivated: bool, wanted: bool) -> Option<bool> {
        if activated {
            self.reader = true;
        }
        if deactivated {
            self.reader = false;
        }
        let on = self.reader && wanted;
        (on != self.on).then(|| {
            self.on = on;
            on
        })
    }

    /// The adapter had no reader to send the last tree to (Windows; AT-SPI does not say).
    #[cfg(any(windows, target_os = "macos", test))]
    fn no_reader(&mut self) {
        self.reader = false;
    }
}

/// What to do with the adapter on an iPhone or iPad this pass.
#[cfg(any(target_os = "ios", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Follow {
    Keep,
    /// The view it was on is gone, or nothing is to be read: off.
    Detach,
    /// Off the last view, if any, and on this one.
    Attach(usize),
}

/// `on`: the view the adapter is on, 0 without one. `view`: SDL's view while a reader runs, else 0.
#[cfg(any(target_os = "ios", test))]
fn follow(on: usize, view: usize, readable: bool) -> Follow {
    match if readable { view } else { 0 } {
        view if view == on => Follow::Keep,
        0 => Follow::Detach,
        view => Follow::Attach(view),
    }
}

pub struct Accessibility {
    shared: Arc<Shared>,
    switch: Switch,
    #[cfg(target_os = "ios")]
    wake: Waker,
    /// The adapter and the view it is on.
    #[cfg(target_os = "ios")]
    adapter: Option<(usize, accesskit_ios::SubclassingAdapter)>,
    #[cfg(windows)]
    adapter: accesskit_windows::SubclassingAdapter,
    #[cfg(target_os = "macos")]
    adapter: accesskit_macos::SubclassingAdapter,
    #[cfg(target_os = "linux")]
    adapter: accesskit_unix::Adapter,
}

impl Accessibility {
    /// Attaches to `window`, which must not have been shown yet (UI Automation's subclassing
    /// adapter must be in place before the first WM_GETOBJECT).
    pub fn attach(window: *mut SDL_Window, wake: Waker) -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        #[cfg(target_os = "ios")]
        {
            let _ = window;
            Ok(Self {
                shared,
                switch: Switch::default(),
                wake,
                adapter: None,
            })
        }
        #[cfg(not(target_os = "ios"))]
        Self::attach_now(window, shared, wake)
    }

    #[cfg(not(target_os = "ios"))]
    fn attach_now(
        window: *mut SDL_Window,
        shared: Arc<Shared>,
        wake: Waker,
    ) -> Result<Self, String> {
        let activation = Activation {
            shared: shared.clone(),
            wake: wake.clone(),
        };
        let actions = Actions {
            shared: shared.clone(),
            wake,
        };
        #[cfg(windows)]
        {
            // SAFETY: a live window; the property is SDL's HWND for it.
            let hwnd = unsafe {
                SDL_GetPointerProperty(
                    SDL_GetWindowProperties(window),
                    SDL_PROP_WINDOW_WIN32_HWND_POINTER,
                    std::ptr::null_mut(),
                )
            };
            if hwnd.is_null() {
                return Err(format!("the window has no HWND: {}", crate::sdl::error()));
            }
            // SAFETY: plain flag query on a live window.
            if unsafe { SDL_GetWindowFlags(window) } & SDL_WINDOW_HIDDEN == 0 {
                return Err("the window is already shown".into());
            }
            let adapter = accesskit_windows::SubclassingAdapter::new(
                windows::Win32::Foundation::HWND(hwnd),
                activation,
                actions,
            );
            Ok(Self {
                shared,
                switch: Switch::default(),
                adapter,
            })
        }
        #[cfg(target_os = "macos")]
        {
            // SDL owns this NSWindow and its content view. The adapter retains the view.
            let cocoa = unsafe {
                SDL_GetPointerProperty(
                    SDL_GetWindowProperties(window),
                    SDL_PROP_WINDOW_COCOA_WINDOW_POINTER,
                    std::ptr::null_mut(),
                )
            };
            if cocoa.is_null() {
                return Err("SDL has no Cocoa window for VoiceOver".into());
            }
            let adapter = unsafe {
                accesskit_macos::SubclassingAdapter::for_window(cocoa, activation, actions)
            };
            Ok(Self {
                shared,
                switch: Switch::default(),
                adapter,
            })
        }
        #[cfg(target_os = "linux")]
        {
            let _ = window;
            let deactivation = Deactivation {
                shared: shared.clone(),
            };
            let adapter = accesskit_unix::Adapter::new(activation, actions, deactivation);
            Ok(Self {
                shared,
                switch: Switch::default(),
                adapter,
            })
        }
        #[cfg(target_os = "tvos")]
        {
            let _ = (window, activation, actions);
            Ok(Self {
                shared,
                switch: Switch::default(),
            })
        }
    }

    /// Once a turn of the main loop: puts the adapter on SDL's view while VoiceOver, Switch Control or
    /// Speak Screen runs, and takes it off again. `readable`: the launcher or a stream's menu is shown.
    #[cfg(target_os = "ios")]
    pub fn follow(&mut self, window: *mut SDL_Window, readable: bool) {
        let on = self.adapter.as_ref().map_or(0, |(view, _)| *view);
        let view = crate::ios_bridge::screen_reader_view(crate::ios_bridge::uikit_window(window));
        let to = match follow(on, view as usize, readable) {
            Follow::Keep => return,
            Follow::Detach => None,
            Follow::Attach(view) => Some(view),
        };
        self.adapter = None;
        self.shared.activated.store(false, Ordering::SeqCst);
        self.shared.deactivated.store(true, Ordering::SeqCst);
        if let Some(view) = to {
            let activation = Activation {
                shared: self.shared.clone(),
                wake: self.wake.clone(),
            };
            let actions = Actions {
                shared: self.shared.clone(),
                wake: self.wake.clone(),
            };
            let deactivation = Deactivation {
                shared: self.shared.clone(),
            };
            // SAFETY: SDL's live view on the main thread, which the adapter retains. It has no other
            // adapter: the last one is gone.
            let adapter = unsafe {
                accesskit_ios::SubclassingAdapter::new(
                    view as *mut std::ffi::c_void,
                    activation,
                    actions,
                    deactivation,
                )
            };
            // The adapter asks by itself only once a reader looks at the view.
            self.shared.deactivated.store(false, Ordering::SeqCst);
            self.shared.activated.store(true, Ordering::SeqCst);
            self.adapter = Some((view, adapter));
        }
        (self.wake)();
    }

    /// Before an egui pass: turns AccessKit output on or off as readers come and go and as the
    /// pass is `wanted` (false for a stream's frames without its menu), and passes the readers'
    /// actions (click, focus, scroll into view, set value) on as input.
    pub fn begin_pass(&mut self, ctx: &egui::Context, events: &mut Vec<egui::Event>, wanted: bool) {
        let activated = self.shared.activated.swap(false, Ordering::SeqCst);
        let deactivated = self.shared.deactivated.swap(false, Ordering::SeqCst);
        match self.switch.pass(activated, deactivated, wanted) {
            Some(true) => ctx.enable_accesskit(),
            Some(false) => ctx.disable_accesskit(),
            None => {}
        }
        let requests = std::mem::take(
            &mut *self
                .shared
                .actions
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        events.extend(
            requests
                .into_iter()
                .map(egui::Event::AccessKitActionRequest),
        );
    }

    /// After an egui pass: the tree it built goes to the screen reader.
    pub fn update(&mut self, window: *mut SDL_Window, update: &TreeUpdate) {
        #[cfg(any(windows, target_os = "macos"))]
        {
            let _ = window;
            match self.adapter.update_if_active(|| update.clone()) {
                Some(events) => events.raise(),
                // No reader has the tree: stop building it until one asks again.
                None => self.switch.no_reader(),
            }
        }
        #[cfg(target_os = "linux")]
        {
            // AT-SPI places the nodes on screen from the window's bounds (X11; Wayland keeps
            // window positions to itself).
            let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
            let (mut top, mut left, mut bottom, mut right) = (0, 0, 0, 0);
            // SAFETY: queries on a live window.
            unsafe {
                SDL_GetWindowPosition(window, &mut x, &mut y);
                SDL_GetWindowSizeInPixels(window, &mut w, &mut h);
                SDL_GetWindowBordersSize(window, &mut top, &mut left, &mut bottom, &mut right);
            }
            let rect = |x0: i32, y0: i32, x1: i32, y1: i32| {
                egui::accesskit::Rect::new(
                    f64::from(x0),
                    f64::from(y0),
                    f64::from(x1),
                    f64::from(y1),
                )
            };
            let inner = rect(x, y, x + w, y + h);
            let outer = rect(x - left, y - top, x + w + right, y + h + bottom);
            self.adapter.set_root_window_bounds(outer, inner);
            self.adapter.update_if_active(|| update.clone());
        }
        #[cfg(target_os = "ios")]
        {
            let _ = window;
            if let Some((_, adapter)) = &self.adapter
                && let Some(events) = adapter.update_if_active(|| update.clone())
            {
                events.raise();
            }
        }
        #[cfg(target_os = "tvos")]
        {
            let _ = (window, update);
        }
    }

    /// The window gained or lost focus. On Windows the subclassing adapter sees that itself.
    pub fn focus(&mut self, focused: bool) {
        #[cfg(target_os = "linux")]
        self.adapter.update_window_focus_state(focused);
        #[cfg(target_os = "macos")]
        if let Some(events) = self.adapter.update_view_focus_state(focused) {
            events.raise();
        }
        #[cfg(any(windows, target_os = "ios", target_os = "tvos"))]
        let _ = focused;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_an_iphone_the_adapter_is_on_sdls_view_only_while_a_reader_has_something_to_read() {
        assert_eq!(follow(0, 0, true), Follow::Keep, "no reader");
        assert_eq!(follow(0, 7, true), Follow::Attach(7), "VoiceOver starts");
        assert_eq!(follow(7, 7, true), Follow::Keep);
        assert_eq!(follow(7, 8, true), Follow::Attach(8), "a new renderer");
        assert_eq!(follow(8, 8, false), Follow::Detach, "a stream's picture");
        assert_eq!(follow(0, 8, false), Follow::Keep);
        assert_eq!(follow(0, 8, true), Follow::Attach(8), "its menu opens");
        assert_eq!(follow(8, 0, true), Follow::Detach, "VoiceOver stops");
    }

    #[test]
    fn the_tree_is_built_only_for_a_reader_and_never_for_a_bare_stream() {
        let mut switch = Switch::default();
        assert_eq!(switch.pass(false, false, true), None, "no reader: no tree");
        assert_eq!(
            switch.pass(true, false, true),
            Some(true),
            "a reader asks: the launcher's tree"
        );
        assert_eq!(
            switch.pass(false, false, true),
            None,
            "built every pass meanwhile"
        );
        assert_eq!(
            switch.pass(false, false, false),
            Some(false),
            "a stream without its menu builds none"
        );
        assert_eq!(switch.pass(false, false, false), None);
        assert_eq!(
            switch.pass(false, false, true),
            Some(true),
            "its menu opens: the tree again"
        );
        switch.no_reader();
        assert_eq!(
            switch.pass(false, false, true),
            Some(false),
            "the adapter had no reader: off"
        );
        assert_eq!(
            switch.pass(false, false, true),
            None,
            "until one asks again"
        );
        assert_eq!(switch.pass(true, false, true), Some(true));
        assert_eq!(
            switch.pass(false, true, true),
            Some(false),
            "the last reader went away (AT-SPI)"
        );
    }

    /// What building the tree costs one egui pass of a stream-menu-sized UI. Run with
    /// `--ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, run by hand"]
    fn measure_the_trees_cost_per_pass() {
        let pass = |ctx: &egui::Context| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                for i in 0..12 {
                    ui.label(format!("Line {i}: 12.3 ms"));
                }
                for i in 0..20 {
                    let _ = ui.button(format!("Button {i}"));
                }
            });
            output.textures_delta.clear();
        };
        for on in [false, true] {
            let ctx = egui::Context::default();
            if on {
                ctx.enable_accesskit();
            }
            for _ in 0..50 {
                pass(&ctx);
            }
            let start = std::time::Instant::now();
            for _ in 0..1000 {
                pass(&ctx);
            }
            println!(
                "accesskit {}: {:.1} µs a pass",
                if on { "on" } else { "off" },
                start.elapsed().as_secs_f64() * 1e3
            );
        }
    }
}
