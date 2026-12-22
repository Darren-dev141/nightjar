//! Settings where the list of sections has no room beside the rows: the list first, then a page per
//! section with a way back to it. Escape and B go the same way (`escape_search`).

use super::*;

impl Launcher {
    /// The list of sections as a page: its title with who the settings are for, the search and the
    /// sections on one surface. A search shows its results here in the list's place. Returns the
    /// entries' ids and whether Profiles was chosen.
    pub(super) fn section_page(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        sections: &[&'static str],
        layered: bool,
        commands: &mut Vec<Command>,
    ) -> (Vec<(&'static str, Id)>, bool) {
        if !layered {
            let screen = self.screen;
            self.page_head(ui, view, tr("Settings"), commands);
            if self.screen != screen {
                return (Vec::new(), false);
            }
        }
        self.settings_search(ui);
        ui.add_space(space::S);
        if self.settings_view.searching() {
            return (Vec::new(), false);
        }
        if layered {
            self.layer_header(ui);
        }
        let first = self.focus_screen && self.restore_key.is_none();
        let before = self.settings_view.section;
        let (entries, profiles) =
            self.section_list(ui, sections, layered, ListPlace::Page, commands);
        if first && let Some((_, id)) = entries.iter().find(|(name, _)| *name == before) {
            self.focus_screen = false;
            ui.memory_mut(|m| m.request_focus(*id));
        }
        ui.add_space(space::XL);
        (entries, profiles)
    }

    /// Above a section's page: the way back to the list, and who the settings are for at the end.
    pub(super) fn section_way_back(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        layered: bool,
        commands: &mut Vec<Command>,
    ) {
        /// How far the words' button reaches past the page's edge: its icon lines up with the title.
        const REACH: f32 = 14.0;
        let width = ui.available_width();
        let phone = Form::of(ui.ctx()) == Form::Phone;
        let words = if layered {
            self.edit_name.clone()
        } else {
            tr("Settings").to_owned()
        };
        let size = Size {
            pad: if phone {
                Size::CONTROL.pad
            } else {
                REACH - 1.0
            },
            ..Size::CONTROL
        };
        let face = if phone {
            Face::new(Some(Icon::Back), "", Tone::Quiet, size)
        } else {
            Face::new(Some(Icon::Back), &words, Tone::Plain, size)
        }
        .said(tr("Back"));
        let (row, _) = ui.allocate_exact_size(vec2(width, size.height), Sense::hover());
        let reach = if phone { 0.0 } else { REACH };
        let back_w = face.width(ui).min(width * 0.5);
        let at = Rect::from_min_size(row.min - vec2(reach, 0.0), vec2(back_w, size.height));
        let back = button_in(ui, at, Id::unique("back"), face, true);
        self.focus_item(&back, "back", false);
        if back.clicked() {
            self.leave_section();
        }
        let room = Rect::from_min_max(Pos2::new(at.right() + space::S, row.top()), row.max);
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(room)
                .layout(Layout::right_to_left(Align::Center)),
            |ui| self.scope_control(ui, view, room.width(), commands),
        );
        ui.add_space(space::S);
    }

    /// Back to the list, on the entry of the section it leaves.
    pub(super) fn leave_section(&mut self) {
        let view = &mut self.settings_view;
        view.page_open = false;
        view.to_top = true;
        view.scope_open = false;
        view.focus_rows = true;
    }
}
