//! What every page stands in: the bar with the destinations, Search and the PC picker, a phone's
//! destinations across the bottom, iPhone Duo's rail, and Back. The same on every page.

use super::design_tokens as t;
use super::frame::{self, Form};
use super::glass;
use super::*;
use egui::Shape;

mod hints;
mod tools;
pub(super) use tools::{pc_dot, picker_name_whole};

/// A button of the bar, square.
pub(crate) const BACK_SIZE: f32 = t::SIZE_TOUCH_MIN;
/// How far a quiet icon button reaches past what it lines up with: its glyph stands in the middle.
pub(super) const ICON_OVERHANG: f32 = 13.0;
/// How far a page scrolls under the bar before the bar needs a ground of its own.
const GROUND_FROM: f32 = 8.0;
/// Between the bar's groups, and between a phone's Back and its page's title.
const GAP: f32 = 8.0;
const DEST_GAP: f32 = 2.0;
const DEST_FONT: f32 = 15.0;
const DEST_ICON: f32 = 20.0;

/// A destination of the launcher: what its bar shows, start to end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Games,
    /// The selected PC's workstation, while it offers one.
    Work,
    Pcs,
    Settings,
}

impl Place {
    /// Its name in English: the bar translates it, and it is what the button is known by.
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Games => en("Games"),
            Self::Work => en("Work"),
            Self::Pcs => en("PCs"),
            Self::Settings => en("Settings"),
        }
    }

    const fn icon(self) -> Icon {
        match self {
            Self::Games => Icon::Gamepad,
            Self::Work => Icon::Work,
            Self::Pcs => Icon::Monitor,
            Self::Settings => Icon::Sliders,
        }
    }

    pub(super) fn id(self) -> Id {
        Id::unique(("nav", self.name()))
    }

    fn focus_key(self) -> String {
        format!("top-{}", self.name())
    }
}

/// How the bar's parts share its width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fit {
    /// Search is a field with its shortcut, not an icon.
    pub field: bool,
    /// "Nightjar" stands beside the mark.
    pub name: bool,
    /// What the PC picker may take.
    pub picker: f32,
    /// Every destination has its word; without, only the current one.
    pub words: bool,
}

/// The widths the bar's parts take when nothing is left out.
#[derive(Clone, Copy, Debug)]
pub(super) struct Parts<'a> {
    /// The mark and the air after the brand.
    pub mark: f32,
    /// The name beside the mark, with its gap.
    pub name: f32,
    /// Each destination's word with its gap, and what a destination is without it.
    pub words: &'a [f32],
    pub dest: f32,
    /// Which destination is the current one.
    pub current: Option<usize>,
    pub field: f32,
    pub picker: f32,
    /// Help and Quit, with the gap before them.
    pub tools: f32,
}

/// The least of the picker: its dot and its chevron.
pub(super) const PICKER_LEAST: f32 = 62.0;

/// What a bar `room` wide keeps. Search folds to its icon first, then the name beside the mark goes, then
/// the picker cuts its PC's name, and at last only the current destination keeps its word.
pub(super) fn fit(parts: &Parts<'_>, room: f32, field_offered: bool) -> Fit {
    let used = |fit: Fit| {
        let words: f32 = parts
            .words
            .iter()
            .enumerate()
            .filter(|(n, _)| fit.words || parts.current == Some(*n))
            .map(|(_, w)| w)
            .sum();
        let count = parts.words.len() as f32;
        parts.mark
            + if fit.name { parts.name } else { 0.0 }
            + words
            + count * parts.dest
            + (count - 1.0).max(0.0) * DEST_GAP
            + GAP
            + if fit.field { parts.field } else { BACK_SIZE }
            + if fit.picker > 0.0 {
                GAP + fit.picker
            } else {
                0.0
            }
            + parts.tools
    };
    let mut fit = Fit {
        field: field_offered,
        name: true,
        picker: parts.picker,
        words: true,
    };
    if used(fit) > room {
        fit.field = false;
    }
    if used(fit) > room {
        fit.name = false;
    }
    let over = used(fit) - room;
    if over > 0.0 && fit.picker > 0.0 {
        fit.picker = (fit.picker - over).max(PICKER_LEAST.min(fit.picker));
    }
    if used(fit) > room + 0.5 {
        fit.words = false;
        fit.picker = parts.picker;
        let over = used(fit) - room;
        if over > 0.0 && fit.picker > 0.0 {
            fit.picker = (fit.picker - over).max(PICKER_LEAST.min(fit.picker));
        }
    }
    fit
}

pub(super) fn measure(ui: &Ui, text: &str, font: egui::FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, Color32::WHITE)
        .size()
        .x
}

/// The layer of the bar over every page.
fn bar_layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Middle, Id::unique("top-bar"))
}

fn sense(blocked: bool) -> Sense {
    if blocked {
        Sense::hover()
    } else {
        Sense::click()
    }
}

/// The neutral ground of the current destination, gliding from one to the next.
fn paint_mark(ui: &Ui, key: Id, rect: Rect, r: f32) {
    let ctx = ui.ctx();
    let along = |salt: &str, at: f32| spring::glide(ctx, key.with(salt), at);
    let rect = Rect::from_min_max(
        pos2(along("left", rect.left()), along("top", rect.top())),
        pos2(along("right", rect.right()), along("bottom", rect.bottom())),
    );
    let mut out = Vec::new();
    Tone::Selected.paint(&mut out, ctx, rect, r);
    ui.painter().extend(out);
}

impl Launcher {
    /// The destinations, start to end.
    pub(super) fn places(&self) -> Vec<Place> {
        let work = self.work_offer.map(|_| Place::Work);
        [
            Some(Place::Games),
            work,
            Some(Place::Pcs),
            Some(Place::Settings),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The destination this page belongs to. Help belongs to none.
    pub(super) fn place(&self) -> Option<Place> {
        match self.screen {
            Screen::Home | Screen::Apps(_) if self.work_host.is_some() => Some(Place::Work),
            Screen::Home | Screen::AllGames | Screen::Game { .. } | Screen::Apps(_) => {
                Some(Place::Games)
            }
            Screen::Hosts | Screen::HostDetails(_) | Screen::Files(_) => Some(Place::Pcs),
            Screen::Help => None,
            _ => Some(Place::Settings),
        }
    }

    /// Whether the PC picker and Search stand on top of a phone's page.
    fn phone_tools(&self, view: &View<'_>) -> bool {
        self.screen == Screen::Home && !view.hosts.list.is_empty()
    }

    /// The ground under what is fixed on top once the page has scrolled beneath it, drawn on the page's own
    /// layer after the page: the bar is over it, the page and its focus ring under it.
    pub(super) fn paint_ground(&self, page: &Ui, view: &View<'_>) {
        if self.page_scrolled <= GROUND_FROM {
            return;
        }
        let ctx = page.ctx();
        let screen = ctx.content_rect();
        let end = if Form::of(ctx) != Form::Phone {
            frame::bar_end(ctx)
        } else if self.phone_tools(view) || (self.has_back() && safe_area::duo(ctx).is_none()) {
            frame::bar_band(ctx).max + GAP
        } else {
            // Only the status bar's strip: the page's own head scrolls away under it.
            safe_area::safe_area(ctx).top
        };
        ctx.layer_painter(page.layer_id()).rect_filled(
            screen.with_max_y(screen.top() + end),
            0.0,
            frame::canvas(ctx),
        );
    }

    /// The bar, in an area above the page: the page scrolls beneath it, and the pointer and the focus
    /// reach it first. It has no ground of its own until something is under it.
    pub(super) fn top_bar(
        &mut self,
        page: &mut Ui,
        view: &View<'_>,
        logo: egui::TextureId,
        blocked: bool,
        commands: &mut Vec<Command>,
    ) {
        let ctx = page.ctx().clone();
        let screen = ctx.content_rect();
        let form = Form::of(&ctx);
        if !blocked
            && !ctx.text_edit_focused()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::K))
        {
            self.open_search();
        }
        let phone = form == Form::Phone;
        if phone && !self.phone_tools(view) {
            return;
        }
        let (left, right) = frame::margins(&ctx);
        let band = frame::bar_band(&ctx);
        let bar = Rect::from_min_max(
            pos2(screen.left() + left, screen.top() + band.min),
            pos2(
                (screen.right() - right).max(screen.left() + left + 120.0),
                screen.top() + band.max,
            ),
        );
        egui::Area::new(Id::unique("top-bar"))
            .accessibility_parent(page.unique_id())
            .order(egui::Order::Middle)
            .fixed_pos(bar.min)
            .constrain(false)
            .show(&ctx, |ui| {
                ui.set_min_size(bar.size());
                if phone {
                    self.phone_row(ui, bar, view, blocked);
                } else {
                    self.wide_bar(ui, bar, form, view, logo, blocked, commands);
                }
            });
    }

    /// A phone's top row on Games and Work: the PC picker at the start, Search at the end, then Quit where
    /// the window may have no button of its own for it.
    fn phone_row(&mut self, ui: &mut Ui, bar: Rect, view: &View<'_>, blocked: bool) {
        let mut end = bar.right();
        let quit = self.quits_here().then(|| {
            end += ICON_OVERHANG;
            let rect = square(end, bar);
            end = rect.left();
            rect
        });
        let search = square(end, bar);
        let room = search.left() - GAP - bar.left();
        let width = self.picker_width(ui, view).min(room);
        let picker = Rect::from_min_size(bar.min, vec2(width, bar.height()));
        self.pc_picker(ui, picker, view, sense(blocked));
        self.search_button(ui, search, false, sense(blocked));
        if let Some(rect) = quit {
            self.quit_button(ui, rect, sense(blocked));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn wide_bar(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        form: Form,
        view: &View<'_>,
        logo: egui::TextureId,
        blocked: bool,
        commands: &mut Vec<Command>,
    ) {
        let low = form.is_low();
        let (mark, name_font, name_gap, after) = if low {
            (26.0, bold(17.0), 8.0, 16.0)
        } else {
            (30.0, bold(19.0), 10.0, 24.0)
        };
        let (pad, icon_gap) = if low { (12.0, 8.0) } else { (14.0, 9.0) };
        // iPhone Duo has its destinations in the rail.
        let places = if safe_area::duo(ui.ctx()).is_some() {
            Vec::new()
        } else {
            self.places()
        };
        let current = places.iter().position(|p| Some(*p) == self.place());
        let words: Vec<f32> = places
            .iter()
            .map(|p| icon_gap + measure(ui, tr(p.name()), semibold(DEST_FONT)))
            .collect();
        // With no PC yet there is nothing to find or to pick.
        let pcs = !view.hosts.list.is_empty();
        let help = !self.tv && !self.ios;
        let quit = self.quits_here();
        let quiet = f32::from(u8::from(help) + u8::from(quit));
        let fit = fit(
            &Parts {
                mark: mark + after,
                name: name_gap + measure(ui, "Nightjar", name_font.clone()),
                words: &words,
                dest: 2.0 * pad + DEST_ICON,
                current,
                field: if pcs { tools::FIELD_W } else { 0.0 },
                picker: if pcs {
                    self.picker_width(ui, view)
                } else {
                    0.0
                },
                tools: if quiet > 0.0 {
                    GAP / 2.0 + quiet * BACK_SIZE - ICON_OVERHANG
                } else {
                    0.0
                },
            },
            bar.width(),
            !low && pcs,
        );
        let mut x = bar.left();
        let at = Rect::from_center_size(pos2(x + mark / 2.0, bar.center().y), Vec2::splat(mark));
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        ui.painter().image(logo, at, uv, Color32::WHITE);
        x += mark;
        if fit.name {
            let ink = *ON_SURFACE;
            let word = ui
                .painter()
                .layout_job(egui::text::LayoutJob::single_section(
                    "Nightjar".to_owned(),
                    egui::TextFormat {
                        extra_letter_spacing: -0.3,
                        ..egui::TextFormat::simple(name_font, ink)
                    },
                ));
            x += name_gap;
            let y = bar.center().y - word.size().y / 2.0;
            let width = word.size().x;
            ui.painter().galley(pos2(x, y), word, ink);
            x += width;
        }
        x += after;
        let slots: Vec<Rect> = words
            .iter()
            .enumerate()
            .map(|(n, word)| {
                let worded = fit.words || current == Some(n);
                let width = 2.0 * pad + DEST_ICON + if worded { *word } else { 0.0 };
                let slot = Rect::from_min_size(pos2(x, bar.top()), vec2(width, bar.height()));
                x += width + DEST_GAP;
                slot
            })
            .collect();
        if let Some(slot) = current.map(|n| slots[n]) {
            let key = Id::unique(("bar-mark", fit.words, places.len()));
            paint_mark(ui, key, slot, t::RADIUS_CONTROL);
        }
        for (n, (place, slot)) in places.iter().zip(&slots).enumerate() {
            let on = current == Some(n);
            let worded = fit.words || on;
            let response = self.destination(ui, *place, *slot, *slot, on, blocked, |ui, feel| {
                let lit = on || feel.hovered || feel.focused;
                let ink = if lit {
                    *ON_SURFACE
                } else {
                    *ON_SURFACE_VARIANT
                };
                let icon = Rect::from_min_size(
                    pos2(slot.left() + pad, slot.center().y - DEST_ICON / 2.0),
                    Vec2::splat(DEST_ICON),
                );
                icons::paint(ui.painter(), place.icon(), icon, ink);
                if worded {
                    let font = if on && high_contrast() {
                        bold(DEST_FONT)
                    } else {
                        semibold(DEST_FONT)
                    };
                    let word = ui
                        .painter()
                        .layout_no_wrap(tr(place.name()).to_owned(), font, ink);
                    let at = pos2(
                        icon.right() + icon_gap,
                        slot.center().y - word.size().y / 2.0,
                    );
                    ui.painter().galley(at, word, ink);
                }
            });
            focus_ring(ui, *slot, &response, radius::CONTROL);
            let response = if worded {
                response
            } else {
                response.on_hover_text(tr(place.name()))
            };
            if response.clicked() {
                self.go_place(ui, *place, commands);
            }
        }
        self.bar_end_group(ui, bar, view, fit, (pcs, help, quit), blocked, commands);
    }

    /// The bar's end, laid out from its edge back and registered in reading order.
    #[allow(clippy::too_many_arguments)]
    fn bar_end_group(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        view: &View<'_>,
        fit: Fit,
        (pcs, help, quit): (bool, bool, bool),
        blocked: bool,
        commands: &mut Vec<Command>,
    ) {
        let mut end = bar.right();
        if help || quit {
            end += ICON_OVERHANG;
        }
        let mut tool = |shown: bool| {
            shown.then(|| {
                let rect = square(end, bar);
                end = rect.left();
                rect
            })
        };
        let quit = tool(quit);
        let help = tool(help);
        if quit.is_some() || help.is_some() {
            end -= GAP / 2.0;
        }
        if pcs {
            let picker =
                Rect::from_min_max(pos2(end - fit.picker, bar.top()), pos2(end, bar.bottom()));
            end = picker.left() - GAP;
            let width = if fit.field {
                tools::FIELD_W
            } else {
                bar.height()
            };
            let search = Rect::from_min_max(pos2(end - width, bar.top()), pos2(end, bar.bottom()));
            self.search_button(ui, search, fit.field, sense(blocked));
            self.pc_picker(ui, picker, view, sense(blocked));
        }
        if let Some(rect) = help {
            let on = self.screen == Screen::Help;
            if self.help_button(ui, rect, on, sense(blocked)) && !on {
                self.go_destination(Screen::Help, commands);
            }
        }
        if let Some(rect) = quit {
            self.quit_button(ui, rect, sense(blocked));
        }
    }

    /// One destination's button, wherever its form puts it: `slot` takes the press, `lift` shows the pointer
    /// over it, `paint` draws the rest.
    #[allow(clippy::too_many_arguments)]
    fn destination(
        &mut self,
        ui: &mut Ui,
        place: Place,
        slot: Rect,
        lift: Rect,
        on: bool,
        blocked: bool,
        paint: impl FnOnce(&mut Ui, glass::Feel),
    ) -> Response {
        let response = ui
            .interact(slot, place.id(), sense(blocked))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, !blocked, on, tr(place.name()))
        });
        self.focus_chrome(&response, &place.focus_key());
        let feel = glass::feel(ui.ctx(), &response, 1.0, 1.0);
        if !on {
            let mut out = Vec::new();
            paint_lift(&mut out, ui.ctx(), lift, t::RADIUS_CONTROL, feel.lift);
            ui.painter().extend(out);
        }
        paint(ui, feel);
        response
    }

    /// Opens a destination as its button does. Games and Work are two sides of one page: which one shows is
    /// remembered for each PC.
    pub(super) fn go_place(&mut self, ui: &mut Ui, place: Place, commands: &mut Vec<Command>) {
        let work = match place {
            Place::Pcs => return self.go_destination(Screen::Hosts, commands),
            Place::Settings => return self.go_destination(Screen::Settings, commands),
            Place::Games => false,
            Place::Work => true,
        };
        let here = matches!(self.screen, Screen::Home | Screen::Apps(_));
        if here && work == self.work_host.is_some() {
            // Games on a PC's own library leads to all of them; elsewhere the page goes to its top.
            if !work && self.screen != Screen::Home {
                self.go_destination(Screen::Home, commands);
            } else {
                self.page_to_top = true;
            }
        } else if here && let Some(host) = self.work_offer {
            self.select_side(ui, host, work, commands);
        } else {
            self.ask_side(work);
            self.go_destination(Screen::Home, commands);
        }
    }

    /// The bar's own [`Self::focus_item`]: remembered and restored like any item, but it floats, so
    /// nothing scrolls to it.
    pub(super) fn focus_chrome(&mut self, response: &Response, key: &str) {
        // Focus moved by the arrow keys never reads as gained: a new key is what tells.
        if response.has_focus() && self.focused_key.as_deref() != Some(key) {
            self.focused_key = Some(key.to_owned());
            self.page_to_top = true;
        }
        if self.restore_key.as_deref() == Some(key) {
            self.restore_key = None;
            self.focus_screen = false;
            response.request_focus();
        }
    }

    /// Opens the search: All games is where it looks, so that page opens with the field focused.
    pub(super) fn open_search(&mut self) {
        self.search_open = true;
        self.search_focus = true;
        if self.screen != Screen::AllGames {
            self.library_filter = console::LibraryFilter::All;
            self.search_pushed = true;
            self.open(Screen::AllGames);
        }
        self.focus_screen = false;
    }

    /// Escape in the search: the words go, and a page opened for the search goes with them, the focus
    /// back where it was. True when it took the key.
    pub(super) fn escape_library_search(&mut self) -> bool {
        if self.screen != Screen::AllGames || !self.search_open {
            return false;
        }
        let pushed = std::mem::take(&mut self.search_pushed);
        self.search_open = false;
        self.library_query.clear();
        if pushed {
            self.leave();
        } else {
            self.focus_screen = true;
        }
        true
    }

    /// Enter on an empty field: as Escape, without leaving the page's filter or focus behind.
    pub(super) fn close_search(&mut self) {
        // The page stays, so it is no longer one a later Escape leaves.
        self.search_pushed = false;
        self.search_open = false;
        self.library_query.clear();
        self.focus_screen = true;
    }

    /// A phone's destinations across the bottom, down to the window's edge: a home indicator stands on them.
    pub(super) fn bottom_bar(&mut self, page: &Ui, blocked: bool, commands: &mut Vec<Command>) {
        const PILL: Vec2 = vec2(58.0, 32.0);
        const ICON: f32 = 23.0;
        const SIDE: f32 = 8.0;
        let ctx = page.ctx();
        let screen = ctx.content_rect();
        let bar = screen.with_min_y(screen.bottom() - frame::foot(ctx));
        let safe = safe_area::safe_area(ctx);
        let places = self.places();
        let place = self.place();
        egui::Area::new(Id::unique("bottom-bar"))
            .accessibility_parent(page.unique_id())
            .order(egui::Order::Middle)
            .fixed_pos(bar.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(bar.size());
                ui.painter().rect_filled(bar, 0.0, frame::canvas(ctx));
                let line = Stroke::new(1.0, shade::TINT_SEPARATOR.get());
                ui.painter().hline(bar.x_range(), bar.top() + 0.5, line);
                let row = Rect::from_min_max(
                    pos2(bar.left() + safe.left + SIDE, bar.top()),
                    pos2(
                        bar.right() - safe.right - SIDE,
                        bar.top() + t::SIZE_TAB_BAR_HEIGHT,
                    ),
                );
                let width = row.width() / places.len().max(1) as f32;
                let cell = |n: usize| {
                    Rect::from_min_size(
                        pos2(row.left() + width * n as f32, row.top()),
                        vec2(width, row.height()),
                    )
                };
                let height = PILL.y + 3.0 + t::TYPE_TAB_LINE;
                let pill = |cell: Rect| {
                    let top = cell.center().y - height / 2.0;
                    Rect::from_min_size(pos2(cell.center().x - PILL.x / 2.0, top), PILL)
                };
                if let Some(n) = places.iter().position(|p| Some(*p) == place) {
                    let key = Id::unique(("bottom-mark", places.len()));
                    paint_mark(ui, key, pill(cell(n)), t::RADIUS_CONTROL);
                }
                for (n, place_here) in places.iter().enumerate() {
                    let on = place == Some(*place_here);
                    let cell = cell(n);
                    let pill = pill(cell);
                    let ink = if on { *ON_SURFACE } else { *ON_SURFACE_VARIANT };
                    let word = tab_word(ui, tr(place_here.name()), width - 4.0, on, ink);
                    let response =
                        self.destination(ui, *place_here, cell, pill, on, blocked, |ui, _| {
                            let icon = Rect::from_center_size(pill.center(), Vec2::splat(ICON));
                            icons::paint(ui.painter(), place_here.icon(), icon, ink);
                            let at = pos2(
                                cell.center().x - word.size().x / 2.0,
                                pill.bottom() + 3.0 + (t::TYPE_TAB_LINE - word.size().y) / 2.0,
                            );
                            ui.painter().galley(at, word.clone(), ink);
                        });
                    // Around what it shows, so the ring stays clear of the window's edge.
                    let shown = Rect::from_center_size(
                        pill.center_top() + vec2(0.0, height / 2.0),
                        vec2(word.size().x.max(PILL.x), height),
                    );
                    focus_ring(ui, shown, &response, radius::CONTROL);
                    if response.clicked() {
                        self.go_place(ui, *place_here, commands);
                    }
                }
            });
    }

    /// iPhone Duo's destinations, in a rail at the side (`safe_area::nav_rail_rect`).
    pub(super) fn side_rail(
        &mut self,
        page: &Ui,
        duo: safe_area::Duo,
        blocked: bool,
        commands: &mut Vec<Command>,
    ) {
        const ICON: f32 = 23.0;
        const PAD: f32 = 4.0;
        let ctx = page.ctx();
        let places = self.places();
        let place = self.place();
        let screen = ctx.content_rect();
        let rail = safe_area::nav_rail_rect(screen, safe_area::safe_area(ctx), duo, places.len());
        egui::Area::new(Id::unique("duo-side-rail"))
            .accessibility_parent(page.unique_id())
            .order(egui::Order::Middle)
            .fixed_pos(rail.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(rail.size());
                let mut out = Vec::new();
                glass::group(&mut out, ctx, rail, t::RADIUS_GROUP, group_fill());
                ui.painter().extend(out);
                let inner = rail.shrink(PAD);
                let height = inner.height() / places.len().max(1) as f32;
                let tab = |n: usize| {
                    Rect::from_min_size(
                        pos2(inner.left(), inner.top() + height * n as f32),
                        vec2(inner.width(), height),
                    )
                };
                if let Some(n) = places.iter().position(|p| Some(*p) == place) {
                    let key = Id::unique(("rail-mark", places.len()));
                    paint_mark(ui, key, tab(n), t::RADIUS_CONTROL);
                }
                for (n, place_here) in places.iter().enumerate() {
                    let on = place == Some(*place_here);
                    let tab = tab(n);
                    let ink = if on { *ON_SURFACE } else { *ON_SURFACE_VARIANT };
                    let word = tab_word(ui, tr(place_here.name()), tab.width() - 4.0, on, ink);
                    let touch = safe_area::rail_touch_rect(screen, rail, tab);
                    let response =
                        self.destination(ui, *place_here, touch, tab, on, blocked, |ui, _| {
                            let icon = Rect::from_center_size(
                                tab.center() - vec2(0.0, 9.0),
                                Vec2::splat(ICON),
                            );
                            icons::paint(ui.painter(), place_here.icon(), icon, ink);
                            let at = pos2(
                                tab.center().x - word.size().x / 2.0,
                                tab.bottom() - 14.0 - word.size().y / 2.0,
                            );
                            ui.painter().galley(at, word, ink);
                        });
                    focus_ring(ui, tab, &response, radius::CONTROL);
                    if response.clicked() {
                        self.go_place(ui, *place_here, commands);
                    }
                }
            });
    }

    /// Back at the start of a page's head, in `slot`, drawn from the page so Tab meets it there. On a
    /// phone it stands fixed on top, on iPhone Duo under the rail; a TV's remote has its own.
    pub(super) fn back_button(&mut self, page: &mut Ui, slot: Rect, said: &str) -> Response {
        let ctx = page.ctx().clone();
        let id = Id::unique("back");
        let duo = safe_area::duo(&ctx);
        if duo.is_none() && Form::of(&ctx) != Form::Phone {
            return button_in(
                page,
                slot,
                id,
                Face::new(Some(Icon::Back), "", Tone::Plain, Size::CONTROL).said(said),
                true,
            )
            .on_hover_text(said);
        }
        let screen = ctx.content_rect();
        let (rect, touch) = match duo {
            Some(duo) => {
                let safe = safe_area::safe_area(&ctx);
                let rail = safe_area::nav_rail_rect(screen, safe, duo, self.places().len());
                let back = safe_area::rail_back_rect(rail, BACK_SIZE);
                let touch = safe_area::rail_touch_rect(screen, rail, back);
                (back, touch)
            }
            None => {
                let left = screen.left() + frame::margins(&ctx).0;
                let top = screen.top() + frame::bar_band(&ctx).min;
                let rect = Rect::from_min_size(pos2(left, top), Vec2::splat(BACK_SIZE));
                (rect, rect)
            }
        };
        // Its own area over the page: the page passes beneath it, and the pointer reaches it first.
        let mut ui = Ui::new(
            ctx.clone(),
            Id::unique("fixed-back"),
            UiBuilder::new()
                .layer_id(bar_layer())
                .accessibility_parent(page.unique_id())
                .max_rect(rect),
        );
        // A new Ui clips to its rect, which would cut the focus ring.
        ui.set_clip_rect(screen);
        let enabled = page.is_enabled();
        // The strip up to the window's edge counts as the button, without a stop of its own.
        let edge = if enabled {
            Sense::CLICK
        } else {
            Sense::hover()
        };
        let wide = ui.interact(touch, id.with("touch"), edge);
        let face = Face::new(Some(Icon::Back), "", Tone::Quiet, Size::CONTROL).said(said);
        let response = button_in(&mut ui, rect, id, face, enabled);
        response.union(wide)
    }
}

/// A square button of the bar ending at `end`.
fn square(end: f32, bar: Rect) -> Rect {
    Rect::from_min_max(pos2(end - bar.height(), bar.top()), pos2(end, bar.bottom()))
}

/// A destination's word under its icon. A long one in another language gets smaller, not cut.
fn tab_word(
    ui: &Ui,
    word: &str,
    room: f32,
    on: bool,
    ink: Color32,
) -> std::sync::Arc<egui::Galley> {
    let font = |size: f32| {
        if on && high_contrast() {
            bold(size)
        } else {
            semibold(size)
        }
    };
    let size = t::TYPE_TAB_SIZE;
    let wide = measure(ui, word, font(size));
    let size = if wide > room {
        (size * room / wide).max(8.0)
    } else {
        size
    };
    ui.painter()
        .layout_no_wrap(word.to_owned(), font(size), ink)
}
