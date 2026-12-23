//! The interface context the Work toolbar draws with, on the Work window's own renderer.

use nightjar_desktop_ui::theme;
use nightjar_desktop_ui::ui::work::WorkToolbarState;

use crate::gui::Gui;

pub fn new() -> Gui {
    let mut gui = Gui::new();
    gui.set_over_video(false);
    gui.set_ignore_synthetic_pen_mouse(true);
    gui
}

/// Draws like the launcher does now, with the letters of every name the toolbar can show. Runs
/// before every pass.
pub fn follow_launcher(ctx: &egui::Context, state: &WorkToolbarState) {
    let mut scripts = theme::ScriptSet::default();
    let names = state.viewers.iter().map(|viewer| &viewer.device);
    let names = names.chain(state.displays.iter().map(|display| &display.label));
    for name in names.chain(&state.running_apps) {
        scripts.merge(theme::scripts_for_text(name));
    }
    theme::follow(ctx, scripts);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::{self, Lang};
    use crate::workstation::picture_note;
    use nightjar_core::work_picture::NoPicture;
    use nightjar_desktop_ui::ui::work::{WorkMember, WorkRole, WorkToolbar};
    use std::time::{Duration, Instant};

    /// A window of 1280x720 pixels at 250 % scaling.
    const WINDOW: egui::Rect =
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(512.0, 288.0));

    /// One pass of the open toolbar in [`WINDOW`].
    fn draw(gui: &Gui, toolbar: &mut WorkToolbar, state: &WorkToolbarState) {
        follow_launcher(&gui.ctx, state);
        let mut input = egui::RawInput {
            screen_rect: Some(WINDOW),
            ..Default::default()
        };
        if let Some(window) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
            window.native_pixels_per_point = Some(2.5);
        }
        gui.ctx
            .run_ui(input, |ui| {
                let _ = toolbar.show(ui.ctx(), state);
            })
            .textures_delta
            .clear();
    }

    /// nightjar #443: only the launcher had Nightjar's fonts, so every label on the toolbar was a
    /// row of empty boxes.
    #[test]
    fn the_toolbar_draws_letters_and_no_boxes_in_every_language() {
        crate::startup::register_hooks();
        let notes = [
            NoPicture::Refused,
            NoPicture::UselessAnswer,
            NoPicture::NotShown,
            NoPicture::NoneCame,
        ];
        let mut state = WorkToolbarState {
            role: WorkRole::Control,
            can_control: true,
            can_handoff: true,
            desktop_presentation: true,
            multi_app: true,
            sharing_active: true,
            recording_active: true,
            mic_active: true,
            clipboard_active: true,
            viewers: vec![WorkMember {
                visit_id: 1,
                device: "Büro-PC".to_owned(),
                role: WorkRole::Viewer,
                is_self: false,
                since_label: String::new(),
            }],
            ..WorkToolbarState::default()
        };
        for lang in Lang::all() {
            strings::set(lang);
            let gui = new();
            let mut toolbar = WorkToolbar::default();
            toolbar.toggle_pin();
            if theme::needs_fallback(lang) {
                if crate::font_loader::system_fonts(lang).regular.is_none() {
                    eprintln!("skipped {lang:?}: its system font is not installed here");
                    continue;
                }
                let started = Instant::now();
                while gui.ctx.data(|d| d.get_temp::<Lang>(theme::fonts_key())) != Some(lang) {
                    assert!(
                        started.elapsed() < Duration::from_secs(30),
                        "the toolbar never gets the letters of {lang:?}"
                    );
                    draw(&gui, &mut toolbar, &state);
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            // From here on a letter that no font has ends the test, and names itself.
            gui.ctx
                .set_missing_glyph_policy(egui::MissingGlyphPolicy::Panic);
            for note in notes {
                state.picture_note = Some(picture_note::words(note));
                draw(&gui, &mut toolbar, &state);
                draw(&gui, &mut toolbar, &state);
                let id = egui::Id::unique("work-no-picture");
                let place = gui.ctx.memory(|memory| memory.area_rect(id)).unwrap();
                assert!(
                    WINDOW.shrink(8.0).contains_rect(place),
                    "{lang:?}, {note:?}: {place:?}"
                );
            }
        }
    }
}
