//! The shortcut editor's row for the controller combo that sends the shortcut during a stream
//! (nightjar#381), and the assignments behind it.

use super::*;
use crate::glyphs::Style;
use nightjar_policy::controller::pad_shortcut::Combo as PadCombo;
use nightjar_policy::shortcuts::pad::{PadShortcuts, Target};

const LABEL: &str = en("Controller combo");
const HELP: &str = en(
    "Hold the first button, then press the second. While a shortcut has a combo, the PC gets a short press of the first button only when you let go, and a long one a quarter of a second late.",
);

/// "Select+X" in the names of the attached controller.
fn name(combo: PadCombo, style: Style) -> String {
    let direction = match combo {
        PadCombo::Up => tr("D-pad up"),
        PadCombo::Down => tr("D-pad down"),
        PadCombo::Left => tr("D-pad left"),
        PadCombo::Right => tr("D-pad right"),
        PadCombo::X | PadCombo::B | PadCombo::A => "",
    };
    combo.label(style.into(), direction)
}

/// The combos other shortcuts have, with those shortcuts' names; `id`: the one being edited.
pub(super) fn taken(
    pads: &PadShortcuts,
    shortcuts: &crate::shortcuts::Shortcuts,
    id: Option<&str>,
) -> Vec<(PadCombo, String)> {
    shortcuts
        .data
        .iter()
        .filter(|entry| Some(entry.id.as_str()) != id)
        .filter_map(|entry| Some((pads.combo_of(entry.into())?, entry.name.clone())))
        .collect()
}

/// The row: the combo in a list, those of other shortcuts greyed out with the name of the one that
/// has them, and what a combo costs.
pub(super) fn row(
    ui: &mut Ui,
    style: Style,
    combo: &mut Option<PadCombo>,
    taken: &[(PadCombo, String)],
) {
    ui.add_space(space::S);
    let shown = combo.map_or_else(|| tr("Off").to_owned(), |combo| name(combo, style));
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(tr(LABEL))
                .font(semibold(text::BODY))
                .color(ON_SURFACE),
        );
        let list = Combo::from_id_salt("shortcut-combo")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(combo, None, tr("Off"));
                for choice in PadCombo::ALL {
                    let label = name(choice, style);
                    match taken.iter().find(|(other, _)| *other == choice) {
                        Some((_, owner)) => {
                            ui.add_enabled_ui(false, |ui| {
                                ui.selectable_label(
                                    false,
                                    format!("{label} · {}", trf("Already used by {}", &[owner])),
                                )
                            });
                        }
                        None => {
                            ui.selectable_value(combo, Some(choice), label);
                        }
                    }
                }
            });
        name_for_readers(ui, &list.response, LABEL, HELP);
    });
    ui.label(
        RichText::new(tr(HELP))
            .font(regular(text::CAPTION))
            .color(ON_SURFACE_VARIANT),
    );
}

impl Launcher {
    /// Gives the shortcut just saved (`id`, or the newest) its combo, or none.
    pub(super) fn assign_shortcut_combo(&mut self, id: Option<&str>, combo: Option<PadCombo>) {
        let saved = match id {
            Some(id) => self.shortcuts.data.iter().find(|entry| entry.id == id),
            None => self.shortcuts.data.last(),
        };
        if let (Some(pads), Some(saved)) = (&mut self.pad_shortcuts, saved) {
            pads.assign(saved.into(), combo);
        }
    }

    /// Drops the combos of shortcuts that are gone or have other keys: call it as the list is saved.
    pub fn keep_fitting_combos(&mut self) {
        if let Some(pads) = &mut self.pad_shortcuts {
            pads.retain(self.shortcuts.data.iter().map(Target::from));
        }
    }

    /// The combos with the shortcut each one sends, for the stream's controllers.
    pub fn combo_shortcuts(&self) -> Vec<(PadCombo, crate::shortcuts::Shortcut)> {
        let Some(pads) = &self.pad_shortcuts else {
            return Vec::new();
        };
        self.shortcuts
            .data
            .iter()
            .filter_map(|entry| Some((pads.combo_of(entry.into())?, entry.clone())))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::Shortcuts;

    #[test]
    fn the_names_follow_the_attached_controller() {
        assert_eq!(name(PadCombo::X, Style::Xbox), "Select+X");
        assert_eq!(name(PadCombo::X, Style::PlayStation), "Share+□");
        assert_eq!(name(PadCombo::X, Style::Nintendo), "− + Y");
        assert_eq!(name(PadCombo::Left, Style::Xbox), "Select+D-pad left");
    }

    #[test]
    fn a_combo_names_the_shortcut_that_has_it_but_not_the_one_being_edited() {
        let mut shortcuts = Shortcuts::default();
        let id = shortcuts
            .save_chord(None, "Start", "WIN", "desktop")
            .unwrap();
        let mut pads = PadShortcuts::default();
        assert!(pads.assign((&shortcuts.data[0]).into(), Some(PadCombo::X)));
        assert_eq!(
            taken(&pads, &shortcuts, None),
            [(PadCombo::X, "Start".to_owned())]
        );
        assert!(taken(&pads, &shortcuts, Some(&id)).is_empty());
    }
}
