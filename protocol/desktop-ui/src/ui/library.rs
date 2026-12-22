//! PCs, Home and a PC's library: the pages that list PCs and games, a game's page, and what
//! selecting a PC or game does.

use super::design_tokens as t;
use super::dialogs::{approve_dialog, short_device_name};
use super::pcs::pc_line_of;
use super::pcs::{PcAction, action_button, action_width};
use super::*;

/// Which inverted dropdown popover is currently open on the All games library screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LibraryPopover {
    Platform,
    Sort,
    Genre,
    Length,
}

/// How wide a List line grows: past it, the store and the date sit too far from the title.
pub(super) const LIST_MAX_W: f32 = 760.0;
/// The places a PC's list holds open while it loads.
const LOADING_ROWS: usize = 2;
/// The capsules at the right of a PC's page.
const ACTION_H: f32 = 48.0;
const ACTIONS_GAP: f32 = 14.0;
/// What a page's title keeps before the name of the running game gives way.
const MIN_TITLE_ROOM: f32 = 160.0;

/// Memoized base filter chips for All games, rebuilt only when `library` changes.
struct AllGamesBaseChips {
    library_gen: u64,
    chips: Vec<console::FilterChip>,
}

/// Memoized search-narrowed filter chips for All games.
struct AllGamesCountedChips {
    library_gen: u64,
    raw_query: String,
    active_filter: console::LibraryFilter,
    words: String,
    chips: Vec<console::FilterChip>,
}

/// Memoized Genre/Length chip lists for All games, holding a clone of `Hosts::facts` so
/// `Arc::make_mut` forces a new pointer whenever facts update.
struct AllGamesFactsChips {
    library_gen: u64,
    facts:
        std::sync::Arc<std::collections::HashMap<String, nightjar_policy::game_info::cache::Facts>>,
    genres: Vec<nightjar_policy::game_info::library::Choice<String>>,
    lengths: Vec<
        nightjar_policy::game_info::library::Choice<nightjar_policy::game_info::library::Length>,
    >,
}

/// Memoized All games filtered/sorted entry indices into `entries` (or `hidden` when Hidden).
struct AllGamesShown {
    library_gen: u64,
    filter: console::LibraryFilter,
    raw_query: String,
    home_sort: crate::config::HomeSort,
    home_order: HomeOrder,
    recents: Vec<crate::config::Recent>,
    genre: Option<String>,
    length: Option<nightjar_policy::game_info::library::Length>,
    facts:
        std::sync::Arc<std::collections::HashMap<String, nightjar_policy::game_info::cache::Facts>>,
    indices: Vec<usize>,
}

/// Remembers that every game in `library_gen` is already present in `facts_asked`.
struct AllGamesFactsAsked {
    library_gen: u64,
    facts_asked: std::sync::Arc<std::collections::HashSet<String>>,
}

fn cached_base_chips(
    ctx: &egui::Context,
    library: &console::Merged,
) -> std::sync::Arc<AllGamesBaseChips> {
    let id = Id::unique("all-games-base-chips");
    let lib_gen = library.generation();
    if let Some(hit) = ctx.data(|d| d.get_temp::<std::sync::Arc<AllGamesBaseChips>>(id))
        && hit.library_gen == lib_gen
    {
        return hit;
    }
    let mut chips = console::library_filters(library.shown());
    if !library.hidden().is_empty() {
        chips.push(console::FilterChip {
            filter: console::LibraryFilter::Hidden,
            store_name: None,
            count: library.hidden().len(),
        });
    }
    let fresh = std::sync::Arc::new(AllGamesBaseChips {
        library_gen: lib_gen,
        chips,
    });
    ctx.data_mut(|d| d.insert_temp(id, std::sync::Arc::clone(&fresh)));
    fresh
}

fn cached_counted_chips(
    ctx: &egui::Context,
    library: &console::Merged,
    base_chips: &[console::FilterChip],
    raw_query: &str,
    active_filter: &console::LibraryFilter,
) -> std::sync::Arc<AllGamesCountedChips> {
    let id = Id::unique("all-games-counted-chips");
    let lib_gen = library.generation();
    if let Some(hit) = ctx.data(|d| d.get_temp::<std::sync::Arc<AllGamesCountedChips>>(id))
        && hit.library_gen == lib_gen
        && hit.raw_query == raw_query
        && hit.active_filter == *active_filter
    {
        return hit;
    }
    let words = raw_query.trim().to_lowercase();
    let mut chips = base_chips.to_vec();
    if !words.is_empty() {
        count_chips(
            &mut chips,
            library.shown(),
            library.shown_meta(),
            library.hidden(),
            library.hidden_meta(),
            &words,
        );
        chips.retain(|c| {
            c.count > 0 || c.filter == console::LibraryFilter::All || c.filter == *active_filter
        });
    }
    let fresh = std::sync::Arc::new(AllGamesCountedChips {
        library_gen: lib_gen,
        raw_query: raw_query.to_owned(),
        active_filter: active_filter.clone(),
        words,
        chips,
    });
    ctx.data_mut(|d| d.insert_temp(id, std::sync::Arc::clone(&fresh)));
    fresh
}

fn cached_facts_chips(
    ctx: &egui::Context,
    library: &console::Merged,
    hosts: &Hosts,
) -> std::sync::Arc<AllGamesFactsChips> {
    let id = Id::unique("all-games-facts-chips");
    let lib_gen = library.generation();
    if let Some(hit) = ctx.data(|d| d.get_temp::<std::sync::Arc<AllGamesFactsChips>>(id))
        && hit.library_gen == lib_gen
        && std::sync::Arc::ptr_eq(&hit.facts, &hosts.facts)
    {
        return hit;
    }
    let pool_facts: Vec<_> = library
        .shown_meta()
        .iter()
        .map(|meta| hosts.facts(&meta.facts_key))
        .collect();
    let genres = nightjar_policy::game_info::library::genres(&pool_facts);
    let lengths = nightjar_policy::game_info::library::lengths(&pool_facts);
    let fresh = std::sync::Arc::new(AllGamesFactsChips {
        library_gen: lib_gen,
        facts: std::sync::Arc::clone(&hosts.facts),
        genres,
        lengths,
    });
    ctx.data_mut(|d| d.insert_temp(id, std::sync::Arc::clone(&fresh)));
    fresh
}

#[allow(clippy::too_many_arguments)]
fn cached_all_games_shown(
    ctx: &egui::Context,
    library: &console::Merged,
    sources: &[Source<'_>],
    hosts: &Hosts,
    settings: &Settings,
    recents: &[crate::config::Recent],
    filter: &console::LibraryFilter,
    raw_query: &str,
    words: &str,
    genre: Option<&str>,
    length: Option<nightjar_policy::game_info::library::Length>,
) -> std::sync::Arc<AllGamesShown> {
    let id = Id::unique("all-games-shown");
    let lib_gen = library.generation();
    if let Some(hit) = ctx.data(|d| d.get_temp::<std::sync::Arc<AllGamesShown>>(id))
        && hit.library_gen == lib_gen
        && hit.filter == *filter
        && hit.raw_query == raw_query
        && hit.home_sort == settings.home_sort
        && hit.home_order == settings.home_order
        && hit.recents.as_slice() == recents
        && hit.genre.as_deref() == genre
        && hit.length == length
        && std::sync::Arc::ptr_eq(&hit.facts, &hosts.facts)
    {
        return hit;
    }
    let entries = library.shown();
    let (pool, pool_meta) = if *filter == console::LibraryFilter::Hidden {
        (library.hidden(), library.hidden_meta())
    } else {
        (entries, library.shown_meta())
    };
    let played = console::Played { sources, recents };
    let has_facts_filter = genre.is_some() || length.is_some();
    let indices = console::filtered_indices(
        pool,
        filter,
        console::Sort::shown(settings, entries),
        played,
        |idx| {
            let meta = &pool_meta[idx];
            if !words.is_empty() && !meta.title_lower.contains(words) {
                return None;
            }
            if has_facts_filter
                && !nightjar_policy::game_info::library::shows(
                    hosts.facts(&meta.facts_key),
                    genre,
                    length,
                )
            {
                return None;
            }
            Some(&meta.title_lower)
        },
    );
    let fresh = std::sync::Arc::new(AllGamesShown {
        library_gen: lib_gen,
        filter: filter.clone(),
        raw_query: raw_query.to_owned(),
        home_sort: settings.home_sort,
        home_order: settings.home_order,
        recents: recents.to_vec(),
        genre: genre.map(str::to_owned),
        length,
        facts: std::sync::Arc::clone(&hosts.facts),
        indices,
    });
    ctx.data_mut(|d| d.insert_temp(id, std::sync::Arc::clone(&fresh)));
    fresh
}

impl Launcher {
    /// Under an empty library, the way to games: wake a paired PC that can be woken, else go to the
    /// PCs, else add one.
    pub(super) fn empty_library_way(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        commands: &mut Vec<Command>,
    ) {
        let asleep = view
            .hosts
            .list
            .iter()
            .find(|h| h.paired() && h.reach == Reach::Offline && self.can_wake(h));
        let (words, icon, key) = match asleep {
            Some(host) => (
                trf("Wake {}", &[&host.display_name()]),
                Icon::Power,
                "empty-library-wake",
            ),
            None if !view.hosts.list.is_empty() => (
                tr("Go to PCs").to_owned(),
                Icon::Monitor,
                "empty-library-pcs",
            ),
            None => (tr("Add PC").to_owned(), Icon::Plus, "empty-library-add"),
        };
        let r = button(ui, Some(icon), &words, Tone::Primary, Size::PLAY);
        self.focus_item(&r, key, true);
        if clicked_for(&r, (key, asleep.map(|h| (h.id, &h.record.unique_id)))) {
            match asleep {
                Some(host) => commands.push(Command::Wake(host.id)),
                None if !view.hosts.list.is_empty() => self.go(Screen::Hosts),
                None => self.add_host_dialog(),
            }
        }
    }

    pub(super) fn add_host_dialog(&mut self) {
        self.dialog = Dialog::AddHost {
            text: String::new(),
            error: None,
        };
        self.focus_dialog = true;
    }

    pub(super) fn apps(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        id: u64,
        commands: &mut Vec<Command>,
    ) {
        let Some(host) = view.hosts.get(id) else {
            self.go(Screen::Hosts);
            return;
        };
        use availability::Availability;
        let state = Availability::of(host, self.refreshing_empty);
        if state != Availability::Empty || !matches!(host.apps, Apps::Loading) {
            self.refreshing_empty = None;
        }
        self.library_focus(ui, host, state);
        if state != Availability::Ready {
            self.library_status(ui, view, host, state, commands);
            return;
        }
        let Apps::Loaded(apps) = &host.apps else {
            return;
        };
        ui.spacing_mut().item_spacing.y = GRID_ROW_GAP;
        // Hidden games stay out of the PC's list as off Home, unless asked for.
        let source = Source::of(host);
        // The sort chosen for Home orders this list too; by title A to Z it stays as the PC arranged it.
        let sources: Vec<Source> = view.hosts.list.iter().map(Source::of).collect();
        let library = self.library.get(&sources, &self.hidden_games);
        let pc_list = self.library.pc_apps(
            &source,
            apps,
            &library,
            self.show_hidden_apps,
            console::Sort::of(&self.settings),
            &self.hidden_games,
        );
        let shown = &pc_list.indices;
        let any_hidden = pc_list.any_hidden;
        let slots = self
            .app_slots(ui, shown.len())
            .arrange(ui, shown.len(), any_hidden);
        let columns = slots.columns;
        // The running game lights the page from its cover, on screen or not (`page_backdrop`).
        let running = running_app_id(host);
        if let Some(app) = running {
            request_cover_unseen(ui, view, id, app as u32, commands);
        }
        let total_rows = shown.len().div_ceil(columns);
        let mut pinned = Vec::with_capacity(3);
        let default = self.focus_screen.then(|| {
            running
                .and_then(|id| shown.iter().position(|&idx| apps[idx].id == id))
                .unwrap_or(0)
        });
        if !shown.is_empty() {
            push_pinned_row(&mut pinned, default.map(|i| i / columns));
        }
        for wanted in [&self.restore_key, &self.focused_key].into_iter().flatten() {
            if let Some(raw) = wanted.strip_prefix("app:")
                && let Ok(app_id) = raw.parse::<i32>()
                && let Some(pos) = shown.iter().position(|&idx| apps[idx].id == app_id)
            {
                push_pinned_row(&mut pinned, Some(pos / columns));
            }
        }
        draw_culled_rows(
            ui,
            total_rows,
            |_| slots.height,
            &pinned,
            |ui, row| {
                let start = row * columns;
                let chunk = &shown[start..(start + columns).min(shown.len())];
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = POSTER_GAP;
                    if slots.compact {
                        let width = columns as f32 * (slots.width + POSTER_GAP) - POSTER_GAP;
                        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
                    }
                    for (i, &idx) in chunk.iter().enumerate() {
                        let app = &apps[idx];
                        let is_running = running == Some(app.id);
                        let art = shown_art(view, id, app.id as u32);
                        let cover = Id::unique(("cover-in", id, app.id));
                        let mut action = en("Open");
                        let (response, dots) = if slots.compact {
                            let hidden = self.show_hidden_apps
                                && any_hidden
                                && console::is_hidden(
                                    &source,
                                    &app.uuid,
                                    app.id as u32,
                                    &self.hidden_games,
                                );
                            let status = compact::status(host, app, is_running, hidden);
                            action = match status {
                                Some(compact::Status::Play) => en("Play"),
                                Some(compact::Status::Resume | compact::Status::Running) => {
                                    en("Resume")
                                }
                                _ => en("Open"),
                            };
                            slots.card(ui, cover, &app.name, art, status, true)
                        } else {
                            let badge = if is_running {
                                Badge::Running
                            } else {
                                Badge::None
                            };
                            let response = poster(
                                ui,
                                cover,
                                &app.name,
                                art,
                                badge,
                                Caption::NAME,
                                slots.width,
                            );
                            let dots = cover_dots(ui, &response, response.rect);
                            (response, dots)
                        };
                        request_cover(ui, view, id, app.id as u32, &response, commands);
                        let first = default == Some(start + i);
                        let key = format!("app:{}", app.id);
                        self.focus_card(&response, &key, &key, first);
                        if clicked_for(
                            &response,
                            (
                                &host.record.unique_id,
                                &app.name,
                                &app.uuid,
                                app.control,
                                is_running,
                            ),
                        ) && let Some(ask) = self.start_app(host, app, commands)
                        {
                            self.ask(ask);
                        }
                        if let Some(anchor) =
                            menu_request_going(ui, &response, dots.as_ref(), action)
                        {
                            self.open_menu(
                                Dialog::GameMenu {
                                    host: id,
                                    game: GameTarget::Classic { app: app.id },
                                },
                                anchor,
                                key,
                            );
                        }
                    }
                });
            },
        );
        if any_hidden {
            let r = quiet_button(
                ui,
                if self.show_hidden_apps {
                    tr("Hide hidden games")
                } else {
                    tr("Show hidden games")
                },
            );
            self.focus_item(&r, "show-hidden", shown.is_empty());
            if r.clicked() {
                self.show_hidden_apps = !self.show_hidden_apps;
            }
        }
    }

    /// The right of a PC's page: what a running game offers, then the list's View and Refresh,
    /// which come and go together so neither moves while the list is read again. Returns how wide
    /// they are.
    pub(super) fn apps_head(
        &mut self,
        ui: &mut Ui,
        host: &Host,
        commands: &mut Vec<Command>,
    ) -> f32 {
        use availability::Availability;
        if matches!(
            Availability::of(host, self.refreshing_empty),
            Availability::Checking
                | Availability::Offline
                | Availability::Pair
                | Availability::Permission
        ) {
            return 0.0;
        }
        let Some(working) = head_refresh(host, self.refreshing_empty) else {
            return self.running_actions(ui, host, ACTIONS_GAP, commands);
        };
        let buttons = compact::Tools::fit(ui, self.tv);
        let kept = buttons.width();
        let top = ui.min_rect().center().y - tools_height(self.tv) / 2.0;
        let running = self.running_actions(ui, host, kept + ACTIONS_GAP, commands);
        let slot = ui.available_rect_before_wrap();
        let start = pos2(slot.right() - kept, top);
        let r = buttons.view(ui, host.id, start);
        self.focus_item(&r, "apps-view", false);
        if r.clicked() {
            self.open_menu(
                Dialog::ListView {
                    host: Some(host.id),
                },
                Anchor::Below(r.rect),
                "apps-view".into(),
            );
        }
        let r = buttons.refresh(ui, host.id, start, working);
        self.focus_item(&r, "apps-refresh", false);
        if r.clicked() && !working {
            commands.push(Command::Refresh(host.id));
        }
        running + kept + if running > 0.0 { ACTIONS_GAP } else { 0.0 }
    }

    /// What a running game offers beside the PC name. Return the width taken from the title.
    /// On a narrow window the actions move below it, leaving View and Refresh in place.
    fn running_actions(
        &mut self,
        ui: &mut Ui,
        host: &Host,
        kept: f32,
        commands: &mut Vec<Command>,
    ) -> f32 {
        if host.running_app().is_none() {
            return 0.0;
        }
        let height = tools_height(self.tv);
        let mut slot = ui.available_rect_before_wrap();
        slot.max.x -= kept;
        let row = ui.min_rect();
        let mut mid = row.center().y;
        let name = at_sentence_start(&running_name(host));
        let current = running_target(host);
        let quit = Face::new(
            Some(Icon::Power),
            tr("Quit game"),
            Tone::Danger,
            Size::CONTROL,
        );
        let quit_w = quit.width(ui);
        let resume =
            resume_target(host).map(|app| (app, action_width(ui, PcAction::Resume(app), f32::MAX)));
        let mut wide = quit_w + resume.map_or(0.0, |(_, w)| w + ACTIONS_GAP);
        let chip_w = running_width(ui, &name);
        // The title of the page comes first: a narrow window drops the chip, the dot on the cover and
        // Resume still say it.
        let title_room = slot.right() - row.left() - chrome::BACK_SIZE - wide;
        let chip = title_room - chip_w - ACTIONS_GAP >= MIN_TITLE_ROOM;
        let below = title_room < MIN_TITLE_ROOM;
        let available = slot.right() + kept - row.left();
        let stack = below && wide > available;
        if chip {
            wide += chip_w + ACTIONS_GAP;
        }
        let mut x = if below {
            row.left()
        } else {
            slot.right() - wide
        };
        if below {
            mid = row.bottom() + ACTIONS_GAP + height / 2.0;
        }
        if chip {
            running_words(ui, pos2(x, mid), &name);
            x += chip_w + ACTIONS_GAP;
        }
        if let Some((app, w)) = resume {
            let w = if stack { available } else { w };
            let rect = Rect::from_min_size(pos2(x, mid - height / 2.0), vec2(w, height));
            let said = trf("Resume {}", &[&name]);
            let r = action_button(
                ui,
                rect,
                Id::unique(("apps-resume", host.id)),
                PcAction::Resume(app),
                &said,
                false,
            );
            self.focus_item(&r, "apps-resume", false);
            if clicked_for(&r, (&current, app)) {
                commands.push(PcAction::Resume(app).command(host.id));
            }
            if stack {
                mid += height + ACTIONS_GAP;
            } else {
                x += w + ACTIONS_GAP;
            }
        }
        let quit_w = if stack { available } else { quit_w };
        let rect = Rect::from_min_size(pos2(x, mid - height / 2.0), vec2(quit_w, height));
        if below {
            ui.expand_to_include_y(rect.bottom());
        }
        let r = button_in(ui, rect, Id::unique(("apps-quit", host.id)), quit, true);
        self.focus_item(&r, "apps-quit", false);
        if clicked_for(&r, current) {
            self.dialog = Dialog::ConfirmQuit {
                host: host.id,
                start: None,
                running: running_name(host),
                resume: None,
                named: host.running_app(),
            };
            self.focus_dialog = true;
        }
        if below { 0.0 } else { wide }
    }

    /// "TV wants to pair" while a PC this device may approve for has a device waiting.
    pub(super) fn pairing_banner(&mut self, ui: &mut Ui, view: &View<'_>) {
        let mut waiting = view
            .hosts
            .list
            .iter()
            .flat_map(|h| h.waiting_to_pair().iter().map(move |r| (h, r)));
        let Some((host, request)) = waiting.next() else {
            return;
        };
        let more = waiting.count();
        let words = if more == 0 {
            trf("{} wants to pair", &[&short_device_name(&request.name)])
        } else {
            trf("{} devices want to pair", &[&(more + 1)])
        };
        let banner = button(ui, Some(Icon::Key), &words, Tone::Quiet, Size::CONTROL);
        self.focus_item(&banner, "pairing-banner", false);
        if banner.clicked() {
            self.dialog = if more == 0 {
                approve_dialog(host, request)
            } else {
                Dialog::PairRequests { only: None }
            };
            self.focus_dialog = true;
        }
        ui.add_space(space::S);
    }

    /// A game of the merged library as a line of the List layout; it opens and offers as its cover does.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn library_line(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        row: &str,
        entry: &console::Entry,
        line: &str,
        first: bool,
        commands: &mut Vec<Command>,
    ) {
        let cover = entry.cover();
        let art = cover.and_then(|c| shown_art(view, c.host, c.app_id));
        let badge = home::badge_of(entry);
        let cover_id = cover.map_or_else(
            || Id::unique(("cover-in", &entry.key)),
            |c| Id::unique(("cover-in", c.host, c.app_id)),
        );
        let response = list_row(ui, cover_id, &entry.title, line, art, badge);
        if let Some(c) = cover {
            request_cover(ui, view, c.host, c.app_id, &response, commands);
        }
        let key = format!("{row}:game:{}", entry.key);
        self.focus_card(&response, &key, &entry.key, first);
        let best = entry.best();
        if response.clicked() {
            self.open(Screen::Game {
                host: best.host,
                app: best.app_id,
            });
        }
        if let Some(anchor) = menu_request(ui, &response, None) {
            self.open_menu(
                Dialog::GameMenu {
                    host: best.host,
                    game: GameTarget::Library {
                        app: best.app_id,
                        favourite: false,
                    },
                },
                anchor,
                key,
            );
        }
    }

    /// Starts an entry of a PC's app list as selecting it does: a control tile asks first, the
    /// running game resumes, another game asks before it replaces the running one. A dialog to ask
    /// first is returned.
    pub fn start_app(
        &mut self,
        host: &Host,
        app: &nightjar_policy::http::App,
        commands: &mut Vec<Command>,
    ) -> Option<Dialog> {
        let id = host.id;
        let running = host.running_app();
        let is_running = helpers::is_running_entry(host, app);
        if app.is_control_action() {
            return Some(Dialog::ConfirmAction {
                host: id,
                app: app.id,
                name: app.name.clone(),
            });
        }
        if app.control != nightjar_policy::http::AppControl::None {
            commands.push(Command::Launch {
                host: id,
                app: app.id,
                resume: false,
            });
        } else if is_running {
            commands.push(Command::Launch {
                host: id,
                app: app.id,
                resume: true,
            });
        } else if running.is_some() && !host.confirms_replacement() {
            return Some(Dialog::ConfirmQuit {
                host: id,
                start: Some((app.id, app.name.clone())),
                running: running_name(host),
                resume: resume_target(host),
                named: host.running_app(),
            });
        } else {
            commands.push(Command::Launch {
                host: id,
                app: app.id,
                resume: false,
            });
        }
        None
    }

    /// What a game can do on its PC now, for its Play, Favourite and Quit game. The game page and
    /// Home's hero read the same answer.
    pub(super) fn play_state(
        &self,
        host: &Host,
        source: &Source<'_>,
        game: &rubylight_native_api::library::Game,
    ) -> PlayState {
        let app_id = game.app_id;
        let mut detail = console::detail(source, app_id, host.native_api());
        let classic = match &host.apps {
            Apps::Loaded(apps) => {
                let pairs: Vec<(i32, &str)> =
                    apps.iter().map(|a| (a.id, a.uuid.as_str())).collect();
                // The library may be a saved snapshot, or older than the app list. A reused
                // number must never start another installation or invoke a control tile.
                console::saved_classic_app(&pairs, &game.install_id, app_id)
                    .and_then(|id| apps.iter().find(|a| a.id == id))
                    .filter(|a| a.control == nightjar_policy::http::AppControl::None)
                    .cloned()
            }
            _ => None,
        };
        let online = host.reach == Reach::Online;
        let access = availability::has_list_access(host);
        let classic_running = online
            && access
            && classic
                .as_ref()
                .is_some_and(|app| helpers::is_running_entry(host, app));
        // Serverinfo and the library arrive independently. Never offer Quit for one title
        // while the command would name the PC's different current game.
        if !access {
            detail.can_start = false;
            detail.end = EndAction::None;
            detail.state = GameState::Idle;
        } else if online && let Some(running) = host.running_app() {
            let same = classic.as_ref().map_or_else(
                || match host
                    .info
                    .as_ref()
                    .and_then(|info| info.current_game_uuid.as_deref())
                {
                    Some(uuid) if !uuid.is_empty() && !game.install_id.is_empty() => {
                        uuid.eq_ignore_ascii_case(&game.install_id)
                    }
                    _ => running as u32 == app_id,
                },
                |_| classic_running,
            );
            if !same {
                detail.state = GameState::Idle;
                detail.end = EndAction::None;
                detail.can_start &= detail.installed;
                detail.other_running = Some(running_name(host));
            }
        } else if online
            && host.native.error.is_none()
            && host.native.library_live
            && console::runs_for_another_device(
                source,
                app_id,
                host.info
                    .as_ref()
                    .map(|info| (info.current_game != 0).then_some(info.current_game)),
            )
        {
            // Another device left it running: the library marks it for every device, serverinfo
            // only for its owner, and a resume from here is refused as no longer running. Play
            // joins or takes it over on the PC; Quit game stays.
            detail.state = GameState::Idle;
            detail.can_start &= detail.installed;
        }
        let resumes = detail.resumes() || classic_running;
        let other_running = if resumes {
            None
        } else {
            detail.other_running.clone().or_else(|| {
                if online {
                    host.running_app().map(|_| running_name(host))
                } else {
                    None
                }
            })
        };
        let can_play = detail.can_start && classic.is_some();
        PlayState {
            detail,
            classic,
            resumes,
            other_running,
            can_play,
        }
    }

    /// Play or Resume: asks first when it would replace another running game.
    pub(super) fn press_play(
        &mut self,
        host: &Host,
        game: &rubylight_native_api::library::Game,
        state: &PlayState,
        commands: &mut Vec<Command>,
    ) {
        // The list can land as Enter repeats, even before the first loading frame.
        // settle_play has already acted on the original press in that frame.
        if commands.iter().any(|c| matches!(c, Command::Launch { .. })) {
            return;
        }
        let Some(app) = &state.classic else {
            // The list starts a stream and is not here yet: Play holds until it lands.
            if state.could_play(host) {
                self.pending_play = Some(PendingPlay {
                    host: host.id,
                    host_uid: host.record.unique_id.clone(),
                    app: game.app_id,
                    install_id: game.install_id.clone(),
                    screen: self.screen,
                    wake: None,
                });
                commands.push(Command::LoadApps(host.id));
            }
            return;
        };
        self.pending_play = None;
        if state.resumes {
            commands.push(Command::Launch {
                host: host.id,
                app: app.id,
                resume: true,
            });
        } else if let (Some(running), false) = (&state.other_running, host.confirms_replacement()) {
            self.dialog = Dialog::ConfirmQuit {
                host: host.id,
                start: Some((app.id, game.title.clone())),
                running: running.clone(),
                resume: resume_target(host),
                named: host.running_app(),
            };
            self.focus_dialog = true;
        } else {
            commands.push(Command::Launch {
                host: host.id,
                app: app.id,
                resume: false,
            });
        }
    }

    /// The words of `action` on a game whose PC is away, and whether its press goes on into the
    /// game: Wake up does for a game that can start there, where the words fit in `room`.
    pub(super) fn away_words(
        &self,
        ui: &Ui,
        action: pcs::PcAction,
        host: &Host,
        state: &PlayState,
        room: f32,
    ) -> (&'static str, bool) {
        let play = action == pcs::PcAction::Wake && host.paired() && state.detail.installed;
        let both = tr("Wake up the PC and play");
        if play && chrome::play_width(ui, both) <= room {
            (both, true)
        } else {
            (action.words(), false)
        }
    }

    /// Wakes the game's PC, and starts the game there once the PC has answered.
    pub(super) fn wake_and_play(
        &mut self,
        ctx: &egui::Context,
        host: &Host,
        game: &rubylight_native_api::library::Game,
        commands: &mut Vec<Command>,
    ) {
        self.pending_play = Some(PendingPlay {
            host: host.id,
            host_uid: host.record.unique_id.clone(),
            app: game.app_id,
            install_id: game.install_id.clone(),
            screen: self.screen,
            wake: Some(PlayWake::Asked(ctx.input(|i| i.time))),
        });
        commands.push(Command::Wake(host.id));
    }

    /// Retry after a failed wake: a Play that waits for that PC goes on waiting.
    pub(super) fn wake_again(&mut self, ctx: &egui::Context, commands: &[Command]) {
        if let Some(pending) = self.pending_play.as_mut()
            && let Some(wake) = pending.wake.as_mut()
            && commands
                .iter()
                .any(|c| matches!(c, Command::Wake(host) if *host == pending.host))
        {
            *wake = PlayWake::Asked(ctx.input(|i| i.time));
        }
    }

    /// The part of [`Self::settle_play`] for a Play that wakes its PC first. What the library and
    /// the session said is from before the PC slept, so the start goes by the PC's own answer
    /// (`start_app`), as an automatic start after a wake does.
    fn settle_wake(&mut self, ctx: &egui::Context, view: &View<'_>, commands: &mut Vec<Command>) {
        let Some((pending, wake)) = self
            .pending_play
            .clone()
            .and_then(|pending| pending.wake.map(|wake| (pending, wake)))
        else {
            return;
        };
        let Some(host) = view
            .hosts
            .get(pending.host)
            .filter(|host| host.record.unique_id == pending.host_uid)
        else {
            self.pending_play = None;
            return;
        };
        let listed = matches!(host.apps, Apps::Loaded(_) | Apps::Failed(_));
        let now = ctx.input(|i| i.time);
        let online = host.reach == Reach::Online;
        let why = match wake.step(view.waking.is_some(), online, listed, now) {
            WakeStep::Wait(next) => {
                match (&host.apps, next) {
                    (Apps::NotLoaded, PlayWake::Awake(_)) => {
                        commands.push(Command::LoadApps(host.id));
                    }
                    // It failed before the wake, when the PC was gone.
                    (Apps::Failed(_), PlayWake::Awake(_)) if next != wake => {
                        commands.push(Command::ReadAppsAgain(host.id));
                    }
                    _ => {}
                }
                if let Some(pending) = self.pending_play.as_mut() {
                    pending.wake = Some(next);
                }
                // The next step may come from the clock alone.
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
                return;
            }
            WakeStep::LetGo => {
                self.pending_play = None;
                return;
            }
            WakeStep::TooLate => trf("{} did not answer in time.", &[&host.display_name()]),
            WakeStep::Ready if !host.paired() => tr("Not paired").to_owned(),
            WakeStep::Ready if !availability::has_list_access(host) => {
                tr("Library access required").to_owned()
            }
            WakeStep::Ready => match &host.apps {
                Apps::Loaded(apps) => {
                    let pairs: Vec<(i32, &str)> =
                        apps.iter().map(|a| (a.id, a.uuid.as_str())).collect();
                    let app = console::saved_classic_app(&pairs, &pending.install_id, pending.app)
                        .and_then(|id| apps.iter().find(|a| a.id == id))
                        .filter(|a| a.control == nightjar_policy::http::AppControl::None);
                    if let Some(app) = app {
                        self.pending_play = None;
                        if let Some(dialog) = self.start_app(host, app, commands) {
                            self.ask(dialog);
                        }
                        return;
                    }
                    tr("The PC’s app list has no entry for this game.").to_owned()
                }
                Apps::Failed(e) => trf("The app list could not be loaded. {}", &[&tr(e)]),
                Apps::NotLoaded | Apps::Loading => return,
            },
        };
        self.pending_play = None;
        self.message(tr("The stream could not start"), why);
    }

    /// Whether Play on this game is waiting for its PC's app list.
    pub(super) fn playing_soon(&self, host: u64, app: u32) -> bool {
        self.pending_play
            .as_ref()
            .is_some_and(|p| p.host == host && p.app == app)
    }

    /// A Play that waited for the list: starts once the entry is there, and says so out loud if it
    /// cannot be. Leaving the page where it was pressed lets it go; an open dialog holds it, so no
    /// stream starts under a menu and no typed text gets replaced.
    pub(super) fn settle_play(
        &mut self,
        ctx: &egui::Context,
        view: &View<'_>,
        sources: &[Source<'_>],
        commands: &mut Vec<Command>,
    ) {
        let Some(pending) = &self.pending_play else {
            return;
        };
        if self.screen != pending.screen {
            self.pending_play = None;
            return;
        }
        if !matches!(self.dialog, Dialog::None) {
            return;
        }
        if pending.wake.is_some() {
            self.settle_wake(ctx, view, commands);
            return;
        }
        let host = view.hosts.get(pending.host);
        let source = sources.iter().find(|s| s.id == pending.host);
        let game = source
            .and_then(|s| s.library)
            .and_then(|l| l.games.iter().find(|g| g.app_id == pending.app));
        let (Some(host), Some(source), Some(game)) = (host, source, game) else {
            self.pending_play = None;
            return;
        };
        let state = self.play_state(host, source, game);
        let why = if host.record.unique_id != pending.host_uid
            || !game.install_id.eq_ignore_ascii_case(&pending.install_id)
        {
            Some(tr("This game is no longer in the PC’s library.").to_owned())
        } else if !availability::has_list_access(host) {
            Some(tr("Library access required").to_owned())
        } else if !state.detail.can_start {
            Some(pc_line_of(host).words().to_owned())
        } else if matches!(host.apps, Apps::NotLoaded | Apps::Loading) {
            return;
        } else {
            state.list_problem(host)
        };
        self.pending_play = None;
        match why {
            Some(why) => self.message(tr("The stream could not start"), why),
            None => self.press_play(host, game, &state, commands),
        }
    }

    /// Quit game, through the native Close game where the PC allows it, else the classic quit.
    pub(super) fn end_prompt(
        host: &Host,
        game: &rubylight_native_api::library::Game,
        state: &PlayState,
    ) -> Dialog {
        if state.detail.end == EndAction::CloseGame {
            Dialog::ConfirmClose {
                host: host.id,
                name: game.title.clone(),
            }
        } else {
            Dialog::ConfirmQuit {
                host: host.id,
                start: None,
                running: game.title.clone(),
                resume: None,
                named: host.running_app(),
            }
        }
    }

    /// Leaves the current screen for the one it was opened from.
    pub(super) fn leave(&mut self) {
        let root = self.root();
        self.pop(root);
    }

    /// A cover's widest in a grid: Home's card size, which Settings' Use small box art sets
    /// (Android's `checkbox_small_icon_mode`). A low screen has the smaller covers of its shelves.
    pub(super) fn cover_widest(&self, ctx: &egui::Context) -> f32 {
        let widest = if frame::Form::of(ctx).is_low() {
            home::cover_width(ctx)
        } else {
            POSTER_MAX_W
        };
        widest * self.settings.home_card_size.scale()
    }
}

/// The running game beside a PC's own actions: a green dot and its name.
fn running_words(ui: &Ui, left: Pos2, name: &str) {
    let galley =
        ui.painter()
            .layout_no_wrap(name.to_owned(), regular(text::BODY), *ON_SURFACE_VARIANT);
    let dot = left + vec2(RUNNING_DOT / 2.0, 0.0);
    ui.painter().circle_filled(dot, RUNNING_DOT / 2.0, *OK);
    let at = left + vec2(2.0 * RUNNING_DOT, -galley.size().y / 2.0);
    ui.painter().galley(at, galley, *ON_SURFACE_VARIANT);
}

const RUNNING_DOT: f32 = 8.0;

fn running_width(ui: &Ui, name: &str) -> f32 {
    2.0 * RUNNING_DOT + chrome::measure(ui, name, regular(text::BODY)) + space::S
}

/// Maps a [`console::LibraryFilter`] to its leading popover/trigger icon or store mark.
fn filter_leading(filter: &console::LibraryFilter) -> super::popover::PopoverLeading {
    use super::popover::PopoverLeading;
    use super::store_badges::StoreKind;
    match filter {
        console::LibraryFilter::All => PopoverLeading::Icon(Icon::Grid),
        console::LibraryFilter::Installed => PopoverLeading::Icon(Icon::Check),
        console::LibraryFilter::NotInstalled => PopoverLeading::Icon(Icon::Download),
        console::LibraryFilter::Store(key) => PopoverLeading::Store(StoreKind::from_key(Some(key))),
        console::LibraryFilter::Games => PopoverLeading::Icon(Icon::Gamepad),
        console::LibraryFilter::Other => PopoverLeading::Icon(Icon::App),
        console::LibraryFilter::Collection(_) | console::LibraryFilter::NoCollection => {
            PopoverLeading::Icon(Icon::Folder)
        }
        console::LibraryFilter::Unadded => PopoverLeading::Icon(Icon::Plus),
        console::LibraryFilter::Hidden => PopoverLeading::Icon(Icon::EyeOff),
    }
}

mod all_games;
mod availability;
mod compact;
pub(super) use compact::tools_height;
mod helpers;

pub(super) use availability::has_list_access;
use helpers::count_chips;
#[cfg(test)]
pub(super) use helpers::plays_this_game;
pub(super) use helpers::{
    PendingPlay, PlayState, PlayWake, WakeStep, card_neighbour, clicked_for, entry_index_in, favourite_key, favourite_neighbour, game_action_clicked, head_refresh, host_clicked, is_running_entry, length_name, library_loading, loading_covers, pc_card_clicked, policy_control, resume_target, ring_clearance, running_app_id, running_entry, running_target, shown_art, shown_cover_art, small_stream_offer, summary_sources,
};
pub use helpers::{
    asked_start, at_sentence_start, join_target, playing_elsewhere, policy_role, running_name,
};
