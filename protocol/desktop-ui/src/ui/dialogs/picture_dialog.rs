//! "Choose picture": the dialog that gives a game another cover on this device. Automatic, Nightjar's
//! own tile, a picture of this device and, with the player's key, every cover SteamGridDB has, in the
//! same order and words as on Android. What it has in hand is [`CoverChoice`]'s; the app keeps what is
//! picked and answers with [`Launcher::picture_answered`].

use std::time::Instant;

use egui::Shape;
use nightjar_policy::console::pictures::{OWN_TILE, PcApp};
use nightjar_policy::game_info::choices::Why;
use nightjar_policy::game_info::names;

use super::*;
use crate::cover_choice::{
    CoverChoice, Listing, PickFailed, Picked, PictureOf, SearchState, game_label,
};
use crate::ui::design_tokens as t;

/// Five covers side by side, three on a phone.
const WIDTH: f32 = 624.0;
const COLUMNS: usize = 5;
const LEAST_COVER: f32 = 80.0;
const GAP: f32 = space::M;
/// The most of it that shows at a time.
const TALLEST: f32 = 640.0;
/// The least: one row and its ring, where a controller's keyboard takes the rest of a small window.
const SHORTEST: f32 = CONTROL_HEIGHT + 3.0 * space::S;
/// Covers load a view ahead of what shows and are let go further away.
const LOAD_WITHIN: f32 = 1.0;
const KEEP_WITHIN: f32 = 2.5;
/// The most letters of a search.
const WORDS_MOST: usize = 100;

/// What stands in a card's frame.
enum Face<'a> {
    /// A cover, or Nightjar's tile where there is none.
    Cover(Option<&'a Art>),
    /// The way to a picture rather than one.
    Symbol(Icon),
}

/// A card to pick.
struct Card<'a> {
    id: Id,
    face: Face<'a>,
    /// What a screen reader says for it.
    said: String,
    /// The game has it now.
    marked: bool,
    /// It was picked and is on its way.
    busy: bool,
}

/// The game a menu or a page offers another picture for, on every PC that has it, or only on `host`
/// for its own list. None where nothing lasting names it.
pub(in crate::ui) fn picture_of(
    host: &Host,
    game: GameTarget,
    sources: &[Source<'_>],
    only_here: bool,
) -> Option<PictureOf> {
    let (app, title, looked_up) = match game {
        GameTarget::Library { app, .. } => {
            let entry = host.library()?.games.iter().find(|g| g.app_id == app)?;
            let store = entry.store.as_ref();
            let store = store.map(|s| (s.source.as_str(), s.id.as_str()));
            let known = crate::hosts::game_of(&entry.title, entry.game_id.as_deref(), store);
            (app, &entry.title, known)
        }
        GameTarget::Classic { app } => {
            let Apps::Loaded(apps) = &host.apps else {
                return None;
            };
            let entry = apps.iter().find(|a| a.id == app)?;
            let known = crate::hosts::game_of(&entry.name, None, None);
            (app as u32, &entry.name, known)
        }
    };
    let copies: Vec<PcApp> = hide_keys_of(host, game, sources)
        .into_iter()
        .filter(|copy| !only_here || (&copy.host, copy.app_id) == (&host.record.unique_id, app))
        .map(PcApp::from)
        .filter(PcApp::is_known)
        .collect();
    (!copies.is_empty()).then(|| PictureOf {
        host: host.id,
        app: app as i32,
        title: title.clone(),
        words: names::clean(&looked_up.name),
        steam: looked_up.steam,
        copies,
    })
}

impl Launcher {
    /// Whether "Choose picture" is offered: with a remote alone it is not.
    pub(in crate::ui) fn offers_pictures(&self) -> bool {
        self.covers.is_some() && !self.tv
    }

    /// The dialog for a game, its first search on the way. None where covers cannot be chosen.
    pub(in crate::ui) fn picture_dialog(&mut self, of: PictureOf) -> Option<Dialog> {
        let covers = self.covers.as_ref()?;
        self.picture_asks += 1;
        let choice = CoverChoice::open(self.picture_asks, of, covers);
        Some(Dialog::Picture(Box::new(choice)))
    }

    /// Whether dialog `ask` still waits for what was picked in it. Once closed, it chooses nothing more.
    pub fn picture_wanted(&self, ask: u64) -> bool {
        matches!(&self.dialog, Dialog::Picture(choice) if choice.ask == ask && choice.picked.is_some())
    }

    /// The app is done with what was picked in dialog `ask`: it shows now, or why not. None in the
    /// error is a picture of this device nobody chose after all.
    pub fn picture_answered(&mut self, ask: u64, result: Result<(), Option<PickFailed>>) {
        let Dialog::Picture(choice) = &mut self.dialog else {
            return;
        };
        if choice.ask != ask {
            return;
        }
        match result {
            Ok(()) => {
                choice.leave_search();
                self.close_dialog();
            }
            Err(failed) => choice.pick_ended(failed),
        }
    }

    /// Settings at the field for the player's SteamGridDB key. Back on this page the dialog goes on.
    fn open_cover_key(&mut self, of: PictureOf) {
        let page = self.screen;
        self.open_settings();
        self.settings_view.open_whole(en("Advanced"));
        self.restore_key = Some(settings::COVER_KEY_LINK.to_owned());
        self.picture_waits = Some((page, of));
    }

    /// Opens the dialog again that sent its player to Settings, once they are back with a key.
    pub(super) fn picture_again(&mut self) {
        let Some((page, _)) = &self.picture_waits else {
            return;
        };
        if self.screen == Screen::Settings {
            return;
        }
        let back = *page == self.screen;
        // Any other page on the way ends it: nobody expects the dialog there later.
        let waited = self.picture_waits.take();
        if let Some((_, of)) = waited.filter(|_| back)
            && let Some(dialog) = self.picture_dialog(of)
            && matches!(&dialog, Dialog::Picture(choice) if choice.has_key())
        {
            self.ask(dialog);
        }
    }

    pub(super) fn draw_picture_dialog(
        &mut self,
        ctx: &egui::Context,
        view: &View<'_>,
        commands: &mut Vec<Command>,
        dialog: &mut Dialog,
        flow: &mut DialogFlow,
    ) -> bool {
        let Dialog::Picture(choice) = dialog else {
            return false;
        };
        let now = Instant::now();
        choice.poll(ctx, now);
        let files = self.has_files();
        let mut act = Act::None;
        modal(ctx, "choose-picture", |ui| {
            fit_width(ui, WIDTH);
            act = if choice.search.is_some() {
                search_page(ui, choice, flow, now)
            } else {
                covers_page(ui, view, commands, choice, flow, files, now)
            };
        });
        match act {
            Act::None => {}
            Act::Close => flow.close = true,
            Act::Turn => {
                self.focus_dialog = true;
                flow.focused = false;
            }
            Act::Key => {
                let of = choice.of.clone();
                *dialog = Dialog::None;
                self.open_cover_key(of);
            }
        }
        true
    }
}

/// What a page of the dialog asks for.
enum Act {
    None,
    Close,
    /// Another page of it, or a list anew: the focus finds its place there.
    Turn,
    /// The field for the key.
    Key,
}

#[allow(clippy::too_many_arguments)]
fn covers_page(
    ui: &mut Ui,
    view: &View<'_>,
    commands: &mut Vec<Command>,
    choice: &mut CoverChoice,
    flow: &mut DialogFlow,
    files: bool,
    now: Instant,
) -> Act {
    let mut act = Act::None;
    dialog_title(ui, tr("Choose picture"));
    ui.scope(|ui| {
        ui.visuals_mut().override_text_color = Some(*ON_SURFACE_VARIANT);
        let about = format!("{} \u{b7} {}", choice.of.title, tr("Only on this device"));
        two_rows(ui, about, regular(text::LABEL));
    });
    ui.add_space(space::S);
    let error = choice.failed.map(|failed| match failed {
        PickFailed::Picture => tr("This picture could not be loaded."),
        PickFailed::Kept => tr("The choice could not be saved."),
    });
    let foot = if error.is_some() {
        t::TYPE_BODY_LINE
    } else {
        0.0
    };
    let room = room_left(ui, foot);
    body(ui, "choose-picture-covers", room, |ui| {
        let top = ui.cursor().top();
        own_choices(ui, view, commands, choice, flow, files);
        ui.add_space(space::XL);
        ui.label(quiet("SteamGridDB", semibold(text::LABEL)));
        ui.add_space(space::S);
        let was = act_of(ui, choice, flow, commands, now);
        if !matches!(was, Act::None) {
            act = was;
        }
        // The dialog keeps its height while covers are on their way.
        if matches!(choice.listing, Listing::Searching | Listing::Covers) {
            let used = ui.cursor().top() - top;
            ui.add_space((room - used - 2.0 * space::S).max(0.0));
        }
    });
    if let Some(error) = error {
        ui.add_space(space::S);
        ui.label(RichText::new(error).font(regular(text::BODY)).color(ERROR));
    }
    dialog_buttons(ui, |ui| {
        if quiet_button(ui, "Close").clicked() {
            act = Act::Close;
        }
    });
    act
}

/// Automatic, Nightjar's tile, a picture of this device, and before them the picture chosen now.
fn own_choices(
    ui: &mut Ui,
    view: &View<'_>,
    commands: &mut Vec<Command>,
    choice: &mut CoverChoice,
    flow: &mut DialogFlow,
    files: bool,
) {
    let (host, app) = (choice.of.host, choice.of.app);
    let pc = view.hosts.get(host);
    let now = pc.and_then(|pc| pc.chosen_art(app));
    let (tile_now, chosen) = (now == Some(OWN_TILE), now.is_some());
    let automatic = view.hosts.automatic_cover(host, app);
    if chosen && automatic.is_none() {
        let version = pc.map_or("", |pc| pc.cover_version(app)).to_owned();
        commands.push(Command::RequestAutomaticArt { host, app, version });
    }
    request_cover_unseen(ui, view, host, app as u32, commands);
    let on_its_way = Art::Loading;
    let automatic = automatic.or(chosen.then_some(&on_its_way));

    let mut cards: Vec<(&str, Option<Picked>, Card)> = Vec::new();
    let mut add = |name: &'static str, picked: Option<Picked>, face, marked| {
        let busy = picked.is_some() && picked == choice.picked;
        let card = Card {
            id: Id::unique(("picture-choice", name)),
            face,
            said: tr(name).to_owned(),
            marked,
            busy,
        };
        cards.push((tr(name), picked, card));
    };
    if chosen && !tile_now {
        let art = pc.and_then(|pc| pc.art.get(&app));
        add(en("Chosen picture"), None, Face::Cover(art), true);
    }
    add(
        en("Automatic"),
        Some(Picked::Automatic),
        Face::Cover(automatic),
        !chosen,
    );
    // A choice of its own while it is the one shown, and where Automatic has a picture instead of it.
    if tile_now || matches!(automatic, Some(Art::Ready(_) | Art::Dropped)) {
        let face = Face::Cover(None);
        add(en("Nightjar’s tile"), Some(Picked::OwnTile), face, tile_now);
    }
    if files {
        let face = Face::Symbol(Icon::Picture);
        add(en("From this device"), Some(Picked::File), face, false);
    }

    let grid = grid(ui);
    let names: Vec<_> = cards
        .iter()
        .map(|(name, ..)| {
            let format = egui::TextFormat::simple(semibold(text::LABEL), *ON_SURFACE);
            let mut job = egui::text::LayoutJob::single_section((*name).to_owned(), format);
            job.wrap.max_width = grid.width;
            job.wrap.max_rows = 2;
            job.wrap.overflow_character = Some('\u{2026}');
            ui.painter().layout_job(job)
        })
        .collect();
    let words = names.iter().map(|n| n.size().y).fold(0.0, f32::max);
    let slot = vec2(grid.width, cover_height(grid.width) + space::S + words);
    let rows = grid.rows(cards.len());
    let height = rows as f32 * (slot.y + space::M) - space::M;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let first = cards.iter().position(|(.., card)| card.marked).unwrap_or(0);
    let mut picked = None;
    for (n, ((_, pick, card), name)) in cards.iter().zip(names).enumerate() {
        let (row, column) = (n / grid.columns, n % grid.columns);
        let at = vec2(
            column as f32 * (grid.width + grid.gap),
            row as f32 * (slot.y + space::M),
        );
        let slot = Rect::from_min_size(area.min + at, slot);
        let response = draw_card(ui, slot, card, &choice.of.title);
        if flow.focus_first && !choice.at_row && n == first {
            response.request_focus();
            flow.focused = true;
        }
        let under = slot.left_bottom() - vec2(0.0, words);
        ui.painter().galley(under, name, *ON_SURFACE);
        if response.clicked() {
            match pick {
                Some(pick) => picked = Some(pick.clone()),
                // It has that picture.
                None => flow.close = true,
            }
        }
    }
    if let Some(picked) = picked {
        send(choice, commands, picked);
    }
}

/// Hands what was picked to the app, unless it still has an earlier one in hand.
fn send(choice: &mut CoverChoice, commands: &mut Vec<Command>, picked: Picked) {
    if choice.pick(picked.clone()) {
        commands.push(Command::ChoosePicture {
            ask: choice.ask,
            copies: choice.of.copies.clone(),
            picked,
        });
    }
}

/// SteamGridDB's part: whose covers show, the covers, or why there are none.
fn act_of(
    ui: &mut Ui,
    choice: &mut CoverChoice,
    flow: &mut DialogFlow,
    commands: &mut Vec<Command>,
    now: Instant,
) -> Act {
    let row = match (&choice.game, choice.listing) {
        (Some(game), _) => Some((
            game_label(game),
            Some(tr("Search for another game").to_owned()),
        )),
        (None, Listing::NoGame { nothing }) => {
            let nothing = nothing.then(|| trf("No game found for “{}”.", &[&choice.words]));
            Some((tr("Search for a game").to_owned(), nothing))
        }
        _ => None,
    };
    if let Some((upper, lower)) = row {
        let response = line(
            ui,
            "game",
            Some(Icon::Search),
            &upper,
            lower.as_deref(),
            true,
        );
        if flow.focus_first && choice.at_row {
            response.request_focus();
            flow.focused = true;
            choice.at_row = false;
        }
        if response.clicked() {
            choice.open_search();
            return Act::Turn;
        }
        ui.add_space(space::S);
    } else {
        // Nothing to go back to: the first card has the focus then.
        choice.at_row = false;
    }
    match choice.listing {
        Listing::NoKey => {
            note(
                ui,
                tr(
                    "With your own SteamGridDB key you choose from many covers per game. You get it for free at steamgriddb.com, under Preferences → API.",
                ),
            );
            if line(ui, "key", Some(Icon::Gear), tr("Add the key"), None, true).clicked() {
                return Act::Key;
            }
        }
        Listing::Searching => waiting_row(ui, tr("Searching…")),
        Listing::Trouble(why) => {
            trouble(ui, why);
            if why == Why::Key {
                if line(
                    ui,
                    "key",
                    Some(Icon::Gear),
                    tr("Change the key"),
                    None,
                    true,
                )
                .clicked()
                {
                    return Act::Key;
                }
            } else if line(
                ui,
                "again",
                Some(Icon::Refresh),
                tr("Try again"),
                None,
                false,
            )
            .clicked()
            {
                choice.at_row = true;
                choice.retry(now);
                return Act::Turn;
            }
        }
        Listing::NoGame { .. } => {}
        Listing::NoCovers => note(ui, tr("No covers for this game.")),
        Listing::Covers => {
            if let Some(picked) = covers(ui, choice, now) {
                send(choice, commands, picked);
            }
            ui.add_space(space::M);
            note(ui, tr("Covers from SteamGridDB, made by its community."));
            if let Some(why) = choice.late {
                trouble(ui, why);
            }
        }
    }
    Act::None
}

/// The covers of the game, whole rows of them; the one clicked.
fn covers(ui: &mut Ui, choice: &mut CoverChoice, now: Instant) -> Option<Picked> {
    let grid = grid(ui);
    let count = choice.covers.len();
    let cover = vec2(grid.width, cover_height(grid.width));
    let step = cover.y + grid.row_gap;
    let height = grid.rows(count) as f32 * step - grid.row_gap;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let shown = ui.clip_rect();
    let mut picked = None;
    for (n, listed) in choice.covers.iter().enumerate() {
        let (row, column) = (n / grid.columns, n % grid.columns);
        let at = vec2(column as f32 * (grid.width + grid.gap), row as f32 * step);
        let id = listed.cover.id;
        let number = n + 1;
        let said = match &listed.cover.author {
            Some(author) => trf("Cover {} by {}", &[&number, author]),
            None => trf("Cover {}", &[&number]),
        };
        // One that could not be loaded keeps its empty frame.
        let art = match &listed.art {
            Art::Missing => &Art::Loading,
            art => art,
        };
        let card = Card {
            id: Id::unique(("cover-to-choose", id)),
            face: Face::Cover(Some(art)),
            said,
            marked: false,
            busy: matches!(&choice.picked, Some(Picked::Cover { id: on_its_way, .. }) if *on_its_way == id),
        };
        let response = draw_card(ui, Rect::from_min_size(area.min + at, cover), &card, "");
        if response.clicked() {
            let url = listed.cover.url.clone();
            picked = Some(Picked::Cover { id, url });
        }
    }
    let rows = |beyond: f32| {
        let row = |y: f32| ((y - area.top()) / step).floor().max(0.0) as usize;
        let more = beyond * shown.height();
        let first = row(shown.top() - more) * grid.columns;
        let end = (row(shown.bottom() + more) + 1) * grid.columns;
        first.min(count)..end.min(count)
    };
    let width = (grid.width * ui.ctx().pixels_per_point()).ceil() as u32;
    choice.look(rows(0.0), rows(LOAD_WITHIN), rows(KEEP_WITHIN), width, now);
    picked
}

/// The page to search for another game on.
fn search_page(ui: &mut Ui, choice: &mut CoverChoice, flow: &mut DialogFlow, now: Instant) -> Act {
    let title = if choice.game.is_some() {
        tr("Search for another game")
    } else {
        tr("Search for a game")
    };
    let title = dialog_title(ui, title);
    ui.add_space(space::S);
    let Some(search) = &mut choice.search else {
        return Act::None;
    };
    let id = Id::unique("choose-picture-words");
    // Down leaves the field for what it found before the field takes the key for its caret.
    let typing = ui.memory(|m| m.has_focus(id));
    let mut down = typing && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowDown));
    let edit = egui::TextEdit::singleline(&mut search.text)
        .id(id)
        .char_limit(WORDS_MOST)
        .hint_text(widgets::hint(tr("Name of the game"), regular(text::BODY)));
    let edit = dialog_field(ui, edit).labelled_by(title.id);
    let mut go = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if go {
        // Enter takes the focus from the field; the next words are typed there.
        edit.request_focus();
    }
    let first = if flow.keys_on_screen {
        pad_field(ui, &edit);
        ui.add_space(space::S);
        text_pad(ui, &mut search.text, Some(WORDS_MOST))
    } else {
        edit
    };
    if flow.focus_first {
        first.request_focus();
        flow.focused = true;
    }
    ui.add_space(space::S);
    let state = search.state;
    let mut opened = None;
    let room = room_left(ui, 0.0);
    body(ui, "choose-picture-games", room, |ui| {
        let top = ui.cursor().top();
        match state {
            SearchState::Searching => waiting_row(ui, tr("Searching…")),
            SearchState::Trouble(why) => trouble(ui, why),
            SearchState::Listed if choice.games.is_empty() => {
                note(ui, &trf("No game found for “{}”.", &[&choice.words]));
            }
            SearchState::Listed => {
                for (n, game) in choice.games.iter().enumerate() {
                    let response = line(ui, n, None, &game_label(game), None, false);
                    if std::mem::take(&mut down) {
                        response.request_focus();
                    }
                    if response.clicked() {
                        opened = Some(n);
                    }
                }
            }
        }
        // As high as a full list, so nothing moves when the games come.
        let used = ui.cursor().top() - top;
        ui.add_space((room.min(8.0 * CONTROL_HEIGHT) - used - 2.0 * space::S).max(0.0));
    });
    let mut act = Act::None;
    dialog_buttons(ui, |ui| {
        let search = primary_button(ui, "Search");
        if down {
            search.request_focus();
        }
        go |= search.clicked();
        if quiet_button(ui, "Back").clicked() {
            choice.leave_search();
            act = Act::Turn;
        }
    });
    if go {
        choice.search();
    }
    if let Some(game) = opened {
        choice.show_game(game, now);
        act = Act::Turn;
    }
    act
}

/// The height a page's list may take: what the window leaves over the dialog's foot and `foot` more.
fn room_left(ui: &Ui, foot: f32) -> f32 {
    let ctx = ui.ctx();
    let safe = safe_area::safe_area(ctx);
    let above = ui.cursor().top() - ui.min_rect().top();
    let edges = 2.0 * (DIALOG_MARGIN + space::M) + safe.top + safe.bottom;
    let buttons = space::L + Size::CONTROL.height + ui.spacing().item_spacing.y;
    let keyboard = safe_area::keyboard_inset_bottom(ctx);
    (ctx.content_rect().height() - edges - keyboard - above - buttons - foot)
        .clamp(SHORTEST, TALLEST)
}

/// A page's list: it scrolls after the focus, and leaves room for its ring at every edge.
fn body(ui: &mut Ui, salt: &'static str, room: f32, add: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        // A thin bar that always shows when the list scrolls, as in a menu.
        ui.spacing_mut().scroll = egui::style::ScrollStyle {
            foreground_color: true,
            ..egui::style::ScrollStyle::thin()
        };
        let list = egui::ScrollArea::vertical()
            .id_salt(salt)
            .max_height(room)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                crate::gui::follow_focus_under(ui, salt, space::S);
                // The ring goes over the list's edge at the sides, where nothing scrolls away.
                let ring = glass::focus_reach(ui.ctx()).ceil() + 1.0;
                ui.set_clip_rect(ui.clip_rect().expand2(vec2(ring, 0.0)));
                ui.add_space(space::S);
                add(ui);
                ui.add_space(space::S);
            });
        widgets::scroll_fades(ui, &list, menus::menu_fill());
    });
}

/// How the covers stand on `ui`.
fn grid(ui: &Ui) -> CoverGrid {
    let room = ui.available_width();
    let columns = ((room + GAP) / (LEAST_COVER + GAP)).floor().max(1.0) as usize;
    let columns = columns.min(COLUMNS);
    let width = ((room - GAP * (columns - 1) as f32) / columns as f32).floor();
    CoverGrid {
        columns,
        width: width.max(1.0),
        gap: GAP,
        row_gap: GAP,
    }
}

/// A card whose frame, two by three, fills the top of `slot`; all of `slot` is the target. A cover that
/// is not there is Nightjar's tile with `title`.
fn draw_card(ui: &Ui, slot: Rect, card: &Card<'_>, title: &str) -> Response {
    let response = ui
        .interact(slot, card.id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, card.marked, &card.said)
    });
    if !ui.is_rect_visible(slot.expand(glass::focus_reach(ui.ctx()))) {
        return response;
    }
    let ctx = ui.ctx();
    let feel = glass::feel(ctx, &response, 1.0, 1.0);
    let r = t::RADIUS_COVER;
    let size = vec2(slot.width(), cover_height(slot.width()));
    let shown = glass::scaled_rect(Rect::from_min_size(slot.min, size), feel.scale);
    let mut out = Vec::new();
    match card.face {
        Face::Cover(art) => cover_art(ui, &mut out, shown, size.x, r, card.id, title, art, true),
        Face::Symbol(icon) => {
            glass::control(&mut out, ctx, shown, r);
            let glyph = Rect::from_center_size(shown.center(), Vec2::splat(28.0));
            out.extend(icons::shapes(icon, glyph, *ON_SURFACE));
        }
    }
    paint_lift(&mut out, ctx, shown, r, feel.lift);
    if card.busy {
        glass::solid(&mut out, ctx, shown, r, SCRIM);
        ring_shapes(&mut out, ctx, shown.center(), 14.0);
    } else if card.marked {
        const DISC: f32 = 12.0;
        let center = shown.right_top() + vec2(-DISC - 6.0, DISC + 6.0);
        out.push(Shape::circle_filled(center, DISC, *MOON));
        let glyph = Rect::from_center_size(center, Vec2::splat(16.0));
        out.extend(icons::shapes(Icon::Check, glyph, *ON_MOON));
    }
    ui.painter().extend(out);
    focus_ring(ui, shown, &response, radius::CONTROL);
    response
}

/// A row to press: `upper`, and `lower` under it, with a chevron where it `leads` to another page.
fn line(
    ui: &mut Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    icon: Option<Icon>,
    upper: &str,
    lower: Option<&str>,
    leads: bool,
) -> Response {
    const PAD: f32 = space::M;
    const GLYPH: f32 = 20.0;
    let height = if lower.is_some() {
        56.0
    } else {
        CONTROL_HEIGHT
    };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let id = Id::unique(("choose-picture-line", key));
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let said = lower.map_or(upper.to_owned(), |lower| format!("{upper}, {lower}"));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &said));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let ctx = ui.ctx();
    let feel = glass::feel(ctx, &response, 1.0, 1.0);
    let r = f32::from(radius::CONTROL);
    let mut out = Vec::new();
    paint_lift(&mut out, ctx, rect, r, feel.lift);
    let (mut left, mut right) = (rect.left() + PAD, rect.right() - PAD);
    let glyph =
        |x: f32| Rect::from_min_size(pos2(x, rect.center().y - GLYPH / 2.0), Vec2::splat(GLYPH));
    if let Some(icon) = icon {
        out.extend(icons::shapes(icon, glyph(left), *ON_SURFACE));
        left += GLYPH + PAD;
    }
    if leads {
        right -= GLYPH;
        out.extend(icons::shapes(
            Icon::Right,
            glyph(right),
            *ON_SURFACE_VARIANT,
        ));
        right -= PAD;
    }
    let set = |words: &str, font: egui::FontId, ink: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(words.to_owned(), font, ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(24.0));
        ui.painter().layout_job(job)
    };
    let upper = set(upper, semibold(text::BODY), *ON_SURFACE);
    let lower = lower.map(|lower| set(lower, regular(text::LABEL), *ON_SURFACE_VARIANT));
    let words = upper.size().y + lower.as_ref().map_or(0.0, |lower| lower.size().y);
    let top = rect.center().y - words / 2.0;
    let below = pos2(left, top + upper.size().y);
    out.push(Shape::galley(pos2(left, top), upper, *ON_SURFACE));
    if let Some(lower) = lower {
        out.push(Shape::galley(below, lower, *ON_SURFACE_VARIANT));
    }
    ui.painter().extend(out);
    focus_ring(ui, rect, &response, radius::CONTROL);
    response
}

fn quiet(words: &str, font: egui::FontId) -> RichText {
    RichText::new(words).font(font).color(ON_SURFACE_VARIANT)
}

fn note(ui: &mut Ui, words: &str) {
    ui.add(egui::Label::new(quiet(words, regular(text::BODY))).wrap());
    ui.add_space(space::S);
}

fn trouble(ui: &mut Ui, why: Why) {
    let words = match why {
        Why::Key => tr("SteamGridDB did not accept your key."),
        Why::Offline => tr("SteamGridDB could not be reached."),
        Why::Busy => tr("SteamGridDB has no answer right now."),
    };
    let words = RichText::new(words).font(regular(text::BODY)).color(ERROR);
    ui.add(egui::Label::new(words).wrap());
    ui.add_space(space::S);
}
