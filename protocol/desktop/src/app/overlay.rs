//! What egui draws over the picture: the launch curtain while the game starts (`ui::launch_curtain`),
//! the stream's HUD (the statistics capsule, the toasts and the prompts of a stream without a
//! picture, `ui::stream_hud`), the Session and graphics page, the sheet of shortcuts, and the
//! Control Center (`control_center.rs` hosts it).

use super::*;

pub(crate) type AudioDeviceEntry = (SDL_AudioDeviceID, String);

/// Cached DualSense USB audio device lists for the Control Center fold so expanding it never
/// enumerates OS audio endpoints on every rendered video frame.
pub(crate) struct ControllerAudioCache {
    outputs: Vec<AudioDeviceEntry>,
    inputs: Vec<AudioDeviceEntry>,
    dirty: bool,
    open_last_frame: bool,
}

impl Default for ControllerAudioCache {
    fn default() -> Self {
        Self {
            outputs: Vec::new(),
            inputs: Vec::new(),
            dirty: true,
            open_last_frame: false,
        }
    }
}

impl ControllerAudioCache {
    /// Marks cached audio endpoints stale after an SDL audio hotplug event.
    pub(crate) fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// Marks the fold closed so the next open refreshes the cached lists once.
    pub(crate) fn on_fold_closed(&mut self) {
        self.open_last_frame = false;
    }

    /// Returns cached `(outputs, inputs)`, refreshing only when the fold transitions from closed
    /// to open or after [`Self::invalidate`].
    pub(crate) fn devices(&mut self) -> (&[AudioDeviceEntry], &[AudioDeviceEntry]) {
        self.devices_with(controller_audio::outputs, controller_audio::inputs)
    }

    pub(crate) fn devices_with(
        &mut self,
        fetch_outputs: impl FnOnce() -> Vec<AudioDeviceEntry>,
        fetch_inputs: impl FnOnce() -> Vec<AudioDeviceEntry>,
    ) -> (&[AudioDeviceEntry], &[AudioDeviceEntry]) {
        if self.dirty || !self.open_last_frame {
            self.outputs = fetch_outputs();
            self.inputs = fetch_inputs();
            self.dirty = false;
        }
        self.open_last_frame = true;
        (&self.outputs, &self.inputs)
    }
}

/// Resets cached host covers and launcher textures (`hosts` covers/ambients and `launcher`
/// logo/backdrop) after the GUI released or changed renderers.
pub(crate) fn reset_launcher_textures(
    hosts: &mut Hosts,
    launcher: &mut Launcher,
    ctx: &egui::Context,
) {
    hosts.renderer_changed();
    launcher.renderer_changed(ctx);
    #[cfg(feature = "demo-library")]
    {
        let mut hosts_view = hosts.ui_view();
        ui::demo::covers(&mut hosts_view, ctx);
        hosts.apply_ui_demo(hosts_view);
    }
}

/// Switches `gui` textures between the main window `main_renderer` and a stream overlay plane
/// `renderer` (`kms_scanout`), returning whether textures were released and owners must reset.
pub(crate) fn switch_overlay_target(
    gui_overlay: &mut *mut SDL_Renderer,
    main_renderer: *mut SDL_Renderer,
    renderer: *mut SDL_Renderer,
    gui: &mut Gui,
    overlay: &mut StreamOverlay,
) -> bool {
    let target = if renderer == main_renderer {
        std::ptr::null_mut()
    } else {
        renderer
    };
    if target == *gui_overlay {
        return false;
    }
    gui.release_renderer();
    gui.renderer_changed();
    overlay.curtain_art = None;
    *gui_overlay = target;
    true
}

/// Moves `gui`, `hosts` covers, and `launcher` textures off an overlay plane renderer back onto
/// the main window's renderer (`kms_scanout`).
pub(crate) fn overlay_back_to_main(
    gui_overlay: &mut *mut SDL_Renderer,
    gui: &mut Gui,
    hosts: &mut Hosts,
    launcher: &mut Launcher,
) -> bool {
    if gui_overlay.is_null() {
        return false;
    }
    gui.release_renderer();
    gui.renderer_changed();
    reset_launcher_textures(hosts, launcher, &gui.ctx);
    *gui_overlay = std::ptr::null_mut();
    true
}

/// UI-owned in-stream menu/overlay state lifted off [`stream::Streaming`].
#[derive(Default)]
pub(crate) struct StreamOverlay {
    pub(crate) menu: control_center::Navigation,
    /// What was in the hand last while the Control Center was open: its hints name that device.
    pub(crate) input: input_source::InputSource,
    pub(crate) controller_audio: ControllerAudioCache,
    /// Row to restore when returning from a PC command confirmation.
    pub(crate) command_focus: Option<egui::Id>,
    pub(crate) session_page: Option<session_page::Page>,
    pub(crate) session_link: String,
    pub(crate) session_page_requested: bool,
    pub(crate) pending_exit: Option<session_page::HostExit>,
    pub(crate) hints: session_page::Hints,
    /// The launch option for this game, including CLI and secondary display policy.
    pub(crate) disconnect_quits: bool,
    /// The held buttons while the menu is open, for its show/hide combo (`menu_combo::Gate`).
    pub(crate) menu_gate: nightjar_policy::controller::menu_combo::Gate,
    /// The game's cover from the launcher's PC, while the launch curtain is down.
    pub(crate) curtain_art: Option<nightjar_desktop_ui::hosts::Art>,
    /// Whether the previous overlay pass had the Control Center open, so closing it flushes
    /// egui's platform cursor reset once instead of leaving `PointingHand` stuck.
    pub(crate) menu_was_visible: bool,
    /// Offered host update version for the streaming PC when it advertises `Feature::HostUpdate`.
    pub(crate) host_update_version: Option<String>,
    /// Set when the player confirms an in-stream host update from the Control Center; consumed on stream end.
    pub(crate) install_host_update: bool,
    /// Launcher UI zoom and Control Center scale in percent (0 = Auto), synced from launcher settings.
    pub(crate) ui_zoom: u32,
    pub(crate) control_center_scale: u32,
    /// Optional draggable translucent ruby orb that opens the Control Center on click.
    pub(crate) floating_orb: ui::stream_hud::FloatingOrbState,
    /// Touch finger currently owning a floating orb press/drag so secondary fingers do not steal it.
    pub(crate) floating_orb_finger: Option<SDL_FingerID>,
    /// Per-frame cached iOS display metrics populated in `App::stream_frame`.
    pub(crate) cached_ios_info: Option<ios_bridge::DisplayInfo>,
    /// Interactive in-stream On-Screen Controls Layout Editor state.
    pub(crate) osc_editor: ui::onscreen_pad::EditorState,
    /// Translucent On-Screen PC Keyboard overlay state.
    pub(crate) pc_keyboard: ui::pc_keyboard::PcKeyboardState,
    /// Opens the system soft keyboard right after Control Center closes.
    pub(crate) open_soft_keyboard: bool,
    /// Set when the player edits or resets the on-screen virtual gamepad layout.
    pub(crate) osc_layout_dirty: bool,
    /// Debounced async disk writer for problem reports, stream settings, and OSC layouts.
    pub(crate) disk_io: super::session::StreamDiskIo,
    /// Cached formatted `"app · host"` title so visible HUD frames avoid allocating every frame.
    cached_title: Option<(String, String, String)>,
    /// Cached UTF-8 script scan for `(app_name, host_name)` so `ensure_overlay_fonts` avoids
    /// rescanning session titles on every frame.
    title_scripts: Option<(String, String, theme::ScriptSet)>,
    /// Interface language whose overlay fallback fonts are already settled in `egui::Context`.
    fonts_settled: Option<(strings::Lang, theme::ScriptSet)>,
    /// Cached `(menu_visible, ui_zoom, control_center_scale)` for `follow_overlay_zoom`.
    zoom_key: Option<(bool, u32, u32)>,
    /// Set when an SDL window/display/scale event invalidates the cached overlay zoom.
    pub(crate) zoom_dirty: bool,
    /// Cached zoom factor from the last `follow_overlay_zoom` evaluation.
    cached_zoom_factor: Option<f32>,
    /// Last `MobileContext` stored in `egui::Context`, avoiding redundant non-iOS write locks.
    mobile_context_set: Option<ui::safe_area::MobileContext>,
    /// Latest agent safety HUD snapshot published by `McpBridge` (None when disabled).
    pub(crate) agent_hud: Option<nightjar_core::http::native_api::mcp_ipc::AgentHudSnapshot>,
    /// Whether the AI agent banner's last-5 actions mini-feed is currently expanded.
    pub(crate) agent_feed_open: bool,
    /// Exact rendered screen-space rect of the interactive MCP agent banner (excluding the
    /// non-interactable 2 px perimeter border), retained for local pointer hit-testing.
    pub(crate) agent_banner_rect: Option<egui::Rect>,
    /// True while a mouse button press sequence initiated inside `agent_banner_rect` is active,
    /// consuming the full press-to-release sequence locally without reaching the remote stream.
    pub(crate) agent_banner_pointer_active: bool,
    /// Bitmask of mouse buttons currently held from a press that started inside `agent_banner_rect`.
    agent_banner_pointer_buttons: u32,
    /// True while egui last observed pointer hover inside `agent_banner_rect`.
    agent_banner_hovered: bool,
    /// Active direct-touch finger IDs whose `SDL_EVENT_FINGER_DOWN` started inside
    /// `agent_banner_rect`; every subsequent event for these fingers is consumed locally.
    agent_banner_fingers: Vec<u64>,
    /// Primary banner-owned touch finger currently driving egui primary pointer press/release.
    agent_banner_primary_finger: Option<u64>,
    /// True while a synthetic SDL touch-mouse press (`SDL_TOUCH_MOUSEID`) initiated on the banner
    /// is held, so duplicate mouse events are swallowed without reaching egui or the remote PC.
    agent_banner_synth_touch_mouse: bool,
    /// Active native SDL3 stylus/pen IDs whose `SDL_EVENT_PEN_DOWN` started inside
    /// `agent_banner_rect`; the entire stroke is consumed locally and never reaches the remote PC.
    agent_banner_pens: Vec<u32>,
    /// Primary banner-owned pen ID currently driving egui primary pointer press/release.
    agent_banner_primary_pen: Option<u32>,
    /// Active `(pen_id, button)` barrel buttons pressed inside `agent_banner_rect` or mid-stroke.
    agent_banner_pen_buttons: Vec<(u32, u8)>,
    /// True while a native stylus hover last landed inside `agent_banner_rect`.
    agent_banner_pen_hovered: bool,
    /// True while a synthetic SDL pen-mouse press (`SDL_PEN_MOUSEID`) initiated on the banner
    /// is held, so duplicate mouse events are swallowed without reaching egui or the remote PC.
    agent_banner_synth_pen_mouse: bool,
    /// Pending action clicked on the AI agent HUD banner, consumed by `poll_mcp_bridge_streaming`.
    pub(crate) pending_agent_action: Option<ui::stream_hud::AgentBannerAction>,
}

/// Classification of a stream-window mouse event for [`StreamOverlay::route_agent_banner_mouse`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentBannerMouseEvent {
    Motion { pos: egui::Pos2, buttons_down: bool },
    ButtonDown { pos: egui::Pos2, button: u8 },
    ButtonUp { pos: egui::Pos2, button: u8 },
    Wheel { pos: egui::Pos2 },
}

/// Classification of a direct-touch finger event for [`StreamOverlay::route_agent_banner_touch`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AgentBannerTouchEvent {
    Down { finger_id: u64, pos: egui::Pos2 },
    Motion { finger_id: u64, pos: egui::Pos2 },
    Up { finger_id: u64, pos: egui::Pos2 },
    Canceled { finger_id: u64 },
}

/// Classification of a native SDL3 stylus/pen event for [`StreamOverlay::route_agent_banner_pen`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AgentBannerPenEvent {
    ProximityIn { pen_id: u32 },
    ProximityOut { pen_id: u32 },
    Motion {
        pen_id: u32,
        pos: egui::Pos2,
        tip_down: bool,
    },
    Down { pen_id: u32, pos: egui::Pos2 },
    Up { pen_id: u32, pos: egui::Pos2 },
    Axis {
        pen_id: u32,
        pos: egui::Pos2,
        tip_down: bool,
    },
    ButtonDown {
        pen_id: u32,
        pos: egui::Pos2,
        button: u8,
    },
    ButtonUp {
        pen_id: u32,
        pos: egui::Pos2,
        button: u8,
    },
}

/// Local egui pointer side effect emitted when the MCP agent banner consumes a touch/pen event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AgentBannerLocalPointer {
    /// Swallow event locally without synthesizing an egui pointer change.
    SwallowOnly,
    /// Move egui pointer to `pos`.
    Move(egui::Pos2),
    /// Move egui pointer to `pos` and press the primary button.
    Press(egui::Pos2),
    /// Move egui pointer to `pos`, release the primary button, and optionally clear hover.
    Release { pos: egui::Pos2, pointer_gone: bool },
    /// Clear egui pointer hover/press state.
    PointerGone,
}

/// How the stream event loop routes a touch or pen event while the MCP agent banner is visible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AgentBannerContactRouting {
    PassToStream,
    PassToStreamAndClearHover,
    ConsumeLocally(AgentBannerLocalPointer),
}

/// How the stream event loop routes a pointer event while the MCP agent banner is visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentBannerPointerRouting {
    /// Forward the event straight to the floating orb, curtain, and remote stream.
    PassToStream,
    /// Inject `egui::Event::PointerGone` + redraw to clear banner hover, then forward.
    PassToStreamAndClearHover,
    /// Route the event locally to egui and consume it (never reach orb/curtain/remote stream).
    ConsumeLocally,
}

impl StreamOverlay {
    pub(crate) fn formatted_title(&mut self, app_name: &str, host_name: &str) -> &str {
        let stale = self
            .cached_title
            .as_ref()
            .is_none_or(|(app, host, _)| app != app_name || host != host_name);
        if stale {
            let formatted = format!("{app_name} · {host_name}");
            self.cached_title = Some((app_name.to_owned(), host_name.to_owned(), formatted));
        }
        &self.cached_title.as_ref().expect("populated above").2
    }

    fn cached_title_str(&self) -> &str {
        self.cached_title
            .as_ref()
            .map_or("", |(_, _, title)| title.as_str())
    }

    /// Ensures overlay fallback fonts for `lang` and the session's `app_name`/`host_name` without
    /// rescanning immutable title strings or locking `ctx` once fonts have settled.
    pub(crate) fn ensure_fonts(
        &mut self,
        ctx: &egui::Context,
        lang: strings::Lang,
        app_name: &str,
        host_name: &str,
    ) {
        let title_scripts = match &self.title_scripts {
            Some((app, host, scripts)) if app == app_name && host == host_name => *scripts,
            _ => {
                let mut scripts = theme::ScriptSet::from_text(app_name);
                scripts.merge(theme::ScriptSet::from_text(host_name));
                self.title_scripts = Some((app_name.to_owned(), host_name.to_owned(), scripts));
                self.fonts_settled = None;
                scripts
            }
        };
        if self
            .fonts_settled
            .is_some_and(|(settled_lang, _)| settled_lang == lang)
        {
            return;
        }
        self.fonts_settled = None;
        let mut scripts = theme::ScriptSet::current(ctx);
        scripts.merge(title_scripts);
        theme::fonts_for_scripts(ctx, lang, scripts);
        let wanted = scripts.without_primary(lang);
        let settled = ctx.data(|d| d.get_temp::<strings::Lang>(theme::fonts_key()) == Some(lang))
            && theme::ScriptSet::current(ctx) == wanted;
        if settled {
            self.fonts_settled = Some((lang, wanted));
        }
    }

    pub(crate) fn close_session_page(&mut self, streaming: &mut Streaming) {
        if self
            .session_page
            .as_ref()
            .is_some_and(session_page::Page::busy)
        {
            return;
        }
        self.session_page = None;
        streaming.session_page_open = false;
        streaming.session_page_busy = false;
        streaming.needs_redraw = true;
    }

    pub(crate) fn sync_to_stream(&mut self, streaming: &mut Streaming) {
        if !streaming.menu_visible {
            self.session_page = None;
            self.pending_exit = None;
            self.session_page_requested = false;
            self.menu_gate = Default::default();
            streaming.pending_command = None;
            self.command_focus = None;
            self.controller_audio.on_fold_closed();
            // Closed: the next frame the Control Center draws is an opening, back where it was left.
            self.menu.closed();
        }
        streaming.session_page_open = self.session_page.is_some();
        streaming.session_page_busy = self
            .session_page
            .as_ref()
            .is_some_and(session_page::Page::busy);
    }

    /// Whether the MCP AI agent safety/approval/killed banner is visible on this frame.
    pub(crate) fn agent_banner_visible(&self) -> bool {
        self.agent_hud.as_ref().is_some_and(|hud| {
            hud.active
                || hud.paused
                || matches!(
                    hud.state,
                    nightjar_core::http::native_api::mcp_ipc::AgentState::AwaitingApproval
                        | nightjar_core::http::native_api::mcp_ipc::AgentState::Killed
                )
        })
    }

    /// Whether the MCP agent banner currently requires direct local pointer interaction
    /// (`AwaitingApproval`, where Approve/Deny are pointer-only decisions).
    pub(crate) fn agent_banner_requires_local_pointer(&self) -> bool {
        self.agent_hud.as_ref().is_some_and(|hud| {
            hud.state == nightjar_core::http::native_api::mcp_ipc::AgentState::AwaitingApproval
        })
    }

    /// Whether any mouse, touch, or pen sequence started inside `agent_banner_rect` is still active.
    pub(crate) fn agent_banner_any_pointer_active(&self) -> bool {
        self.agent_banner_pointer_active
            || !self.agent_banner_fingers.is_empty()
            || !self.agent_banner_pens.is_empty()
            || !self.agent_banner_pen_buttons.is_empty()
            || self.agent_banner_synth_touch_mouse
            || self.agent_banner_synth_pen_mouse
    }

    /// Resets transient mouse pointer-capture / hover state for the MCP agent banner.
    /// Returns `true` if egui should receive `PointerGone` to clear hover/press state.
    pub(crate) fn reset_agent_banner_pointer(&mut self) -> bool {
        let had = self.agent_banner_pointer_active
            || self.agent_banner_pointer_buttons != 0
            || self.agent_banner_hovered;
        self.agent_banner_pointer_active = false;
        self.agent_banner_pointer_buttons = 0;
        self.agent_banner_hovered = false;
        had
    }

    /// Clears transient banner hover state when the banner hides while preserving any in-flight
    /// held mouse/touch/pen contacts so their trailing release events are still swallowed locally.
    pub(crate) fn clear_agent_banner_hover(&mut self) -> bool {
        let had = self.agent_banner_hovered || self.agent_banner_pen_hovered;
        self.agent_banner_hovered = false;
        self.agent_banner_pen_hovered = false;
        had && !self.agent_banner_any_pointer_active()
    }

    /// Resets all mouse, touch, and pen banner tracking (e.g. on focus loss or stream end).
    /// Returns `true` if egui should receive `PointerGone` to clear hover/press state.
    pub(crate) fn reset_agent_banner_all(&mut self) -> bool {
        let had = self.reset_agent_banner_pointer()
            || !self.agent_banner_fingers.is_empty()
            || self.agent_banner_primary_finger.is_some()
            || self.agent_banner_synth_touch_mouse
            || !self.agent_banner_pens.is_empty()
            || self.agent_banner_primary_pen.is_some()
            || !self.agent_banner_pen_buttons.is_empty()
            || self.agent_banner_pen_hovered
            || self.agent_banner_synth_pen_mouse;
        self.agent_banner_fingers.clear();
        self.agent_banner_primary_finger = None;
        self.agent_banner_synth_touch_mouse = false;
        self.agent_banner_pens.clear();
        self.agent_banner_primary_pen = None;
        self.agent_banner_pen_buttons.clear();
        self.agent_banner_pen_hovered = false;
        self.agent_banner_synth_pen_mouse = false;
        had
    }

    /// Swallows SDL3's synthesized touch-mouse (`SDL_TOUCH_MOUSEID`) or pen-mouse
    /// (`SDL_PEN_MOUSEID`) events targeting `agent_banner_rect` or belonging to an active
    /// banner-owned touch/pen sequence so native touch/pen handlers drive egui cleanly once
    /// without double-clicks or leaking synthetic clicks to the remote stream.
    pub(crate) fn route_agent_banner_synthetic_mouse(
        &mut self,
        is_pen: bool,
        event: AgentBannerMouseEvent,
    ) -> bool {
        let rect = self.agent_banner_rect;
        let has_native_active = if is_pen {
            !self.agent_banner_pens.is_empty()
                || !self.agent_banner_pen_buttons.is_empty()
                || self.agent_banner_pen_hovered
        } else {
            !self.agent_banner_fingers.is_empty()
        };
        let synth_active = if is_pen {
            &mut self.agent_banner_synth_pen_mouse
        } else {
            &mut self.agent_banner_synth_touch_mouse
        };
        match event {
            AgentBannerMouseEvent::ButtonDown { pos, .. } => {
                let inside = rect.is_some_and(|r| r.contains(pos));
                if inside || *synth_active || has_native_active {
                    *synth_active = true;
                    true
                } else {
                    false
                }
            }
            AgentBannerMouseEvent::ButtonUp { .. } => {
                if *synth_active || has_native_active {
                    *synth_active = false;
                    true
                } else {
                    false
                }
            }
            AgentBannerMouseEvent::Motion { pos, buttons_down } => {
                let inside = rect.is_some_and(|r| r.contains(pos));
                if *synth_active {
                    if !buttons_down {
                        *synth_active = false;
                    }
                    true
                } else if has_native_active {
                    true
                } else {
                    !buttons_down && inside
                }
            }
            AgentBannerMouseEvent::Wheel { pos } => {
                let inside = rect.is_some_and(|r| r.contains(pos));
                inside || *synth_active || has_native_active
            }
        }
    }

    /// Pure touch-routing decision for direct-touch `SDL_EVENT_FINGER_*` events. Any touch
    /// sequence starting inside `agent_banner_rect` is tracked by finger ID and consumed locally
    /// through lift/cancel so it never reaches `input.rs` or the remote PC, while touches starting
    /// outside the banner pass straight to the stream.
    pub(crate) fn route_agent_banner_touch(
        &mut self,
        event: AgentBannerTouchEvent,
    ) -> AgentBannerContactRouting {
        let rect = self.agent_banner_rect;
        match event {
            AgentBannerTouchEvent::Down { finger_id, pos } => {
                if rect.is_some_and(|r| r.contains(pos)) {
                    if !self.agent_banner_fingers.contains(&finger_id) {
                        self.agent_banner_fingers.push(finger_id);
                    }
                    if self.agent_banner_primary_finger.is_none() {
                        self.agent_banner_primary_finger = Some(finger_id);
                        AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::Press(
                            pos,
                        ))
                    } else {
                        AgentBannerContactRouting::ConsumeLocally(
                            AgentBannerLocalPointer::SwallowOnly,
                        )
                    }
                } else {
                    AgentBannerContactRouting::PassToStream
                }
            }
            AgentBannerTouchEvent::Motion { finger_id, pos } => {
                if self.agent_banner_fingers.contains(&finger_id) {
                    if self.agent_banner_primary_finger == Some(finger_id) {
                        AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::Move(
                            pos,
                        ))
                    } else {
                        AgentBannerContactRouting::ConsumeLocally(
                            AgentBannerLocalPointer::SwallowOnly,
                        )
                    }
                } else {
                    AgentBannerContactRouting::PassToStream
                }
            }
            AgentBannerTouchEvent::Up { finger_id, pos } => {
                if let Some(idx) = self
                    .agent_banner_fingers
                    .iter()
                    .position(|&id| id == finger_id)
                {
                    self.agent_banner_fingers.swap_remove(idx);
                    if self.agent_banner_primary_finger == Some(finger_id) {
                        self.agent_banner_primary_finger = None;
                        AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::Release {
                            pos,
                            pointer_gone: true,
                        })
                    } else {
                        AgentBannerContactRouting::ConsumeLocally(
                            AgentBannerLocalPointer::SwallowOnly,
                        )
                    }
                } else {
                    AgentBannerContactRouting::PassToStream
                }
            }
            AgentBannerTouchEvent::Canceled { finger_id } => {
                if let Some(idx) = self
                    .agent_banner_fingers
                    .iter()
                    .position(|&id| id == finger_id)
                {
                    self.agent_banner_fingers.swap_remove(idx);
                    if self.agent_banner_primary_finger == Some(finger_id) {
                        self.agent_banner_primary_finger = None;
                        AgentBannerContactRouting::ConsumeLocally(
                            AgentBannerLocalPointer::PointerGone,
                        )
                    } else {
                        AgentBannerContactRouting::ConsumeLocally(
                            AgentBannerLocalPointer::SwallowOnly,
                        )
                    }
                } else {
                    AgentBannerContactRouting::PassToStream
                }
            }
        }
    }

    fn has_banner_pen_button(&self, pen_id: u32) -> bool {
        self.agent_banner_pen_buttons
            .iter()
            .any(|&(id, _)| id == pen_id)
    }

    /// Pure stylus-routing decision for native SDL3 pen events (`SDL_EVENT_PEN_*`). Tracks
    /// banner-owned pen strokes and barrel buttons starting inside `agent_banner_rect` and
    /// consumes hover/press/motion/axis/button/release/proximity-out locally so stylus input on
    /// the banner never reaches `input.rs` or the remote PC.
    pub(crate) fn route_agent_banner_pen(
        &mut self,
        event: AgentBannerPenEvent,
    ) -> AgentBannerContactRouting {
        let rect = self.agent_banner_rect;
        match event {
            AgentBannerPenEvent::ProximityIn { .. } => AgentBannerContactRouting::PassToStream,
            AgentBannerPenEvent::ProximityOut { pen_id } => {
                let mut owned = false;
                if let Some(idx) = self.agent_banner_pens.iter().position(|&id| id == pen_id) {
                    self.agent_banner_pens.swap_remove(idx);
                    owned = true;
                }
                let before_btns = self.agent_banner_pen_buttons.len();
                self.agent_banner_pen_buttons
                    .retain(|&(id, _)| id != pen_id);
                if self.agent_banner_pen_buttons.len() != before_btns {
                    owned = true;
                }
                if self.agent_banner_primary_pen == Some(pen_id) {
                    self.agent_banner_primary_pen = None;
                    owned = true;
                }
                if owned {
                    self.agent_banner_pen_hovered = false;
                    AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::PointerGone)
                } else if std::mem::take(&mut self.agent_banner_pen_hovered) {
                    AgentBannerContactRouting::PassToStreamAndClearHover
                } else {
                    AgentBannerContactRouting::PassToStream
                }
            }
            AgentBannerPenEvent::Down { pen_id, pos } => {
                if rect.is_some_and(|r| r.contains(pos)) {
                    if !self.agent_banner_pens.contains(&pen_id) {
                        self.agent_banner_pens.push(pen_id);
                    }
                    self.agent_banner_pen_hovered = true;
                    if self.agent_banner_primary_pen.is_none() {
                        self.agent_banner_primary_pen = Some(pen_id);
                        AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::Press(
                            pos,
                        ))
                    } else {
                        AgentBannerContactRouting::ConsumeLocally(
                            AgentBannerLocalPointer::SwallowOnly,
                        )
                    }
                } else if self.has_banner_pen_button(pen_id) {
                    if !self.agent_banner_pens.contains(&pen_id) {
                        self.agent_banner_pens.push(pen_id);
                    }
                    AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::SwallowOnly)
                } else if std::mem::take(&mut self.agent_banner_pen_hovered) {
                    AgentBannerContactRouting::PassToStreamAndClearHover
                } else {
                    AgentBannerContactRouting::PassToStream
                }
            }
            AgentBannerPenEvent::Up { pen_id, pos } => {
                let inside = rect.is_some_and(|r| r.contains(pos));
                if let Some(idx) = self.agent_banner_pens.iter().position(|&id| id == pen_id) {
                    self.agent_banner_pens.swap_remove(idx);
                    self.agent_banner_pen_hovered = inside;
                    if self.agent_banner_primary_pen == Some(pen_id) {
                        self.agent_banner_primary_pen = None;
                        AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::Release {
                            pos,
                            pointer_gone: !inside,
                        })
                    } else {
                        AgentBannerContactRouting::ConsumeLocally(
                            AgentBannerLocalPointer::SwallowOnly,
                        )
                    }
                } else if self.has_banner_pen_button(pen_id) {
                    AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::SwallowOnly)
                } else if std::mem::take(&mut self.agent_banner_pen_hovered) {
                    AgentBannerContactRouting::PassToStreamAndClearHover
                } else {
                    AgentBannerContactRouting::PassToStream
                }
            }
            AgentBannerPenEvent::Motion {
                pen_id,
                pos,
                tip_down,
            } => {
                let inside = rect.is_some_and(|r| r.contains(pos));
                if self.agent_banner_pens.contains(&pen_id) || self.has_banner_pen_button(pen_id) {
                    self.agent_banner_pen_hovered = inside;
                    if self.agent_banner_primary_pen == Some(pen_id) {
                        AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::Move(
                            pos,
                        ))
                    } else {
                        AgentBannerContactRouting::ConsumeLocally(
                            AgentBannerLocalPointer::SwallowOnly,
                        )
                    }
                } else if tip_down {
                    // External remote stroke started outside the banner: never steal mid-stroke.
                    if std::mem::take(&mut self.agent_banner_pen_hovered) {
                        AgentBannerContactRouting::PassToStreamAndClearHover
                    } else {
                        AgentBannerContactRouting::PassToStream
                    }
                } else if inside {
                    self.agent_banner_pen_hovered = true;
                    AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::Move(pos))
                } else if std::mem::take(&mut self.agent_banner_pen_hovered) {
                    AgentBannerContactRouting::PassToStreamAndClearHover
                } else {
                    AgentBannerContactRouting::PassToStream
                }
            }
            AgentBannerPenEvent::Axis {
                pen_id,
                pos,
                tip_down,
            } => {
                let inside = rect.is_some_and(|r| r.contains(pos));
                if self.agent_banner_pens.contains(&pen_id)
                    || self.has_banner_pen_button(pen_id)
                    || (!tip_down && inside)
                {
                    AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::SwallowOnly)
                } else {
                    AgentBannerContactRouting::PassToStream
                }
            }
            AgentBannerPenEvent::ButtonDown {
                pen_id,
                pos,
                button,
            } => {
                let inside = rect.is_some_and(|r| r.contains(pos));
                if inside
                    || self.agent_banner_pens.contains(&pen_id)
                    || self.has_banner_pen_button(pen_id)
                {
                    if !self.agent_banner_pen_buttons.contains(&(pen_id, button)) {
                        self.agent_banner_pen_buttons.push((pen_id, button));
                    }
                    AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::SwallowOnly)
                } else {
                    AgentBannerContactRouting::PassToStream
                }
            }
            AgentBannerPenEvent::ButtonUp { pen_id, button, .. } => {
                if let Some(idx) = self
                    .agent_banner_pen_buttons
                    .iter()
                    .position(|&b| b == (pen_id, button))
                {
                    self.agent_banner_pen_buttons.swap_remove(idx);
                    AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::SwallowOnly)
                } else if self.agent_banner_pens.contains(&pen_id)
                    || self.has_banner_pen_button(pen_id)
                {
                    AgentBannerContactRouting::ConsumeLocally(AgentBannerLocalPointer::SwallowOnly)
                } else {
                    AgentBannerContactRouting::PassToStream
                }
            }
        }
    }

    /// Pure pointer-routing decision for stream mouse events while the MCP agent banner is
    /// visible. Consumes hover, wheel, and the entire press-to-release sequence initiated inside
    /// `agent_banner_rect` locally without leaking clicks to the floating orb, curtain, or stream.
    pub(crate) fn route_agent_banner_mouse(
        &mut self,
        event: AgentBannerMouseEvent,
    ) -> AgentBannerPointerRouting {
        let Some(rect) = self.agent_banner_rect else {
            if self.agent_banner_pointer_active {
                let mask = |button: u8| 1u32 << u32::from(button.min(31));
                match event {
                    AgentBannerMouseEvent::ButtonDown { button, .. } => {
                        self.agent_banner_pointer_buttons |= mask(button);
                        return AgentBannerPointerRouting::ConsumeLocally;
                    }
                    AgentBannerMouseEvent::ButtonUp { button, .. } => {
                        self.agent_banner_pointer_buttons &= !mask(button);
                        self.agent_banner_pointer_active = self.agent_banner_pointer_buttons != 0;
                        return AgentBannerPointerRouting::ConsumeLocally;
                    }
                    AgentBannerMouseEvent::Motion { buttons_down, .. } => {
                        if !buttons_down {
                            self.agent_banner_pointer_buttons = 0;
                            self.agent_banner_pointer_active = false;
                            self.agent_banner_hovered = false;
                            return AgentBannerPointerRouting::PassToStreamAndClearHover;
                        }
                        return AgentBannerPointerRouting::ConsumeLocally;
                    }
                    AgentBannerMouseEvent::Wheel { .. } => {
                        return AgentBannerPointerRouting::ConsumeLocally;
                    }
                }
            }
            return if self.reset_agent_banner_pointer() {
                AgentBannerPointerRouting::PassToStreamAndClearHover
            } else {
                AgentBannerPointerRouting::PassToStream
            };
        };
        let mask = |button: u8| 1u32 << u32::from(button.min(31));
        match event {
            AgentBannerMouseEvent::ButtonDown { pos, button } => {
                let inside = rect.contains(pos);
                if inside || self.agent_banner_pointer_active {
                    self.agent_banner_pointer_buttons |= mask(button);
                    self.agent_banner_pointer_active = true;
                    self.agent_banner_hovered = inside;
                    AgentBannerPointerRouting::ConsumeLocally
                } else if std::mem::take(&mut self.agent_banner_hovered) {
                    AgentBannerPointerRouting::PassToStreamAndClearHover
                } else {
                    AgentBannerPointerRouting::PassToStream
                }
            }
            AgentBannerMouseEvent::ButtonUp { pos, button } => {
                let inside = rect.contains(pos);
                if self.agent_banner_pointer_active {
                    self.agent_banner_pointer_buttons &= !mask(button);
                    self.agent_banner_pointer_active = self.agent_banner_pointer_buttons != 0;
                    self.agent_banner_hovered = inside;
                    AgentBannerPointerRouting::ConsumeLocally
                } else if std::mem::take(&mut self.agent_banner_hovered) {
                    AgentBannerPointerRouting::PassToStreamAndClearHover
                } else {
                    AgentBannerPointerRouting::PassToStream
                }
            }
            AgentBannerMouseEvent::Motion { pos, buttons_down } => {
                let inside = rect.contains(pos);
                if self.agent_banner_pointer_active {
                    if !buttons_down {
                        self.agent_banner_pointer_buttons = 0;
                        self.agent_banner_pointer_active = false;
                        if inside {
                            self.agent_banner_hovered = true;
                            AgentBannerPointerRouting::ConsumeLocally
                        } else {
                            self.agent_banner_hovered = false;
                            AgentBannerPointerRouting::PassToStreamAndClearHover
                        }
                    } else {
                        self.agent_banner_hovered = inside;
                        AgentBannerPointerRouting::ConsumeLocally
                    }
                } else if buttons_down {
                    // External drag started on the remote stream crossing over the banner:
                    // never steal it mid-drag so the remote game never gets stuck buttons.
                    if std::mem::take(&mut self.agent_banner_hovered) {
                        AgentBannerPointerRouting::PassToStreamAndClearHover
                    } else {
                        AgentBannerPointerRouting::PassToStream
                    }
                } else if inside {
                    self.agent_banner_hovered = true;
                    AgentBannerPointerRouting::ConsumeLocally
                } else if std::mem::take(&mut self.agent_banner_hovered) {
                    AgentBannerPointerRouting::PassToStreamAndClearHover
                } else {
                    AgentBannerPointerRouting::PassToStream
                }
            }
            AgentBannerMouseEvent::Wheel { pos } => {
                let inside = rect.contains(pos);
                if inside || self.agent_banner_pointer_active {
                    self.agent_banner_hovered = inside;
                    AgentBannerPointerRouting::ConsumeLocally
                } else if std::mem::take(&mut self.agent_banner_hovered) {
                    AgentBannerPointerRouting::PassToStreamAndClearHover
                } else {
                    AgentBannerPointerRouting::PassToStream
                }
            }
        }
    }
}

/// Whether a stream with `settings` goes on video planes, drawing straight to the display
/// (`kms_scanout::planned`).
#[cfg(target_os = "linux")]
pub(crate) fn kms_planned(settings: &config::Settings, renderer: *mut SDL_Renderer) -> bool {
    stream::kms_scanout::planned(settings, &sdl::renderer_name(renderer)).is_ok()
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn kms_planned(_settings: &config::Settings, _renderer: *mut SDL_Renderer) -> bool {
    false
}

/// Whether the display Nightjar draws straight to takes HDR10 (`kms_scanout::display_hdr`).
#[cfg(target_os = "linux")]
pub(crate) fn kms_display_hdr(window: *mut SDL_Window) -> bool {
    match stream::kms_scanout::display_hdr(window) {
        Ok(()) => true,
        Err(why) => {
            eprintln!("nightjar: kms: no HDR on video planes: {why}");
            false
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn kms_display_hdr(_window: *mut SDL_Window) -> bool {
    false
}

/// Loads stream-overlay fonts while preserving every non-Latin fallback script already active in
/// `ctx` (from the launcher) and unioning any scripts present in `app_name` / `host_name` so
/// entering or leaving a stream never wipes fallback fonts or rebuilds the font atlas.
#[cfg(test)]
pub(crate) fn ensure_overlay_fonts(
    ctx: &egui::Context,
    lang: strings::Lang,
    app_name: &str,
    host_name: &str,
) {
    let mut scripts = theme::ScriptSet::current(ctx);
    scripts.merge(theme::ScriptSet::from_text(app_name));
    scripts.merge(theme::ScriptSet::from_text(host_name));
    theme::fonts_for_scripts(ctx, lang, scripts);
}

pub(crate) fn draw_overlay(
    gui: &mut Gui,
    window: *mut SDL_Window,
    renderer: *mut SDL_Renderer,
    s: &mut Streaming,
    overlay: &mut StreamOverlay,
    pads: &mut Gamepads,
    shortcuts: &mut shortcuts::Shortcuts,
) -> bool {
    // Glass holds nothing while a stream plays, and draws no live blur over its video.
    gui.set_over_video(true);
    let mut shortcuts_changed = false;
    // While the game is paused on the PC, its line shows where a toast does.
    let toast = s
        .toast
        .as_ref()
        .map(|(t, _)| t.clone())
        .or_else(|| s.quick_suspend.banner().map(str::to_owned));
    let input_only = s.facts.role == nightjar_core::http::AppRole::InputOnly;
    let small_stream = s.small_stream_input_only();
    let mic_only = s.mic_only();
    if !s.menu_visible && overlay.menu_was_visible {
        s.settle_bitrate_slider(
            nightjar_desktop_ui::stream_overlay_widgets::take_pending_bitrate_slider(&gui.ctx),
        );
    }
    if s.menu_visible || !s.is_focused() {
        let mut released = Vec::new();
        overlay.pc_keyboard.release_modifiers(&mut released);
        if !released.is_empty() {
            let keys: Vec<(u16, bool, u8, u8)> = released
                .iter()
                .map(|ev| (ev.vk, ev.down, ev.modifiers, ev.flags))
                .collect();
            s.send_pc_keys(&keys);
        }
    }
    let curtain = s.curtain_view();
    let osc_visible = cfg!(target_os = "ios")
        && s.onscreen_pad_shown(pads)
        && !s.menu_visible
        && curtain.is_none()
        && !mic_only
        && !overlay.osc_editor.active
        && !overlay.pc_keyboard.visible;
    if s.mobile.osc_was_active && !osc_visible {
        s.release_virtual_pad(pads);
    }
    s.mobile.osc_was_active = osc_visible;
    let floating_orb_shown = !overlay.osc_editor.active
        && !overlay.pc_keyboard.visible
        && ui::stream_hud::floating_button_visible_for(
            cfg!(target_os = "ios"),
            s.floating_button_enabled(),
            s.is_captured_relative(),
            s.is_focused(),
            s.menu_visible,
            curtain.is_some(),
            mic_only,
        );
    if !floating_orb_shown {
        overlay.floating_orb.dragging = false;
        overlay.floating_orb.last_rect = None;
        overlay.floating_orb_finger = None;
    }
    let agent_banner_shown = overlay.agent_banner_visible();
    if !agent_banner_shown {
        overlay.agent_banner_rect = None;
        if overlay.clear_agent_banner_hover() {
            gui.pointer_gone();
        }
    }
    s.set_interactive_hud_visible(overlay.pc_keyboard.visible, agent_banner_shown);
    let has_sw_fallback = s.decoder_fallback_notice().is_some();
    if !s.overlay_visible
        && toast.is_none()
        && !has_sw_fallback
        && !input_only
        && !s.menu_visible
        && curtain.is_none()
        && !mic_only
        && !floating_orb_shown
        && !osc_visible
        && !overlay.osc_editor.active
        && !overlay.pc_keyboard.visible
        && !agent_banner_shown
    {
        if std::mem::take(&mut overlay.menu_was_visible) {
            gui.platform(window, &egui::PlatformOutput::default());
        }
        if std::mem::take(&mut overlay.open_soft_keyboard) {
            s.open_screen_keyboard(window);
        }
        s.kms_overlay_hidden();
        return false;
    }
    if s.menu_visible {
        // The Control Center's rows name their keys only with a keyboard in hand, as the launcher's.
        nightjar_desktop_ui::menu_style::set_keys_named(&gui.ctx, overlay.input.names_keys());
        // The tiles' buttons as the controllers in hand label them, none without one.
        nightjar_desktop_ui::stream_menu::set_pad_style(
            &gui.ctx,
            (pads.connected_count() > 0)
                .then(|| glyphs::Style::of_brands(pads.pads.iter().map(gamepad::Pad::brand))),
        );
    }
    // A stream started from the command line never drew the launcher, which loads these too.
    overlay.ensure_fonts(
        &gui.ctx,
        strings::current(),
        &s.facts.app_name,
        &s.facts.host_name,
    );
    let zoom_key = (
        s.menu_visible,
        overlay.ui_zoom,
        overlay.control_center_scale,
    );
    if std::mem::take(&mut overlay.zoom_dirty) || overlay.zoom_key != Some(zoom_key) {
        let zoom = gui.follow_overlay_zoom(
            window,
            s.menu_visible,
            overlay.ui_zoom,
            overlay.control_center_scale,
        );
        overlay.zoom_key = Some(zoom_key);
        overlay.cached_zoom_factor = Some(zoom);
        s.mobile.ui_zoom_factor = zoom.max(0.1);
    } else if let Some(zoom) = overlay.cached_zoom_factor {
        s.mobile.ui_zoom_factor = zoom.max(0.1);
    }
    let mobile_ctx = if cfg!(any(target_os = "ios", target_os = "tvos")) {
        let zoom = overlay
            .cached_zoom_factor
            .unwrap_or_else(|| gui.ctx.zoom_factor());
        startup::mobile_context_with_info(window, zoom, overlay.cached_ios_info)
    } else {
        ui::safe_area::MobileContext::default()
    };
    // iPhone Duo: folding changes the screen's insets a moment after its size, and takes the focus
    // for a moment, which hides the orb and forgets its place. Neither shows in the digest: without
    // a pass of its own the orb was painted again from before, and its taps went to the PC.
    let duo_moved = mobile_ctx.duo.is_some()
        && (overlay.mobile_context_set != Some(mobile_ctx)
            || overlay.floating_orb.lost_its_place(floating_orb_shown));
    if overlay.mobile_context_set != Some(mobile_ctx) {
        ui::safe_area::set_mobile_context(&gui.ctx, mobile_ctx);
        overlay.mobile_context_set = Some(mobile_ctx);
    }
    let mode = s.overlay_mode;
    // iPhone Duo's outer screen has its camera in a corner; other devices keep the overlay's place.
    let clear_of = if ios_bridge::known_foldable() {
        mobile_ctx.safe
    } else {
        ui::safe_area::SafeAreaInsets::ZERO
    };
    let (anchor, offset) = overlay_anchor(s.overlay_corner, clear_of);
    let visible = s.overlay_visible;
    let _ = overlay.formatted_title(&s.facts.app_name, &s.facts.host_name);
    // Screen readers get the menu, PC keyboard, and Remote Input screen, not every stats frame.
    gui.set_readable(s.menu_visible || input_only || overlay.pc_keyboard.visible);
    // The menu and the screens that take input always run egui. The overlay repaints the shapes it
    // drew while what it shows is unchanged: its lines change once a second, not every present.
    let live = s.menu_visible
        || mic_only
        || input_only
        || curtain.is_some()
        || overlay.floating_orb.dragging
        || overlay.osc_editor.active
        || overlay.pc_keyboard.visible
        || agent_banner_shown;
    let compact_device_line = (s.overlay_visible
        && mode == config::OverlayMode::Compact
        && s.compact_overlay_device_info()
        && !s.overlay.compact.text.is_empty())
    .then(|| compact_with_device_info(s));
    let digest = overlay_digest(
        s,
        mode,
        live,
        overlay.cached_title_str(),
        toast.as_deref(),
        gui.surface(window, renderer),
        compact_device_line.as_ref(),
        floating_orb_shown,
        (overlay.floating_orb.norm_x, overlay.floating_orb.norm_y),
        osc_visible,
        overlay.agent_hud.as_ref(),
        overlay.agent_feed_open,
    );
    if !gui::overlay_must_run(
        gui.overlay_shown(),
        digest,
        live || duo_moved,
        gui.input_pending(),
        gui.animating(),
    ) {
        if std::mem::take(&mut overlay.menu_was_visible) {
            gui.platform(window, &egui::PlatformOutput::default());
        }
        if !s.kms_overlay_keeps_frame() {
            s.kms_clear_overlay_canvas();
            gui.overlay_repaint(renderer);
            s.kms_overlay_drawn(gui.overlay_bounds());
        }
        return false;
    }
    let title = overlay.cached_title_str().to_owned();
    let output = gui.run(window, renderer, |ui| {
        let ctx = ui.ctx().clone();
        // The curtain in the root layer, opaque over the picture; the menu and the toasts draw over it.
        if let Some(view) = &curtain {
            let go_hint = overlay.input.go(pads.swap_face_buttons);
            let cancel_hint = overlay.input.back(pads.swap_face_buttons);
            let scene = ui::launch_curtain::Scene {
                game: &s.facts.app_name,
                pc: &s.facts.host_name,
                host_id: s.host_id,
                app_id: s.app().id,
                art: overlay.curtain_art.as_ref(),
                view,
                go_hint: &go_hint,
                cancel_hint: &cancel_hint,
            };
            match ui::launch_curtain::show(ui, &scene) {
                Some(ui::launch_curtain::Pressed::ShowScreen) => s.curtain_show_screen(pads),
                Some(ui::launch_curtain::Pressed::Cancel) => s.curtain_cancel(),
                None => {}
            }
        }
        // The prompts of a stream without a picture stand on the HUD's surface, as the statistics do.
        if mic_only {
            ui::stream_hud::prompt(&ctx, "mic-only", |ui| {
                ui::stream_hud::heading(
                    ui,
                    tr(mic_only_title(
                        s.microphone_muted,
                        s.microphone_unavailable,
                        s.microphone_busy(),
                    )),
                );
                ui::stream_hud::line(ui, &s.facts.host_name);
                ui.horizontal(|ui| {
                    // Unmuting also tries an unavailable microphone again.
                    let mute = if s.microphone_muted {
                        tr("Unmute")
                    } else {
                        tr("Mute")
                    };
                    if ui.button(mute).clicked() {
                        let muted = !s.microphone_muted;
                        s.mute_microphone(muted, pads);
                        s.needs_redraw = true;
                    }
                    if ui.button(tr("Stop")).clicked() {
                        s.exit = Some(Exit::User);
                    }
                });
            });
        } else if input_only {
            ui::stream_hud::prompt(&ctx, "input-only", |ui| {
                ui::stream_hud::heading(ui, tr("Remote Input connected"));
                ui::stream_hud::line(ui, &title);
                ui::stream_hud::line(ui, tr("Keyboard, mouse and controllers control the PC."));
                if let Some(keys) = shortcuts::chord_for(Scope::Stream, Action::Disconnect) {
                    ui::stream_hud::line(ui, &trf("{} disconnects", &[&keys.text()]));
                }
                if small_stream {
                    let mbps = format!(
                        "{:.1}",
                        f64::from(nightjar_policy::launch::estimated_kbps()) / 1000.0
                    );
                    ui::stream_hud::line(
                        ui,
                        &trf(
                            "The PC still streams small video (about {} Mbit/s); it isn’t shown.",
                            &[&mbps],
                        ),
                    );
                }
            });
        }
        if s.menu_visible && overlay.session_page.is_some() {
            // The page stands in the Control Center's frame, as a page a card opened does.
            let lines = page_hosts::connection_lines(s, &overlay.session_link);
            let hints = overlay.hints;
            let mut outcome = session_ui::Outcome::Stay;
            if let Some(mut page) = overlay.session_page.take() {
                control_center::show_page(
                    &ctx,
                    s,
                    overlay,
                    pads,
                    shortcuts.data.len(),
                    tr("Session and graphics"),
                    &title,
                    |ui| {
                        outcome = session_ui::show(ui, &mut page, &lines, hints);
                    },
                );
                overlay.session_page = Some(page);
            }
            match outcome {
                session_ui::Outcome::Stay => {}
                session_ui::Outcome::Resume => s.toggle_menu(window, pads),
                session_ui::Outcome::HostMenu => page_hosts::open_host_menu(s, window, pads),
                session_ui::Outcome::Back => {
                    overlay.close_session_page(s);
                    // Back on the module's page, the card that opened this one has the focus again.
                    overlay.menu.center.restore_focus(&ctx);
                }
                session_ui::Outcome::Disconnect | session_ui::Outcome::Leave => {
                    s.exit = Some(Exit::User)
                }
            }
        }
        if s.menu_visible && overlay.session_page.is_none() && s.shortcut_sheet.is_some() {
            let from_menu = s.shortcut_sheet == Some(stream::Sheet::FromMenu);
            let style = glyphs::Style::of_brands(pads.pads.iter().map(gamepad::Pad::brand));
            let offered = s.controller_mouse_offered(pads);
            let (quit, menu, back_opens) =
                (pads.quit_combo(), pads.menu_combo(), pads.back_opens_menu());
            let mut back = false;
            control_center::show_page(
                &ctx,
                s,
                overlay,
                pads,
                shortcuts.data.len(),
                tr("Shortcuts & help"),
                &title,
                |ui| {
                    back = menu_style::sheet(ui, style, quit, menu, back_opens, offered, from_menu);
                },
            );
            if back {
                s.close_shortcut_sheet(window, pads);
                if from_menu {
                    overlay.menu.center.restore_focus(&ctx);
                }
            }
        } else if s.menu_visible && overlay.session_page.is_none() {
            let renderer_name = sdl::renderer_name(renderer);
            shortcuts_changed |= control_center::show(
                &ctx,
                window,
                &renderer_name,
                s,
                overlay,
                pads,
                shortcuts,
                &title,
            );
        } else if overlay.menu_was_visible {
            s.settle_bitrate_slider(
                nightjar_desktop_ui::stream_overlay_widgets::take_pending_bitrate_slider(&ctx),
            );
        }
        // The HUD: shapes on `SURFACE_HUD_*`, no blur and no shadow, under the Control Center.
        if visible {
            let stats = if mode == config::OverlayMode::Micro {
                let line = &s.overlay.micro;
                ui::stream_hud::Stats::Micro {
                    mark: line.health.glyph(),
                    health: stream::overlay::health_rgb(line.health),
                    text: &line.text,
                    notice: s.overlay.notice.as_deref(),
                }
            } else if mode == config::OverlayMode::Compact {
                let line = compact_device_line.as_ref().unwrap_or(&s.overlay.compact);
                ui::stream_hud::Stats::Compact {
                    mark: line.health.glyph(),
                    health: stream::overlay::health_rgb(line.health),
                    text: &line.text,
                    notice: s.overlay.notice.as_deref(),
                }
            } else {
                ui::stream_hud::Stats::Lines {
                    title: &title,
                    lines: s.overlay.lines(mode),
                }
            };
            let (panel, text) = (
                nightjar_policy::overlay::panel_alpha(s.overlay_opacity),
                nightjar_policy::overlay::text_alpha(s.overlay_opacity),
            );
            // iPhone Duo standing half open: off the picture too, in the middle under the menu button.
            let pane = ui::safe_area::duo(&ctx).and_then(|duo| duo.lower_pane(ctx.content_rect()));
            let (anchor, offset) = pane.map_or((anchor, offset), |pane| {
                (
                    egui::Align2::CENTER_TOP,
                    egui::vec2(0.0, pane.top() + ui::stream_hud::LOWER_PANE_STATS),
                )
            });
            ui::stream_hud::stats_at(&ctx, anchor, offset, stats, panel, text);
        }
        if let Some(text) = &toast {
            ui::stream_hud::toast(&ctx, text);
        }
        if !s.menu_visible
            && let Some(notice) = s.decoder_fallback_notice()
        {
            ui::stream_hud::sw_decode_badge(&ctx, notice);
        }
        if let Some(hud) = &overlay.agent_hud {
            let (action, rect) = ui::stream_hud::agent_banner_with_rect(
                &ctx,
                hud,
                &mut overlay.agent_feed_open,
                12.0,
            );
            overlay.agent_banner_rect = rect;
            if let Some(action) = action {
                overlay.pending_agent_action = Some(action);
            }
        } else {
            overlay.agent_banner_rect = None;
        }
        if osc_visible || overlay.osc_editor.active {
            let screen = ctx.content_rect();
            let safe = ui::safe_area::safe_area(&ctx);
            // iPhone Duo standing half open: below the fold, off the picture, where touches look
            // for them too (`MobileRuntime::controls_pane`).
            let pane = ui::safe_area::duo(&ctx).and_then(|duo| duo.lower_pane(screen));
            let usable = safe.inset_rect(screen);
            let usable = pane.map_or(usable, |pane| usable.intersect(pane));
            let bounds = nightjar_policy::onscreen_pad::PadBounds {
                x: usable.left(),
                y: usable.top(),
                w: usable.width().max(1.0),
                h: usable.height().max(1.0),
            };
            let portrait = screen.height() > screen.width() && pane.is_none();
            let global_scale = (s.settings.osc_scale.clamp(60, 160) as f32) / 100.0;
            let face_style = match s.settings.emulated_controller.as_str() {
                "ps4" | "ps5" | "playstation" => ui::onscreen_pad::FaceGlyphStyle::PlayStation,
                "nintendo" | "switch" => ui::onscreen_pad::FaceGlyphStyle::Nintendo,
                _ => ui::onscreen_pad::FaceGlyphStyle::Xbox,
            };
            if overlay.osc_editor.active {
                let layout = s.mobile.active_layout_mut(portrait);
                match ui::onscreen_pad::draw_editor(
                    &ctx,
                    bounds,
                    layout,
                    global_scale,
                    s.settings.osc_opacity,
                    face_style,
                    s.settings.swap_face_buttons,
                    &mut overlay.osc_editor,
                ) {
                    ui::onscreen_pad::EditorAction::Changed => {
                        overlay.osc_layout_dirty = true;
                    }
                    ui::onscreen_pad::EditorAction::Reset => {
                        *layout = if portrait {
                            nightjar_policy::onscreen_pad::PadLayout::default_portrait()
                        } else {
                            nightjar_policy::onscreen_pad::PadLayout::default_landscape()
                        };
                        overlay.osc_layout_dirty = true;
                    }
                    ui::onscreen_pad::EditorAction::Done => {
                        overlay.osc_layout_dirty = true;
                        s.needs_redraw = true;
                    }
                    ui::onscreen_pad::EditorAction::None => {}
                }
            } else {
                let layout = s.mobile.active_layout(portrait);
                if let Some(pane) = pane {
                    ui::onscreen_pad::draw_deck(&ctx, pane);
                }
                ui::onscreen_pad::draw_overlay(
                    &ctx,
                    bounds,
                    layout,
                    &s.mobile.pad_runtime,
                    s.settings.osc_opacity,
                    global_scale,
                    s.settings.osc_only_l3_r3,
                    face_style,
                    s.settings.swap_face_buttons,
                );
            }
        }
        if overlay.pc_keyboard.visible && !s.menu_visible && curtain.is_none() {
            overlay.pc_keyboard.pad_style = match overlay.input {
                input_source::InputSource::Pad(style) => Some(style),
                _ => None,
            };
            overlay.pc_keyboard.swap_face_buttons = pads.swap_face_buttons;
            let events = ui::pc_keyboard::draw(&ctx, &mut overlay.pc_keyboard);
            if !events.is_empty() {
                let keys: Vec<(u16, bool, u8, u8)> = events
                    .iter()
                    .map(|ev| (ev.vk, ev.down, ev.modifiers, ev.flags))
                    .collect();
                s.send_pc_keys(&keys);
            }
        }
        if floating_orb_shown
            && ui::stream_hud::floating_orb(&ctx, &mut overlay.floating_orb)
                == ui::stream_hud::FloatingButtonAction::OpenControlCenter
        {
            overlay.floating_orb.reset_interaction();
            s.toggle_menu(window, pads);
        }
    });
    if (!floating_orb_shown && overlay.floating_orb.reset_interaction())
        || std::mem::take(&mut overlay.floating_orb.clear_hover_after_snap)
    {
        gui.pointer_gone();
        s.needs_redraw = true;
    }
    if s.menu_visible || overlay.menu_was_visible || overlay.pc_keyboard.visible {
        gui.platform(window, &output.platform_output);
    }
    if std::mem::take(&mut overlay.open_soft_keyboard) {
        s.open_screen_keyboard(window);
    }
    overlay.menu_was_visible = s.menu_visible;
    if s.kms_overlay_engaged() {
        // egui ran (input, layout and the pointer stay live), but the software canvas repaints
        // only when the shapes changed: an open, untouched menu keeps the plane's buffer.
        let keeps = s.kms_overlay_keeps_frame();
        if gui.overlay_paint_unchanged(renderer, output, digest, keeps, || {
            s.kms_clear_overlay_canvas()
        }) {
            s.kms_overlay_drawn(gui.overlay_bounds());
        }
    } else {
        s.kms_clear_overlay_canvas();
        gui.overlay_paint(renderer, output, digest);
        s.kms_overlay_drawn(gui.overlay_bounds());
    }
    shortcuts_changed
}

fn compact_with_device_info(s: &Streaming) -> stream::overlay::Compact {
    let clock = crate::startup::local_clock_hh_mm();
    s.overlay.compact.with_device_info(
        stream::overlay::battery_percent(),
        (!clock.is_empty()).then_some(clock.as_str()),
    )
}

/// Digests what the overlay pass draws: the stream's overlay state, the title and toast, the
/// language, the size and scale it draws at (`surface`) and whether a live screen is up. Equal
/// digests draw the same shapes, so `gui::overlay_must_run` can repaint them.
#[allow(clippy::too_many_arguments)]
fn overlay_digest(
    s: &Streaming,
    mode: config::OverlayMode,
    live: bool,
    title: &str,
    toast: Option<&str>,
    surface: ((i32, i32), f32),
    compact_line: Option<&stream::overlay::Compact>,
    floating_orb_shown: bool,
    floating_orb_pos: (f32, f32),
    osc_visible: bool,
    agent_hud: Option<&nightjar_core::http::native_api::mcp_ipc::AgentHudSnapshot>,
    agent_feed_open: bool,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    live.hash(&mut hasher);
    s.mobile.controls_pane.is_some().hash(&mut hasher);
    osc_visible.hash(&mut hasher);
    if osc_visible {
        let st = s.mobile.pad_runtime.state;
        st.buttons.hash(&mut hasher);
        st.left_trigger.hash(&mut hasher);
        st.right_trigger.hash(&mut hasher);
        st.left_stick_x.hash(&mut hasher);
        st.left_stick_y.hash(&mut hasher);
        st.right_stick_x.hash(&mut hasher);
        st.right_stick_y.hash(&mut hasher);
        s.settings.osc_opacity.hash(&mut hasher);
        s.settings.osc_scale.hash(&mut hasher);
        s.settings.osc_only_l3_r3.hash(&mut hasher);
    }
    floating_orb_shown.hash(&mut hasher);
    if floating_orb_shown {
        floating_orb_pos.0.to_bits().hash(&mut hasher);
        floating_orb_pos.1.to_bits().hash(&mut hasher);
    }
    std::mem::discriminant(&mode).hash(&mut hasher);
    std::mem::discriminant(&s.overlay_corner).hash(&mut hasher);
    s.overlay_visible.hash(&mut hasher);
    strings::current().hash(&mut hasher);
    surface.0.hash(&mut hasher);
    surface.1.to_bits().hash(&mut hasher);
    title.hash(&mut hasher);
    toast.hash(&mut hasher);
    for (key, value) in s.overlay.lines(mode) {
        key.hash(&mut hasher);
        value.hash(&mut hasher);
    }
    let compact = compact_line.unwrap_or(&s.overlay.compact);
    compact.text.hash(&mut hasher);
    std::mem::discriminant(&compact.health).hash(&mut hasher);
    s.overlay.micro.text.hash(&mut hasher);
    std::mem::discriminant(&s.overlay.micro.health).hash(&mut hasher);
    s.overlay_opacity.hash(&mut hasher);
    s.overlay.notice.hash(&mut hasher);
    s.decoder_fallback_notice().hash(&mut hasher);
    agent_feed_open.hash(&mut hasher);
    if let Some(hud) = agent_hud {
        hud.active.hash(&mut hasher);
        hud.paused.hash(&mut hasher);
        std::mem::discriminant(&hud.state).hash(&mut hasher);
        hud.takeover_hotkey.hash(&mut hasher);
        (hud.cooldown_remaining_ms / 100).hash(&mut hasher);
        hud.recent_actions.len().hash(&mut hasher);
        if let Some(last) = hud.recent_actions.last() {
            last.timestamp_ms.hash(&mut hasher);
            std::mem::discriminant(&last.outcome).hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Where the overlay sits: its corner, 16 points in from both edges and clear of a notch or a
/// corner camera (`safe`).
pub(crate) fn overlay_anchor(
    corner: config::OverlayCorner,
    safe: ui::safe_area::SafeAreaInsets,
) -> (egui::Align2, egui::Vec2) {
    use config::OverlayCorner;
    let (left, right) = (16.0 + safe.left, -16.0 - safe.right);
    let (top, bottom) = (16.0 + safe.top, -16.0 - safe.bottom);
    match corner {
        OverlayCorner::TopLeft => (egui::Align2::LEFT_TOP, egui::vec2(left, top)),
        OverlayCorner::TopRight => (egui::Align2::RIGHT_TOP, egui::vec2(right, top)),
        OverlayCorner::BottomLeft => (egui::Align2::LEFT_BOTTOM, egui::vec2(left, bottom)),
        OverlayCorner::BottomRight => (egui::Align2::RIGHT_BOTTOM, egui::vec2(right, bottom)),
    }
}

/// What a key or button does while the stream menu is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuStep {
    /// Not the menu's: egui or the controller navigation gets it.
    Pass,
    /// A held key's repeat of a toggle: holding it doesn't flip the menu open and shut.
    Swallow,
    ToggleSheet,
    CloseSessionPage,
    CloseSheet,
    /// Back from a page a tile opened to the grid.
    ClosePage,
    CloseMenu,
}

/// Escape, the pad's Back button, or the face button assigned to Back.
pub(super) fn menu_back(event: &SDL_Event, swap: bool) -> bool {
    // SAFETY: union members read by event type.
    unsafe {
        match SDL_EventType(event.r#type) {
            SDL_EVENT_KEY_DOWN => event.key.scancode == SDL_SCANCODE_ESCAPE,
            SDL_EVENT_GAMEPAD_BUTTON_DOWN => {
                let back = if swap {
                    SDL_GAMEPAD_BUTTON_SOUTH
                } else {
                    SDL_GAMEPAD_BUTTON_EAST
                };
                let button = SDL_GamepadButton(i32::from(event.gbutton.button));
                button == back || button == SDL_GAMEPAD_BUTTON_BACK
            }
            _ => false,
        }
    }
}

/// The step for a stream chord (`action`), Escape or B (`back`), with the menu's pages. Back acts
/// on what is drawn: the Session page first (the sheet never draws over it), then the sheet, then
/// a page a tile opened (`page`).
pub(crate) fn menu_step(
    action: Option<Action>,
    back: bool,
    repeat: bool,
    sheet: bool,
    session_page: bool,
    page: bool,
) -> MenuStep {
    let controls = action == Some(Action::StreamControls);
    if action != Some(Action::StreamShortcuts) && !back && !controls {
        return MenuStep::Pass;
    }
    if repeat {
        return MenuStep::Swallow;
    }
    if action == Some(Action::StreamShortcuts) {
        MenuStep::ToggleSheet
    } else if session_page {
        MenuStep::CloseSessionPage
    } else if back && sheet {
        MenuStep::CloseSheet
    } else if back && page {
        MenuStep::ClosePage
    } else {
        MenuStep::CloseMenu
    }
}

#[cfg(test)]
mod overlay_font_tests {
    use super::*;

    fn wait_for_scripts(ctx: &egui::Context, expected: theme::ScriptSet, mut poll: impl FnMut()) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            poll();
            if theme::ScriptSet::current(ctx) == expected {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for scripts {expected:?}, got {:?}",
                theme::ScriptSet::current(ctx)
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn ensure_overlay_fonts_preserves_loaded_scripts_and_unions_stream_title() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let initial = theme::ScriptSet::from_text("ゼルダの伝説");
        wait_for_scripts(&ctx, initial, || {
            theme::fonts_for_scripts(&ctx, strings::Lang::En, initial);
        });
        assert_eq!(theme::ScriptSet::current(&ctx), initial);

        // Entering an ASCII stream must synchronously keep the launcher's already-loaded
        // Japanese fallback scripts without resetting the font atlas.
        ensure_overlay_fonts(&ctx, strings::Lang::En, "Desktop", "Gaming PC");
        assert_eq!(
            theme::ScriptSet::current(&ctx),
            initial,
            "entering an ASCII stream must not wipe previously loaded non-Latin fallback scripts"
        );

        // Entering a stream whose title introduces another script unions it without dropping prior scripts.
        let mut expected = initial;
        expected.merge(theme::ScriptSet::from_text("Ведьмак"));
        let mut overlay = StreamOverlay::default();
        wait_for_scripts(&ctx, expected, || {
            overlay.ensure_fonts(&ctx, strings::Lang::En, "Ведьмак", "PC");
        });
        assert_eq!(theme::ScriptSet::current(&ctx), expected);

        // Once settled, repeat steady frames hit `fonts_settled` without touching `ctx`, while a
        // language switch invalidates `fonts_settled`.
        assert_eq!(overlay.fonts_settled, Some((strings::Lang::En, expected)));
        ctx.data_mut(|d| d.remove::<strings::Lang>(theme::fonts_key()));
        overlay.ensure_fonts(&ctx, strings::Lang::En, "Ведьмак", "PC");
        assert_eq!(
            ctx.data(|d| d.get_temp::<strings::Lang>(theme::fonts_key())),
            None,
            "settled cache hit must skip ctx font lookup/writes"
        );
        // Switching language invalidates the prior `(En, expected)` cache entry (entering the slow
        // path, updating `ctx` once loaded or leaving `fonts_settled` at `None` while pending).
        overlay.ensure_fonts(&ctx, strings::Lang::De, "Ведьмак", "PC");
        assert_ne!(
            overlay.fonts_settled,
            Some((strings::Lang::En, expected)),
            "switching language must invalidate previous settled-font cache"
        );
    }

    #[test]
    fn stream_overlay_caches_formatted_title() {
        let mut overlay = StreamOverlay::default();
        assert_eq!(overlay.formatted_title("Doom", "DeskPC"), "Doom · DeskPC");
        assert_eq!(overlay.formatted_title("Doom", "DeskPC"), "Doom · DeskPC");
        assert_eq!(overlay.formatted_title("Hades", "DeskPC"), "Hades · DeskPC");
        assert_eq!(
            overlay.formatted_title("Hades", "CouchPC"),
            "Hades · CouchPC"
        );
    }
}
