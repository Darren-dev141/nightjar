//! All games: every game of every PC under its filters, and the search over them.

use super::*;
use crate::ui::popover::{self, PopoverLeading};

/// One of the drop-downs in the page's head.
struct Tool {
    opens: LibraryPopover,
    /// Its focus key.
    key: &'static str,
    leading: PopoverLeading,
    label: String,
    /// It hides some games.
    chosen: bool,
}

fn popover_id(of: LibraryPopover) -> Id {
    match of {
        LibraryPopover::Platform => Id::unique("all-games-platform-popover"),
        LibraryPopover::Sort => Id::unique("all-games-sort-popover"),
        LibraryPopover::Genre => Id::unique(("all-games", "genre")),
        LibraryPopover::Length => Id::unique(("all-games", "length")),
    }
}

/// Where the button that opens a menu was drawn this frame.
fn anchor_of(ctx: &egui::Context, of: LibraryPopover) -> Option<Rect> {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|d| d.get_temp::<(u64, Rect)>(popover_id(of).with("anchor")))
        .filter(|(drawn, _)| *drawn == frame)
        .map(|(_, rect)| rect)
}

/// A filter's name.
fn filter_name(chip: &console::FilterChip) -> String {
    let own = || chip.store_name.clone();
    match &chip.filter {
        console::LibraryFilter::All => tr("All").to_owned(),
        console::LibraryFilter::Installed => tr("Installed").to_owned(),
        console::LibraryFilter::NotInstalled => tr("Not installed").to_owned(),
        console::LibraryFilter::Store(key) => own().unwrap_or_else(|| console::store_name(key, "")),
        console::LibraryFilter::Games => tr("Games").to_owned(),
        console::LibraryFilter::Other => tr("Other apps").to_owned(),
        console::LibraryFilter::Collection(name) => own().unwrap_or_else(|| name.clone()),
        console::LibraryFilter::NoCollection => tr("No collection").to_owned(),
        console::LibraryFilter::Unadded => tr("Not added").to_owned(),
        console::LibraryFilter::Hidden => tr("Hidden").to_owned(),
    }
}

const TOOL_GAP: f32 = 8.0;
/// The view's button, a square one.
const VIEW_W: f32 = design_tokens::SIZE_TOUCH_MIN;

impl Launcher {
    /// The page's drop-downs, first to last.
    fn library_tools(&self, ctx: &egui::Context, view: &View<'_>) -> Vec<Tool> {
        let sources: Vec<Source> = view.hosts.list.iter().map(Source::of).collect();
        let library = self.library.get(&sources, &self.hidden_games);
        let chips = cached_base_chips(ctx, &library);
        let facts = cached_facts_chips(ctx, &library, view.hosts);
        let platform = chips
            .chips
            .iter()
            .find(|chip| chip.filter == self.library_filter)
            .filter(|chip| chip.filter != console::LibraryFilter::All)
            .map_or_else(|| tr("All platforms").to_owned(), filter_name);
        let mut tools = vec![Tool {
            opens: LibraryPopover::Platform,
            key: "platform-popover",
            leading: filter_leading(&self.library_filter),
            label: platform,
            chosen: self.library_filter != console::LibraryFilter::All,
        }];
        if !facts.genres.is_empty() {
            let own = self.genre_filter.clone();
            tools.push(Tool {
                opens: LibraryPopover::Genre,
                key: "genre",
                leading: PopoverLeading::None,
                chosen: own.is_some(),
                label: own.unwrap_or_else(|| tr("Genre").to_owned()),
            });
        }
        if !facts.lengths.is_empty() {
            let own = self.length_filter.map(|length| tr(length_name(length)));
            tools.push(Tool {
                opens: LibraryPopover::Length,
                key: "length",
                leading: PopoverLeading::None,
                chosen: own.is_some(),
                label: own.unwrap_or_else(|| tr("Length")).to_owned(),
            });
        }
        let sort = console::Sort::shown(&self.settings, library.shown());
        tools.push(Tool {
            opens: LibraryPopover::Sort,
            key: "sort-popover",
            leading: PopoverLeading::None,
            label: trf("Sort: {}", &[&tr(sort.by.label())]),
            chosen: false,
        });
        tools
    }

    /// A drop-down's button where the layout puts it next.
    fn library_tool(&mut self, ui: &mut Ui, tool: &Tool) {
        let id = popover_id(tool.opens);
        let open = self.library_popover == Some(tool.opens);
        let response = popover::trigger(ui, id, tool.leading, &tool.label, open, tool.chosen);
        self.focus_item(&response, tool.key, false);
        if response.clicked() {
            self.library_popover = (!open).then_some(tool.opens);
            popover::reset_focus_state(ui.ctx(), id);
        }
        let frame = ui.ctx().cumulative_frame_nr();
        ui.data_mut(|d| d.insert_temp(id.with("anchor"), (frame, response.rect)));
    }

    fn library_view_button(&mut self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(VIEW_W), Sense::hover());
        let r = round_button(ui, rect, Icon::Sliders, tr("View"));
        self.focus_item(&r, "all-games-view", false);
        if r.clicked() {
            self.library_popover = None;
            let menu = Dialog::ListView { host: None };
            self.open_menu(menu, Anchor::Below(r.rect), "all-games-view".into());
        }
    }

    /// The page's drop-downs and its view at the end of its head. Where the title leaves no room for them
    /// they go on a line of their own under it. Returns the width they take from the title.
    pub(in crate::ui) fn all_games_head(&mut self, ui: &mut Ui, view: &View<'_>) -> f32 {
        const TITLE_LEAST: f32 = 200.0;
        let tools = self.library_tools(ui.ctx(), view);
        let width: f32 = tools
            .iter()
            .map(|tool| popover::trigger_width(ui, tool.leading, &tool.label) + TOOL_GAP)
            .sum::<f32>()
            + VIEW_W;
        let row = ui.min_rect().left()..=ui.max_rect().right();
        self.tools_below = row.end() - row.start() < width + TITLE_LEAST;
        if self.tools_below {
            return 0.0;
        }
        let slot = ui.available_rect_before_wrap();
        let place = Rect::from_min_max(pos2(slot.right() - width, slot.top()), slot.right_bottom());
        let row = UiBuilder::new()
            .max_rect(place)
            .layout(Layout::left_to_right(Align::Center));
        ui.scope_builder(row, |ui| {
            ui.spacing_mut().item_spacing.x = TOOL_GAP;
            for tool in &tools {
                self.library_tool(ui, tool);
            }
            self.library_view_button(ui);
        });
        width
    }

    /// The drop-downs on their own line, which scrolls sideways when it is longer than the page.
    fn library_tools_line(&mut self, ui: &mut Ui, view: &View<'_>) {
        let tools = self.library_tools(ui.ctx(), view);
        let line = egui::ScrollArea::horizontal()
            .id_salt("all-games-tools")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = TOOL_GAP;
                    for tool in &tools {
                        self.library_tool(ui, tool);
                    }
                    self.library_view_button(ui);
                });
            });
        scroll_right_fade(ui, &line);
        ui.add_space(space::L);
    }

    /// What a TV's head says of all games: how many there are, and the one that has the focus with the word
    /// that would stand under it.
    pub(in crate::ui) fn all_games_named(&self, view: &View<'_>) -> (usize, Option<Named>) {
        let sources: Vec<Source> = view.hosts.list.iter().map(Source::of).collect();
        let library = self.library.get(&sources, &self.hidden_games);
        let games = library.shown();
        let focused = self
            .focused_key
            .as_deref()
            .and_then(|key| key.strip_prefix("game:"))
            .and_then(|key| games.iter().find(|game| game.key == key))
            .map(|game| Named {
                name: game.title.clone(),
                says: home::badge_of(game).words(),
            });
        (games.len(), focused)
    }

    /// Every game of every PC under its filter chips: All, Installed, each store, Other apps.
    pub(in crate::ui) fn all_games(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        commands: &mut Vec<Command>,
    ) {
        let sources: Vec<Source> = view.hosts.list.iter().map(Source::of).collect();
        let library = self.library.get(&sources, &self.hidden_games);
        let (entries, hidden) = (library.shown(), library.hidden());
        let base_chips = cached_base_chips(ui.ctx(), &library);
        // A filter whose games went away falls back to all of them (with only hidden ones left, to those).
        if !base_chips
            .chips
            .iter()
            .any(|c| c.filter == self.library_filter)
        {
            self.library_filter = base_chips
                .chips
                .first()
                .map_or(console::LibraryFilter::All, |c| c.filter.clone());
        }
        // A chip exists only for games it shows: with none, the library itself is empty, or not
        // read yet.
        if base_chips.chips.is_empty() {
            if library_loading(view) {
                ui.add_space(space::L);
                loading_covers(
                    ui,
                    tr("Loading the games…"),
                    LOADING_ROWS,
                    true,
                    self.cover_widest(ui.ctx()),
                );
                return;
            }
            ui.label(RichText::new(tr("No games to show yet. They appear here once a PC that shares its game library is online.")).color(ON_SURFACE_VARIANT));
            self.empty_library_way(ui, view, commands);
            return;
        }
        // While words narrow them each chip counts what it would show, and one that would show
        // nothing goes; All stays, and so does the chip chosen.
        let counted = cached_counted_chips(
            ui.ctx(),
            &library,
            &base_chips.chips,
            &self.library_query,
            &self.library_filter,
        );
        let chips = &counted.chips;
        let words = counted.words.as_str();
        // IGDB's facts, with the player's keys: asked for once per game; the Genre and Length
        // chips come once some game has them.
        if view.hosts.facts_offered() {
            let asked_id = Id::unique("all-games-facts-asked");
            let already_asked = ui.ctx().data(|d| {
                d.get_temp::<std::sync::Arc<AllGamesFactsAsked>>(asked_id)
                    .is_some_and(|hit| {
                        hit.library_gen == library.generation()
                            && std::sync::Arc::ptr_eq(&hit.facts_asked, &view.hosts.facts_asked)
                    })
            });
            if !already_asked {
                let wanted: Vec<_> = entries
                    .iter()
                    .zip(library.shown_meta())
                    .chain(hidden.iter().zip(library.hidden_meta()))
                    .filter(|(_, meta)| !view.hosts.facts_asked(&meta.facts_key))
                    .map(|(entry, meta)| nightjar_policy::game_info::job::Game {
                        name: entry.title.clone(),
                        steam: meta.steam_id,
                    })
                    .collect();
                if wanted.is_empty() {
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(
                            asked_id,
                            std::sync::Arc::new(AllGamesFactsAsked {
                                library_gen: library.generation(),
                                facts_asked: std::sync::Arc::clone(&view.hosts.facts_asked),
                            }),
                        );
                    });
                } else {
                    commands.push(Command::WantFacts(wanted));
                }
            }
        }
        let facts_chips = cached_facts_chips(ui.ctx(), &library, view.hosts);
        let genres = &facts_chips.genres;
        let lengths = &facts_chips.lengths;
        // A choice whose games went away is dropped.
        if self
            .genre_filter
            .as_ref()
            .is_some_and(|g| !genres.iter().any(|c| c.value.eq_ignore_ascii_case(g)))
        {
            self.genre_filter = None;
        }
        if self
            .length_filter
            .is_some_and(|l| !lengths.iter().any(|c| c.value == l))
        {
            self.length_filter = None;
        }
        let shown_cache = cached_all_games_shown(
            ui.ctx(),
            &library,
            &sources,
            view.hosts,
            &self.settings,
            &self.recents,
            &self.library_filter,
            &self.library_query,
            words,
            self.genre_filter.as_deref(),
            self.length_filter,
        );
        let pool = if self.library_filter == console::LibraryFilter::Hidden {
            hidden
        } else {
            entries
        };
        let shown = &shown_cache.indices;
        if self.search_open {
            let blocked = !ui.is_enabled();
            let count = if shown.len() == 1 {
                tr("1 game").to_owned()
            } else {
                trf("{} games", &[&shown.len()])
            };
            let labels = super::search::StageLabels {
                title: tr("Search"),
                count,
                hint: tr("Search your library…"),
            };
            let outcome = super::search::stage_bar(
                ui,
                &mut self.library_query,
                &mut self.search_focus,
                &labels,
                self.input_source,
                self.settings.swap_face_buttons,
                blocked,
            );
            if outcome.close_clicked {
                self.escape_library_search();
                return;
            }
            if outcome.close_empty_enter {
                self.close_search();
                return;
            }
            if outcome.step_to_results {
                self.focus_screen = true;
            }
            // The search's on-screen keys for a controller when no OS keyboard exists sit cleanly
            // beneath the magnified search capsule.
            if self.wants_text_pad() {
                let first = text_pad(ui, &mut self.library_query, None);
                self.focus_item(&first, "search-pad", true);
                ui.add_space(space::M);
            }
        }
        if !self.search_open && self.tools_below {
            self.library_tools_line(ui, view);
        }
        // Where each drop-down's menu hangs: from its button, drawn above.
        let anchor = |of: LibraryPopover| anchor_of(ui.ctx(), of);
        let platform_anchor = anchor(LibraryPopover::Platform);
        let sort_anchor = anchor(LibraryPopover::Sort);
        let mut genre_anchor = anchor(LibraryPopover::Genre);
        let mut length_anchor = anchor(LibraryPopover::Length);
        let platform_id = popover_id(LibraryPopover::Platform);
        let sort_id = popover_id(LibraryPopover::Sort);
        let genre_id = popover_id(LibraryPopover::Genre);
        let length_id = popover_id(LibraryPopover::Length);

        let effective_sort = console::Sort::shown(&self.settings, entries);

        // While searching, the filters are one press away under the field; elsewhere the page's head has
        // them as drop-downs.
        if self.search_open {
            let quick_filters = |ui: &mut Ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);

                for chip in chips {
                    if chip.filter != self.library_filter
                        && matches!(
                            chip.filter,
                            console::LibraryFilter::NotInstalled | console::LibraryFilter::Games
                        )
                    {
                        continue;
                    }
                    let name = filter_name(chip);
                    let selected = chip.filter == self.library_filter;
                    let key = chip.filter.key();
                    let tone = if selected {
                        Tone::Selected
                    } else {
                        Tone::Quiet
                    };
                    let icon = if chip.filter == console::LibraryFilter::All {
                        None
                    } else if selected {
                        Some(Icon::Check)
                    } else {
                        Some(Icon::Plus)
                    };
                    let r = button_with(
                        ui,
                        Some(Id::unique(("all-games", &key))),
                        icon,
                        &name,
                        Some(chip.count),
                        tone,
                        Size::CONTROL,
                    );
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            true,
                            selected,
                            format!("{name}, {}", chip.count),
                        )
                    });
                    self.focus_item(&r, &key, false);
                    if r.clicked() {
                        self.library_filter =
                            if selected && chip.filter != console::LibraryFilter::All {
                                console::LibraryFilter::All
                            } else {
                                chip.filter.clone()
                            };
                        self.library_popover = None;
                    }
                }
                if !genres.is_empty() {
                    let name = self
                        .genre_filter
                        .clone()
                        .unwrap_or_else(|| tr("Genre").to_owned());
                    let genre_open = self.library_popover == Some(LibraryPopover::Genre);
                    let r = super::popover::trigger(
                        ui,
                        genre_id,
                        super::popover::PopoverLeading::None,
                        &name,
                        genre_open,
                        self.genre_filter.is_some(),
                    );
                    self.focus_item(&r, "genre", false);
                    if r.clicked() {
                        self.library_popover = (!genre_open).then_some(LibraryPopover::Genre);
                        super::popover::reset_focus_state(ui.ctx(), genre_id);
                    }
                    genre_anchor = Some(r.rect);
                }
                if !lengths.is_empty() {
                    let name = self.length_filter.map_or_else(
                        || tr("Length").to_owned(),
                        |l| tr(length_name(l)).to_owned(),
                    );
                    let length_open = self.library_popover == Some(LibraryPopover::Length);
                    let r = super::popover::trigger(
                        ui,
                        length_id,
                        super::popover::PopoverLeading::None,
                        &name,
                        length_open,
                        self.length_filter.is_some(),
                    );
                    self.focus_item(&r, "length", false);
                    if r.clicked() {
                        self.library_popover = (!length_open).then_some(LibraryPopover::Length);
                        super::popover::reset_focus_state(ui.ctx(), length_id);
                    }
                    length_anchor = Some(r.rect);
                }
            };
            if safe_area::duo(ui.ctx()).is_some() {
                // iPhone Duo: one line that scrolls sideways, as the settings' sections do. A library
                // with many collections wrapped them onto four lines, and with the keyboard up no
                // result was left in sight.
                let line = egui::ScrollArea::horizontal()
                    .id_salt("duo-search-filters")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| ui.horizontal(quick_filters));
                let screen = ui.ctx().content_rect();
                scroll_right_fade_into(ui, &line, |rect| {
                    super::search::dissolve_right(screen, rect)
                });
            } else {
                ui.horizontal_wrapped(quick_filters);
            }
            ui.add_space(space::M);
        }

        // The menu that is open, over the covers.
        if let Some(open_kind) = self.library_popover {
            let mut is_open = true;
            match open_kind {
                LibraryPopover::Platform => {
                    if let Some(anchor) = platform_anchor {
                        let items: Vec<super::popover::PopoverItem> = chips
                            .iter()
                            .map(|chip| {
                                let label = if chip.filter == console::LibraryFilter::All {
                                    tr("All platforms").to_owned()
                                } else {
                                    filter_name(chip)
                                };
                                super::popover::PopoverItem {
                                    id: chip.filter.key(),
                                    label,
                                    count: Some(chip.count),
                                    selected: chip.filter == self.library_filter,
                                    leading: filter_leading(&chip.filter),
                                }
                            })
                            .collect();
                        if let Some(idx) = super::popover::menu(
                            ui.ctx(),
                            platform_id,
                            anchor,
                            &items,
                            &mut is_open,
                        ) && let Some(picked) = chips.get(idx)
                        {
                            self.library_filter = picked.filter.clone();
                        }
                    } else {
                        is_open = false;
                    }
                }
                LibraryPopover::Sort => {
                    if let Some(anchor) = sort_anchor {
                        let sorts = console::offered_sorts(entries);
                        let mut items: Vec<super::popover::PopoverItem> = sorts
                            .iter()
                            .map(|&sort| super::popover::PopoverItem {
                                id: format!("sort-{}", sort.label()),
                                label: tr(sort.label()).to_owned(),
                                count: None,
                                selected: effective_sort.by == sort,
                                leading: super::popover::PopoverLeading::Icon(Icon::Sliders),
                            })
                            .collect();
                        let next_order = if effective_sort.order == HomeOrder::Ascending {
                            HomeOrder::Descending
                        } else {
                            HomeOrder::Ascending
                        };
                        items.push(super::popover::PopoverItem {
                            id: "sort-order".into(),
                            label: trf("Order: {}", &[&tr(effective_sort.order.label())]),
                            count: None,
                            selected: false,
                            leading: super::popover::PopoverLeading::Icon(
                                if effective_sort.order == HomeOrder::Ascending {
                                    Icon::Up
                                } else {
                                    Icon::Down
                                },
                            ),
                        });
                        if let Some(idx) =
                            super::popover::menu(ui.ctx(), sort_id, anchor, &items, &mut is_open)
                        {
                            if let Some(&picked_sort) = sorts.get(idx) {
                                self.settings.home_sort = picked_sort;
                            } else {
                                self.settings.home_sort = effective_sort.by;
                                self.settings.home_order = next_order;
                            }
                            commands.push(Command::SaveSettings);
                        }
                    } else {
                        is_open = false;
                    }
                }
                LibraryPopover::Genre => {
                    if let Some(anchor) = genre_anchor {
                        let mut items = vec![super::popover::PopoverItem {
                            id: "any-genre".into(),
                            label: tr("Any genre").to_owned(),
                            count: None,
                            selected: self.genre_filter.is_none(),
                            leading: super::popover::PopoverLeading::None,
                        }];
                        for choice in genres {
                            items.push(super::popover::PopoverItem {
                                id: choice.value.clone(),
                                label: choice.value.clone(),
                                count: Some(choice.count),
                                selected: self
                                    .genre_filter
                                    .as_ref()
                                    .is_some_and(|g| g.eq_ignore_ascii_case(&choice.value)),
                                leading: super::popover::PopoverLeading::None,
                            });
                        }
                        if let Some(idx) =
                            super::popover::menu(ui.ctx(), genre_id, anchor, &items, &mut is_open)
                        {
                            self.genre_filter = if idx == 0 {
                                None
                            } else {
                                genres.get(idx - 1).map(|c| c.value.clone())
                            };
                        }
                    } else {
                        is_open = false;
                    }
                }
                LibraryPopover::Length => {
                    if let Some(anchor) = length_anchor {
                        let mut items = vec![super::popover::PopoverItem {
                            id: "any-length".into(),
                            label: tr("Any length").to_owned(),
                            count: None,
                            selected: self.length_filter.is_none(),
                            leading: super::popover::PopoverLeading::None,
                        }];
                        for choice in lengths {
                            items.push(super::popover::PopoverItem {
                                id: length_name(choice.value).to_owned(),
                                label: tr(length_name(choice.value)).to_owned(),
                                count: Some(choice.count),
                                selected: self.length_filter == Some(choice.value),
                                leading: super::popover::PopoverLeading::None,
                            });
                        }
                        if let Some(idx) =
                            super::popover::menu(ui.ctx(), length_id, anchor, &items, &mut is_open)
                        {
                            self.length_filter = if idx == 0 {
                                None
                            } else {
                                lengths.get(idx - 1).map(|c| c.value)
                            };
                        }
                    } else {
                        is_open = false;
                    }
                }
            }
            if !is_open {
                self.library_popover = None;
            }
        }
        if shown.is_empty() {
            let searching = self.search_open && !self.library_query.trim().is_empty();
            let filtered = self.library_filter != console::LibraryFilter::All
                || self.genre_filter.is_some()
                || self.length_filter.is_some();
            let message = if searching {
                tr("No games match your search.")
            } else {
                tr("No games match this filter.")
            };
            ui.label(RichText::new(message).color(ON_SURFACE_VARIANT));
            ui.add_space(space::S);
            ui.horizontal_wrapped(|ui| {
                if searching {
                    let clear = quiet_button(ui, "Clear search");
                    self.focus_item(&clear, "clear-library-search", true);
                    if clear.clicked() {
                        self.library_query.clear();
                        self.search_focus = true;
                        self.focus_screen = false;
                    }
                }
                if filtered {
                    let reset = quiet_button(ui, "Clear filters");
                    self.focus_item(&reset, "clear-library-filters", !searching);
                    if reset.clicked() {
                        self.library_filter = console::LibraryFilter::All;
                        self.genre_filter = None;
                        self.length_filter = None;
                        self.focus_screen = true;
                    }
                }
            });
            return;
        }
        let grid = CoverGrid::on(ui, self.cover_widest(ui.ctx()));
        let width = grid.width;
        ui.spacing_mut().item_spacing.y = grid.row_gap;
        let mut pinned = Vec::with_capacity(3);
        if self.focus_screen && self.restore_key.is_none() {
            push_pinned_row(&mut pinned, Some(0));
        }
        for wanted in [&self.restore_key, &self.focused_key].into_iter().flatten() {
            if let Some(game_key) = wanted.strip_prefix("game:")
                && let Some(pos) = shown.iter().position(|&idx| pool[idx].key == game_key)
            {
                push_pinned_row(&mut pinned, Some(pos / grid.columns));
            }
        }
        let line_of = |row: usize| &shown[grid.row(row, shown.len())];
        // A TV says the focused game's name in the page's heading.
        let tv = self.tv;
        let caption = |row: usize| {
            let badges = line_of(row).iter().map(|&idx| home::badge_of(&pool[idx]));
            Caption::for_row(tv, badges)
        };
        let mut first = true;
        draw_culled_rows(
            ui,
            grid.rows(shown.len()),
            |row| cover_height(width) + caption(row).height(),
            &pinned,
            |ui, row_idx| {
                let line = line_of(row_idx);
                let caption = caption(row_idx);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = grid.gap;
                    for (col_idx, &entry_idx) in line.iter().enumerate() {
                        let is_first = row_idx == 0 && col_idx == 0 && std::mem::take(&mut first);
                        let entry = &pool[entry_idx];
                        let item = home::CoverItem::of(entry, format!("game:{}", entry.key));
                        self.game_cover(ui, view, &item, caption, width, is_first, commands);
                    }
                });
            },
        );
        ui.add_space(space::L);
    }
}
