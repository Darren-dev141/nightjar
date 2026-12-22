//! Moonlight's PCs, offered once on the first run and always under Add PC. Both say before the
//! click what taking them over means; the click only returns a command.

use super::chrome::{capsule_width, control_capsule};
use super::design_tokens as t;
use super::dialogs::pairing_panel;
use super::*;
use std::sync::Arc;

/// The first run's card: as wide as a found PC's.
const CARD_W: f32 = 560.0;
const PAD: f32 = 20.0;
const TITLE_TO_BODY: f32 = 8.0;
const BODY_TO_ACTIONS: f32 = 16.0;
const ACTION_H: f32 = 48.0;
const ACTION_GAP: f32 = 16.0;

const TAKE: &str = en("Use its PCs");
const CHOOSE: &str = en("Choose file…");
const NO_PIN: &str = en("The PCs Moonlight knows can work here without pairing again.");
const ONE_DEVICE: &str = en(
    "Each PC then sees Moonlight and Nightjar as one device with one set of permissions. Unpairing one unpairs both.",
);

/// Where Nightjar can take Moonlight's PCs from. Only whether its settings exist is known before
/// the click.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FromMoonlight {
    /// Moonlight's settings are where Nightjar can read them.
    pub found: bool,
    /// Nightjar can't look outside its sandbox: the folder to name for the file dialog.
    pub folder: Option<String>,
}

impl FromMoonlight {
    /// Whether the first run offers it. A computer without Moonlight gets no card.
    fn worth_a_card(&self) -> bool {
        self.found || self.folder.is_some()
    }

    fn command(&self) -> Command {
        if self.found {
            Command::FromMoonlight
        } else {
            Command::ChooseMoonlightFile
        }
    }

    /// Which file to choose, where Nightjar has to be shown it.
    fn file_words(&self) -> Option<String> {
        let folder = self.folder.as_ref().filter(|_| !self.found)?;
        Some(trf(
            "Choose the file Moonlight.conf. It is usually in {}.",
            &[folder],
        ))
    }

    /// The card's heading and its words. No PC is paired here while it shows.
    fn card_words(&self) -> (&'static str, String) {
        let file = self.file_words();
        let title = if file.is_some() {
            tr("Do you use Moonlight on this computer?")
        } else {
            tr("Moonlight is on this computer")
        };
        let words: Vec<String> = [NO_PIN, ONE_DEVICE]
            .into_iter()
            .map(|words| tr(words).to_owned())
            .chain(file)
            .collect();
        (title, words.join("\n"))
    }

    /// The dialog's paragraphs. With a PC paired here (`paired`) Nightjar's own key stays.
    fn dialog_words(&self, paired: bool) -> Vec<String> {
        let mut words = if paired {
            vec![
                tr("Nightjar already has a paired PC, so its own pairing stays. The PCs Moonlight knows are added with their addresses. Pair each of them once.")
                    .to_owned(),
            ]
        } else {
            vec![tr(NO_PIN).to_owned(), tr(ONE_DEVICE).to_owned()]
        };
        if let Some(file) = self.file_words() {
            words.push(file);
        } else if !self.found {
            words.push(
                tr("Moonlight was not found on this computer. A portable copy keeps its PCs in the file Moonlight.ini, in a folder beside portable.dat.")
                    .to_owned(),
            );
        }
        words
    }
}

/// The first run's card, measured before the page places it.
pub(super) struct Card {
    title: Arc<egui::Galley>,
    body: Arc<egui::Galley>,
    action: &'static str,
    /// The widths of the action and of Not now.
    widths: [f32; 2],
    width: f32,
}

impl Card {
    /// None once it was answered, and while Nightjar has no key it could replace.
    pub(super) fn of(ui: &Ui, launcher: &Launcher) -> Option<Self> {
        let offer = launcher
            .from_moonlight
            .as_ref()
            .filter(|offer| offer.worth_a_card())?;
        if launcher.settings.moonlight_offer_seen
            || !launcher.identity_ready
            || launcher.identity_error.is_some()
        {
            return None;
        }
        let width = ui.max_rect().width().min(CARD_W);
        let lay = |words: String, font: egui::FontId, ink: Color32| {
            let mut job =
                egui::text::LayoutJob::simple(words, font, ink, (width - 2.0 * PAD).max(120.0));
            job.halign = Align::Center;
            ui.painter().layout_job(job)
        };
        let (title, body) = offer.card_words();
        let action = tr(if offer.found { TAKE } else { CHOOSE });
        Some(Self {
            title: lay(
                title.to_owned(),
                semibold(t::TYPE_SECTION_SIZE),
                *ON_SURFACE,
            ),
            body: lay(body, regular(text::BODY), *ON_SURFACE_VARIANT),
            action,
            widths: [capsule_width(ui, action), capsule_width(ui, tr("Not now"))],
            width,
        })
    }

    fn stacked(&self) -> bool {
        self.widths[0] + ACTION_GAP + self.widths[1] > self.width - 2.0 * PAD
    }

    pub(super) fn height(&self) -> f32 {
        let actions = if self.stacked() {
            2.0 * ACTION_H + ACTION_GAP
        } else {
            ACTION_H
        };
        PAD + self.title.size().y
            + TITLE_TO_BODY
            + self.body.size().y
            + BODY_TO_ACTIONS
            + actions
            + PAD
    }

    /// Where the action and Not now go in `card`.
    fn actions(&self, card: Rect) -> [Rect; 2] {
        let size = |n: usize| vec2(self.widths[n].min(self.width - 2.0 * PAD), ACTION_H);
        let bottom = card.bottom() - PAD;
        if self.stacked() {
            let middle = card.center().x;
            let top = bottom - 2.0 * ACTION_H - ACTION_GAP;
            [
                Rect::from_min_size(pos2(middle - size(0).x / 2.0, top), size(0)),
                Rect::from_min_size(pos2(middle - size(1).x / 2.0, bottom - ACTION_H), size(1)),
            ]
        } else {
            let row = size(0).x + ACTION_GAP + size(1).x;
            let left = card.center().x - row / 2.0;
            [
                Rect::from_min_size(pos2(left, bottom - ACTION_H), size(0)),
                Rect::from_min_size(
                    pos2(left + size(0).x + ACTION_GAP, bottom - ACTION_H),
                    size(1),
                ),
            ]
        }
    }
}

impl Launcher {
    /// Draws the first run's card with its top middle at `at`.
    pub(super) fn moonlight_card(
        &mut self,
        ui: &mut Ui,
        card: Card,
        at: Pos2,
        commands: &mut Vec<Command>,
    ) {
        let rect = Rect::from_min_size(
            pos2(at.x - card.width / 2.0, at.y),
            vec2(card.width, card.height()),
        );
        let mut out = Vec::new();
        glass::surface(
            &mut out,
            ui.ctx(),
            rect,
            t::RADIUS_PANEL,
            glass::Material::Panel,
        );
        ui.painter().extend(out);
        let [take, later] = card.actions(rect);
        let action = card.action;
        let mut y = rect.top() + PAD;
        for (key, role, words, gap) in [
            (
                "first-run-moonlight-title",
                egui::Role::Heading,
                card.title,
                TITLE_TO_BODY,
            ),
            (
                "first-run-moonlight-words",
                egui::Role::Label,
                card.body,
                0.0,
            ),
        ] {
            let height = words.size().y;
            first_run::message(ui, key, role, pos2(at.x, y), words, *ON_SURFACE);
            y += height + gap;
        }
        let take = control_capsule(
            ui,
            take,
            Id::unique("first-run-moonlight"),
            Icon::Monitor,
            action,
            action,
            true,
        );
        self.focus_item(&take, "first-run-moonlight", false);
        if take.clicked() {
            self.focused_key = Some("first-run-moonlight".into());
            commands.extend(self.from_moonlight.as_ref().map(FromMoonlight::command));
        }
        let words = tr("Not now");
        let later = control_capsule(
            ui,
            later,
            Id::unique("first-run-moonlight-later"),
            Icon::Close,
            words,
            words,
            true,
        );
        self.focus_item(&later, "first-run-moonlight-later", false);
        if later.clicked() {
            self.settings.moonlight_offer_seen = true;
            // The button goes with its card: the focus moves to the page's first.
            self.focus_screen = true;
            commands.push(Command::SaveSettings);
        }
    }

    /// Add PC → From Moonlight. Whether it closes, and whether it took the focus.
    pub(super) fn moonlight_dialog(
        &self,
        ui: &mut Ui,
        paired: bool,
        focus_first: bool,
        commands: &mut Vec<Command>,
    ) -> (bool, bool) {
        let Some(offer) = &self.from_moonlight else {
            return (true, false);
        };
        let (mut close, mut focused) = (false, false);
        pairing_panel::fit_width(ui, 460.0);
        name_dialog(ui.heading(RichText::new(tr("From Moonlight")).font(bold(text::TITLE))));
        ui.add_space(space::M);
        let take = tr(if paired { en("Add its PCs") } else { TAKE });
        let mut choices = Vec::new();
        if offer.found {
            choices.push((take, Tone::Primary, Some(Command::FromMoonlight)));
        }
        let tone = if offer.found {
            Tone::Quiet
        } else {
            Tone::Primary
        };
        choices.push((tr(CHOOSE), tone, Some(Command::ChooseMoonlightFile)));
        choices.push((tr("Cancel"), Tone::Quiet, None));
        let rows = pairing_panel::form_rows(ui, choices.iter().map(|(words, ..)| *words));
        pairing_panel::body(ui, rows, focus_first, |ui| {
            ui.spacing_mut().item_spacing.y = space::S;
            for words in offer.dialog_words(paired) {
                ui.add(
                    egui::Label::new(
                        RichText::new(words)
                            .font(regular(text::BODY))
                            .color(ON_SURFACE_VARIANT),
                    )
                    .wrap(),
                );
            }
        });
        pairing_panel::form_actions(ui, |ui| {
            for (n, (words, tone, command)) in choices.into_iter().enumerate() {
                let button = pairing_panel::form_button(ui, words, tone, true);
                if focus_first && n == 0 {
                    button.request_focus();
                    focused = true;
                }
                if button.clicked() {
                    commands.extend(command);
                    close = true;
                }
            }
        });
        (close, focused)
    }
}
