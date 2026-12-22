//! Home's stream tip: one sentence from this device's own streams, one button that changes the
//! PC's setting, "Not now" and "Why?" with the numbers. After a change it offers Undo until it is
//! closed or the next evenings have shown whether it helped. The decision is `rubylight_native_api::advice`'s;
//! the app puts the tip into [`Launcher::tip`] and carries out [`TipAction`].

use rubylight_native_api::advice::{Arg, Change, Codec, Finding, Pacing, Side, Template};

use super::*;
use crate::ui::doctor_card::copy::decimal;

/// The card's width at most, as the setup card's place on the page.
const CARD_W: f32 = 560.0;
/// What to do about a router that keeps leaving its channel.
const FIXED_CHANNEL: &str = en("A fixed Wi-Fi channel in the router’s settings may stop this.");

/// What Home says about the streams of one PC.
#[derive(Clone, Debug, PartialEq)]
pub struct TipView {
    /// The PC's name as the launcher shows it.
    pub pc: String,
    pub says: TipSays,
    /// Home drew it: the app was told once ([`TipAction::Seen`]).
    seen: bool,
    /// It came while Home was open already. It waits until Home opens again, so that Play never
    /// moves away under the pointer.
    pub(in crate::ui) late: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TipSays {
    /// A suggestion, or a change that did not help.
    Finding(Box<Finding>),
    /// The change just made, which can be undone.
    Done(Change),
}

/// What the player did with the tip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipAction {
    /// It is on the screen.
    Seen,
    Accept,
    /// "Not now", "Keep" for a change that did not help, or "Got it" for a hint without a setting.
    NotNow,
    Never,
    Undo,
    /// "OK" after a change: read, nothing to undo.
    Close,
}

impl TipView {
    pub fn new(pc: String, says: TipSays) -> Self {
        Self {
            pc,
            says,
            seen: false,
            late: false,
        }
    }

    /// `next` in place of this tip; the same one stays seen.
    pub fn replaced_by(self, next: Option<Self>) -> Option<Self> {
        next.map(|next| Self {
            seen: self.seen && self.says == next.says,
            late: self.late,
            ..next
        })
    }
}

fn number(value: f32) -> String {
    // As `advice::Arg::english` rounds: a tenth says something only below 10.
    let decimals = usize::from(value < 9.95 && (value * 10.0).round() % 10.0 != 0.0);
    decimal(value, decimals)
}

/// A value of the sentence in the player's language.
fn words(arg: Arg) -> String {
    match arg {
        Arg::Ms(ms) => number(ms),
        Arg::Count(count) => count.to_string(),
        Arg::Codec(Codec::H264) => "H.264".into(),
        Arg::Codec(Codec::Hevc) => "HEVC".into(),
        Arg::Codec(Codec::Av1) => "AV1".into(),
        Arg::Codec(Codec::Pyrowave | Codec::Unknown) => en("PyroWave").into(),
        Arg::Pacing(pacing) => tr(match pacing {
            Pacing::Latency | Pacing::Other => crate::config::FramePacing::Latency,
            Pacing::Balanced => crate::config::FramePacing::Balanced,
            Pacing::Capped => crate::config::FramePacing::CapFps,
            Pacing::Smoothest => crate::config::FramePacing::Smoothness,
        }
        .label())
        .to_owned(),
        Arg::Fps(fps) => trf("{} fps", &[&fps]),
        Arg::Kbps(kbps) => trf("{} Mbps", &[&number(kbps as f32 / 1000.0)]),
        Arg::Hdr(on) => if on { en("HDR") } else { "SDR" }.into(),
    }
}

/// The sentences, marked for translation. They equal [`Template::english`].
fn template(template: Template) -> &'static str {
    match template {
        Template::Sooner => en("On this device, {} pictures are shown {} ms sooner than {}."),
        Template::SoonerPacing => {
            en("On this device, “{}” shows pictures {} ms sooner than “{}”, and as evenly.")
        }
        Template::Steadier => en("On this device, the picture is steadier with {} than with {}."),
        Template::Loss => en("Pictures were lost in {} of the last {} streams at {}."),
        Template::Decoder => {
            en("This device needs {} ms for one {} picture, but a new one comes every {} ms.")
        }
        Template::Heat => en("This device gets hot after {} minutes at {}."),
        Template::HeatSteady => en("This device gets hot after {} minutes at {}. {} held steady."),
        Template::RoomWifi => en("Your Wi-Fi carries {} without loss. You use {}."),
        Template::Room => en("Your network carries {} without loss. You use {}."),
        Template::Missed => en("{} did not bring what was expected here. Go back to {}?"),
        Template::Router => en(
            "Your Wi-Fi router leaves its channel every {} seconds to look at others, and the picture stalls each time.",
        ),
    }
}

/// The finding's sentence.
fn sentence(finding: &Finding) -> String {
    let sentence = finding.sentence();
    let values: Vec<String> = sentence.args.iter().map(|&arg| words(arg)).collect();
    let values: Vec<&dyn std::fmt::Display> =
        values.iter().map(|v| v as &dyn std::fmt::Display).collect();
    trf(template(sentence.template), &values)
}

/// A button's words and what it does.
type Choice = (String, TipAction);

/// The main button and the one that leaves things as they are.
fn choices(finding: &Finding) -> (Choice, Option<Choice>) {
    let Some((from, to)) = finding.change.values() else {
        return ((tr("Got it").to_owned(), TipAction::NotNow), None);
    };
    let to = words(to);
    let (main, keep) = if finding.missed {
        (
            trf("Go back to {}", &[&to]),
            trf("Keep {}", &[&words(from)]),
        )
    } else if finding.other.is_some() {
        (trf("Switch to {}", &[&to]), tr("Not now").to_owned())
    } else {
        (trf("Try {}", &[&to]), tr("Not now").to_owned())
    };
    ((main, TipAction::Accept), Some((keep, TipAction::NotNow)))
}

/// One side's numbers, the value they belong to first.
fn side_lines(value: Arg, side: &Side) -> Vec<String> {
    let share = |share: u16| number(f32::from(share) / 10.0);
    let mut lines = vec![trf(
        "{} · Streams: {} · {} min",
        &[&words(value), &side.streams, &side.minutes],
    )];
    let numbers = [
        side.shown_ms
            .map(|ms| trf("Shown after {} ms", &[&number(ms)])),
        side.decode_ms
            .map(|ms| trf("Decoded in {} ms", &[&number(ms)])),
        side.uneven
            .map(|s| trf("Pictures missing in {} % of the seconds", &[&share(s)])),
        side.lossy
            .map(|s| trf("Pictures lost in {} % of the seconds", &[&share(s)])),
        side.hot_after_minutes
            .map(|minutes| trf("Hot after {} min", &[&minutes])),
        side.room_kbps
            .map(|kbps| trf("Large pictures arrived at {}", &[&words(Arg::Kbps(kbps))])),
    ];
    lines.extend(numbers.into_iter().flatten());
    lines
}

impl Launcher {
    /// The tip above Home's games. It waits while a device asks to pair or a dialog is open, and
    /// takes no focus: whoever comes back to play goes on as before.
    pub(in crate::ui) fn tip_card(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        commands: &mut Vec<Command>,
    ) {
        let pairing = view
            .hosts
            .list
            .iter()
            .any(|host| !host.waiting_to_pair().is_empty());
        if pairing || !matches!(self.dialog, Dialog::None) {
            return;
        }
        let Some(tip) = self.tip.as_mut().filter(|tip| !tip.late) else {
            return;
        };
        if !std::mem::replace(&mut tip.seen, true) {
            commands.push(Command::Tip(TipAction::Seen));
        }
        let (text, hint, main, other, why) = match &tip.says {
            TipSays::Finding(finding) => {
                let (main, keep) = choices(finding);
                let hint = (finding.change == Change::Router).then(|| tr(FIXED_CHANNEL));
                (sentence(finding), hint, main, keep, true)
            }
            TipSays::Done(change) => {
                let Some((_, to)) = change.values() else {
                    return;
                };
                (
                    trf("{} is now set for {}.", &[&words(to), &tip.pc]),
                    None,
                    (tr("Undo").to_owned(), TipAction::Undo),
                    Some((tr("OK").to_owned(), TipAction::Close)),
                    false,
                )
            }
        };
        let heading = format!("{} · {}", tr("Stream tip"), tip.pc);
        let width = CARD_W.min(ui.available_width()).max(200.0);
        let margin = 14.0;
        ui.add_space(margin);
        ui.horizontal(|ui| {
            ui.add_space(margin);
            ui.vertical(|ui| {
                ui.set_width(width - 2.0 * margin);
                glass_behind(ui, glass::Material::Menu, t::RADIUS_GROUP, margin, |ui| {
                    ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
                    ui.label(
                        RichText::new(heading)
                            .font(regular(text::LABEL))
                            .color(ON_SURFACE_VARIANT),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(text)
                                .font(semibold(text::BODY))
                                .color(ON_SURFACE),
                        )
                        .wrap(),
                    );
                    if let Some(hint) = hint {
                        ui.add(egui::Label::new(RichText::new(hint).color(ON_SURFACE)).wrap());
                    }
                    ui.add_space(space::XS);
                    ui.horizontal_wrapped(|ui| {
                        let (words, action) = main;
                        let accept = button(ui, None, &words, Tone::Raised, Size::CONTROL);
                        self.focus_item(&accept, "tip-main", false);
                        if accept.clicked() {
                            commands.push(Command::Tip(action));
                        }
                        if let Some((words, action)) = other {
                            let keep = button(ui, None, &words, Tone::Plain, Size::CONTROL);
                            self.focus_item(&keep, "tip-other", false);
                            if keep.clicked() {
                                commands.push(Command::Tip(action));
                            }
                        }
                        if why {
                            let why = button(ui, None, tr("Why?"), Tone::Plain, Size::CONTROL);
                            self.focus_item(&why, "tip-why", false);
                            if why.clicked() {
                                self.ask(Dialog::TipReason);
                            }
                        }
                    });
                });
            });
        });
        ui.add_space(margin + space::S);
    }

    /// "Why?": both sides in numbers, where they come from, and "Never suggest this again". True
    /// when it is done with.
    pub(in crate::ui) fn tip_reason(
        &self,
        ctx: &egui::Context,
        commands: &mut Vec<Command>,
        focus: bool,
    ) -> bool {
        let Some(TipView {
            pc,
            says: TipSays::Finding(finding),
            ..
        }) = &self.tip
        else {
            return true;
        };
        let sides = match finding.change.values() {
            Some((from, to)) => vec![
                side_lines(from, &finding.now),
                finding
                    .other
                    .as_ref()
                    .map_or_else(Vec::new, |other| side_lines(to, other)),
            ],
            None => vec![vec![trf(
                "Seen in streams: {} of {}",
                &[&finding.now.troubled, &finding.now.streams],
            )]],
        };
        let mut close = false;
        modal(ctx, "tip-reason", |ui| {
            dialog_width(ui, 480.0);
            dialog_title(ui, tr("Why this tip?"));
            ui.label(RichText::new(sentence(finding)).color(ON_SURFACE));
            if finding.change == Change::Router {
                ui.label(RichText::new(tr(FIXED_CHANNEL)).color(ON_SURFACE));
            }
            for lines in sides.into_iter().filter(|lines| !lines.is_empty()) {
                ui.add_space(space::S);
                for (n, line) in lines.into_iter().enumerate() {
                    let line = RichText::new(line);
                    ui.label(if n == 0 {
                        line.font(semibold(text::BODY)).color(ON_SURFACE)
                    } else {
                        line.color(ON_SURFACE_VARIANT)
                    });
                }
            }
            ui.add_space(space::S);
            let source = trf(
                "Measured by this device in your own streams from {}. Nothing was sent anywhere.",
                &[pc],
            );
            ui.label(RichText::new(source).color(ON_SURFACE_VARIANT));
            if !finding.missed && finding.change != Change::Router {
                let promise = trf(
                    "The change applies to {} from the next stream. Nightjar then checks whether it helped.",
                    &[pc],
                );
                ui.label(RichText::new(promise).color(ON_SURFACE_VARIANT));
            }
            dialog_buttons(ui, |ui| {
                let back = primary_button(ui, "Back");
                if focus {
                    back.request_focus();
                }
                close = back.clicked();
                if !finding.missed && quiet_button(ui, "Never suggest this again").clicked() {
                    commands.push(Command::Tip(TipAction::Never));
                    close = true;
                }
            });
        });
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sentences_are_the_shared_ones() {
        for each in Template::ALL {
            assert_eq!(template(each), each.english());
        }
        assert_eq!(FIXED_CHANNEL, rubylight_native_api::advice::ROUTER_HINT);
    }

    #[test]
    fn numbers_read_as_the_shared_english_does() {
        for value in [0.04, 0.35, 3.0, 3.04, 9.94, 9.96, 16.67, 120.0] {
            assert_eq!(number(value), Arg::Ms(value).english(), "{value}");
        }
        assert_eq!(words(Arg::Kbps(40_000)), "40 Mbps");
        assert_eq!(words(Arg::Fps(90)), "90 fps");
    }
}
