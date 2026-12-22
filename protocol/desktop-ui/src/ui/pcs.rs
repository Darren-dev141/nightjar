//! The PCs page: a card per PC with its state and its one action, then where the search stands. What
//! a PC offers and the words for its state live here, for every page that shows a PC.

use super::first_run::first_run_of;
use super::glass;
use super::*;
use egui::Shape;
use nightjar_policy::internet_path::InternetPath;

pub(super) mod card;
mod clips;
pub(super) use card::{action_button, action_width};
pub use clips::{DvrClipSource, DvrClips};
pub(super) use clips::{format_clip_duration, format_clip_timestamp};

/// Where the PCs' cards start below the page's title.
const TITLE_GAP: f32 = 18.0;
/// Centre of the icon and label in a PC-generated cover, measured from its top.
const APP_ART_Y: f32 = 0.41;
/// What is left out at each side of such a cover: at its very edge the far side is mixed in.
const APP_ART_SIDE: f32 = 0.015;

/// A manual retry remains associated with the selected PC through discovery and
/// reordering. A manually entered address may learn its unique ID on first contact.
pub(super) struct Recheck {
    id: u64,
    uid: String,
    result: Option<(Reach, f64)>,
}

impl Launcher {
    /// Called only when the desktop has actually scheduled an offline retry.
    /// A fast refusal can arrive before any frame has drawn Checking….
    pub fn pc_recheck_started(&mut self, id: u64, uid: &str) {
        self.pc_rechecks.retain(|check| check.id != id);
        self.pc_rechecks.push(Recheck {
            id,
            uid: uid.to_owned(),
            result: None,
        });
    }

    pub(super) fn update_pc_rechecks(&mut self, ctx: &egui::Context, hosts: &Hosts) {
        if self.pc_rechecks.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        self.pc_rechecks.retain_mut(|check| {
            let Some(host) = hosts.get(check.id) else {
                return false;
            };
            if !check.uid.is_empty() && check.uid != host.record.unique_id {
                return false;
            }
            if host.checking || host.reach == Reach::Unknown {
                return check.result.is_none();
            }
            let (answer, until) = *check.result.get_or_insert_with(|| {
                check.uid.clone_from(&host.record.unique_id);
                (host.reach, now + 5.0)
            });
            if host.reach != answer || now >= until {
                return false;
            }
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
            true
        });
    }

    pub(super) fn draw_pc_recheck(&self, ctx: &egui::Context, hosts: &Hosts) {
        let latest = self
            .pc_rechecks
            .iter()
            .filter_map(|c| c.result.map(|(answer, until)| (c.id, answer, until)))
            .max_by(|a, b| a.2.total_cmp(&b.2));
        if let Some((id, answer, _)) = latest
            && let Some(host) = hosts.get(id)
        {
            let name = short_device_name(host.display_name());
            let message = if answer == Reach::Offline {
                trf("{} is still offline.", &[&name])
            } else {
                trf("{} is online.", &[&name])
            };
            Self::paint_toast(ctx, &message);
        }
    }

    pub(super) fn pc_status<'a>(&self, id: u64, line: &'a PcLine) -> &'a str {
        if matches!(line, PcLine::Offline)
            && self
                .pc_rechecks
                .iter()
                .any(|c| c.id == id && c.result.is_some())
        {
            tr("Still offline")
        } else {
            line.words()
        }
    }
}

/// The one thing a PC's card offers. Selecting the card itself does what it always did
/// ([`host_clicked`]), so a quick resume or a look at an asleep PC's covers stays a click away.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(super) enum PcAction {
    Resume(i32),
    Open,
    Wake,
    TryAgain,
    Pair,
}

impl Launcher {
    pub(super) fn pc_action(&self, host: &Host) -> PcAction {
        match (host.reach, host.paired()) {
            (Reach::Offline, _) if self.can_wake(host) => PcAction::Wake,
            (Reach::Offline, _) => PcAction::TryAgain,
            (Reach::Unknown, false) => PcAction::TryAgain,
            (Reach::Online, false) => PcAction::Pair,
            (_, true) => running_entry(host).map_or(PcAction::Open, |app| PcAction::Resume(app.id)),
        }
    }
}

impl PcAction {
    pub(super) fn checking(self, host: &Host) -> bool {
        self == Self::TryAgain && host.checking
    }

    pub(super) fn words(self) -> &'static str {
        match self {
            Self::Resume(_) => tr("Resume"),
            Self::Open => tr("Open"),
            Self::Wake => tr("Wake up"),
            Self::TryAgain => tr("Try again"),
            Self::Pair => tr("Pair"),
        }
    }

    pub(super) fn icon(self) -> Option<Icon> {
        match self {
            Self::Resume(_) => Some(Icon::Play),
            Self::Wake => Some(Icon::Power),
            Self::TryAgain => Some(Icon::Refresh),
            Self::Open | Self::Pair => None,
        }
    }

    pub(super) fn command(self, id: u64) -> Command {
        match self {
            Self::Resume(app) => Command::Launch {
                host: id,
                app,
                resume: true,
            },
            Self::Open => Command::OpenApps(id),
            Self::Wake => Command::Wake(id),
            Self::TryAgain => Command::Refresh(id),
            Self::Pair => Command::Pair(id),
        }
    }
}

/// The line under a PC's name.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum PcLine {
    Running(String),
    Online,
    /// Online through the internet rather than the local network: the words name the path.
    Away(String),
    Offline,
    NotPaired,
    Checking,
}

pub(super) fn pc_line_of(host: &Host) -> PcLine {
    match (host.reach, host.paired()) {
        (Reach::Offline, _) if host.checking => PcLine::Checking,
        (Reach::Offline, _) => PcLine::Offline,
        (Reach::Unknown, _) => PcLine::Checking,
        (Reach::Online, false) => PcLine::NotPaired,
        (Reach::Online, true) => match host.running_app() {
            Some(_) => PcLine::Running(at_sentence_start(&running_name(host))),
            None => match host.path() {
                Some(path) if path != InternetPath::Lan => {
                    PcLine::Away(trf("Online · {}", &[&tr(path_words(path))]))
                }
                _ => PcLine::Online,
            },
        },
    }
}

/// PC cards and menus give a next step. The worker's exact error belongs in View details.
pub(super) fn offline_guidance(host: &Host) -> Option<&'static str> {
    (host.reach == Reach::Offline && !host.checking).then(|| {
        if host.paired() {
            tr("Check that the PC is awake, connected and running its streaming app.")
        } else {
            tr("Check the PC’s address and make sure its streaming app is running.")
        }
    })
}

/// Selecting the body of a paired PC still opens its saved library during a check.
pub(super) fn card_checking(host: &Host) -> bool {
    !host.paired() && host.reach != Reach::Online && host.checking
}

/// The words for a path to a PC (`nightjar_core::internet`), to translate where shown.
pub(super) fn path_words(path: InternetPath) -> &'static str {
    match path {
        InternetPath::Lan => en("Local network"),
        InternetPath::Ipv6 => en("Internet (IPv6)"),
        InternetPath::MappedIpv4 => en("Internet (forwarded port)"),
        InternetPath::Punched => en("Internet (direct path)"),
    }
}

impl PcLine {
    pub(super) fn words(&self) -> &str {
        match self {
            Self::Running(game) => game,
            Self::Away(words) => words,
            Self::Online => tr("Online"),
            Self::Offline => tr("Offline"),
            Self::NotPaired => tr("Not paired"),
            Self::Checking => tr("Checking…"),
        }
    }
}

/// Fit the icon and up to two lines of text into a square in the middle. Extend only
/// the plain edges of the background to fill the rest of the monitor or Home banner.
fn app_face(art: Vec2, face: Rect) -> [(Rect, Rect); 3] {
    let width = face.height().min(0.82 * face.width());
    let middle = Rect::from_center_size(face.center(), vec2(width, face.height()));
    let whole = cover_uv(art, middle.size());
    let mut uv = Rect::from_center_size(whole.center(), whole.size() * (1.0 - 2.0 * APP_ART_SIDE));
    let top = (APP_ART_Y - uv.height() / 2.0).clamp(0.0, 1.0 - uv.height());
    uv = uv.translate(vec2(0.0, top - uv.top()));
    let x = face.center().x;
    let edge = |u: f32| Rect::from_min_max(pos2(u, uv.top()), pos2(u, uv.bottom()));
    [
        (
            Rect::from_min_max(face.min, pos2(x, face.bottom())),
            edge(uv.left()),
        ),
        (
            Rect::from_min_max(pos2(x, face.top()), face.max),
            edge(uv.right()),
        ),
        (middle, uv),
    ]
}

pub(super) fn paint_app_cover(
    out: &mut Vec<Shape>,
    ctx: &egui::Context,
    face: Rect,
    r: f32,
    texture: &egui::TextureHandle,
    tint: Color32,
) {
    let [left, right, middle] = app_face(texture.size_vec2(), face);
    for ((part, uv), radius) in [(left, r), (right, r), (middle, 0.0)] {
        glass::image(out, ctx, part, radius, texture.id(), uv, tint);
    }
}

/// The game a PC's card shows the cover of: the one that runs there. The id its cover is kept
/// under is the library's, or the PC's own until the library is here.
pub(super) fn card_game(host: &Host) -> Option<i32> {
    if host.reach == Reach::Offline || !host.paired() {
        return None;
    }
    let running = host.running_app()?;
    Some(running_entry(host).map_or(running, |app| app.id))
}

impl Launcher {
    pub(super) fn hosts(&mut self, ui: &mut Ui, view: &View<'_>, commands: &mut Vec<Command>) {
        if let Some(state) = first_run_of(view.hosts) {
            self.first_run(ui, view, state, commands);
            return;
        }
        if self.found_shown
            && self.restore_key.is_none()
            && self
                .focused_key
                .as_deref()
                .is_some_and(|key| key.starts_with("host:"))
        {
            self.restore_key.clone_from(&self.focused_key);
        }
        self.found_shown = false;
        if ui.ctx().content_rect().height() >= 540.0 {
            ui.horizontal(|ui| {
                ui.set_min_height(44.0);
                ui.label(
                    RichText::new(tr("PCs"))
                        .font(bold(text::LARGE_TITLE))
                        .color(ON_SURFACE),
                );
            });
            ui.add_space(TITLE_GAP - ui.spacing().item_spacing.y);
        }
        let (columns, width) = card::grid(ui.available_width());
        for (row, chunk) in view.hosts.list.chunks(columns).enumerate() {
            let heads: Vec<card::Head> = chunk
                .iter()
                .map(|host| {
                    let line = pc_line_of(host);
                    let status = self.pc_status(host.id, &line).to_owned();
                    card::Head::new(ui, host, line, &status, None, width)
                })
                .collect();
            let (band, _) = ui.allocate_exact_size(
                vec2(ui.available_width(), card::height(&heads)),
                Sense::hover(),
            );
            // iPhone Duo held sideways: a card at each side of the fold, none across it.
            let halves = (columns == 2)
                .then(|| super::safe_area::duo_columns(ui.ctx(), band.left(), band.right()))
                .flatten();
            for (i, (host, head)) in chunk.iter().zip(&heads).enumerate() {
                let slot = match halves {
                    Some(halves) => Rect::from_x_y_ranges(halves[i], band.y_range()),
                    None => Rect::from_min_size(
                        band.min + vec2(i as f32 * (width + CARD_GAP), 0.0),
                        vec2(width, band.height()),
                    ),
                };
                self.pc_card(ui, view, host, head, slot, row == 0 && i == 0, commands);
            }
            ui.add_space(CARD_GAP - ui.spacing().item_spacing.y);
        }
        if let [host] = view.hosts.list.as_slice()
            && host.reach == Reach::Offline
            && !host.paired()
        {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                let advice =
                    tr("Check the PC’s address and make sure its streaming app is running.");
                ui.label(RichText::new(advice).color(ON_SURFACE_VARIANT));
                let details = link_button(ui, "View details");
                self.focus_item(&details, "pc-details", false);
                if clicked_for(&details, (host.id, &host.record.unique_id)) {
                    self.open(Screen::HostDetails(host.id));
                }
            });
        }
        // A short list may not be all of them: say whether the search goes on (or offer it again
        // when it could not start) and where help is.
        if view.hosts.list.len() <= columns {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                let words = if view.hosts.discovering {
                    tr("Looking for other PCs on this network")
                } else {
                    tr("Can’t search this network for PCs")
                };
                ui.label(RichText::new(words).color(ON_SURFACE_VARIANT));
                ui.label(RichText::new("·").color(OUTLINE));
                if !view.hosts.discovering {
                    let again = link_button(ui, "Search again");
                    self.focus_item(&again, "pcs-search-again", false);
                    if again.clicked() {
                        commands.push(Command::SearchAgain);
                    }
                    ui.label(RichText::new("·").color(OUTLINE));
                }
                let help = how_to_connect(ui, commands);
                self.focus_item(&help, "how-to-connect", false);
            });
        }
        ui.add_space(space::L);
    }

    #[allow(clippy::too_many_arguments)]
    fn pc_card(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        host: &Host,
        head: &card::Head,
        slot: Rect,
        first: bool,
        commands: &mut Vec<Command>,
    ) {
        let line = pc_line_of(host);
        let status = self.pc_status(host.id, &line);
        let action = self.pc_action(host);
        let checking = action.checking(host);
        let name = host.display_name();
        // Clicking the card itself does what it always did; only its action and More take focus.
        let clickable = !card_checking(host);
        let sense = if clickable {
            Sense::CLICK
        } else {
            Sense::hover()
        };
        let card = ui.interact(slot, Id::unique(("pc-card", host.id)), sense);
        let said = format!("{name}, {status}");
        card.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, clickable, said.clone()));
        // The game's cover is asked for although no page of it is open; its list comes first when
        // nothing asked for that yet.
        if let Some(app) = card_game(host) {
            request_cover_unseen(ui, view, host.id, app as u32, commands);
            if host.reach == Reach::Online && matches!(host.apps, Apps::NotLoaded) {
                commands.push(Command::LoadApps(host.id));
            }
        }
        if ui.is_rect_visible(slot) {
            // Over its action the card is still pointed at.
            let hovered = card.contains_pointer() && ui.is_enabled();
            let lift = (hovered, card.is_pointer_button_down_on());
            card::paint(ui, slot, host, head, lift);
        }
        // Why an offline PC did not answer, with its next step, where the card has no room for it.
        let why = offline_guidance(host);
        if head.cut() || why.is_some() {
            let _ = card.clone().on_hover_text(match why {
                Some(why) => format!("{said}\n{why}"),
                None => said.clone(),
            });
        }
        let foot = card::Foot::of(slot);
        let action_id = Id::unique(("pc-action", host.id));
        let mut end = foot.start.x + action_width(ui, action, foot.room());
        let action_response = action_button(
            ui,
            Rect::from_min_max(foot.start, pos2(end, foot.more.bottom())),
            action_id,
            action,
            &format!("{}, {name}, {status}", action.words()),
            checking,
        );
        // Focus on any of the card's controls brings the whole card into view, clear of the chrome.
        let whole = |control: &Response| {
            let mut whole = control.clone();
            whole.rect = slot;
            whole
        };
        let key = format!("host:{}", host.id);
        self.focus_item(&whole(&action_response), &key, first);
        if let Some(version) = host.update_offer() {
            let at = pos2(end + space::S, foot.start.y);
            let room = foot.more.left() - space::S - at.x;
            if let Some(right) = self.pc_update_button(ui, host, version, at, room, &whole) {
                end = right;
            }
        }
        // An update keeps priority on a narrow card: its menu always leads to the settings too.
        if host.paired() && end + space::S <= foot.settings.left() {
            let label = tr("Customize for this PC");
            let settings = quiet_icon(
                ui,
                foot.settings,
                action_id.with("settings"),
                Icon::Sliders,
                label,
                true,
            );
            settings.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{label}, {name}"))
            });
            let settings_key = format!("pc-settings:{}", host.id);
            self.focus_item(&whole(&settings), &settings_key, false);
            if settings.has_focus() {
                hint_here(ui.ctx(), label);
            }
            if clicked_for(&settings, (host.id, &host.record.unique_id)) {
                commands.push(Command::HostSettings(host.id));
            }
        }
        let options = tr("Options");
        let more = quiet_icon(
            ui,
            foot.more,
            action_id.with("options"),
            Icon::Dots,
            options,
            true,
        );
        more.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{options}, {name}"))
        });
        self.focus_item(&whole(&more), &format!("options:{}", host.id), false);
        if clicked_for(&action_response, (action, checking, running_target(host))) && !checking {
            commands.push(action.command(host.id));
        } else if pc_card_clicked(&card, host, self.settings.quick_resume) {
            host_clicked(host, self.settings.quick_resume, commands);
        }
        let anchor = menu_request(ui, &card, Some(&more))
            .or_else(|| menu_request(ui, &action_response, None));
        if action_response.has_focus() {
            hint_here(ui.ctx(), action.words());
        }
        if let Some(anchor) = anchor {
            let beside_card = if matches!(anchor, Anchor::Beside(_)) {
                Anchor::Beside(slot)
            } else {
                anchor
            };
            self.open_menu(Dialog::HostOptions { host: host.id }, beside_card, key);
        }
    }

    /// Updates the streaming app on a PC that offers it: in words where `room` lets it, else as an
    /// icon. Says where the button ends, or nothing when there is no room for one.
    fn pc_update_button(
        &mut self,
        ui: &mut Ui,
        host: &Host,
        version: &str,
        at: Pos2,
        room: f32,
        whole: &impl Fn(&Response) -> Response,
    ) -> Option<f32> {
        let words = trf("Update to {}", &[&version]);
        let said = trf(
            "Update the streaming app on {} to {}?",
            &[&host.display_name(), &version],
        );
        let look =
            |words| Face::new(Some(Icon::Download), words, Tone::Quiet, Size::CONTROL).said(&said);
        let face = [words.as_str(), ""]
            .map(look)
            .into_iter()
            .find(|face| face.width(ui) <= room)?;
        let rect = Rect::from_min_size(at, vec2(face.width(ui), Size::CONTROL.height));
        let id = Id::unique(("pc-action", host.id)).with("update-host");
        let update = button_in(ui, rect, id, face, true).on_hover_text(&said);
        let key = format!("update:{}", host.id);
        self.focus_item(&whole(&update), &key, false);
        if update.has_focus() {
            hint_here(ui.ctx(), tr("Update host"));
        }
        if update.clicked() {
            self.focused_key = Some(key);
            self.dialog = Dialog::ConfirmUpdate {
                host: host.id,
                name: host.display_name().to_owned(),
                version: version.to_owned(),
            };
            self.focus_dialog = true;
        }
        Some(rect.right())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Desktop's and Steam's covers, as the PC makes them (600 x 800), show whole icons
    /// and names with room above and below, and the cover covers the side parts' round inner corners.
    #[test]
    fn an_apps_cover_shows_its_whole_picture_in_the_middle_of_the_screen() {
        let face = Rect::from_min_size(pos2(10.0, 20.0), vec2(132.0, 82.0));
        let [left, right, (middle, uv)] = app_face(vec2(600.0, 800.0), face);
        for (top, bottom) in [(0.209, 0.623), (0.182, 0.623)] {
            let at = |v: f32| (v - uv.top()) / uv.height();
            assert!(at(top) > 0.08 && at(bottom) < 0.92, "{uv:?}");
            assert!(
                (at(top) + at(bottom) - 1.0).abs() < 0.06,
                "in the middle: {uv:?}"
            );
        }
        assert!(
            (uv.width() * 600.0 / (uv.height() * 800.0) - middle.width() / middle.height()).abs()
                < 1e-3,
            "not stretched"
        );
        assert_eq!(
            (left.0.left(), right.0.right()),
            (face.left(), face.right())
        );
        assert!(left.0.right() == right.0.left() && middle.contains(left.0.right_top()));
        assert!(
            middle.left() - face.left() > (0.075 * face.width()).max(5.0),
            "clear of the round corners"
        );
        for (_, uv) in [left, right] {
            assert!(uv.left() > 0.0 && uv.right() < 1.0 && uv.top() >= 0.0 && uv.bottom() <= 1.0);
        }
    }
}
