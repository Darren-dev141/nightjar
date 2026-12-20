//! A running stream: its start once connected, the second screen, its frames and events, and its end.

use super::*;

mod loop_times;
pub(crate) use loop_times::LoopTimes;
mod runtime;
pub(crate) use runtime::{PendingEnd, StreamDiskIo, TimerResolution};
use runtime::{REASON_WAIT, save_stream_settings};

impl App {
    pub(crate) fn begin_stream(
        &mut self,
        connecting: Connecting,
        session: nightjar_core::session::Session,
        facts: stream::Facts,
    ) {
        // Drop the previous stream's handle first: on macOS its observers must be gone
        // before the new ones install, or the old tokens are overwritten and lost.
        drop(self.session_lock.take());
        self.session_lock = Some(stream::session_lock::SessionLock::start());
        self.session_locked = false;
        self.lock_mic_was_muted = false;
        self.ui_feedback.suspend_for_stream();
        ui::feedback_hook::set_stream_active(&self.gui.ctx, true);
        self.overlay = StreamOverlay::default();
        // The Control Center's hints start with what started the stream.
        self.overlay.input = self.launcher.input_source;
        if let Some(auto) = self.autostream.as_mut() {
            auto.streaming_began();
        }
        if let Some(cli) = self.cli.as_mut() {
            cli.streaming_began();
        }
        let settings = connecting.settings.clone();
        self.pads.configure(&settings);
        let display = display_of(self.window);
        let pacing = connecting.pacing;
        eprintln!(
            "nightjar: streaming {}x{}@{} {} at {} kbps, pacing {:?}",
            facts.width,
            facts.height,
            facts.fps,
            stream::codec_name(facts.format),
            facts.bitrate_kbps,
            pacing
        );
        // Without V-Sync the GPU renderer tears where it can (`prefers_immediate`); the property
        // holds for the stream, so the VRR pacing's later interval changes follow it too.
        // Without V-Sync the GPU renderer tears where it can (`prefers_immediate`); the property
        // holds for the stream, so the VRR pacing's later interval changes follow it too.
        // A VRR stream with `vrr_tear_free = false` ("Fastest") presents `IMMEDIATE` on Wayland
        // unless `NIGHTJAR_WAYLAND_VRR_TEARING=0` overrides it (`wl_scanout::vrr_tearing`).
        #[cfg(target_os = "linux")]
        sdl::set_vrr_tearing(stream::wl_scanout::vrr_tearing(
            settings.vrr_tear_free,
            stream::wl_scanout::env_on(stream::wl_scanout::VRR_TEARING_ENV),
        ));
        // "HDR brightness follows the desktop": an installed description follows it in place.
        #[cfg(target_os = "linux")]
        stream::wl_scanout::set_brightness(stream::wl_scanout::Brightness::of_setting(
            settings.hdr_desktop_brightness,
        ));
        // The stream draws at 1.0: the launcher's white scale is the launcher's alone.
        #[cfg(target_os = "linux")]
        sdl::launcher_white(self.renderer, false);
        #[cfg(target_os = "linux")]
        sdl::prefer_immediate(
            self.renderer,
            stream::present::prefers_immediate(
                connecting.vrr(),
                sdl::video_driver() == "wayland",
                handheld::gamescope(),
            ),
        );
        // SAFETY: window and renderer calls on the main thread.
        self.set_render_vsync(stream::present::sync_interval(
            pacing,
            stream::present::VrrSync::Off,
        ));
        unsafe {
            #[cfg(target_os = "linux")]
            eprintln!(
                "nightjar: present mode {}",
                sdl::present_mode_name(sdl::present_mode(self.renderer))
            );
            let wanted = if facts.role == nightjar_core::http::AppRole::InputOnly {
                WindowMode::Windowed
            } else {
                settings.window_mode
            };
            match stream_window_mode(wanted, handheld::gamescope(), kms::active()) {
                WindowMode::Fullscreen => {
                    let id = SDL_GetDisplayForWindow(self.window);
                    let refresh_hz =
                        fullscreen_refresh_hz(connecting.vrr(), &mode_refresh_rates(id), facts.fps);
                    sdl::enter_exclusive_fullscreen(
                        self.window,
                        facts.width,
                        facts.height,
                        refresh_hz,
                    );
                }
                // Own Space is SDL's fullscreen on the desktop's mode, as Borderless: whether that
                // goes to a Space was decided at start (`sdl::fullscreen_spaces`).
                WindowMode::Borderless | WindowMode::Space => {
                    sdl::set_window_fullscreen(self.window, true);
                }
                // The launcher may be fullscreen from its Window setting: a windowed stream
                // leaves it (not under gamescope, where there is no desktop to be on).
                WindowMode::Windowed if !handheld::fills_screen() => {
                    sdl::set_window_fullscreen(self.window, false);
                }
                WindowMode::Windowed => {}
            }
            sdl::sync_window(self.window);
        }
        self.remember_recent(&connecting);
        // A stream with full chroma: what its PC offered is kept for the next launch there.
        let outcome = session.outcome();
        let (packed, describe_modes) = (
            outcome.config.experimental_packed_444,
            outcome.host_packed444_modes,
        );
        if let Some(host) = self.hosts.get_mut(connecting.host_id)
            && full_chroma::started(&mut host.record, packed, describe_modes)
        {
            self.save_hosts();
        }
        // A bitrate the player set before a reconnect keeps automatic bitrate off, as it was.
        let manual_bitrate = connecting.plan().bitrate_before_manual.is_some();
        let mut streaming = Streaming::new(connecting, session, facts, display);
        self.overlay.disconnect_quits = self.disconnect_quits(&streaming);
        // Load custom mobile virtual pad layouts if saved in the config folder.
        let osc_land_path = self.store.dir().join("osc_layout_landscape.json");
        if let Ok(bytes) = std::fs::read(&osc_land_path)
            && let Ok(layout) = serde_json::from_slice(&bytes)
        {
            streaming.mobile.pad_layout_landscape = layout;
        }
        let osc_port_path = self.store.dir().join("osc_layout_portrait.json");
        if let Ok(bytes) = std::fs::read(&osc_port_path)
            && let Ok(layout) = serde_json::from_slice(&bytes)
        {
            streaming.mobile.pad_layout_portrait = layout;
        }
        #[cfg(any(target_os = "ios", target_os = "tvos"))]
        {
            let ui_win = ios_bridge::uikit_window(self.window);
            #[cfg(target_os = "ios")]
            if let Some(size) = startup::ios_phone_panel(self.window) {
                streaming.set_panel_size(size);
            }
            let with_mic = settings.microphone
                && !streaming.microphone_muted
                && streaming.facts.role != nightjar_core::http::AppRole::RemoteMonitor
                && streaming.session.microphone_available();
            ios_bridge::configure_audio_session(with_mic, settings.mic_allow_bluetooth);
            streaming.mobile.ios_audio_mic_state = Some((with_mic, settings.mic_allow_bluetooth));
            ios_bridge::request_orientation(ui_win, settings.stream_orientation);
            if settings.hdr && settings.hdr_max_brightness {
                ios_bridge::set_hdr_brightness(ui_win, true);
            }
            if settings.gamepad_motion_fallback && settings.controller_motion {
                ios_bridge::set_device_motion_enabled(true);
            }
            ios_bridge::install_pencil_interaction(ui_win);
        }
        // Before automatic bitrate is turned on below. Another PC's off is not this stream's to wait
        // for: it stays for the app's end.
        if let Some(at) = self
            .abr_stops
            .iter()
            .position(|(host, _)| *host == streaming.host_id)
        {
            streaming.follow_abr_stop(Some(self.abr_stops.swap_remove(at).1));
        }
        streaming.watch_microphone_busy(self.waker.clone());
        self.pads.prepare_audio(
            settings.controllers
                && settings.controller_audio
                && streaming.facts.role != nightjar_core::http::AppRole::RemoteMonitor,
        );
        if !self.is_renderer_lost() {
            streaming.display_changed(self.renderer);
        }
        // iPhone Duo: learn now, while the stream may start on the inner screen whose fold
        // marks the phone, that a later close is a move to the other screen.
        #[cfg(target_os = "ios")]
        let _ = ios_bridge::is_foldable(ios_bridge::uikit_window(self.window));
        if stream::own_lowering_at_start(
            manual_bitrate,
            settings.lower_bitrate.keeps(),
            settings.lower_bitrate.busy_controller(),
            streaming.quality_mode != config::QualityMode::Off,
            streaming.facts.link_notice,
        ) {
            streaming.enable_adaptive_bitrate(true);
        }
        if settings.controllers
            && streaming.facts.role != nightjar_core::http::AppRole::RemoteMonitor
        {
            self.pads.set_limit(streaming.facts.controller_limit);
            self.pads.prepare_sc26_announce();
            streaming.session.input(|q| self.pads.announce_all(q));
        }
        // SAFETY: a live window.
        let focused = unsafe { SDL_GetWindowFlags(self.window) & SDL_WINDOW_INPUT_FOCUS != 0 };
        // A stream that opens behind another window starts silent with Mute in background.
        streaming.audio_follows_focus(focused);
        // The launch curtain's buttons keep the pointer; the stream takes it as the curtain lifts.
        let curtain = streaming.curtain_down();
        if focused && !curtain {
            streaming.set_capture(self.window, true);
        } else {
            if !curtain {
                streaming.capture_on_focus();
            }
            // Ensure the OS cursor is visible whenever a stream starts uncaptured (curtain or unfocused).
            // SAFETY: main-thread SDL cursor call.
            unsafe { SDL_ShowCursor() };
            self.pointer.shown();
        }
        let (pyrowave, notices_changed) = match self.hosts.get_mut(streaming.host_id) {
            Some(host) => stream::pyrowave_notice(
                &mut host.record,
                settings.codec.is_pyrowave(),
                streaming.facts.pyrowave_fallback.as_deref(),
                streaming.facts.format,
            ),
            None => (None, false),
        };
        let (frame_warp, frame_warp_changed) = match self.hosts.get_mut(streaming.host_id) {
            Some(host) => stream::frame_warp_notice(
                &mut host.record,
                streaming.facts.frame_warp.is_some(),
                streaming.facts.frame_warp_refused,
            ),
            None => (None, false),
        };
        // Color lines once per PC per kind, like PyroWave above: a reconnect from this PC
        // does not repeat what its first stream already said.
        let (color, color_changed) = match self.hosts.get_mut(streaming.host_id) {
            Some(host) => stream::claimed_color_notice(
                &mut host.record,
                streaming.facts.color_notice.as_deref(),
                streaming.facts.format,
            ),
            None => (streaming.facts.color_notice.clone(), false),
        };
        if notices_changed || frame_warp_changed || color_changed {
            self.save_hosts();
        }
        let hdr_note = std::mem::take(&mut self.hdr_note).then(|| tr(HDR_OFF_NOTE));
        #[cfg(target_os = "linux")]
        let decoder_notes =
            self.linux_stream_start(&settings, pacing == stream::present::PacingMode::Vsync);
        #[cfg(not(target_os = "linux"))]
        let decoder_notes: Vec<String> = Vec::new();
        let packed_note = self.packed_note.take();
        let pyrowave_note = self.pyrowave_note.take();
        let steamos_vrr_overlay_note = if streaming.plan.vrr {
            self.steamos_vrr_overlay_note.take()
        } else {
            self.steamos_vrr_overlay_note = None;
            None
        };
        let dock_vrr_note = self.dock_vrr_note.take();
        let kms_notes = std::mem::take(&mut self.kms_notes);
        let notices: Vec<&str> = hdr_note
            .into_iter()
            .chain(kms_notes.iter().map(String::as_str))
            .chain(packed_note.as_deref())
            .chain(pyrowave_note.as_deref())
            .chain(steamos_vrr_overlay_note.as_deref())
            .chain(dock_vrr_note.as_deref())
            .chain(decoder_notes.iter().map(String::as_str))
            .chain(pyrowave.as_deref())
            .chain(streaming.facts.pyrowave_link.as_deref())
            .chain(streaming.facts.pyrowave_minimum.as_deref())
            .chain(streaming.facts.codec_fallback.as_deref())
            .chain(color.as_deref())
            .chain(streaming.facts.jumbo_fallback.as_deref())
            .chain(frame_warp.as_deref())
            .collect();
        let notices = notices.join("\n");
        let network = &self.launcher.network;
        let profiles = &self.launcher.profiles;
        let selected = profiles.selected(network.kind(&profiles.home_wifi));
        let warning = if network.error.is_some()
            && (profiles.automatic || profiles.mobile_limit_kbps > 0)
        {
            Some(tr(
                "Network details unavailable; automatic profiles and the mobile data limit could not be applied.",
            ))
        } else if selected.is_some_and(|id| !profiles.entries.iter().any(|p| p.id == id)) {
            Some(tr(
                "The selected profile is missing; main settings and PC/game overrides apply.",
            ))
        } else if profiles.automatic
            && profiles.home.is_some()
            && !profiles.home_wifi.is_empty()
            && network.wifi
            && network.ssid.is_none()
        {
            Some(tr("Wi-Fi name unavailable; using the other Wi-Fi profile."))
        } else {
            None
        };
        // Under gamescope the controller is the input; on an Apple TV the controller's combo is
        // named when a controller was the last thing pressed, and the remote's Play/Pause
        // (`stream::input`) when the remote was.
        let source = self.launcher.input_source;
        let pad = (handheld::gamescope()
            || (cfg!(target_os = "tvos") && matches!(source, input_source::InputSource::Pad(_))))
        .then(|| {
            let style =
                crate::glyphs::Style::of_brands(self.pads.pads.iter().map(gamepad::Pad::brand));
            // Start+Back as a PlayStation or Switch controller names them (Options+Share).
            let start_back = (style != crate::glyphs::Style::Xbox)
                .then(|| style.chord(&[style.start(), style.select()]));
            pad_menu_hint(
                self.pads.menu_combo(),
                self.pads.quit_combo(),
                start_back,
                |combo| style.quit_combo(combo),
            )
        })
        .flatten()
        .or_else(|| {
            (cfg!(target_os = "tvos") && source == input_source::InputSource::Remote)
                .then(|| tr("Play/Pause on the remote opens the Control Center").to_owned())
        });
        let toast = start_toast(
            warning,
            (!notices.is_empty()).then_some(notices.as_str()),
            pad,
            source.names_keys(),
        );
        if !toast.is_empty() {
            streaming.show_toast(toast);
        }
        // Controllers this PC has no player slot for: said below the start's own notice.
        if let Some(refused) = self.pads.refused_notice() {
            streaming.add_toast(refused);
        }
        // Controllers connected here while a settings layer has Controllers Off: said with the layer,
        // so a PC's or game's own Off is not mistaken for a controller the PC lost.
        if let Some(off) = streaming.controllers_off_notice(self.pads.connected_count()) {
            streaming.add_toast(off);
        }
        if let Some(notice) = self.pads.take_sc26_permission_notice() {
            streaming.add_toast(notice);
        }
        #[cfg(target_os = "windows")]
        if settings.controllers
            && streaming.facts.role != nightjar_core::http::AppRole::RemoteMonitor
            && self.pads.has_sc26()
            && gamepad::local_steam_running()
        {
            eprintln!(
                "nightjar: Steam is running on this PC alongside a Steam Controller; close Steam or disable its Desktop Layout to avoid double inputs"
            );
            streaming.add_toast(tr(
                "Steam is running on this PC alongside your Steam Controller, which can cause double inputs. Close Steam on this PC or turn off Steam’s Desktop Layout for this controller.",
            ));
        }
        // Leaving for Settings or triggering a host update would close Nightjar instead where the
        // stream's end closes it.
        let closes_app = self.cli.as_ref().is_some_and(|cli| cli.launch.quit_on_exit)
            || self.autostream.is_some();
        streaming.closes_app = closes_app;
        // Surface an available in-app host update on stream start and inside the Control Center
        // only when leaving the stream returns to the launcher (otherwise exiting kills the
        // background update worker).
        self.overlay.host_update_version = (!closes_app && !second_screen::this_process())
            .then(|| {
                self.hosts
                    .get(streaming.host_id)
                    .and_then(|h| h.ui_view().update_offer().map(str::to_owned))
            })
            .flatten();
        if let Some(version) = self.overlay.host_update_version.as_deref() {
            streaming.add_toast(trf(
                "Rubylight {} is available. Open the Control Center or the PC card to update.",
                &[&version],
            ));
        }
        // Straight to the display, the pictures go on a display plane from the first one.
        #[cfg(target_os = "linux")]
        {
            let wishes = stream::kms_scanout::Wishes {
                tearing: pacing != stream::present::PacingMode::Vsync,
                tear_free: settings.vrr_tear_free,
                vrr: settings.vrr,
                fps: streaming.facts.fps.max(1) as u32,
            };
            streaming.kms = stream::kms_scanout::Scanout::open(
                self.window,
                &sdl::renderer_name(self.renderer),
                &settings,
                wishes,
            );
        }
        self.loop_times = LoopTimes::default();
        self.streaming = Some((streaming, TimerResolution::begin()));
        self.start_second_screen(&settings);
    }

    /// Dual screen mode: a stream of a game, with a second monitor and a PC that keeps a second
    /// stream beside the first, starts the second screen's process (`second_screen`).
    fn start_second_screen(&mut self, settings: &config::Settings) {
        if !settings.dual_screen || second_screen::this_process() || self.second_screen.is_some() {
            return;
        }
        let Some((streaming, _)) = &self.streaming else {
            return;
        };
        if streaming.mic_only() || streaming.facts.role != nightjar_core::http::AppRole::Stream {
            return;
        }
        let Some(host) = self.hosts.get(streaming.host_id) else {
            return;
        };
        let target = if !host.info.as_ref().is_some_and(|i| {
            i.capabilities
                .has(nightjar_core::http::Feature::SecondScreen)
        }) {
            Err("this PC does not keep a second stream beside the first".to_owned())
        } else {
            // SAFETY: a live window.
            let main = unsafe { SDL_GetDisplayForWindow(self.window) };
            let apps = match &host.apps {
                Apps::Loaded(apps) => apps.as_slice(),
                _ => &[],
            };
            // A joined game is another device's, which the PC does not report as running to this one.
            let joined = streaming.joined().then(|| streaming.app().id);
            let running = second_screen::joined_running(
                host.running_app().map(|id| {
                    (
                        id,
                        host.info
                            .as_ref()
                            .and_then(|i| i.current_game_uuid.as_deref()),
                    )
                }),
                joined,
            );
            second_screen::pick_display(&window_place::display_bounds(), main)
                .ok_or_else(|| "no second monitor".to_owned())
                .and_then(|point| {
                    let (pc, game) = second_screen::target(&host.record, streaming.app(), apps, running)?;
                    // This stream got past the PIN lock: the second screen's does not ask again.
                    let hand_over = match self.launcher.pin.as_ref().map(pin_ui::PinLock::hand_over) {
                        Some(Ok(Some(token))) => token,
                        Some(Ok(None)) | None => String::new(),
                        Some(Err(e)) => {
                            eprintln!("nightjar: dual screen: the PIN lock cannot be handed to the second screen ({e}); it asks for the PIN there");
                            String::new()
                        }
                    };
                    second_screen::Companion::start(&pc, &game, point, joined, &hand_over)
                        .map(|companion| (companion, pc, game, point))
                        .map_err(|e| format!("could not start: {e}"))
                })
        };
        match target {
            Ok((companion, pc, game, point)) => {
                eprintln!(
                    "nightjar: dual screen: the second screen streams {game} from {pc} on the monitor at {},{}",
                    point.0, point.1
                );
                self.second_screen = Some(companion);
            }
            Err(why) => {
                eprintln!("nightjar: dual screen: no second screen: {why}");
                if let Some((streaming, _)) = self.streaming.as_mut() {
                    streaming.show_toast(tr("The second screen could not be opened."));
                }
            }
        }
    }

    /// The second screen's process has ended or is ending: the PIN lock it was handed opens
    /// nothing any more.
    pub(crate) fn second_screen_gone(&self) {
        if let Some(pin) = &self.launcher.pin {
            pin.end_hand_over();
        }
    }

    /// The second screen ends with the first screen's stream, a reconnect aside, and a second
    /// screen that failed says so.
    pub(crate) fn second_screen_step(&mut self) {
        if self.streaming.is_none()
            && !self.attempts.is_connecting()
            && !self.has_pending_device_reconnect()
        {
            if let Some(companion) = self.second_screen.take() {
                companion.end();
                self.second_screen_gone();
            }
            return;
        }
        let Some(companion) = self.second_screen.as_mut() else {
            return;
        };
        let failed = match companion.exited() {
            None => return,
            Some(Ok(status)) if status.success() => {
                eprintln!("nightjar: dual screen: the second screen closed");
                false
            }
            Some(Ok(status)) => {
                eprintln!(
                    "nightjar: dual screen: the second screen failed ({status}); its log is in logs/second-screen"
                );
                true
            }
            Some(Err(e)) => {
                eprintln!("nightjar: dual screen: the second screen cannot be watched: {e}");
                true
            }
        };
        self.second_screen = None;
        self.second_screen_gone();
        if failed && let Some((streaming, _)) = self.streaming.as_mut() {
            streaming.show_toast(tr("The second screen could not be opened."));
        }
    }

    /// Use the same choice for the Control Center's warning and the actual
    /// disconnect. An explicit CLI choice wins over this game's saved preference.
    fn disconnect_quits(&self, streaming: &Streaming) -> bool {
        let host = streaming.host_id;
        let app = streaming.app();
        let given = self
            .cli
            .as_ref()
            .filter(|cli| cli.host == host)
            .and_then(|cli| cli.launch.options.quit_after);
        let chosen = streaming.quit_on_leave
            || given.unwrap_or_else(|| {
                self.hosts
                    .get(host)
                    .is_some_and(|h| h.record.quits_on_leave(&app.uuid, app.id))
            });
        nightjar_policy::launch::quits_on_leave(
            chosen,
            ui::policy_role(streaming.facts.role),
            true,
            second_screen::this_process(),
        )
    }

    pub(crate) fn end_stream(&mut self, exit: Exit) {
        // Before the overlay plane's renderer goes with the stream.
        self.gui_back_from_overlay();
        let Some((mut streaming, _timer)) = self.streaming.take() else {
            return;
        };
        self.overlay.disk_io.flush_and_join(
            &self.launcher.settings,
            &self.store,
            Some(&streaming),
            &self.waker,
        );
        if let Some(err) = self.overlay.disk_io.take_settings_error() {
            eprintln!("nightjar: saving settings failed: {err}");
            if first_save_failure(&mut self.save_failed_told) {
                self.launcher.notify(
                    tr("Changes could not be saved"),
                    save_failed_text(self.store.dir()),
                );
            }
        }
        // The lock watch belongs to the stream: stop it with the stream, so no
        // observer or poller outlives the stream it was started for.
        drop(self.session_lock.take());
        // Left for the controller editor: Settings opens at its section, and the game keeps running.
        let settings_after = streaming.settings_after.take();
        let install_host_update = std::mem::take(&mut self.overlay.install_host_update);
        self.overlay.host_update_version = None;
        let host = streaming.host_id;
        // The launcher didn't see the window move while the stream had it.
        self.gui.set_refresh(display_of(self.window).refresh_hz);
        self.refresh_hdr_display();
        self.open_play.left_by_player = matches!(exit, Exit::User | Exit::CloseWindow);
        let renderer_lost = self.note_stream_end_device(&exit, &mut streaming);
        // Microphone only has no video; it is going once connected.
        let reconnect = if matches!(exit, Exit::Reconnect)
            || exit.retryable(streaming.video_started() || streaming.mic_only())
        {
            // SAFETY: the window lives as long as the app.
            let away = unsafe {
                SDL_GetWindowFlags(self.window) & (SDL_WINDOW_MINIMIZED | SDL_WINDOW_HIDDEN) != 0
            };
            streaming.reconnect_plan(!matches!(exit, Exit::Reconnect), away)
        } else {
            None
        };
        // The stream doctor's report when it found something, unless the stream goes on.
        let health = streaming.health_summary().filter(|_| reconnect.is_none());
        eprintln!(
            "nightjar: stream ended ({})",
            match &exit {
                Exit::User => "left by the user".to_owned(),
                Exit::CloseWindow => "window closed".to_owned(),
                Exit::Reconnect => "reconnecting".to_owned(),
                Exit::NetworkReturned =>
                    "the network is back where the connection cannot carry on, reconnecting"
                        .to_owned(),
                Exit::RenderDeviceLost(m) => m.clone(),
                Exit::Terminated(code) => format!("host or transport error {code}"),
                Exit::Ended(None) => "ended by the PC".to_owned(),
                Exit::Ended(Some(m)) => m.clone(),
            }
        );
        // Quit on leave: only a leave the player asked for quits the game; a stream that is still
        // up when it ends that way was connected. The second screen's leave never does: the
        // game is the first screen's too.
        if let Some(section) = settings_after {
            self.launcher.open_settings_section(section);
        }
        if matches!(exit, Exit::User)
            && settings_after.is_none()
            && !install_host_update
            && self.disconnect_quits(&streaming)
        {
            let app = streaming.app();
            eprintln!(
                "nightjar: quitting {} on the PC, as chosen for leaving its stream",
                app.name
            );
            self.launcher
                .toast(trf("Quitting {} on the PC…", &[&app.name]));
            self.quitting_on_leave = Some((host, app.name.clone()));
            self.hosts.quit_app(host);
        }
        let streaming_app = streaming.app().id;
        // Settings → Advanced → Export latency CSV saves this file: the measurements of the last
        // stream, written once now.
        let csv = self
            .store
            .dir()
            .join("statistics")
            .join(stream::LATENCY_CSV);
        if let Err(e) = streaming.keep_latency_csv(&csv) {
            eprintln!("nightjar: latency CSV {}: {e}", csv.display());
        }
        // A reconnect of the same stream starts on the decoder this one leaves when its
        // parameters still hold and the render device is still alive: never keep a decoder on a
        // lost device.
        streaming.keep_decoder_for_reconnect(reconnect.is_some() && !renderer_lost);
        // Kept for the next stream, which turns the PC's automatic bitrate on only after it is off.
        let stopped_host = streaming.host_id;
        let closes_app = streaming.closes_app;
        self.overlay.floating_orb_finger = None;
        let mut released_pc_mods = Vec::new();
        self.overlay.pc_keyboard.close(&mut released_pc_mods);
        Self::send_pc_keyboard_events(&mut streaming, &released_pc_mods);
        if let Some(bridge) = self.mcp_bridge.as_mut() {
            let held = bridge.on_stream_end();
            streaming.release_agent_held(&held);
        }
        self.overlay.agent_hud = None;
        self.overlay.agent_banner_rect = None;
        let _ = self.overlay.reset_agent_banner_all();
        let (stop, teardown) = streaming.finish(self.window, &mut self.pads);
        self.ui_feedback.resume_after_stream();
        #[cfg(any(target_os = "ios", target_os = "tvos"))]
        {
            let ui_win = ios_bridge::uikit_window(self.window);
            ios_bridge::allow_turning(ui_win, true);
            ios_bridge::request_orientation(
                ui_win,
                nightjar_policy::touch_modes::StreamOrientation::Rotate,
            );
        }
        // A player who just left a stream, maybe with a controller, is still there.
        self.screen_awake.active(Instant::now());
        // The ones that reached their PC are done with; another PC's stays beside this one.
        self.abr_stops.retain(|(_, stop)| !stop.finished());
        self.abr_stops.extend(stop.map(|stop| (stopped_host, stop)));
        // The stream's cursor shows the pointer again on leaving.
        self.pointer.shown();
        // The launcher's window takes the Window setting again: a stream leaves the screen in its
        // own mode (an exclusive one with Fullscreen). The second screen's process ends with the
        // stream and keeps its windowed window.
        if second_screen::this_process() {
            // SAFETY: a window call on the main thread.
            unsafe {
                SDL_SetWindowFullscreen(self.window, false);
            }
        } else if restores_launcher_window_mode_on_exit(reconnect.is_some()) {
            self.apply_launcher_window_mode();
        }
        self.set_render_vsync(1);
        self.hosts.refresh_after_exit(host);
        if install_host_update && !closes_app && !second_screen::this_process() {
            self.hosts.install_update(host);
        }
        // A reconnect asks the PC itself before it launches.
        if reconnect.is_none() && self.running {
            self.hosts.read_stream_move(
                host,
                streaming_app,
                matches!(exit, Exit::User | Exit::CloseWindow),
            );
        }
        if let Some(plan) = reconnect {
            self.start_or_defer_reconnect(plan, teardown, renderer_lost);
        } else {
            self.push_teardown(teardown);
            // A failure the PC ended the stream on: the message waits for the poll just started,
            // which carries the PC's own words for it where it says them.
            let reason_poll = match exit {
                Exit::Terminated(code) if stream::host_ended_stream(code) => {
                    self.hosts.polling_seq(host)
                }
                _ => None,
            };
            let ended = match exit {
                Exit::CloseWindow => {
                    if !self.quit_requested && self.can_hide_to_tray() {
                        self.hide_to_tray();
                    } else {
                        self.running = false;
                    }
                    None
                }
                Exit::User | Exit::Reconnect | Exit::Ended(None) => None,
                Exit::Terminated(code) => stream::termination_text(code),
                // Not reconnecting after all (minimized since the network came back): the connection is lost.
                Exit::NetworkReturned => {
                    stream::termination_text(nightjar_core::session::error::FAILED)
                }
                Exit::RenderDeviceLost(message) | Exit::Ended(Some(message)) => Some(message),
            };
            match reason_poll {
                Some(seq) if self.running => {
                    self.pending_end = Some(PendingEnd {
                        host,
                        seq,
                        ended,
                        health,
                        until: Instant::now() + REASON_WAIT,
                    });
                }
                _ => {
                    if let Some((title, body)) =
                        stream::doctor::after_stream(ended, health).filter(|_| self.running)
                    {
                        self.launcher.message(title, body);
                    }
                }
            }
        }
        // egui forgets held modifiers from before the stream.
        self.gui.push(egui::Event::WindowFocused(true));
        self.launcher.refocus();
    }

    pub(crate) fn stream_frame(&mut self) {
        let turn_start = Instant::now();
        // A second screen that fails during the stream says so on it; the launcher's frames
        // only run again once the stream has ended.
        self.second_screen_step();
        let window = self.window;
        let renderer = self.renderer;
        #[cfg(any(target_os = "ios", target_os = "tvos"))]
        let ios_info = ios_bridge::display_info(ios_bridge::uikit_window(window));
        #[cfg(not(any(target_os = "ios", target_os = "tvos")))]
        let ios_info: Option<ios_bridge::DisplayInfo> = None;
        let display = startup::display_of_with_info(window, ios_info);
        self.overlay.cached_ios_info = ios_info;
        // The stream menu animates at most once per refresh.
        let menu_frame = Duration::from_secs_f32(1.0 / display.refresh_hz.max(30.0));
        let renderer_lost = self.is_renderer_lost()
            || self
                .streaming
                .as_ref()
                .is_some_and(|(s, _)| s.render_device_lost());
        let Some((streaming, _)) = self.streaming.as_mut() else {
            return;
        };
        #[cfg(any(target_os = "ios", target_os = "tvos"))]
        if let Some(info) = ios_info {
            let safe = nightjar_policy::panel_follow::Insets {
                top: info.safe_top.max(0.0),
                bottom: info.safe_bottom.max(0.0),
                left: info.safe_left.max(0.0),
                right: info.safe_right.max(0.0),
            };
            #[cfg(target_os = "ios")]
            if streaming.settings.hdr {
                startup::follow_headroom(window);
            }
            // iPhone Duo half open with the fold lying across the window (a stream in portrait):
            // the picture stands above the fold and the on-screen controls below it. With the
            // fold standing upright (a stream in landscape) the picture keeps the whole screen: a
            // half would show it at about a quarter of its size however little the phone is bent.
            let half_open = ios_bridge::known_foldable()
                .then(|| ios_bridge::fold_division(ios_bridge::uikit_window(window)))
                .flatten();
            if ios_bridge::known_foldable()
                && let Some(free) = streaming.mobile.turn_lock.for_stream(
                    streaming.settings.stream_orientation,
                    half_open.is_some(),
                    turn_start,
                )
            {
                eprintln!(
                    "nightjar: the stream {}",
                    if free {
                        "may turn upright"
                    } else {
                        "stays sideways"
                    }
                );
                ios_bridge::allow_turning(ios_bridge::uikit_window(window), free);
            }
            let fold = half_open.filter(|fold| fold.w > fold.h);
            let (insets, controls) = match fold {
                Some(fold) => {
                    let (mut w, mut h) = (0, 0);
                    // SAFETY: live SDL window on the main thread.
                    unsafe { SDL_GetWindowSize(window, &mut w, &mut h) };
                    let size = (w as f32, h as f32);
                    (
                        nightjar_policy::panel_follow::pane_above_fold(size, safe, fold)
                            .unwrap_or(safe),
                        nightjar_policy::panel_follow::pane_below_fold(size, safe, fold),
                    )
                }
                None => (safe, None),
            };
            let controls = controls.map(|pane| stream::mobile_runtime::SafeInsets {
                top: pane.top,
                bottom: pane.bottom,
                left: pane.left,
                right: pane.right,
            });
            if controls != streaming.mobile.controls_pane {
                // A posture change need not resize the window or deliver finger-up events.
                // Release the old controls and redraw even on a static desktop.
                if controls.is_some() != streaming.mobile.controls_pane.is_some() {
                    streaming.forget_fingers(&self.pads);
                }
                streaming.mobile.controls_pane = controls;
                streaming.mobile.last_video_rect = None;
                streaming.needs_redraw = true;
            }
            streaming
                .mobile
                .set_cached_safe_insets(stream::mobile_runtime::SafeInsets {
                    top: insets.top,
                    bottom: insets.bottom,
                    left: insets.left,
                    right: insets.right,
                });
        }
        // SAFETY: the window lives as long as the app.
        let away =
            unsafe { SDL_GetWindowFlags(window) & (SDL_WINDOW_MINIMIZED | SDL_WINDOW_HIDDEN) != 0 };
        let sc26_route_local =
            streaming.menu_visible || streaming.curtain_down() || self.overlay.pc_keyboard.visible;
        streaming.drain_notices(&mut self.pads, away, self.overlay.pc_keyboard.visible);
        // Session locked or unlocked since the last frame: mute and restore once, on
        // the edge — the microphone through `mute_microphone`, playback through the
        // background-mute path (`audio_follows_focus`), each restored as it was.
        let locked_now = stream::session_lock::is_locked();
        if locked_now != self.session_locked {
            self.session_locked = locked_now;
            if locked_now {
                self.lock_mic_was_muted = streaming.microphone_muted;
                streaming.mute_microphone(true, &mut self.pads);
            } else {
                let was_muted = self.lock_mic_was_muted;
                streaming.mute_microphone(was_muted, &mut self.pads);
            }
            // SAFETY: a live window.
            let focused = unsafe { SDL_GetWindowFlags(window) & SDL_WINDOW_INPUT_FOCUS != 0 };
            streaming.set_session_locked(locked_now, focused);
        }
        let sc26_events = self.pads.take_sc26_events();
        let sc26_opened_menu =
            !sc26_route_local && streaming.guide_menu_pending() && self.pads.has_sc26();
        if sc26_opened_menu {
            self.overlay.input =
                input_source::InputSource::Pad(nightjar_desktop_ui::glyphs::Style::Xbox);
        }
        if let Some(name) = streaming.open_guide_menu(window, &mut self.pads) {
            if !streaming.menu_visible {
                streaming.toggle_menu(window, &mut self.pads);
            }
            if streaming.menu_visible
                && self.overlay.menu.page == stream_menu::Page::Grid
                && self.overlay.session_page.is_none()
                && streaming.shortcut_sheet.is_none()
            {
                // Who waits to join is on the Control Center's Guests page.
                self.overlay.menu.center.select(
                    &self.gui.ctx,
                    nightjar_policy::control_center::Module::Guests,
                );
                streaming.needs_redraw = true;
            } else {
                streaming.show_toast(trf("{} wants to join your game", &[&name]));
            }
        }
        if !sc26_events.is_empty() {
            if self.overlay.pc_keyboard.visible && !streaming.menu_visible {
                self.dispatch_sc26_pc_keyboard_events(&sc26_events);
            } else {
                self.dispatch_sc26_stream_events(&sc26_events, sc26_route_local);
            }
        }
        let Some((streaming, _)) = self.streaming.as_mut() else {
            return;
        };
        streaming.follow_text_field(window);
        // SAFETY: SDL screen-keyboard query on the main thread.
        let has_os_osk = unsafe { SDL_HasScreenKeyboardSupport() };
        let kb_suppressed = streaming.menu_visible
            || streaming.curtain_down()
            || streaming.mic_only()
            || streaming.facts.role == nightjar_core::http::AppRole::RemoteMonitor;
        let kb_field_focused = streaming.text_field_focused();
        let kb_follow_enabled = streaming.settings.keyboard_follows_text_fields;
        let mut kb_released = Vec::new();
        let kb_action = self.overlay.pc_keyboard.sync_text_field(
            kb_field_focused,
            kb_follow_enabled,
            has_os_osk,
            kb_suppressed,
            &mut kb_released,
        );
        match kb_action {
            ui::pc_keyboard::TextFieldAction::AutoOpen => {
                self.open_pc_keyboard(true);
            }
            ui::pc_keyboard::TextFieldAction::AutoClose => {
                Self::send_pc_keyboard_events(streaming, &kb_released);
                self.stick_nav.clear();
                self.nav_repeat.clear();
                streaming.set_virtual_keyboard_open(window, false);
                streaming.needs_redraw = true;
            }
            ui::pc_keyboard::TextFieldAction::None => {}
        }
        let Some((streaming, _)) = self.streaming.as_mut() else {
            return;
        };
        streaming.follow_fullscreen(window);
        // Automatic mouse mode: the PC's cursor states the notices brought, with the window.
        streaming.follow_mouse(window);
        // Keep MCP agent banner cursor release aligned if automatic mouse mode switched between
        // absolute and relative modes while an agent approval/active banner is shown.
        streaming.set_agent_banner_capture_release(
            window,
            agent_banner_requires_capture_release(
                self.overlay.agent_hud.as_ref(),
                streaming.is_absolute(),
            ),
            self.overlay.agent_banner_requires_local_pointer(),
        );
        if self.overlay.pc_keyboard.visible && !streaming.menu_visible && streaming.is_captured() {
            streaming.set_capture(window, false);
        }
        streaming.keep_focus_on_duo(window);
        streaming.follow_curtain(window, &mut self.pads);
        #[cfg(windows)]
        streaming.follow_tab_chord(window);
        streaming.pump();
        streaming.follow_display(startup::duo_inner(display));
        if streaming.export_statistics {
            streaming.save_statistics(&self.store.dir().join("statistics"));
        }
        if std::mem::take(&mut streaming.export_problem_report) {
            let renderer_name = sdl::renderer_name(self.renderer);
            let diag = streaming.diagnostics_text(VERSION, &renderer_name);
            let header = format!(
                "Nightjar {VERSION} / {} {}\nRenderer {renderer_name} (decoder setting {:?})\n\
                Redacted logs, oldest line first; addresses, PC names, user folders, PINs and credentials are removed.\n\n\
                Stream & device diagnostics:\n{diag}",
                std::env::consts::OS,
                std::env::consts::ARCH,
                self.launcher.settings.decoder,
            );
            self.overlay
                .disk_io
                .request_problem_report(header, &self.waker);
        }
        let pad_active = super::controllers_allowed_for(
            streaming,
            self.window,
            self.launcher.settings.background_controllers,
        );
        self.poll_mcp_bridge_streaming();
        let Some((streaming, _)) = self.streaming.as_mut() else {
            return;
        };
        let direct_pad_us = streaming.direct_motion.last_pad_activity_us();
        // The launch curtain's ring turns as the menu animates; PC keyboard and MCP agent banner
        // also drive interactive local UI.
        let menu_visible = streaming.menu_visible
            || streaming.curtain_down()
            || self.overlay.pc_keyboard.visible
            || self.overlay.agent_banner_visible();
        let mcp_capture_waiting = self
            .mcp_bridge
            .as_ref()
            .is_some_and(mcp_bridge::McpBridge::has_pending_capture);
        let wait = if renderer_lost || streaming.exit.is_some() || mcp_capture_waiting {
            stream::Wait::Now
        } else {
            streaming.wait()
        };
        let pointer_dragging = self.gui.ctx.dragged_id().is_some();
        let wait = match wait {
            stream::Wait::For(d) => {
                let mut d = d;
                if self.pads.has_sc26() && (pad_active || menu_visible) {
                    d = d.min(Duration::from_millis(16));
                }
                if let Some(flush_in) = self
                    .overlay
                    .disk_io
                    .next_flush_in(Instant::now(), pointer_dragging)
                {
                    d = d.min(flush_in);
                }
                stream::Wait::For(d)
            }
            other => other,
        };
        let request = match wait {
            stream::Wait::Now => Duration::ZERO,
            stream::Wait::For(d) => d,
        };
        let before_events = Instant::now();
        self.wait_stream_events(wait, menu_frame, menu_visible, pad_active, direct_pad_us);
        let after_events = Instant::now();
        // Service due 250 Hz controller-mouse ticks immediately after event waiting, before any
        // presentation or render pass can delay packet transmission.
        if !self.overlay.pc_keyboard.visible
            && let Some((streaming, _)) = self.streaming.as_mut()
        {
            streaming.tick_controller_mouse(&mut self.pads);
        }
        // A held D-pad or stick steps the stream menu or PC keyboard again, as in the launcher.
        if self.streaming.as_ref().is_some_and(|(s, _)| s.menu_visible) {
            if self.repeat_navigation()
                && let Some((s, _)) = self.streaming.as_mut()
            {
                s.needs_redraw = true;
            }
        } else if self.overlay.pc_keyboard.visible {
            if self.repeat_pc_keyboard_navigation()
                && let Some((s, _)) = self.streaming.as_mut()
            {
                s.needs_redraw = true;
            }
        } else {
            self.nav_repeat.clear();
        }
        let renderer_lost = self.is_renderer_lost()
            || self
                .streaming
                .as_ref()
                .is_some_and(|(s, _)| s.render_device_lost());
        let Some((streaming, _)) = self.streaming.as_mut() else {
            return;
        };
        if renderer_lost && streaming.exit.is_none() {
            streaming.note_render_device_lost(crate::render_device::lost_reason().into());
        }
        // Never touch the renderer once the device was lost or the stream already decided to exit.
        if let Some(exit) = streaming.exit.take() {
            return self.finish_stream_exit(exit);
        }
        // Without a new picture (a still desktop, a paused game) the menu, PC keyboard, or agent
        // banner draws when egui asks.
        if (streaming.menu_visible
            || streaming.curtain_down()
            || self.overlay.pc_keyboard.visible
            || self.overlay.agent_banner_visible())
            && self
                .gui
                .repaint_in(menu_frame)
                .is_some_and(|wait| wait.is_zero())
        {
            streaming.needs_redraw = true;
        }
        streaming.pump_touchpad(window);
        streaming.tick_mobile(window, &mut self.pads);
        let gestures = std::mem::take(&mut streaming.mobile.pending_gestures);
        for gesture in gestures {
            use nightjar_policy::touch_modes::FingerTapAction;
            match gesture {
                FingerTapAction::None => {}
                FingerTapAction::ControlCenter => {
                    if let Some((streaming, _)) = self.streaming.as_mut() {
                        streaming.toggle_menu(window, &mut self.pads);
                        streaming.needs_redraw = true;
                    }
                }
                FingerTapAction::Keyboard => {
                    if let Some((streaming, _)) = self.streaming.as_mut() {
                        streaming.toggle_screen_keyboard(window);
                    }
                }
                FingerTapAction::PcKeyboard => {
                    self.toggle_pc_keyboard();
                }
                FingerTapAction::OnScreenControls => {
                    if let Some((streaming, _)) = self.streaming.as_mut() {
                        streaming.toggle_onscreen_controls(&self.pads);
                    }
                }
                FingerTapAction::RightClick => {
                    if let Some((streaming, _)) = self.streaming.as_mut() {
                        streaming.session.input(|q| {
                            let _ = q.send_mouse_button(
                                nightjar_core::input::packets::mouse_button::RIGHT,
                                true,
                            );
                            let _ = q.send_mouse_button(
                                nightjar_core::input::packets::mouse_button::RIGHT,
                                false,
                            );
                        });
                    }
                }
                FingerTapAction::Escape => {
                    if let Some((streaming, _)) = self.streaming.as_mut() {
                        streaming.session.input(|q| {
                            let _ = q.send_keyboard(0x8000 | 0x1B, true, 0, 0);
                            let _ = q.send_keyboard(0x8000 | 0x1B, false, 0, 0);
                        });
                    }
                }
            }
        }
        let Some((streaming, _)) = self.streaming.as_mut() else {
            return;
        };
        streaming.pump();
        if let Some(host) = self.hosts.get(streaming.host_id) {
            self.overlay.hints = host.native.session_hints();
            self.overlay.curtain_art = streaming
                .curtain_down()
                .then(|| host.art.get(&streaming.app().id).cloned())
                .flatten();
        }
        if std::mem::take(&mut streaming.close_session_page_requested) {
            self.overlay.close_session_page(streaming);
        }
        if self.overlay.session_page_requested {
            let link = self
                .launcher
                .network
                .description(&self.launcher.profiles.home_wifi);
            self.overlay.session_page_requested = false;
            self.overlay.session_link = link;
            self.overlay.session_page = Some(page_hosts::open_session_page(
                streaming,
                self.waker.clone(),
                self.overlay.pending_exit.take(),
            ));
        }
        self.overlay.sync_to_stream(streaming);
        if streaming.update_overlay() && streaming.overlay_visible {
            streaming.note_overlay_updated();
        }
        let pointer_dragging = self.gui.ctx.dragged_id().is_some();
        save_stream_settings(
            &mut self.launcher.settings,
            &self.store,
            &mut self.overlay.disk_io,
            streaming,
            pointer_dragging,
            self.overlay.osc_editor.active,
            &self.waker,
        );
        if let Some(err) = self.overlay.disk_io.take_settings_error() {
            eprintln!("nightjar: saving settings failed: {err}");
            if first_save_failure(&mut self.save_failed_told) {
                streaming.show_toast(save_failed_text(self.store.dir()));
            }
        }
        if let Some(result) = self.overlay.disk_io.take_problem_report_result() {
            match result {
                Ok(()) => streaming.show_toast(tr("Problem report saved.")),
                Err(e) => streaming.show_toast(format!("{}: {e}", tr("Could not save the report"))),
            }
        }
        // macOS asks for the password for a USB device or to remove Nightjar's USB helper, and
        // its prompt may not say why: the stream does, again and again for as long as the
        // prompt is up.
        if let Some(why) = streaming
            .usb
            .as_mut()
            .and_then(crate::usb::Panel::take_notice)
        {
            streaming.add_toast(why);
        }
        // Background screenshot encodes finishing: surface them here instead of blocking the
        // present thread on the PNG compression.
        for result in sdl::take_screenshot_results() {
            match result {
                Ok(path) => streaming.show_toast(trf("Saved to {}", &[&path.display()])),
                Err(error) => {
                    eprintln!("nightjar: screenshot failed: {error}");
                    streaming.show_toast(trf("Screenshot failed: {}", &[&error]));
                }
            }
        }
        if let Some((_, at)) = &streaming.toast {
            // The lost-network notice stays until a network returns.
            if at.elapsed() > stream::TOAST_SHOWN && !streaming.network_lost {
                streaming.toast = None;
                streaming.needs_redraw = true;
            }
        }
        if self.overlay.pc_keyboard.visible {
            streaming.pause_deck_imu(&mut self.pads);
        } else {
            streaming.sync_deck_imu(window, &mut self.pads);
        }
        let gui = &mut self.gui;
        // The input filter sends controller input while the present waits (direct_motion.rs).
        // While the built-in PC keyboard is visible, keep controllers local so nothing leaks to the game.
        let lent_pads = (!self.overlay.pc_keyboard.visible)
            .then(|| streaming.direct_motion.lend(std::mem::take(&mut self.pads)));
        let local_pads = &mut self.pads;
        let shortcuts = &mut self.launcher.shortcuts;
        self.overlay.ui_zoom = self.launcher.settings.ui_zoom;
        self.overlay.control_center_scale = self.launcher.settings.control_center_scale;
        let mut shortcuts_changed = false;
        let screenshot = std::mem::take(&mut self.screenshot_requested);
        let agent_capture = self
            .mcp_bridge
            .as_ref()
            .is_some_and(mcp_bridge::McpBridge::has_pending_capture);
        sdl::read_back_frames(renderer, screenshot || agent_capture);
        let dir = self.screenshot_dir.clone();
        let waker = self.waker.clone();
        let main_renderer = self.renderer;
        let gui_overlay = &mut self.gui_overlay;
        let mut released_textures = false;
        let overlay = &mut self.overlay;
        let mcp_bridge_opt = &mut self.mcp_bridge;
        // Propagate interactive HUD visibility (virtual keyboard or MCP agent banner) BEFORE
        // presentation so Linux KMS and video-only paths draw and display the overlay plane even
        // when performance stats, Control Center, and toasts are all disabled.
        streaming.set_interactive_hud_visible(
            overlay.pc_keyboard.visible,
            overlay.agent_banner_visible(),
        );
        let before_present = Instant::now();
        streaming.present(renderer, |s, renderer| {
            // The overlay draws into a display plane's own renderer while the planes show the
            // stream (`kms_scanout`): the gui's textures move to the renderer it draws with.
            released_textures |=
                switch_overlay_target(gui_overlay, main_renderer, renderer, gui, overlay);
            // In a video-only frame on a PQ output the overlay's meshes write PQ themselves.
            gui.set_window_state(s.ui_state(renderer));
            if let Some(ref lent) = lent_pads {
                shortcuts_changed = draw_overlay(
                    gui,
                    window,
                    renderer,
                    s,
                    overlay,
                    &mut lent.pads(),
                    shortcuts,
                );
            } else {
                shortcuts_changed =
                    draw_overlay(gui, window, renderer, s, overlay, local_pads, shortcuts);
            }
            gui.set_window_state(std::ptr::null_mut());
            if agent_capture {
                let frame = sdl::capture_frame_rgba(renderer);
                // Immediately disarm readback after a single frame so idle cost stays zero.
                sdl::read_back_frames(renderer, false);
                let geom = s.display_geometry(window);
                if let Some(bridge) = mcp_bridge_opt.as_mut() {
                    bridge.fulfill_captures(frame, geom);
                }
            }
            if screenshot {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis());
                let path = dir.join(format!("nightjar-stream-{stamp}.png"));
                // Only the pixels are copied here; the PNG encodes on a background thread and
                // wakes the main loop via `waker` when the result lands.
                let wake = waker.clone();
                if let Err(e) = sdl::screenshot_async_with_waker(renderer, path, move || wake()) {
                    eprintln!("nightjar: screenshot failed: {e}");
                    s.show_toast(trf("Screenshot failed: {}", &[&e]));
                }
            }
        });
        if let Some(report) = self.loop_times.observe(
            [
                turn_start,
                before_events,
                after_events,
                before_present,
                Instant::now(),
            ],
            request,
            streaming.replaced_pictures(),
        ) {
            eprintln!("{report}");
        }
        if released_textures {
            reset_launcher_textures(&mut self.hosts, &mut self.launcher, &self.gui.ctx);
        }
        if let Some(lent) = lent_pads {
            self.pads = lent.take_back();
        }
        if self.overlay.pc_keyboard.take_closed_by_user() {
            self.close_pc_keyboard(true);
        }
        let Some((streaming, _)) = self.streaming.as_mut() else {
            return;
        };
        // A shortcut saved or deleted in the stream menu lands in the same file as the settings' list.
        if shortcuts_changed && let Err(e) = self.store.save_shortcuts(&self.launcher.shortcuts) {
            streaming.show_toast(trf("Could not save shortcuts: {}", &[&e]));
        }
        if std::mem::take(&mut self.overlay.osc_layout_dirty) {
            let pointer_dragging = self.gui.ctx.dragged_id().is_some();
            self.overlay.disk_io.schedule_osc(
                Instant::now(),
                !self.overlay.osc_editor.active,
                pointer_dragging,
            );
        }
        let pointer_dragging = self.gui.ctx.dragged_id().is_some();
        self.overlay.disk_io.flush_ready(
            Instant::now(),
            pointer_dragging,
            streaming.menu_visible,
            self.overlay.osc_editor.active,
            &self.launcher.settings,
            &self.store,
            streaming,
            &self.waker,
        );
        // No picture for 12 s after the start means the stream never came up.
        if streaming.facts.role != nightjar_core::http::AppRole::InputOnly
            && !streaming.has_picture()
            && streaming.since_start() > Duration::from_secs(12)
            && streaming.exit.is_none()
        {
            streaming.exit = Some(Exit::Terminated(
                nightjar_core::session::error::NO_VIDEO_TRAFFIC,
            ));
        }
        if let Some(auto) = &self.autostream
            && streaming.exit.is_none()
            && auto.ran_its_time()
        {
            streaming.exit = Some(Exit::User);
        }
        if let Some(exit) = streaming.exit.take() {
            self.finish_stream_exit(exit);
        }
    }

    pub(crate) fn poll_mcp_bridge_idle(&mut self) {
        let Some(bridge) = self.mcp_bridge.as_mut() else {
            return;
        };
        let _ = bridge.sweep_watchdog();
        let commands = bridge.drain_commands();
        for queued in commands {
            if queued.is_expired_or_cancelled() {
                continue;
            }
            use mcp_bridge::{BridgeCommand, OutgoingResponse};
            use nightjar_core::http::native_api::mcp_ipc::{
                McpErrorCode, McpIpcResponse, McpResult,
            };
            match queued.cmd {
                BridgeCommand::ReleaseHeld(_) => {}
                BridgeCommand::SessionStatus { id, reply } => {
                    let status = bridge.build_session_status(
                        false,
                        "idle",
                        None,
                        mcp_bridge::McpBridge::idle_geometry(),
                        (0, 0),
                    );
                    let _ = reply.send(OutgoingResponse::plain(McpIpcResponse::ok(
                        id,
                        McpResult::SessionStatus(status),
                    )));
                }
                BridgeCommand::CaptureFrame(cap) => {
                    let _ = cap.reply.send(OutgoingResponse::plain(McpIpcResponse::err(
                        cap.id,
                        McpErrorCode::NoSession,
                        "no active streaming session",
                    )));
                }
                BridgeCommand::MouseAction { id, reply, .. }
                | BridgeCommand::KeyboardType { id, reply, .. }
                | BridgeCommand::KeyboardHotkey { id, reply, .. } => {
                    let _ = reply.send(OutgoingResponse::plain(McpIpcResponse::err(
                        id,
                        McpErrorCode::NoSession,
                        "no active streaming session",
                    )));
                }
                BridgeCommand::ClipboardGet {
                    id,
                    expected_epoch,
                    reply,
                } => {
                    let resp = match bridge.check_action_epoch(expected_epoch) {
                        Ok(()) => match read_local_clipboard_text() {
                            Ok(text) => McpIpcResponse::ok(id, McpResult::Clipboard { text }),
                            Err(e) => McpIpcResponse::err(id, McpErrorCode::Internal, e),
                        },
                        Err((code, msg)) => McpIpcResponse::err(id, code, msg),
                    };
                    let _ = reply.send(OutgoingResponse::plain(resp));
                }
                BridgeCommand::ClipboardSet {
                    id,
                    expected_epoch,
                    text,
                    reply,
                } => {
                    let resp = match bridge.check_action_epoch(expected_epoch) {
                        Ok(()) => match write_local_clipboard_text(&text) {
                            Ok(()) => McpIpcResponse::ok(id, McpResult::Ack { detail: None }),
                            Err(e) => McpIpcResponse::err(id, McpErrorCode::Internal, e),
                        },
                        Err((code, msg)) => McpIpcResponse::err(id, code, msg),
                    };
                    let _ = reply.send(OutgoingResponse::plain(resp));
                }
                BridgeCommand::DevTelemetry { id, reply } => {
                    let _ = reply.send(OutgoingResponse::plain(
                        mcp_bridge::McpBridge::no_session_telemetry(id),
                    ));
                }
                BridgeCommand::DevWatchdogs { id, reply } => {
                    let report = bridge.build_watchdog_report((0, 0));
                    let _ = reply.send(OutgoingResponse::plain(McpIpcResponse::ok(
                        id,
                        McpResult::DevWatchdogs(report),
                    )));
                }
            }
        }
        self.overlay.agent_hud = None;
        self.overlay.agent_banner_rect = None;
        let _ = self.overlay.reset_agent_banner_all();
    }

    fn poll_mcp_bridge_streaming(&mut self) {
        let Some(bridge) = self.mcp_bridge.as_mut() else {
            return;
        };
        let poll_start = Instant::now();
        let Some((streaming, _)) = self.streaming.as_mut() else {
            return;
        };
        let window = self.window;

        let panic_kill = streaming.take_panic_kill_triggered();
        let pending_action = self.overlay.pending_agent_action.take();
        let human_epoch = streaming.human_input_epoch();
        let outcome = apply_mcp_bridge_controls(bridge, panic_kill, pending_action, human_epoch);
        for held in outcome.releases {
            streaming.release_agent_held(&held);
        }
        if outcome.raise_keys {
            streaming.raise_all_keys();
        }
        if outcome.needs_redraw {
            streaming.needs_redraw = true;
        }
        let swept = bridge.sweep_watchdog();
        if !swept.is_empty() {
            streaming.release_agent_held(&swept);
            streaming.raise_all_keys();
            streaming.needs_redraw = true;
        }

        let commands = bridge.drain_commands();
        let idle_poll = commands.is_empty();
        for queued in commands {
            if queued.is_expired_or_cancelled() {
                continue;
            }
            use mcp_bridge::{BridgeCommand, OutgoingResponse};
            use nightjar_core::http::native_api::mcp_ipc::{
                HeldRelease, McpErrorCode, McpIpcResponse, McpResult, MouseActionKind, MouseButton,
            };
            match queued.cmd {
                BridgeCommand::ReleaseHeld(held) => {
                    streaming.release_agent_held(&held);
                    streaming.raise_all_keys();
                    streaming.needs_redraw = true;
                }
                BridgeCommand::SessionStatus { id, reply } => {
                    let geom = streaming.display_geometry(window);
                    let status = bridge.build_session_status(
                        true,
                        "stream",
                        Some(streaming.facts.app_name.clone()),
                        geom,
                        streaming.mcp_held_counts(),
                    );
                    let _ = reply.send(OutgoingResponse::plain(McpIpcResponse::ok(
                        id,
                        McpResult::SessionStatus(status),
                    )));
                }
                BridgeCommand::CaptureFrame(cap) => {
                    if !cap.is_expired_or_cancelled() {
                        bridge.queue_capture(cap);
                        streaming.needs_redraw = true;
                    }
                }
                BridgeCommand::MouseAction {
                    id,
                    expected_epoch,
                    req,
                    reply,
                } => {
                    let action_kind = req.kind;
                    let btn = req.button.unwrap_or(MouseButton::Left);
                    let resp = match bridge.check_action_epoch(expected_epoch) {
                        Ok(()) => {
                            let geom = streaming.display_geometry(window);
                            match streaming.apply_agent_mouse(&req, &geom) {
                                Ok(()) => McpIpcResponse::ok(id, McpResult::Ack { detail: None }),
                                Err(e) => McpIpcResponse::err(id, McpErrorCode::Invalid, e),
                            }
                        }
                        Err((code, msg)) => McpIpcResponse::err(id, code, msg),
                    };
                    let succeeded = resp.ok;
                    if reply.send(OutgoingResponse::plain(resp)).is_err()
                        && succeeded
                        && action_kind == MouseActionKind::Down
                    {
                        // IPC waiter timed out right as Down dispatched: release immediately.
                        streaming.release_agent_held(&HeldRelease {
                            keys: Vec::new(),
                            buttons: vec![btn],
                        });
                        streaming.raise_all_keys();
                    }
                }
                BridgeCommand::KeyboardType {
                    id,
                    expected_epoch,
                    text,
                    reply,
                } => {
                    let resp = match bridge.check_action_epoch(expected_epoch) {
                        Ok(()) => match streaming.apply_agent_text(&text) {
                            Ok(()) => McpIpcResponse::ok(id, McpResult::Ack { detail: None }),
                            Err(e) => McpIpcResponse::err(id, McpErrorCode::Internal, e),
                        },
                        Err((code, msg)) => McpIpcResponse::err(id, code, msg),
                    };
                    let _ = reply.send(OutgoingResponse::plain(resp));
                }
                BridgeCommand::KeyboardHotkey {
                    id,
                    expected_epoch,
                    keys,
                    reply,
                } => {
                    let resp = match bridge.check_action_epoch(expected_epoch) {
                        Ok(()) => match streaming.apply_agent_hotkey(&keys) {
                            Ok(()) => McpIpcResponse::ok(id, McpResult::Ack { detail: None }),
                            Err(e) => McpIpcResponse::err(id, McpErrorCode::Invalid, e),
                        },
                        Err((code, msg)) => McpIpcResponse::err(id, code, msg),
                    };
                    let _ = reply.send(OutgoingResponse::plain(resp));
                }
                BridgeCommand::ClipboardGet {
                    id,
                    expected_epoch,
                    reply,
                } => {
                    let resp = match bridge.check_action_epoch(expected_epoch) {
                        Ok(()) => match read_local_clipboard_text() {
                            Ok(text) => McpIpcResponse::ok(id, McpResult::Clipboard { text }),
                            Err(e) => McpIpcResponse::err(id, McpErrorCode::Internal, e),
                        },
                        Err((code, msg)) => McpIpcResponse::err(id, code, msg),
                    };
                    let _ = reply.send(OutgoingResponse::plain(resp));
                }
                BridgeCommand::ClipboardSet {
                    id,
                    expected_epoch,
                    text,
                    reply,
                } => {
                    let resp = match bridge.check_action_epoch(expected_epoch) {
                        Ok(()) => match write_local_clipboard_text(&text) {
                            Ok(()) => McpIpcResponse::ok(id, McpResult::Ack { detail: None }),
                            Err(e) => McpIpcResponse::err(id, McpErrorCode::Internal, e),
                        },
                        Err((code, msg)) => McpIpcResponse::err(id, code, msg),
                    };
                    let _ = reply.send(OutgoingResponse::plain(resp));
                }
                BridgeCommand::DevTelemetry { id, reply } => {
                    let snap = streaming.mcp_telemetry(bridge.idle_overhead_us());
                    let _ = reply.send(OutgoingResponse::plain(
                        mcp_bridge::McpBridge::ok_telemetry(id, snap),
                    ));
                }
                BridgeCommand::DevWatchdogs { id, reply } => {
                    let report = bridge.build_watchdog_report(streaming.mcp_held_counts());
                    let _ = reply.send(OutgoingResponse::plain(McpIpcResponse::ok(
                        id,
                        McpResult::DevWatchdogs(report),
                    )));
                }
            }
        }

        let snap = bridge.hud_snapshot();
        let prev = self.overlay.agent_hud.as_ref();
        let hud_changed = prev.is_none_or(|p| {
            p.active != snap.active
                || p.paused != snap.paused
                || p.state != snap.state
                || (p.cooldown_remaining_ms / 100) != (snap.cooldown_remaining_ms / 100)
        });
        if hud_changed {
            streaming.needs_redraw = true;
        }
        self.overlay.agent_hud = Some(snap);
        streaming.set_agent_banner_capture_release(
            window,
            agent_banner_requires_capture_release(
                self.overlay.agent_hud.as_ref(),
                streaming.is_absolute(),
            ),
            self.overlay.agent_banner_requires_local_pointer(),
        );
        if idle_poll {
            bridge.set_idle_overhead_us(poll_start.elapsed().as_micros().min(u64::MAX as u128) as u64);
        }
    }

    pub(super) fn dispatch_stream_event(&mut self, event: &SDL_Event) {
        // The stream ends on it (`render_device_ended`); the launcher then makes the renderer again.
        // SAFETY: reading the event type.
        self.note_render_device(SDL_EventType(unsafe { event.r#type }));
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos"))]
        if self.take_pairing_url(event) {
            return;
        }
        self.dispatch_stream_event_inner(event);
        // A click or wheel turn has gone out (or the menu took it): later motion may pass it.
        if let Some((s, _)) = self.streaming.as_ref() {
            s.direct_motion.dispatched(event);
        }
    }

    fn dispatch_stream_event_inner(&mut self, event: &SDL_Event) {
        self.track_visibility(event);
        // SAFETY: reading the event type.
        let kind = SDL_EventType(unsafe { event.r#type });
        if kind == SDL_EVENT_QUIT {
            self.quit_requested = true;
        }
        if kind == SDL_EVENT_GAMEPAD_REMOVED {
            // SAFETY: union member matches `SDL_EVENT_GAMEPAD_REMOVED`.
            let pad_id = unsafe { event.gdevice.which.0 };
            self.stick_nav.remove_pad(pad_id);
            self.trigger_nav.remove_pad(pad_id);
            self.nav_repeat.remove_pad(pad_id);
        }
        if matches!(
            kind,
            SDL_EVENT_AUDIO_DEVICE_ADDED | SDL_EVENT_AUDIO_DEVICE_REMOVED
        ) {
            stream::invalidate_audio_device_cache();
            self.overlay.controller_audio.invalidate();
        }
        if kind == SDL_EVENT_GAMEPAD_REMOVED || self.stream_controllers_allowed() {
            self.note_gamepad_activity(event);
        }
        // A stream keeps the night look; the launcher it returns to has the system's theme.
        if kind == SDL_EVENT_SYSTEM_THEME_CHANGED {
            self.launcher.system_light = sdl::system_light();
        }
        if kind.0 == self.wake_event {
            // The Session page's worker published something new.
            if let Some((s, _)) = self.streaming.as_mut()
                && self.overlay.session_page.is_some()
            {
                s.needs_redraw = true;
            }
            return;
        }
        // SAFETY: a key event's members.
        let key_action = (kind == SDL_EVENT_KEY_DOWN)
            .then(|| unsafe {
                shortcuts_runtime::key_action(Scope::Stream, event.key.scancode, event.key.r#mod)
            })
            .flatten();
        // SAFETY: a key event's members.
        let repeat = kind == SDL_EVENT_KEY_DOWN && unsafe { event.key.repeat };
        if key_action == Some(Action::Screenshot) && !repeat {
            self.screenshot_requested = true;
            if let Some((s, _)) = self.streaming.as_mut() {
                s.release_win_keys();
                s.needs_redraw = true;
            }
            return;
        }
        log_window_hdr(event);
        if matches!(
            kind,
            SDL_EVENT_WINDOW_RESIZED
                | SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED
                | SDL_EVENT_WINDOW_EXPOSED
                | SDL_EVENT_WINDOW_HDR_STATE_CHANGED
                | SDL_EVENT_WINDOW_DISPLAY_CHANGED
        ) && let Some((s, _)) = self.streaming.as_mut()
        {
            s.needs_redraw = true;
        }
        if self.is_renderer_lost()
            || self
                .streaming
                .as_ref()
                .is_some_and(|(s, _)| s.render_device_lost())
        {
            if crate::render_device::is_exit_event(kind)
                && let Some((s, _)) = self.streaming.as_mut()
            {
                s.handle(event, self.window, self.renderer, &mut self.pads);
            }
            return;
        }
        let Some((streaming, _)) = self.streaming.as_mut() else {
            return;
        };
        if matches!(
            kind,
            SDL_EVENT_WINDOW_RESIZED
                | SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED
                | SDL_EVENT_WINDOW_DISPLAY_CHANGED
                | SDL_EVENT_WINDOW_DISPLAY_SCALE_CHANGED
                | SDL_EVENT_DISPLAY_CURRENT_MODE_CHANGED
                | SDL_EVENT_DISPLAY_ADDED
                | SDL_EVENT_DISPLAY_REMOVED
        ) {
            self.overlay.zoom_dirty = true;
        }
        // iPhone Duo's own headroom updates leave the display as it was (`startup::follow_headroom`).
        #[cfg(target_os = "ios")]
        // SAFETY: the window member is read for a window event only.
        let headroom_only = kind == SDL_EVENT_WINDOW_HDR_STATE_CHANGED
            && unsafe { event.window.data2 } == startup::HEADROOM_ONLY;
        #[cfg(not(target_os = "ios"))]
        let headroom_only = false;
        if matches!(
            kind,
            SDL_EVENT_WINDOW_HDR_STATE_CHANGED
                | SDL_EVENT_WINDOW_DISPLAY_CHANGED
                | SDL_EVENT_DISPLAY_CURRENT_MODE_CHANGED
        ) && !headroom_only
        {
            streaming.display_changed(self.renderer);
        }
        // iPhone Duo: opening or closing the phone moves the app between its outer and inner
        // screens, which UIKit reports as a resize of the window, not a display change. The
        // stream then follows the new screen as it follows a display change: its size, rate,
        // HDR headroom and display link (`startup::ios_phone_panel`).
        #[cfg(target_os = "ios")]
        if matches!(
            kind,
            SDL_EVENT_WINDOW_RESIZED | SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED
        ) && let Some(size) = startup::ios_phone_panel(self.window)
            && streaming.panel_resized(size)
        {
            // Settings shows the screen's size once the stream ends.
            self.launcher.display = stream_display_of(self.window);
            streaming.display_changed(self.renderer);
            // The fingers were on the other screen, and the orb lay in another place: both start over.
            streaming.forget_fingers(&self.pads);
            self.gui.clear_touch_state();
            self.overlay.floating_orb_finger = None;
            self.overlay.floating_orb.last_rect = None;
            if self.overlay.floating_orb.reset_interaction() {
                self.gui.pointer_gone();
            }
        }
        if kind == SDL_EVENT_WINDOW_FOCUS_LOST {
            self.gui.clear_touch_state();
        }
        if kind == SDL_EVENT_KEY_DOWN
            && !repeat
            // SAFETY: `kind == SDL_EVENT_KEY_DOWN` guarantees `event.key` is active.
            && unsafe {
                stream::direct_motion::is_panic_kill_chord(
                    event.key.scancode,
                    event.key.r#mod,
                    true,
                )
            }
        {
            streaming.trigger_panic_kill();
            if let Some(bridge) = self.mcp_bridge.as_ref() {
                let held = bridge.trigger_panic_kill_switch();
                streaming.release_agent_held(&held);
            }
            return;
        }
        if streaming.menu_visible && self.dispatch_stream_menu(event, kind, key_action, repeat) {
            return;
        }
        if key_action == Some(Action::PcKeyboard) && !repeat {
            self.toggle_pc_keyboard();
            return;
        }
        if self.overlay.pc_keyboard.visible
            && self.dispatch_pc_keyboard_event(event, kind, key_action, repeat)
        {
            return;
        }
        if self.overlay.osc_editor.active
            && !matches!(
                kind,
                SDL_EVENT_QUIT
                    | SDL_EVENT_WINDOW_CLOSE_REQUESTED
                    | SDL_EVENT_WINDOW_FOCUS_LOST
                    | SDL_EVENT_WINDOW_FOCUS_GAINED
                    | SDL_EVENT_GAMEPAD_ADDED
                    | SDL_EVENT_GAMEPAD_REMOVED
                    | SDL_EVENT_AUDIO_DEVICE_ADDED
                    | SDL_EVENT_AUDIO_DEVICE_REMOVED
                    | SDL_EVENT_RENDER_DEVICE_RESET
                    | SDL_EVENT_RENDER_DEVICE_LOST
            )
        {
            self.gui.handle(event, Scale::of(self.window));
            if let Some((s, _)) = self.streaming.as_mut() {
                s.needs_redraw = true;
            }
            return;
        }
        let pad_allowed = self.stream_controllers_allowed();
        let Some((streaming, _)) = self.streaming.as_mut() else {
            return;
        };
        // Interactive MCP AI agent safety/approval/killed banner: hit-test `agent_banner_rect`
        // across mouse, direct touch, and native stylus/pen events (plus synthetic touch/pen
        // mouse duplicates) BEFORE the floating orb, privacy/launch curtain, or stream forwarding
        // so banner interactions (Approve session, Deny, Pause, Take over, Reset, Actions) NEVER
        // leak to the remote PC or prematurely bump `human_input_epoch`.
        let direct_touch = matches!(
            kind,
            SDL_EVENT_FINGER_DOWN
                | SDL_EVENT_FINGER_MOTION
                | SDL_EVENT_FINGER_UP
                | SDL_EVENT_FINGER_CANCELED
        ) && unsafe {
            // SAFETY: union member matches the touch finger event checked above.
            SDL_GetTouchDeviceType(event.tfinger.touchID) == SDL_TOUCH_DEVICE_DIRECT
        };
        let scale = Scale::of(self.window);
        let banner_consumed = route_stream_event_to_agent_banner(
            &mut self.overlay,
            &mut self.gui,
            event,
            scale,
            streaming.is_captured_relative(),
            direct_touch,
            &mut streaming.needs_redraw,
        );
        streaming.set_agent_banner_pointer_active(self.overlay.agent_banner_any_pointer_active());
        if banner_consumed {
            return;
        }
        // Optional draggable floating ruby Control Center orb: when visible and targeted by the
        // mouse or touch (or mid-drag), route events to egui without leaking stray clicks to the PC.
        let orb_visible = !self.overlay.osc_editor.active
            && ui::stream_hud::floating_button_visible_for(
                cfg!(target_os = "ios"),
                streaming.floating_button_enabled(),
                streaming.is_captured_relative(),
                streaming.is_focused(),
                streaming.menu_visible,
                streaming.curtain_down(),
                streaming.mic_only(),
            );
        if !orb_visible
            || matches!(
                kind,
                SDL_EVENT_WINDOW_FOCUS_LOST | SDL_EVENT_WINDOW_MOUSE_LEAVE
            )
        {
            self.overlay.floating_orb_finger = None;
            if self.overlay.floating_orb.reset_interaction() {
                self.gui.pointer_gone();
                streaming.needs_redraw = true;
            }
        }
        if orb_visible
            && matches!(
                kind,
                SDL_EVENT_FINGER_DOWN
                    | SDL_EVENT_FINGER_MOTION
                    | SDL_EVENT_FINGER_UP
                    | SDL_EVENT_FINGER_CANCELED
            )
        {
            // SAFETY: union member matches the touch finger event checked above.
            let f = unsafe { event.tfinger };
            // SAFETY: querying SDL touch device type on the main thread.
            let direct_touch =
                unsafe { SDL_GetTouchDeviceType(f.touchID) == SDL_TOUCH_DEVICE_DIRECT };
            let orb_owns_finger = match kind {
                SDL_EVENT_FINGER_DOWN => direct_touch && self.overlay.floating_orb_finger.is_none(),
                _ => direct_touch && self.overlay.floating_orb_finger == Some(f.fingerID),
            };
            if orb_owns_finger {
                if kind == SDL_EVENT_FINGER_CANCELED {
                    self.overlay.floating_orb_finger = None;
                    self.overlay.floating_orb.reset_interaction();
                    self.gui.pointer_gone();
                    streaming.needs_redraw = true;
                    return;
                }
                let scale = Scale::of(self.window);
                let zoom = self.gui.ctx.zoom_factor().max(0.01);
                let p = scale.point(f.x * scale.size.x, f.y * scale.size.y);
                let pos = egui::Pos2::new(p.x / zoom, p.y / zoom);
                let orb_event = match kind {
                    SDL_EVENT_FINGER_DOWN => {
                        ui::stream_hud::OrbMouseEvent::ButtonDown { pos, primary: true }
                    }
                    SDL_EVENT_FINGER_MOTION => ui::stream_hud::OrbMouseEvent::Motion {
                        pos,
                        buttons_down: true,
                    },
                    _ => ui::stream_hud::OrbMouseEvent::ButtonUp { pos, primary: true },
                };
                match self.overlay.floating_orb.route_mouse_event(orb_event) {
                    ui::stream_hud::OrbPointerRouting::ConsumeInOrb => {
                        match kind {
                            SDL_EVENT_FINGER_DOWN => {
                                self.overlay.floating_orb_finger = Some(f.fingerID);
                                self.gui.push(egui::Event::PointerMoved(pos));
                                self.gui.push(egui::Event::PointerButton {
                                    pos,
                                    button: egui::PointerButton::Primary,
                                    pressed: true,
                                    modifiers: egui::Modifiers::NONE,
                                });
                            }
                            SDL_EVENT_FINGER_MOTION => {
                                self.gui.push(egui::Event::PointerMoved(pos));
                            }
                            _ => {
                                self.overlay.floating_orb_finger = None;
                                self.gui.push(egui::Event::PointerButton {
                                    pos,
                                    button: egui::PointerButton::Primary,
                                    pressed: false,
                                    modifiers: egui::Modifiers::NONE,
                                });
                                self.gui.pointer_gone();
                            }
                        }
                        streaming.needs_redraw = true;
                        return;
                    }
                    ui::stream_hud::OrbPointerRouting::PassToStreamAndClearHover => {
                        if kind == SDL_EVENT_FINGER_UP {
                            self.overlay.floating_orb_finger = None;
                        }
                        self.gui.pointer_gone();
                        streaming.needs_redraw = true;
                    }
                    ui::stream_hud::OrbPointerRouting::PassToStream => {
                        if kind == SDL_EVENT_FINGER_UP {
                            self.overlay.floating_orb_finger = None;
                        }
                    }
                }
            }
        }
        if orb_visible
            && matches!(
                kind,
                SDL_EVENT_MOUSE_MOTION | SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP
            )
        {
            let scale = Scale::of(self.window);
            let zoom = self.gui.ctx.zoom_factor().max(0.01);
            // SAFETY: union member matches the mouse event variant checked above.
            let orb_event = unsafe {
                if kind == SDL_EVENT_MOUSE_MOTION {
                    let p = scale.point(event.motion.x, event.motion.y);
                    ui::stream_hud::OrbMouseEvent::Motion {
                        pos: egui::Pos2::new(p.x / zoom, p.y / zoom),
                        buttons_down: event.motion.state.0 != 0,
                    }
                } else {
                    let p = scale.point(event.button.x, event.button.y);
                    let pos = egui::Pos2::new(p.x / zoom, p.y / zoom);
                    let primary = i32::from(event.button.button) == SDL_BUTTON_LEFT;
                    if kind == SDL_EVENT_MOUSE_BUTTON_DOWN {
                        ui::stream_hud::OrbMouseEvent::ButtonDown { pos, primary }
                    } else {
                        ui::stream_hud::OrbMouseEvent::ButtonUp { pos, primary }
                    }
                }
            };
            match self.overlay.floating_orb.route_mouse_event(orb_event) {
                ui::stream_hud::OrbPointerRouting::ConsumeInOrb => {
                    self.gui.handle(event, scale);
                    streaming.needs_redraw = true;
                    return;
                }
                ui::stream_hud::OrbPointerRouting::PassToStreamAndClearHover => {
                    self.gui.pointer_gone();
                    streaming.needs_redraw = true;
                }
                ui::stream_hud::OrbPointerRouting::PassToStream => {}
            }
        }
        // Microphone only's window has its own buttons; its chords still reach the stream. The
        // launch curtain's buttons take the pointer while it is down.
        let curtain = streaming.curtain_takes_pointer()
            && matches!(
                kind,
                SDL_EVENT_MOUSE_MOTION
                    | SDL_EVENT_MOUSE_BUTTON_DOWN
                    | SDL_EVENT_MOUSE_BUTTON_UP
                    | SDL_EVENT_MOUSE_WHEEL
                    | SDL_EVENT_WINDOW_MOUSE_LEAVE
            );
        if curtain
            || (streaming.mic_only()
                && !matches!(
                    kind,
                    SDL_EVENT_QUIT
                        | SDL_EVENT_WINDOW_CLOSE_REQUESTED
                        | SDL_EVENT_WINDOW_FOCUS_LOST
                        | SDL_EVENT_WINDOW_FOCUS_GAINED
                        | SDL_EVENT_AUDIO_DEVICE_ADDED
                        | SDL_EVENT_AUDIO_DEVICE_REMOVED
                        | SDL_EVENT_RENDER_DEVICE_RESET
                        | SDL_EVENT_RENDER_DEVICE_LOST
                ))
        {
            self.gui.handle(event, Scale::of(self.window));
            streaming.needs_redraw = true;
        }
        streaming.handle(event, self.window, self.renderer, &mut self.pads);
        // What opened the Control Center (or acts on the Launch Curtain) names its hints from its first frame on.
        if (streaming.menu_visible || streaming.curtain_down())
            && let Some(source) = input_source::of(event, |id| self.pads.real_pad_type(id))
            && (pad_allowed || !matches!(source, input_source::InputSource::Pad(_)))
        {
            self.overlay.input = source;
        }
    }

    fn send_pc_keyboard_events(streaming: &mut Streaming, events: &[ui::pc_keyboard::PcKeyEvent]) {
        if events.is_empty() {
            return;
        }
        let keys: Vec<(u16, bool, u8, u8)> = events
            .iter()
            .map(|ev| (ev.vk, ev.down, ev.modifiers, ev.flags))
            .collect();
        streaming.send_pc_keys(&keys);
    }

    fn open_pc_keyboard(&mut self, auto: bool) {
        let Some((streaming, _)) = self.streaming.as_mut() else {
            return;
        };
        if streaming.mic_only()
            || streaming.facts.role == nightjar_core::http::AppRole::RemoteMonitor
        {
            return;
        }
        streaming.release_virtual_pad(&self.pads);
        streaming.mobile.osc_was_active = false;
        streaming.raise_all_keys();
        streaming.session.input(|q| self.pads.release(q));
        streaming.pause_deck_imu(&mut self.pads);
        streaming.set_virtual_keyboard_open(self.window, true);
        self.overlay.pc_keyboard.open(auto);
        self.stick_nav.clear();
        self.nav_repeat.clear();
        streaming.needs_redraw = true;
    }

    fn close_pc_keyboard(&mut self, manual: bool) {
        let mut released = Vec::new();
        self.overlay.pc_keyboard.close(&mut released);
        self.stick_nav.clear();
        self.nav_repeat.clear();
        if let Some((streaming, _)) = self.streaming.as_mut() {
            Self::send_pc_keyboard_events(streaming, &released);
            if manual {
                streaming.dismiss_text_field();
            }
            streaming.set_virtual_keyboard_open(self.window, false);
            streaming.needs_redraw = true;
        }
    }

    fn toggle_pc_keyboard(&mut self) {
        if self.overlay.pc_keyboard.visible {
            self.close_pc_keyboard(true);
        } else {
            self.open_pc_keyboard(false);
        }
    }

    fn dispatch_pc_keyboard_event(
        &mut self,
        event: &SDL_Event,
        kind: SDL_EventType,
        key_action: Option<Action>,
        repeat: bool,
    ) -> bool {
        if matches!(
            kind,
            SDL_EVENT_QUIT
                | SDL_EVENT_WINDOW_CLOSE_REQUESTED
                | SDL_EVENT_WINDOW_FOCUS_LOST
                | SDL_EVENT_WINDOW_FOCUS_GAINED
                | SDL_EVENT_GAMEPAD_ADDED
                | SDL_EVENT_GAMEPAD_REMOVED
                | SDL_EVENT_AUDIO_DEVICE_ADDED
                | SDL_EVENT_AUDIO_DEVICE_REMOVED
                | SDL_EVENT_RENDER_DEVICE_RESET
                | SDL_EVENT_RENDER_DEVICE_LOST
        ) {
            return false;
        }
        if key_action == Some(Action::StreamControls) && !repeat {
            let mut released = Vec::new();
            self.overlay.pc_keyboard.release_modifiers(&mut released);
            if let Some((streaming, _)) = self.streaming.as_mut() {
                Self::send_pc_keyboard_events(streaming, &released);
                streaming.toggle_menu(self.window, &mut self.pads);
            }
            return true;
        }
        if key_action == Some(Action::Disconnect) && !repeat {
            let mut released = Vec::new();
            self.overlay.pc_keyboard.close(&mut released);
            if let Some((streaming, _)) = self.streaming.as_mut() {
                Self::send_pc_keyboard_events(streaming, &released);
                streaming.exit = Some(Exit::User);
            }
            return true;
        }
        if kind == SDL_EVENT_KEY_DOWN {
            // SAFETY: `kind == SDL_EVENT_KEY_DOWN` guarantees `event.key` is active.
            let scancode = unsafe { event.key.scancode };
            match pc_keyboard_keydown_decision(
                self.overlay.pc_keyboard.auto_opened,
                scancode,
                repeat,
            ) {
                PcKeyboardKeyDownDecision::DismissAutoAndForwardToStream => {
                    self.close_pc_keyboard(true);
                    return false;
                }
                PcKeyboardKeyDownDecision::CloseManuallyAndConsume => {
                    self.close_pc_keyboard(true);
                    return true;
                }
                PcKeyboardKeyDownDecision::ConsumeInKeyboard => {}
            }
        }
        if matches!(
            kind,
            SDL_EVENT_GAMEPAD_BUTTON_DOWN
                | SDL_EVENT_GAMEPAD_BUTTON_UP
                | SDL_EVENT_GAMEPAD_AXIS_MOTION
                | SDL_EVENT_GAMEPAD_TOUCHPAD_DOWN
                | SDL_EVENT_GAMEPAD_TOUCHPAD_MOTION
                | SDL_EVENT_GAMEPAD_TOUCHPAD_UP
                | SDL_EVENT_GAMEPAD_SENSOR_UPDATE
                | SDL_EVENT_SENSOR_UPDATE
                | SDL_EVENT_GAMEPAD_UPDATE_COMPLETE
                | SDL_EVENT_GAMEPAD_REMAPPED
                | SDL_EVENT_GAMEPAD_STEAM_HANDLE_UPDATED
                | SDL_EVENT_JOYSTICK_AXIS_MOTION
                | SDL_EVENT_JOYSTICK_BALL_MOTION
                | SDL_EVENT_JOYSTICK_HAT_MOTION
                | SDL_EVENT_JOYSTICK_BUTTON_DOWN
                | SDL_EVENT_JOYSTICK_BUTTON_UP
                | SDL_EVENT_JOYSTICK_ADDED
                | SDL_EVENT_JOYSTICK_REMOVED
                | SDL_EVENT_JOYSTICK_BATTERY_UPDATED
                | SDL_EVENT_JOYSTICK_UPDATE_COMPLETE
        ) {
            return self.dispatch_pc_keyboard_gamepad(event, kind);
        }
        if let Some(source) = input_source::of(event, |id| self.pads.real_pad_type(id))
            && !matches!(source, input_source::InputSource::Pad(_))
            && source != self.overlay.input
        {
            self.overlay.input = source;
        }
        self.gui.handle(event, Scale::of(self.window));
        if let Some((s, _)) = self.streaming.as_mut() {
            s.needs_redraw = true;
        }
        true
    }

    fn dispatch_pc_keyboard_gamepad(&mut self, event: &SDL_Event, kind: SDL_EventType) -> bool {
        if !self.stream_controllers_allowed() {
            return true;
        }
        if let Some(source) = input_source::of(event, |id| self.pads.real_pad_type(id))
            && source != self.overlay.input
        {
            self.overlay.input = source;
            if let Some((s, _)) = self.streaming.as_mut() {
                s.needs_redraw = true;
            }
        }
        match kind {
            SDL_EVENT_GAMEPAD_BUTTON_DOWN => {
                // SAFETY: `kind == SDL_EVENT_GAMEPAD_BUTTON_DOWN` guarantees `event.gbutton` is active.
                let b = unsafe { event.gbutton };
                let button = SDL_GamepadButton(i32::from(b.button));
                if let Some(action) =
                    pc_keyboard_gamepad_button(button, self.pads.swap_face_buttons)
                {
                    if let Some(repeat_key) = pc_keyboard_repeat_key(action) {
                        self.nav_repeat.hold(
                            b.which.0,
                            nav_repeat::Input::Button(b.button),
                            repeat_key,
                            Instant::now(),
                        );
                    }
                    let mut out = Vec::new();
                    let closed = self
                        .overlay
                        .pc_keyboard
                        .handle_gamepad_action(action, &mut out);
                    if let Some((streaming, _)) = self.streaming.as_mut() {
                        Self::send_pc_keyboard_events(streaming, &out);
                        streaming.needs_redraw = true;
                    }
                    if closed {
                        self.close_pc_keyboard(true);
                    }
                }
                true
            }
            SDL_EVENT_GAMEPAD_BUTTON_UP => {
                // SAFETY: `kind == SDL_EVENT_GAMEPAD_BUTTON_UP` guarantees `event.gbutton` is active.
                let b = unsafe { event.gbutton };
                self.nav_repeat
                    .release(b.which.0, nav_repeat::Input::Button(b.button));
                true
            }
            SDL_EVENT_GAMEPAD_AXIS_MOTION => {
                // SAFETY: `kind == SDL_EVENT_GAMEPAD_AXIS_MOTION` guarantees `event.gaxis` is active.
                let a = unsafe { event.gaxis };
                let (slot, neg_act, pos_act, neg_key, pos_key) =
                    match SDL_GamepadAxis(i32::from(a.axis)) {
                        SDL_GAMEPAD_AXIS_LEFTX => (
                            0,
                            ui::pc_keyboard::PcGamepadAction::Left,
                            ui::pc_keyboard::PcGamepadAction::Right,
                            egui::Key::ArrowLeft,
                            egui::Key::ArrowRight,
                        ),
                        SDL_GAMEPAD_AXIS_LEFTY => (
                            1,
                            ui::pc_keyboard::PcGamepadAction::Up,
                            ui::pc_keyboard::PcGamepadAction::Down,
                            egui::Key::ArrowUp,
                            egui::Key::ArrowDown,
                        ),
                        _ => return true,
                    };
                let (prev, next) = self.stick_nav.update(a.which.0, slot, a.value);
                if prev == next {
                    return true;
                }
                if next != 0 {
                    let (action, key) = if next < 0 {
                        (neg_act, neg_key)
                    } else {
                        (pos_act, pos_key)
                    };
                    self.nav_repeat.hold(
                        a.which.0,
                        nav_repeat::Input::Axis(a.axis, next > 0),
                        key,
                        Instant::now(),
                    );
                    let mut out = Vec::new();
                    let _ = self
                        .overlay
                        .pc_keyboard
                        .handle_gamepad_action(action, &mut out);
                    if let Some((streaming, _)) = self.streaming.as_mut() {
                        Self::send_pc_keyboard_events(streaming, &out);
                        streaming.needs_redraw = true;
                    }
                } else {
                    self.nav_repeat
                        .release(a.which.0, nav_repeat::Input::Axis(a.axis, prev > 0));
                }
                true
            }
            _ => true,
        }
    }

    fn dispatch_sc26_pc_keyboard_events(&mut self, events: &[SDL_Event]) {
        for event in events {
            // SAFETY: reading event type and matching union fields.
            let kind = SDL_EventType(unsafe { event.r#type });
            if kind == SDL_EVENT_GAMEPAD_REMOVED {
                // SAFETY: `kind == SDL_EVENT_GAMEPAD_REMOVED` guarantees `event.gdevice` is active.
                let pad_id = unsafe { event.gdevice.which.0 };
                self.stick_nav.remove_pad(pad_id);
                self.nav_repeat.remove_pad(pad_id);
                continue;
            }
            if self.overlay.pc_keyboard.visible {
                let _ = self.dispatch_pc_keyboard_gamepad(event, kind);
            }
        }
    }

    fn repeat_pc_keyboard_navigation(&mut self) -> bool {
        let keys = self.nav_repeat.due(Instant::now(), |pad, input| {
            let sc26_held = match input {
                nav_repeat::Input::Button(button) => {
                    self.pads.sc26_nav_held(pad, Some(button), None)
                }
                nav_repeat::Input::Axis(axis, positive) => {
                    self.pads.sc26_nav_held(pad, None, Some((axis, positive)))
                }
            };
            if let Some(held) = sc26_held {
                return held;
            }
            // SAFETY: SDL gamepad queries on the main thread; a null gamepad has left.
            unsafe {
                let gamepad = SDL_GetGamepadFromID(SDL_JoystickID(pad));
                if gamepad.is_null() {
                    return false;
                }
                match input {
                    nav_repeat::Input::Button(button) => {
                        SDL_GetGamepadButton(gamepad, SDL_GamepadButton(i32::from(button)))
                    }
                    nav_repeat::Input::Axis(axis, positive) => {
                        let value = i32::from(SDL_GetGamepadAxis(
                            gamepad,
                            SDL_GamepadAxis(i32::from(axis)),
                        ));
                        if positive {
                            value > 12000
                        } else {
                            value < -12000
                        }
                    }
                }
            }
        });
        let mut stepped = false;
        let mut out = Vec::new();
        for key in keys {
            let action = match key {
                egui::Key::ArrowUp => Some(ui::pc_keyboard::PcGamepadAction::Up),
                egui::Key::ArrowDown => Some(ui::pc_keyboard::PcGamepadAction::Down),
                egui::Key::ArrowLeft => Some(ui::pc_keyboard::PcGamepadAction::Left),
                egui::Key::ArrowRight => Some(ui::pc_keyboard::PcGamepadAction::Right),
                _ => None,
            };
            if let Some(action) = action {
                let _ = self
                    .overlay
                    .pc_keyboard
                    .handle_gamepad_action(action, &mut out);
                stepped = true;
            }
        }
        if !out.is_empty()
            && let Some((streaming, _)) = self.streaming.as_mut()
        {
            Self::send_pc_keyboard_events(streaming, &out);
        }
        stepped
    }
}

/// Side effects returned by [`apply_mcp_bridge_controls`] for the stream to execute.
#[derive(Default)]
struct McpBridgeControlOutcome {
    releases: Vec<nightjar_core::http::native_api::mcp_ipc::HeldRelease>,
    raise_keys: bool,
    needs_redraw: bool,
}

/// Applies panic kill-switch, prior physical human-input epoch synchronization, and pending
/// local MCP agent banner actions in strict safety order:
///
/// 1. Panic kill-switch (if triggered).
/// 2. Drain / synchronize prior `human_input_epoch` **before** applying `pending_action`, so
///    mouse movement on the way to clicking **Approve session** or **Reset** never immediately
///    pauses or preempts the newly approved lease.
/// 3. Apply the local UI banner action (`Approve`, `Deny`, `PauseAgent`, `TakeOver`, `Reset`,
///    or `ToggleFeed`).
fn apply_mcp_bridge_controls(
    bridge: &mcp_bridge::McpBridge,
    panic_kill: bool,
    pending_action: Option<ui::stream_hud::AgentBannerAction>,
    human_input_epoch: u64,
) -> McpBridgeControlOutcome {
    let mut out = McpBridgeControlOutcome::default();
    if panic_kill {
        out.releases.push(bridge.trigger_panic_kill_switch());
        out.raise_keys = true;
        out.needs_redraw = true;
    }
    if let Some(held) = bridge.sync_human_input_epoch(human_input_epoch) {
        out.releases.push(held);
        out.raise_keys = true;
        out.needs_redraw = true;
    }
    if let Some(action) = pending_action {
        match action {
            ui::stream_hud::AgentBannerAction::PauseAgent => {
                if let Some(held) = bridge.pause_for_human() {
                    out.releases.push(held);
                }
                out.raise_keys = true;
                out.needs_redraw = true;
            }
            ui::stream_hud::AgentBannerAction::TakeOver => {
                out.releases.push(bridge.trigger_panic_kill_switch());
                out.raise_keys = true;
                out.needs_redraw = true;
            }
            ui::stream_hud::AgentBannerAction::ToggleFeed => {
                out.needs_redraw = true;
            }
            ui::stream_hud::AgentBannerAction::Approve => {
                if let Err(e) = bridge.approve_session() {
                    eprintln!("nightjar: MCP approve_session failed: {e}");
                }
                out.needs_redraw = true;
            }
            ui::stream_hud::AgentBannerAction::Deny => {
                out.releases.push(bridge.deny_session());
                out.raise_keys = true;
                out.needs_redraw = true;
            }
            ui::stream_hud::AgentBannerAction::Reset => {
                bridge.reset_killed();
                out.needs_redraw = true;
            }
        }
    }
    out
}

/// Whether the current MCP agent HUD state requires releasing stream mouse capture so the
/// operator has a visible, free local pointer to interact with the banner (`Approve session`,
/// `Deny`, `Pause`, `Take over`, `Actions`) without leaking clicks or relative motion to the
/// remote PC.
///
/// - `AwaitingApproval` ALWAYS releases capture (in both relative and absolute modes) because
///   Approve/Deny are pointer-only decisions with no keyboard shortcut.
/// - `Active` releases **relative** mouse capture (`!absolute_mouse`) so the operator is not
///   locked behind a hidden cursor while the AI agent controls the remote PC.
pub(crate) fn agent_banner_requires_capture_release(
    hud: Option<&nightjar_core::http::native_api::mcp_ipc::AgentHudSnapshot>,
    absolute_mouse: bool,
) -> bool {
    let Some(hud) = hud else {
        return false;
    };
    use nightjar_core::http::native_api::mcp_ipc::AgentState;
    match hud.state {
        AgentState::AwaitingApproval => true,
        AgentState::Active => !absolute_mouse,
        AgentState::Disabled | AgentState::Idle | AgentState::HumanPaused | AgentState::Killed => {
            false
        }
    }
}

fn apply_agent_banner_local_pointer(
    overlay: &mut overlay::StreamOverlay,
    gui: &mut Gui,
    local: overlay::AgentBannerLocalPointer,
    needs_redraw: &mut bool,
) {
    if !overlay.floating_orb.dragging && !overlay.floating_orb.pointer_down {
        overlay.floating_orb.hovered = false;
    }
    match local {
        overlay::AgentBannerLocalPointer::SwallowOnly => {}
        overlay::AgentBannerLocalPointer::Move(pos) => {
            gui.push(egui::Event::PointerMoved(pos));
        }
        overlay::AgentBannerLocalPointer::Press(pos) => {
            gui.push(egui::Event::PointerMoved(pos));
            gui.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
        }
        overlay::AgentBannerLocalPointer::Release { pos, pointer_gone } => {
            gui.push(egui::Event::PointerMoved(pos));
            gui.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            if pointer_gone {
                gui.pointer_gone();
            }
        }
        overlay::AgentBannerLocalPointer::PointerGone => {
            gui.pointer_gone();
        }
    }
    *needs_redraw = true;
}

/// Routes a single stream-window SDL event against the MCP AI agent safety/approval/killed banner
/// across mouse, direct touch, native stylus/pen, and synthetic SDL touch/pen-mouse duplicates.
///
/// Returns `true` when the event is consumed locally by the banner and MUST NOT reach the
/// floating orb, launch curtain, `streaming.handle`, or remote PC.
pub(crate) fn route_stream_event_to_agent_banner(
    overlay: &mut overlay::StreamOverlay,
    gui: &mut Gui,
    event: &SDL_Event,
    scale: Scale,
    is_captured_relative: bool,
    direct_touch: bool,
    needs_redraw: &mut bool,
) -> bool {
    // SAFETY: `event.r#type` is the common leading field of `SDL_Event`.
    let kind = SDL_EventType(unsafe { event.r#type });
    if kind == SDL_EVENT_WINDOW_FOCUS_LOST {
        if overlay.reset_agent_banner_all() {
            gui.pointer_gone();
            *needs_redraw = true;
        }
        return false;
    }
    if kind == SDL_EVENT_WINDOW_MOUSE_LEAVE {
        if overlay.reset_agent_banner_pointer() {
            gui.pointer_gone();
            *needs_redraw = true;
        }
        return false;
    }

    let has_banner_or_active =
        overlay.agent_banner_rect.is_some() || overlay.agent_banner_any_pointer_active();
    if !has_banner_or_active {
        if overlay.reset_agent_banner_all() {
            gui.pointer_gone();
            *needs_redraw = true;
        }
        return false;
    }

    // 1. Direct touch events (`SDL_EVENT_FINGER_*`) carry absolute normalized window coordinates
    //    even while mouse capture is relative; isolate any sequence starting inside the banner.
    if direct_touch
        && matches!(
            kind,
            SDL_EVENT_FINGER_DOWN
                | SDL_EVENT_FINGER_MOTION
                | SDL_EVENT_FINGER_UP
                | SDL_EVENT_FINGER_CANCELED
        )
    {
        // SAFETY: union member matches the touch finger event checked above.
        let f = unsafe { event.tfinger };
        let pos = gui.sdl_point_to_egui(f.x * scale.size.x, f.y * scale.size.y, scale);
        let touch_ev = match kind {
            SDL_EVENT_FINGER_DOWN => overlay::AgentBannerTouchEvent::Down {
                finger_id: f.fingerID.0,
                pos,
            },
            SDL_EVENT_FINGER_MOTION => overlay::AgentBannerTouchEvent::Motion {
                finger_id: f.fingerID.0,
                pos,
            },
            SDL_EVENT_FINGER_UP => overlay::AgentBannerTouchEvent::Up {
                finger_id: f.fingerID.0,
                pos,
            },
            _ => overlay::AgentBannerTouchEvent::Canceled {
                finger_id: f.fingerID.0,
            },
        };
        match overlay.route_agent_banner_touch(touch_ev) {
            overlay::AgentBannerContactRouting::ConsumeLocally(local) => {
                apply_agent_banner_local_pointer(overlay, gui, local, needs_redraw);
                return true;
            }
            overlay::AgentBannerContactRouting::PassToStreamAndClearHover => {
                gui.pointer_gone();
                *needs_redraw = true;
            }
            overlay::AgentBannerContactRouting::PassToStream => {}
        }
        return false;
    }

    // 2. Native SDL3 stylus/pen events (`SDL_EVENT_PEN_*`) carry absolute window coordinates
    //    even while mouse capture is relative; isolate strokes, barrel buttons, and hover inside
    //    the banner so stylus input never leaks to a touch/pen-capable remote PC.
    if matches!(
        kind,
        SDL_EVENT_PEN_PROXIMITY_IN
            | SDL_EVENT_PEN_PROXIMITY_OUT
            | SDL_EVENT_PEN_MOTION
            | SDL_EVENT_PEN_DOWN
            | SDL_EVENT_PEN_UP
            | SDL_EVENT_PEN_AXIS
            | SDL_EVENT_PEN_BUTTON_DOWN
            | SDL_EVENT_PEN_BUTTON_UP
    ) {
        // SAFETY: each branch reads only the union member matching `kind`.
        let pen_ev = unsafe {
            match kind {
                SDL_EVENT_PEN_PROXIMITY_IN => overlay::AgentBannerPenEvent::ProximityIn {
                    pen_id: event.pproximity.which.0,
                },
                SDL_EVENT_PEN_PROXIMITY_OUT => overlay::AgentBannerPenEvent::ProximityOut {
                    pen_id: event.pproximity.which.0,
                },
                SDL_EVENT_PEN_MOTION => overlay::AgentBannerPenEvent::Motion {
                    pen_id: event.pmotion.which.0,
                    pos: gui.sdl_point_to_egui(event.pmotion.x, event.pmotion.y, scale),
                    tip_down: (event.pmotion.pen_state & SDL_PEN_INPUT_DOWN)
                        != SDL_PenInputFlags(0),
                },
                SDL_EVENT_PEN_DOWN => overlay::AgentBannerPenEvent::Down {
                    pen_id: event.ptouch.which.0,
                    pos: gui.sdl_point_to_egui(event.ptouch.x, event.ptouch.y, scale),
                },
                SDL_EVENT_PEN_UP => overlay::AgentBannerPenEvent::Up {
                    pen_id: event.ptouch.which.0,
                    pos: gui.sdl_point_to_egui(event.ptouch.x, event.ptouch.y, scale),
                },
                SDL_EVENT_PEN_AXIS => overlay::AgentBannerPenEvent::Axis {
                    pen_id: event.paxis.which.0,
                    pos: gui.sdl_point_to_egui(event.paxis.x, event.paxis.y, scale),
                    tip_down: (event.paxis.pen_state & SDL_PEN_INPUT_DOWN) != SDL_PenInputFlags(0),
                },
                SDL_EVENT_PEN_BUTTON_DOWN => overlay::AgentBannerPenEvent::ButtonDown {
                    pen_id: event.pbutton.which.0,
                    pos: gui.sdl_point_to_egui(event.pbutton.x, event.pbutton.y, scale),
                    button: event.pbutton.button,
                },
                _ => overlay::AgentBannerPenEvent::ButtonUp {
                    pen_id: event.pbutton.which.0,
                    pos: gui.sdl_point_to_egui(event.pbutton.x, event.pbutton.y, scale),
                    button: event.pbutton.button,
                },
            }
        };
        match overlay.route_agent_banner_pen(pen_ev) {
            overlay::AgentBannerContactRouting::ConsumeLocally(local) => {
                apply_agent_banner_local_pointer(overlay, gui, local, needs_redraw);
                return true;
            }
            overlay::AgentBannerContactRouting::PassToStreamAndClearHover => {
                gui.pointer_gone();
                *needs_redraw = true;
            }
            overlay::AgentBannerContactRouting::PassToStream => {}
        }
        return false;
    }

    // 3. Mouse events (real mouse + synthetic SDL touch-mouse / pen-mouse duplicates).
    if matches!(
        kind,
        SDL_EVENT_MOUSE_MOTION
            | SDL_EVENT_MOUSE_BUTTON_DOWN
            | SDL_EVENT_MOUSE_BUTTON_UP
            | SDL_EVENT_MOUSE_WHEEL
    ) {
        // SAFETY: union member matches the mouse event variant checked above.
        let (which, banner_event) = unsafe {
            match kind {
                SDL_EVENT_MOUSE_MOTION => (
                    event.motion.which,
                    overlay::AgentBannerMouseEvent::Motion {
                        pos: gui.sdl_point_to_egui(event.motion.x, event.motion.y, scale),
                        buttons_down: event.motion.state.0 != 0,
                    },
                ),
                SDL_EVENT_MOUSE_BUTTON_DOWN => (
                    event.button.which,
                    overlay::AgentBannerMouseEvent::ButtonDown {
                        pos: gui.sdl_point_to_egui(event.button.x, event.button.y, scale),
                        button: event.button.button,
                    },
                ),
                SDL_EVENT_MOUSE_BUTTON_UP => (
                    event.button.which,
                    overlay::AgentBannerMouseEvent::ButtonUp {
                        pos: gui.sdl_point_to_egui(event.button.x, event.button.y, scale),
                        button: event.button.button,
                    },
                ),
                _ => (
                    event.wheel.which,
                    overlay::AgentBannerMouseEvent::Wheel {
                        pos: gui.sdl_point_to_egui(event.wheel.mouse_x, event.wheel.mouse_y, scale),
                    },
                ),
            }
        };
        // Swallow SDL's synthetic touch/pen mouse events targeting the banner or belonging to an
        // active banner touch/pen sequence so native touch/pen routing drives egui once without
        // double-clicks or leaking clicks to the remote stream.
        if matches!(which, SDL_TOUCH_MOUSEID | SDL_PEN_MOUSEID) {
            if overlay.route_agent_banner_synthetic_mouse(which == SDL_PEN_MOUSEID, banner_event) {
                *needs_redraw = true;
                return true;
            }
            return false;
        }
        let mouse_eligible = (!is_captured_relative
            || overlay.agent_banner_requires_local_pointer())
            && !stream::direct_motion::sent(event);
        if !mouse_eligible {
            if overlay.reset_agent_banner_pointer() {
                gui.pointer_gone();
                *needs_redraw = true;
            }
            return false;
        }
        match overlay.route_agent_banner_mouse(banner_event) {
            overlay::AgentBannerPointerRouting::ConsumeLocally => {
                if !overlay.floating_orb.dragging && !overlay.floating_orb.pointer_down {
                    overlay.floating_orb.hovered = false;
                }
                gui.handle(event, scale);
                *needs_redraw = true;
                return true;
            }
            overlay::AgentBannerPointerRouting::PassToStreamAndClearHover => {
                gui.pointer_gone();
                *needs_redraw = true;
            }
            overlay::AgentBannerPointerRouting::PassToStream => {}
        }
    }
    false
}

/// Shared keyboard-aware mouse capture policy for closing the built-in PC virtual keyboard or
/// closing Control Center while the virtual keyboard stays visible (covering both relative and
/// absolute mouse modes).
///
/// - While `vk_visible`, `menu_visible`, or `curtain_down` is true, capture MUST stay `false`.
/// - When closing the virtual keyboard, capture is restored ONLY if it was captured beforehand
///   (`Some(true)`), never force-capturing when the user had already released mouse capture.
#[cfg(test)]
pub(crate) fn virtual_keyboard_capture_target(
    vk_visible: bool,
    menu_visible: bool,
    curtain_down: bool,
    capture_before_vk: Option<bool>,
) -> bool {
    if vk_visible || menu_visible || curtain_down {
        return false;
    }
    capture_before_vk.unwrap_or(false)
}

/// Decision for a physical hardware keyboard key-down while the built-in PC virtual keyboard is
/// visible (stream chords `PcKeyboard`, `StreamControls`, `Disconnect`, `Screenshot`, and panic
/// kill are handled before this helper).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PcKeyboardKeyDownDecision {
    /// Dismiss the auto-opened virtual keyboard and let the first physical keystroke pass straight
    /// through to the remote stream.
    DismissAutoAndForwardToStream,
    /// Close the manually opened virtual keyboard locally (on `Escape`) and consume the key.
    CloseManuallyAndConsume,
    /// Keep the manually opened virtual keyboard open and consume the key locally.
    ConsumeInKeyboard,
}

pub(crate) fn pc_keyboard_keydown_decision(
    auto_opened: bool,
    scancode: SDL_Scancode,
    repeat: bool,
) -> PcKeyboardKeyDownDecision {
    if auto_opened {
        PcKeyboardKeyDownDecision::DismissAutoAndForwardToStream
    } else if !repeat && scancode == SDL_SCANCODE_ESCAPE {
        PcKeyboardKeyDownDecision::CloseManuallyAndConsume
    } else {
        PcKeyboardKeyDownDecision::ConsumeInKeyboard
    }
}

pub(crate) fn pc_keyboard_gamepad_button(
    button: SDL_GamepadButton,
    swap_face_buttons: bool,
) -> Option<ui::pc_keyboard::PcGamepadAction> {
    use ui::pc_keyboard::PcGamepadAction;
    match button {
        SDL_GAMEPAD_BUTTON_DPAD_UP => Some(PcGamepadAction::Up),
        SDL_GAMEPAD_BUTTON_DPAD_DOWN => Some(PcGamepadAction::Down),
        SDL_GAMEPAD_BUTTON_DPAD_LEFT => Some(PcGamepadAction::Left),
        SDL_GAMEPAD_BUTTON_DPAD_RIGHT => Some(PcGamepadAction::Right),
        SDL_GAMEPAD_BUTTON_SOUTH => Some(if swap_face_buttons {
            PcGamepadAction::Close
        } else {
            PcGamepadAction::PressFocused
        }),
        SDL_GAMEPAD_BUTTON_EAST => Some(if swap_face_buttons {
            PcGamepadAction::PressFocused
        } else {
            PcGamepadAction::Close
        }),
        SDL_GAMEPAD_BUTTON_WEST => Some(PcGamepadAction::Backspace),
        SDL_GAMEPAD_BUTTON_NORTH => Some(PcGamepadAction::Space),
        SDL_GAMEPAD_BUTTON_LEFT_SHOULDER => Some(PcGamepadAction::ToggleShift),
        SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER => Some(PcGamepadAction::SwitchLayout),
        SDL_GAMEPAD_BUTTON_START => Some(PcGamepadAction::Enter),
        _ => None,
    }
}

fn pc_keyboard_repeat_key(action: ui::pc_keyboard::PcGamepadAction) -> Option<egui::Key> {
    use ui::pc_keyboard::PcGamepadAction;
    match action {
        PcGamepadAction::Up => Some(egui::Key::ArrowUp),
        PcGamepadAction::Down => Some(egui::Key::ArrowDown),
        PcGamepadAction::Left => Some(egui::Key::ArrowLeft),
        PcGamepadAction::Right => Some(egui::Key::ArrowRight),
        _ => None,
    }
}

fn read_local_clipboard_text() -> Result<String, String> {
    // SAFETY: SDL clipboard calls run on the main thread; returned buffer is freed with SDL_free.
    unsafe {
        if !SDL_HasClipboardText() {
            return Ok(String::new());
        }
        let ptr = SDL_GetClipboardText();
        if ptr.is_null() {
            return Err(sdl::error());
        }
        let text = std::ffi::CStr::from_ptr(ptr).to_string_lossy().into_owned();
        SDL_free(ptr.cast());
        Ok(text)
    }
}

fn write_local_clipboard_text(text: &str) -> Result<(), String> {
    let cstr =
        std::ffi::CString::new(text).map_err(|_| "clipboard text contains NUL byte".to_owned())?;
    // SAFETY: SDL clipboard call on the main thread with a valid NUL-terminated string.
    if unsafe { SDL_SetClipboardText(cstr.as_ptr()) } {
        Ok(())
    } else {
        Err(sdl::error())
    }
}

pub(crate) use super::overlay::menu_step;

/// The stream's window mode: gamescope scales the window itself, so no exclusive mode change there.
/// Straight to the display (`kms`) the window keeps the display's mode at any setting: a window
/// size or an exclusive mode would make SDL's KMSDRM set the mode nearest it, and the stream's
/// own mode (its rate at the display's size) is the video planes' (`kms_scanout`).
pub(crate) fn stream_window_mode(mode: WindowMode, gamescope: bool, kms: bool) -> WindowMode {
    match mode {
        _ if kms => WindowMode::Borderless,
        WindowMode::Fullscreen if gamescope => WindowMode::Borderless,
        mode => mode,
    }
}

/// Whether leaving a session should restore the launcher's own window mode: an automatic
/// reconnect immediately launches the next stream on the same fullscreen/borderless surface.
pub(crate) fn restores_launcher_window_mode_on_exit(reconnecting: bool) -> bool {
    !reconnecting
}

/// A setting that needs the GPU renderer, off for a stream straight to the display where the
/// renderer could not be made (`kms::without_gpu`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) const KMS_GPU_OFF: &str = strings::en(
    "{} is off for this stream: the GPU renderer could not be made while drawing straight to the display.",
);

/// An HDR stream under gamescope without HDR output plays in SDR and says so (handheld.rs).
pub(crate) const HDR_OFF_NOTE: &str =
    strings::en("HDR is off: gamescope offers no HDR output here, so this stream is in SDR.");

/// The toast a stream starts with: a network warning, the PyroWave fallback and what became of
/// 4:4:4 and 10-bit SDR, else the way to the Control Center: `pad`, the controller's
/// ([`pad_menu_hint`], under gamescope and on an Apple TV), or the stream hotkeys where `keys`
/// (a keyboard in hand, `InputSource::names_keys`); else nothing.
pub(crate) fn start_toast(
    warning: Option<&str>,
    color: Option<&str>,
    pad: Option<String>,
    keys: bool,
) -> String {
    let lines: Vec<&str> = warning.into_iter().chain(color).collect();
    if !lines.is_empty() {
        lines.join("\n")
    } else {
        pad.or_else(|| keys.then(controls_hint)).unwrap_or_default()
    }
}

/// Under gamescope, where the controller is the input and Steam keeps the Guide button, the
/// start toast names the chosen "Buttons to show/hide the Control Center" (`name`, as the controller
/// names its buttons; `start_back`, Start+Back in the names of a controller that is no Xbox's);
/// None when it is Unset (the hotkeys then), or the same as the quit combo.
pub(crate) fn pad_menu_hint(
    menu: crate::config::GamepadMenuCombo,
    quit: crate::config::GamepadQuitCombo,
    start_back: Option<String>,
    name: impl Fn(crate::config::GamepadQuitCombo) -> String,
) -> Option<String> {
    use crate::config::GamepadMenuCombo;
    match (menu, menu.quit()) {
        (GamepadMenuCombo::Unset, _) => None,
        (_, None) => Some(match start_back {
            Some(names) => trf("{} opens the Control Center", &[&names]),
            None => tr("Start+Back opens the Control Center").to_owned(),
        }),
        (_, Some(combo)) if combo == quit => None,
        (_, Some(combo)) => Some(trf("{} opens the Control Center", &[&name(combo)])),
    }
}

/// The stream hotkeys that open the controls, disconnect and release input, as they are bound.
fn controls_hint() -> String {
    use shortcuts::{Chord, chord_for};
    let keys = |action| chord_for(Scope::Stream, action).map(Chord::text);
    let parts = [
        keys(Action::StreamControls).map(|k| trf("{} opens controls", &[&k])),
        keys(Action::Disconnect).map(|k| trf("{} disconnects", &[&k])),
        keys(Action::Capture).map(|k| trf("{} releases input", &[&k])),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod pc_keyboard_routing_tests {
    use super::*;
    use ui::pc_keyboard::PcGamepadAction;

    #[test]
    fn gamepad_buttons_map_cleanly_for_xbox_and_swapped_nintendo_layouts() {
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_DPAD_UP, false),
            Some(PcGamepadAction::Up)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_DPAD_DOWN, false),
            Some(PcGamepadAction::Down)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_DPAD_LEFT, false),
            Some(PcGamepadAction::Left)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_DPAD_RIGHT, false),
            Some(PcGamepadAction::Right)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_SOUTH, false),
            Some(PcGamepadAction::PressFocused)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_EAST, false),
            Some(PcGamepadAction::Close)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_SOUTH, true),
            Some(PcGamepadAction::Close)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_EAST, true),
            Some(PcGamepadAction::PressFocused)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_WEST, false),
            Some(PcGamepadAction::Backspace)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_NORTH, false),
            Some(PcGamepadAction::Space)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_LEFT_SHOULDER, false),
            Some(PcGamepadAction::ToggleShift)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER, false),
            Some(PcGamepadAction::SwitchLayout)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_START, false),
            Some(PcGamepadAction::Enter)
        );
        assert_eq!(
            pc_keyboard_gamepad_button(SDL_GAMEPAD_BUTTON_BACK, false),
            None
        );
    }

    #[test]
    fn desktop_pc_keyboard_hotkey_resolves_to_action_pc_keyboard() {
        shortcuts::isolate_thread_hotkeys_for_test();
        let ctrl_alt_shift = SDL_Keymod(SDL_KMOD_LCTRL.0 | SDL_KMOD_LALT.0 | SDL_KMOD_LSHIFT.0);
        assert_eq!(
            shortcuts_runtime::key_action(Scope::Stream, SDL_SCANCODE_K, ctrl_alt_shift),
            Some(Action::PcKeyboard)
        );
        assert_eq!(
            shortcuts_runtime::key_action(Scope::Stream, SDL_SCANCODE_K, SDL_KMOD_NONE),
            None
        );
    }

    #[test]
    fn agent_banner_pointer_routing_captures_full_click_sequence_and_suppresses_remote_stream() {
        use overlay::{AgentBannerMouseEvent, AgentBannerPointerRouting};

        let mut ov = overlay::StreamOverlay::default();
        let rect = egui::Rect::from_min_size(egui::pos2(300.0, 12.0), egui::vec2(420.0, 44.0));
        ov.agent_banner_rect = Some(rect);
        let inside = rect.center();
        let outside = egui::pos2(80.0, 400.0);

        // Hover over banner consumes locally so remote cursor/human_input_epoch are untouched.
        assert_eq!(
            ov.route_agent_banner_mouse(AgentBannerMouseEvent::Motion {
                pos: inside,
                buttons_down: false,
            }),
            AgentBannerPointerRouting::ConsumeLocally
        );
        assert!(!ov.agent_banner_pointer_active);

        // Press inside banner starts a captured sequence; dragging outside and releasing outside
        // STILL consumes the entire press-to-release sequence locally (never reaches remote stream!).
        assert_eq!(
            ov.route_agent_banner_mouse(AgentBannerMouseEvent::ButtonDown {
                pos: inside,
                button: SDL_BUTTON_LEFT as u8,
            }),
            AgentBannerPointerRouting::ConsumeLocally
        );
        assert!(ov.agent_banner_pointer_active);
        assert_eq!(
            ov.route_agent_banner_mouse(AgentBannerMouseEvent::Motion {
                pos: outside,
                buttons_down: true,
            }),
            AgentBannerPointerRouting::ConsumeLocally
        );
        assert_eq!(
            ov.route_agent_banner_mouse(AgentBannerMouseEvent::Wheel { pos: outside }),
            AgentBannerPointerRouting::ConsumeLocally
        );
        assert_eq!(
            ov.route_agent_banner_mouse(AgentBannerMouseEvent::ButtonUp {
                pos: outside,
                button: SDL_BUTTON_LEFT as u8,
            }),
            AgentBannerPointerRouting::ConsumeLocally
        );
        assert!(!ov.agent_banner_pointer_active);

        // Subsequent click outside the banner passes cleanly to the stream.
        assert_eq!(
            ov.route_agent_banner_mouse(AgentBannerMouseEvent::ButtonDown {
                pos: outside,
                button: SDL_BUTTON_LEFT as u8,
            }),
            AgentBannerPointerRouting::PassToStream
        );

        // External drag started on the remote stream crossing over the banner must NOT be stolen.
        assert_eq!(
            ov.route_agent_banner_mouse(AgentBannerMouseEvent::Motion {
                pos: inside,
                buttons_down: true,
            }),
            AgentBannerPointerRouting::PassToStream
        );
        assert_eq!(
            ov.route_agent_banner_mouse(AgentBannerMouseEvent::ButtonUp {
                pos: inside,
                button: SDL_BUTTON_LEFT as u8,
            }),
            AgentBannerPointerRouting::PassToStream
        );

        // Hovering banner then moving off clears egui hover once and passes through.
        assert_eq!(
            ov.route_agent_banner_mouse(AgentBannerMouseEvent::Motion {
                pos: inside,
                buttons_down: false,
            }),
            AgentBannerPointerRouting::ConsumeLocally
        );
        assert_eq!(
            ov.route_agent_banner_mouse(AgentBannerMouseEvent::Motion {
                pos: outside,
                buttons_down: false,
            }),
            AgentBannerPointerRouting::PassToStreamAndClearHover
        );
        assert_eq!(
            ov.route_agent_banner_mouse(AgentBannerMouseEvent::Motion {
                pos: outside,
                buttons_down: false,
            }),
            AgentBannerPointerRouting::PassToStream
        );
    }

    #[test]
    fn approving_or_resetting_via_banner_drains_prior_human_epoch_without_immediate_takeover() {
        use nightjar_core::http::native_api::mcp_ipc::{
            AgentControlAction, AgentGuardConfig, AgentState, IPC_PROTOCOL_VERSION, McpIpcRequest,
            McpOp, McpProfile,
        };
        use std::sync::Arc;

        let wake: crate::hosts::Waker = Arc::new(|| {});
        let bridge = mcp_bridge::McpBridge::new_for_test(
            AgentGuardConfig {
                enabled: true,
                require_session_approval: true,
                human_takeover_cooldown_ms: 5_000,
                ..AgentGuardConfig::default()
            },
            wake,
        );

        // Agent requests control -> AwaitingApproval.
        let req = bridge.dispatch_ipc_for_test(McpIpcRequest {
            id: 1,
            version: IPC_PROTOCOL_VERSION,
            profile: McpProfile::ComputerUse,
            op: McpOp::AgentControl {
                action: AgentControlAction::RequestControl,
                reason: Some("test".to_owned()),
                limit: None,
            },
        });
        assert!(req.ok);
        assert_eq!(bridge.hud_snapshot().state, AgentState::AwaitingApproval);

        // User moved the mouse across the stream window toward the top-center banner (advancing
        // `human_input_epoch` from 0 -> 7), then clicked "Approve session" (which is consumed
        // locally by `route_agent_banner_mouse` and does NOT advance `human_input_epoch`).
        let outcome = apply_mcp_bridge_controls(
            &bridge,
            false,
            Some(ui::stream_hud::AgentBannerAction::Approve),
            7,
        );
        assert!(outcome.needs_redraw);
        assert!(!outcome.raise_keys);
        assert_eq!(
            bridge.hud_snapshot().state,
            AgentState::Active,
            "clicking Approve after moving cursor to banner must activate without immediate takeover"
        );

        // Next poll with the same epoch (7) MUST keep the newly approved lease Active!
        let next = apply_mcp_bridge_controls(&bridge, false, None, 7);
        assert!(!next.raise_keys);
        assert_eq!(bridge.hud_snapshot().state, AgentState::Active);

        // Genuine new physical human input (epoch 8) after approval immediately preempts.
        let preempt = apply_mcp_bridge_controls(&bridge, false, None, 8);
        assert!(preempt.raise_keys);
        assert_eq!(bridge.hud_snapshot().state, AgentState::HumanPaused);

        // Kill switch followed by mouse movement (epoch 12) and Reset banner click drains epoch 12
        // before resetting, leaving state Idle cleanly.
        let _ = apply_mcp_bridge_controls(
            &bridge,
            false,
            Some(ui::stream_hud::AgentBannerAction::TakeOver),
            8,
        );
        assert_eq!(bridge.hud_snapshot().state, AgentState::Killed);

        let reset = apply_mcp_bridge_controls(
            &bridge,
            false,
            Some(ui::stream_hud::AgentBannerAction::Reset),
            12,
        );
        assert!(reset.needs_redraw);
        assert_eq!(bridge.hud_snapshot().state, AgentState::Idle);
    }

    #[test]
    fn auto_opened_virtual_keyboard_dismisses_on_physical_typing_while_manual_stays_open() {
        let mut kb = ui::pc_keyboard::PcKeyboardState::default();

        // Auto-opened by host text field: physical key-down dismisses VK and forwards first key.
        kb.open(true);
        assert!(kb.visible && kb.auto_opened);
        assert_eq!(
            pc_keyboard_keydown_decision(kb.auto_opened, SDL_SCANCODE_A, false),
            PcKeyboardKeyDownDecision::DismissAutoAndForwardToStream
        );
        assert_eq!(
            pc_keyboard_keydown_decision(kb.auto_opened, SDL_SCANCODE_ESCAPE, false),
            PcKeyboardKeyDownDecision::DismissAutoAndForwardToStream
        );
        let mut released = Vec::new();
        kb.close(&mut released);
        assert!(!kb.visible && !kb.auto_opened);

        // Manually opened by Control Center or Ctrl+Alt+Shift+K: physical typing stays consumed
        // in keyboard focus until explicitly dismissed with Esc / B / Close / shortcut.
        kb.open(false);
        assert!(kb.visible && !kb.auto_opened);
        assert_eq!(
            pc_keyboard_keydown_decision(kb.auto_opened, SDL_SCANCODE_A, false),
            PcKeyboardKeyDownDecision::ConsumeInKeyboard
        );
        assert_eq!(
            pc_keyboard_keydown_decision(kb.auto_opened, SDL_SCANCODE_ESCAPE, true),
            PcKeyboardKeyDownDecision::ConsumeInKeyboard,
            "held Escape repeat must not close manually opened keyboard twice"
        );
        assert_eq!(
            pc_keyboard_keydown_decision(kb.auto_opened, SDL_SCANCODE_ESCAPE, false),
            PcKeyboardKeyDownDecision::CloseManuallyAndConsume
        );
    }

    #[test]
    fn virtual_keyboard_capture_policy_preserves_prior_capture_and_keeps_vk_uncaptured_after_menu()
    {
        // Case 1: Stream was captured before VK opened -> closing VK restores capture.
        assert!(virtual_keyboard_capture_target(
            false,
            false,
            false,
            Some(true)
        ));

        // Case 2: User had already released mouse capture before VK opened -> closing VK
        // (manually or on text-field auto-close) MUST keep capture released!
        assert!(!virtual_keyboard_capture_target(
            false,
            false,
            false,
            Some(false)
        ));
        assert!(!virtual_keyboard_capture_target(false, false, false, None));

        // Case 3: Control Center closes while VK stays open -> capture stays off in BOTH
        // relative and absolute mouse modes (policy is independent of `streaming.absolute`).
        assert!(!virtual_keyboard_capture_target(
            true,
            false,
            false,
            Some(true)
        ));
        assert!(!virtual_keyboard_capture_target(
            true,
            false,
            false,
            Some(false)
        ));

        // Control Center or launch curtain still open -> never captures even on VK close.
        assert!(!virtual_keyboard_capture_target(
            false,
            true,
            false,
            Some(true)
        ));
        assert!(!virtual_keyboard_capture_target(
            false,
            false,
            true,
            Some(true)
        ));
    }

    fn test_scale_1280x720() -> Scale {
        Scale {
            pixels_per_point: 1.0,
            density: 1.0,
            size: egui::vec2(1280.0, 720.0),
        }
    }

    fn pump_banner_frame(
        gui: &mut Gui,
        overlay: &mut overlay::StreamOverlay,
        time: f64,
    ) -> Option<ui::stream_hud::AgentBannerAction> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
        let events = gui.take_events();
        let mut emitted = None;
        let mut out = gui.ctx.run_ui(
            egui::RawInput {
                time: Some(time),
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(hud) = overlay.agent_hud.as_ref() {
                    let (action, rect) = ui::stream_hud::agent_banner_with_rect(
                        ui.ctx(),
                        hud,
                        &mut overlay.agent_feed_open,
                        12.0,
                    );
                    overlay.agent_banner_rect = rect;
                    emitted = action;
                }
            },
        );
        out.textures_delta.clear();
        emitted
    }

    fn make_touch_event(
        kind: SDL_EventType,
        finger_id: u64,
        x_norm: f32,
        y_norm: f32,
    ) -> SDL_Event {
        // SAFETY: `SDL_Event` is a plain C union; zero-initializing and filling `tfinger` is sound.
        let mut ev: SDL_Event = unsafe { std::mem::zeroed() };
        ev.tfinger.r#type = kind;
        ev.tfinger.touchID = SDL_TouchID(1);
        ev.tfinger.fingerID = SDL_FingerID(finger_id);
        ev.tfinger.x = x_norm;
        ev.tfinger.y = y_norm;
        ev.tfinger.pressure = 1.0;
        ev
    }

    fn make_mouse_event(
        kind: SDL_EventType,
        which: SDL_MouseID,
        x: f32,
        y: f32,
        button: u8,
        down: bool,
        buttons_mask: u32,
    ) -> SDL_Event {
        // SAFETY: `SDL_Event` is a plain C union; zero-initializing and filling the matching variant is sound.
        let mut ev: SDL_Event = unsafe { std::mem::zeroed() };
        match kind {
            SDL_EVENT_MOUSE_MOTION => {
                ev.motion.r#type = kind;
                ev.motion.which = which;
                ev.motion.x = x;
                ev.motion.y = y;
                ev.motion.state = SDL_MouseButtonFlags(buttons_mask);
            }
            SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP => {
                ev.button.r#type = kind;
                ev.button.which = which;
                ev.button.x = x;
                ev.button.y = y;
                ev.button.button = button;
                ev.button.down = down;
            }
            SDL_EVENT_MOUSE_WHEEL => {
                ev.wheel.r#type = kind;
                ev.wheel.which = which;
                ev.wheel.mouse_x = x;
                ev.wheel.mouse_y = y;
                ev.wheel.y = 1.0;
            }
            _ => unreachable!(),
        }
        ev
    }

    fn test_agent_hud(
        state: nightjar_core::http::native_api::mcp_ipc::AgentState,
    ) -> nightjar_core::http::native_api::mcp_ipc::AgentHudSnapshot {
        use nightjar_core::http::native_api::mcp_ipc::{AgentHudSnapshot, AgentState};
        AgentHudSnapshot {
            enabled: true,
            active: state == AgentState::Active,
            paused: state == AgentState::HumanPaused,
            state,
            takeover_hotkey: "Ctrl+Alt+Esc".to_owned(),
            cooldown_remaining_ms: 0,
            recent_actions: Vec::new(),
        }
    }

    #[test]
    fn agent_banner_touch_sequence_is_consumed_locally_and_never_forwarded_to_stream() {
        use nightjar_core::http::native_api::mcp_ipc::AgentState;

        let mut gui = Gui::new();
        let mut ov = overlay::StreamOverlay::default();
        ov.agent_hud = Some(test_agent_hud(AgentState::AwaitingApproval));
        let scale = test_scale_1280x720();
        for t in [1.0, 1.05, 1.1] {
            let _ = pump_banner_frame(&mut gui, &mut ov, t);
        }
        let banner_rect = ov.agent_banner_rect.expect("approval banner rect rendered");
        let approve_center = gui
            .ctx
            .read_response(egui::Id::unique("agent-banner-approve"))
            .expect("Approve button rendered")
            .rect
            .center();
        assert!(banner_rect.contains(approve_center));

        let mut needs_redraw = false;
        let norm_x = approve_center.x / scale.size.x;
        let norm_y = approve_center.y / scale.size.y;

        // Real SDL3 touch-down also emits synthetic `SDL_TOUCH_MOUSEID` mouse events:
        // verify they are swallowed so egui is not double-clicked and nothing reaches the stream.
        let synth_down = make_mouse_event(
            SDL_EVENT_MOUSE_BUTTON_DOWN,
            SDL_TOUCH_MOUSEID,
            approve_center.x,
            approve_center.y,
            SDL_BUTTON_LEFT as u8,
            true,
            1,
        );
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &synth_down,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));

        // Finger 1 taps Approve inside `agent_banner_rect` (even when mouse capture is relative!).
        let f1_down = make_touch_event(SDL_EVENT_FINGER_DOWN, 1, norm_x, norm_y);
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &f1_down,
            scale,
            true,
            true,
            &mut needs_redraw,
        ));
        assert!(ov.agent_banner_any_pointer_active());
        assert_eq!(pump_banner_frame(&mut gui, &mut ov, 1.15), None);

        // Secondary finger 2 touching inside banner is also swallowed locally without leaking.
        let f2_down = make_touch_event(SDL_EVENT_FINGER_DOWN, 2, norm_x, norm_y);
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &f2_down,
            scale,
            true,
            true,
            &mut needs_redraw,
        ));

        // External finger 3 starting OUTSIDE banner passes straight to the remote stream!
        let f3_down = make_touch_event(SDL_EVENT_FINGER_DOWN, 3, 0.1, 0.8);
        assert!(!route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &f3_down,
            scale,
            true,
            true,
            &mut needs_redraw,
        ));
        // External finger 3 dragging over the banner MUST NOT be stolen mid-stroke.
        let f3_over = make_touch_event(SDL_EVENT_FINGER_MOTION, 3, norm_x, norm_y);
        assert!(!route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &f3_over,
            scale,
            true,
            true,
            &mut needs_redraw,
        ));

        // Finger 1 moves slightly and lifts on Approve -> triggers Approve action locally!
        let synth_up = make_mouse_event(
            SDL_EVENT_MOUSE_BUTTON_UP,
            SDL_TOUCH_MOUSEID,
            approve_center.x,
            approve_center.y,
            SDL_BUTTON_LEFT as u8,
            false,
            0,
        );
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &synth_up,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));
        let f1_up = make_touch_event(SDL_EVENT_FINGER_UP, 1, norm_x, norm_y);
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &f1_up,
            scale,
            true,
            true,
            &mut needs_redraw,
        ));
        assert_eq!(
            pump_banner_frame(&mut gui, &mut ov, 1.2),
            Some(ui::stream_hud::AgentBannerAction::Approve),
            "tapping Approve on touchscreen must trigger Approve locally"
        );

        // Finger 2 drags outside banner and lifts -> STILL consumed locally, never leaks!
        let f2_move_out = make_touch_event(SDL_EVENT_FINGER_MOTION, 2, 0.1, 0.9);
        let f2_up_out = make_touch_event(SDL_EVENT_FINGER_UP, 2, 0.1, 0.9);
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &f2_move_out,
            scale,
            true,
            true,
            &mut needs_redraw,
        ));
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &f2_up_out,
            scale,
            true,
            true,
            &mut needs_redraw,
        ));
        assert!(!ov.agent_banner_any_pointer_active());
    }

    #[test]
    fn agent_banner_pen_sequence_is_consumed_locally_and_never_forwarded_to_stream() {
        use nightjar_core::http::native_api::mcp_ipc::AgentState;

        let mut gui = Gui::new();
        let mut ov = overlay::StreamOverlay::default();
        ov.agent_hud = Some(test_agent_hud(AgentState::Active));
        let scale = test_scale_1280x720();
        for t in [1.0, 1.05, 1.1] {
            let _ = pump_banner_frame(&mut gui, &mut ov, t);
        }
        let takeover_center = gui
            .ctx
            .read_response(egui::Id::unique("agent-banner-takeover"))
            .expect("Take over button rendered")
            .rect
            .center();

        let mut needs_redraw = false;

        // Pen hover over banner consumes locally (never forwards to remote pen stream).
        // SAFETY: zero-initializing `SDL_Event` and populating pen fields is sound.
        let mut hover: SDL_Event = unsafe { std::mem::zeroed() };
        hover.pmotion.r#type = SDL_EVENT_PEN_MOTION;
        hover.pmotion.which = SDL_PenID(7);
        hover.pmotion.x = takeover_center.x;
        hover.pmotion.y = takeover_center.y;
        hover.pmotion.pen_state = SDL_PenInputFlags(0);
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &hover,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));

        // Synthetic SDL pen-mouse down on banner is swallowed cleanly.
        let synth_pen_down = make_mouse_event(
            SDL_EVENT_MOUSE_BUTTON_DOWN,
            SDL_PEN_MOUSEID,
            takeover_center.x,
            takeover_center.y,
            SDL_BUTTON_LEFT as u8,
            true,
            1,
        );
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &synth_pen_down,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));

        // Pen tip down on Take over button starts banner-owned stroke.
        let mut down: SDL_Event = unsafe { std::mem::zeroed() };
        down.ptouch.r#type = SDL_EVENT_PEN_DOWN;
        down.ptouch.which = SDL_PenID(7);
        down.ptouch.x = takeover_center.x;
        down.ptouch.y = takeover_center.y;
        down.ptouch.pen_state = SDL_PEN_INPUT_DOWN;
        down.ptouch.down = true;
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &down,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));
        assert!(ov.agent_banner_any_pointer_active());
        assert_eq!(pump_banner_frame(&mut gui, &mut ov, 1.15), None);

        // Pressure axis and barrel button events during banner stroke are swallowed locally.
        let mut axis: SDL_Event = unsafe { std::mem::zeroed() };
        axis.paxis.r#type = SDL_EVENT_PEN_AXIS;
        axis.paxis.which = SDL_PenID(7);
        axis.paxis.x = 100.0;
        axis.paxis.y = 500.0;
        axis.paxis.pen_state = SDL_PEN_INPUT_DOWN;
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &axis,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));

        let mut btn_down: SDL_Event = unsafe { std::mem::zeroed() };
        btn_down.pbutton.r#type = SDL_EVENT_PEN_BUTTON_DOWN;
        btn_down.pbutton.which = SDL_PenID(7);
        btn_down.pbutton.x = 100.0;
        btn_down.pbutton.y = 500.0;
        btn_down.pbutton.button = 1;
        btn_down.pbutton.down = true;
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &btn_down,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));

        let mut btn_up = btn_down;
        btn_up.pbutton.r#type = SDL_EVENT_PEN_BUTTON_UP;
        btn_up.pbutton.down = false;
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &btn_up,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));

        // Pen tip up on Take over button fires TakeOver locally and clears stroke ownership.
        let synth_pen_up = make_mouse_event(
            SDL_EVENT_MOUSE_BUTTON_UP,
            SDL_PEN_MOUSEID,
            takeover_center.x,
            takeover_center.y,
            SDL_BUTTON_LEFT as u8,
            false,
            0,
        );
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &synth_pen_up,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));
        let mut up: SDL_Event = unsafe { std::mem::zeroed() };
        up.ptouch.r#type = SDL_EVENT_PEN_UP;
        up.ptouch.which = SDL_PenID(7);
        up.ptouch.x = takeover_center.x;
        up.ptouch.y = takeover_center.y;
        up.ptouch.pen_state = SDL_PenInputFlags(0);
        up.ptouch.down = false;
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &up,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));
        assert!(!ov.agent_banner_any_pointer_active());
        assert_eq!(
            pump_banner_frame(&mut gui, &mut ov, 1.2),
            Some(ui::stream_hud::AgentBannerAction::TakeOver),
            "stylus tap on Take over button must trigger TakeOver locally"
        );

        // External pen stroke starting outside banner passes straight to remote stream!
        let mut ext_down: SDL_Event = unsafe { std::mem::zeroed() };
        ext_down.ptouch.r#type = SDL_EVENT_PEN_DOWN;
        ext_down.ptouch.which = SDL_PenID(9);
        ext_down.ptouch.x = 120.0;
        ext_down.ptouch.y = 480.0;
        ext_down.ptouch.pen_state = SDL_PEN_INPUT_DOWN;
        ext_down.ptouch.down = true;
        assert!(!route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &ext_down,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));
        // Dragging that external pen stroke across the banner must NOT steal it mid-stroke.
        let mut ext_drag: SDL_Event = unsafe { std::mem::zeroed() };
        ext_drag.pmotion.r#type = SDL_EVENT_PEN_MOTION;
        ext_drag.pmotion.which = SDL_PenID(9);
        ext_drag.pmotion.x = takeover_center.x;
        ext_drag.pmotion.y = takeover_center.y;
        ext_drag.pmotion.pen_state = SDL_PEN_INPUT_DOWN;
        assert!(!route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &ext_drag,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));

        // Standalone hover barrel-button press over banner -> move outside while holding ->
        // axis outside -> tip down/up outside -> button up: ALL must be consumed locally so
        // held barrel button state never leaks through pen motion/axis into touch.rs!
        let mut hover_btn_down: SDL_Event = unsafe { std::mem::zeroed() };
        hover_btn_down.pbutton.r#type = SDL_EVENT_PEN_BUTTON_DOWN;
        hover_btn_down.pbutton.which = SDL_PenID(11);
        hover_btn_down.pbutton.x = takeover_center.x;
        hover_btn_down.pbutton.y = takeover_center.y;
        hover_btn_down.pbutton.button = 1;
        hover_btn_down.pbutton.down = true;
        hover_btn_down.pbutton.pen_state = SDL_PEN_INPUT_BUTTON_1;
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &hover_btn_down,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));
        assert!(ov.agent_banner_any_pointer_active());

        let mut hover_move_out: SDL_Event = unsafe { std::mem::zeroed() };
        hover_move_out.pmotion.r#type = SDL_EVENT_PEN_MOTION;
        hover_move_out.pmotion.which = SDL_PenID(11);
        hover_move_out.pmotion.x = 120.0;
        hover_move_out.pmotion.y = 500.0;
        hover_move_out.pmotion.pen_state = SDL_PEN_INPUT_BUTTON_1;
        assert!(
            route_stream_event_to_agent_banner(
                &mut ov,
                &mut gui,
                &hover_move_out,
                scale,
                true,
                false,
                &mut needs_redraw,
            ),
            "pen motion outside banner while holding a banner-started barrel button must stay consumed locally"
        );

        let mut hover_axis_out: SDL_Event = unsafe { std::mem::zeroed() };
        hover_axis_out.paxis.r#type = SDL_EVENT_PEN_AXIS;
        hover_axis_out.paxis.which = SDL_PenID(11);
        hover_axis_out.paxis.x = 120.0;
        hover_axis_out.paxis.y = 500.0;
        hover_axis_out.paxis.pen_state = SDL_PEN_INPUT_BUTTON_1;
        assert!(
            route_stream_event_to_agent_banner(
                &mut ov,
                &mut gui,
                &hover_axis_out,
                scale,
                true,
                false,
                &mut needs_redraw,
            ),
            "pen axis outside banner while holding a banner-started barrel button must stay consumed locally"
        );

        let mut hover_tip_down_out: SDL_Event = unsafe { std::mem::zeroed() };
        hover_tip_down_out.ptouch.r#type = SDL_EVENT_PEN_DOWN;
        hover_tip_down_out.ptouch.which = SDL_PenID(11);
        hover_tip_down_out.ptouch.x = 120.0;
        hover_tip_down_out.ptouch.y = 500.0;
        hover_tip_down_out.ptouch.pen_state =
            SDL_PenInputFlags(SDL_PEN_INPUT_DOWN.0 | SDL_PEN_INPUT_BUTTON_1.0);
        hover_tip_down_out.ptouch.down = true;
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &hover_tip_down_out,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));
        let mut hover_tip_up_out = hover_tip_down_out;
        hover_tip_up_out.ptouch.r#type = SDL_EVENT_PEN_UP;
        hover_tip_up_out.ptouch.down = false;
        hover_tip_up_out.ptouch.pen_state = SDL_PEN_INPUT_BUTTON_1;
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &hover_tip_up_out,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));

        let mut hover_btn_up = hover_btn_down;
        hover_btn_up.pbutton.r#type = SDL_EVENT_PEN_BUTTON_UP;
        hover_btn_up.pbutton.x = 120.0;
        hover_btn_up.pbutton.y = 500.0;
        hover_btn_up.pbutton.down = false;
        hover_btn_up.pbutton.pen_state = SDL_PenInputFlags(0);

        // Pressing a SECOND barrel button outside the banner while still holding the first
        // banner-started barrel button (tip raised) must ALSO stay consumed locally through
        // release of both buttons (in either order) so touch.rs never sees the held mask!
        let mut second_btn_down: SDL_Event = unsafe { std::mem::zeroed() };
        second_btn_down.pbutton.r#type = SDL_EVENT_PEN_BUTTON_DOWN;
        second_btn_down.pbutton.which = SDL_PenID(11);
        second_btn_down.pbutton.x = 120.0;
        second_btn_down.pbutton.y = 500.0;
        second_btn_down.pbutton.button = 2;
        second_btn_down.pbutton.down = true;
        second_btn_down.pbutton.pen_state =
            SDL_PenInputFlags(SDL_PEN_INPUT_BUTTON_1.0 | SDL_PEN_INPUT_BUTTON_2.0);
        assert!(
            route_stream_event_to_agent_banner(
                &mut ov,
                &mut gui,
                &second_btn_down,
                scale,
                true,
                false,
                &mut needs_redraw,
            ),
            "second barrel button pressed outside while holding a banner-started barrel button must stay consumed locally"
        );
        // Release button 1 first; button 2 is still held so ownership stays active.
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &hover_btn_up,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));
        assert!(ov.agent_banner_any_pointer_active());
        let mut second_btn_motion = hover_move_out;
        second_btn_motion.pmotion.pen_state = SDL_PEN_INPUT_BUTTON_2;
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &second_btn_motion,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));
        // Now release button 2 outside; ownership clears cleanly.
        let mut second_btn_up = second_btn_down;
        second_btn_up.pbutton.r#type = SDL_EVENT_PEN_BUTTON_UP;
        second_btn_up.pbutton.down = false;
        second_btn_up.pbutton.pen_state = SDL_PenInputFlags(0);
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &second_btn_up,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));
        assert!(!ov.agent_banner_any_pointer_active());

        // Once the barrel button is released, outside pen motion passes to stream again.
        let mut after_release_motion = hover_move_out;
        after_release_motion.pmotion.pen_state = SDL_PenInputFlags(0);
        assert!(!route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &after_release_motion,
            scale,
            true,
            false,
            &mut needs_redraw,
        ));
    }

    #[test]
    fn captured_relative_mouse_releases_for_approval_and_active_banner_without_leaking_clicks() {
        use nightjar_core::http::native_api::mcp_ipc::AgentState;

        let mut capture = stream::OverlayCaptureState::default();
        let mut captured = true;
        let absolute_mouse = false; // Fullscreen relative-mouse gaming!

        // 1. Agent requests control -> AwaitingApproval requires capture release!
        let awaiting = test_agent_hud(AgentState::AwaitingApproval);
        assert!(agent_banner_requires_capture_release(
            Some(&awaiting),
            absolute_mouse
        ));
        assert!(agent_banner_requires_capture_release(Some(&awaiting), true));
        assert_eq!(capture.set_agent_banner(true, captured, false), Some(false));
        captured = false;
        let is_captured_relative = captured && !absolute_mouse;
        assert!(
            !is_captured_relative,
            "relative capture must be released during AwaitingApproval"
        );

        // 2. Render approval banner and click Approve session via real SDL mouse events:
        //    entire click sequence is consumed locally and triggers Approve!
        let mut gui = Gui::new();
        let mut ov = overlay::StreamOverlay::default();
        ov.agent_hud = Some(awaiting);
        let scale = test_scale_1280x720();
        for t in [1.0, 1.05, 1.1] {
            let _ = pump_banner_frame(&mut gui, &mut ov, t);
        }
        let approve_center = gui
            .ctx
            .read_response(egui::Id::unique("agent-banner-approve"))
            .expect("Approve button rendered")
            .rect
            .center();
        let mut needs_redraw = false;
        let hw_mouse = SDL_MouseID(1);
        let mv = make_mouse_event(
            SDL_EVENT_MOUSE_MOTION,
            hw_mouse,
            approve_center.x,
            approve_center.y,
            0,
            false,
            0,
        );
        let dn = make_mouse_event(
            SDL_EVENT_MOUSE_BUTTON_DOWN,
            hw_mouse,
            approve_center.x,
            approve_center.y,
            SDL_BUTTON_LEFT as u8,
            true,
            1,
        );
        let up = make_mouse_event(
            SDL_EVENT_MOUSE_BUTTON_UP,
            hw_mouse,
            approve_center.x,
            approve_center.y,
            SDL_BUTTON_LEFT as u8,
            false,
            0,
        );
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &mv,
            scale,
            is_captured_relative,
            false,
            &mut needs_redraw,
        ));
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &dn,
            scale,
            is_captured_relative,
            false,
            &mut needs_redraw,
        ));
        assert!(ov.agent_banner_any_pointer_active());
        let _ = pump_banner_frame(&mut gui, &mut ov, 1.15);
        assert!(route_stream_event_to_agent_banner(
            &mut ov,
            &mut gui,
            &up,
            scale,
            is_captured_relative,
            false,
            &mut needs_redraw,
        ));
        assert!(!ov.agent_banner_any_pointer_active());
        assert_eq!(
            pump_banner_frame(&mut gui, &mut ov, 1.2),
            Some(ui::stream_hud::AgentBannerAction::Approve)
        );

        // 3. After Approve -> Active in relative mode keeps capture released so the user can
        //    click Take over / Pause immediately without leaking clicks!
        let active = test_agent_hud(AgentState::Active);
        assert!(agent_banner_requires_capture_release(
            Some(&active),
            absolute_mouse
        ));
        assert!(!agent_banner_requires_capture_release(Some(&active), true));
        assert_eq!(capture.set_agent_banner(true, captured, false), None);

        // 4. User clicks Take over -> Killed releases the banner capture hold and restores prior
        //    relative-mouse capture (`true`) cleanly!
        let killed = test_agent_hud(AgentState::Killed);
        assert!(!agent_banner_requires_capture_release(
            Some(&killed),
            absolute_mouse
        ));
        assert_eq!(capture.set_agent_banner(false, captured, false), Some(true));

        // 5. If user had ALREADY released input (`captured = false`) before AwaitingApproval,
        //    denying MUST keep capture released (`false`) instead of recapturing!
        let mut released_capture = stream::OverlayCaptureState::default();
        assert_eq!(
            released_capture.set_agent_banner(true, false, false),
            Some(false)
        );
        assert_eq!(
            released_capture.set_agent_banner(false, false, false),
            Some(false)
        );
    }

    #[test]
    fn nested_overlay_release_input_auto_vk_menu_host_lowers_field_close_menu_keeps_input_released()
    {
        let mut capture = stream::OverlayCaptureState::default();
        let mut kb = ui::pc_keyboard::PcKeyboardState::default();
        let mut released_keys = Vec::new();

        // Step 1: User explicitly releases input (`captured = false`).
        let mut captured = false;

        // Step 2: Host focuses text field -> VK auto-opens, preserving pre-overlay `false`.
        assert_eq!(
            kb.sync_text_field(true, true, false, false, &mut released_keys),
            ui::pc_keyboard::TextFieldAction::AutoOpen
        );
        kb.open(true);
        assert_eq!(
            capture.set_virtual_keyboard(true, captured, false),
            Some(false)
        );
        captured = false;
        assert_eq!(capture.pre_overlay_capture(), Some(false));

        // Step 3: User opens Control Center (`menu_visible = true`).
        assert_eq!(capture.set_menu(true, captured, false), Some(false));
        captured = false;
        assert_eq!(capture.pre_overlay_capture(), Some(false));

        // Step 4: Host lowers its text field while Control Center is still open -> VK auto-closes.
        //         `pre_overlay_capture = Some(false)` MUST be preserved for Control Center close!
        assert_eq!(
            kb.sync_text_field(false, true, false, true, &mut released_keys),
            ui::pc_keyboard::TextFieldAction::AutoClose
        );
        assert!(!kb.visible);
        assert_eq!(
            capture.set_virtual_keyboard(false, captured, false),
            Some(false)
        );
        captured = false;
        assert_eq!(capture.pre_overlay_capture(), Some(false));

        // Step 5: User closes Control Center -> input MUST remain released (`false`), NEVER recaptured!
        let final_capture = capture
            .set_menu(false, captured, false)
            .expect("closing last overlay yields explicit capture target");
        assert!(
            !final_capture,
            "closing Control Center after host lowered text field must keep input released"
        );
        assert!(!capture.any_open());
        assert_eq!(capture.pre_overlay_capture(), None);
    }
}
