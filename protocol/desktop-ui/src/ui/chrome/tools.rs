//! What the bar holds beside the destinations: Search, the PC picker, Help and Quit.

use super::*;

/// The search field's width in the bar.
pub(super) const FIELD_W: f32 = 216.0;
/// The picker's sides, its dot, and the air between its parts.
const PICKER_PAD: f32 = 18.0;
const PICKER_GAP: f32 = 9.0;
const DOT: f32 = 8.0;
const CHEVRON: f32 = 17.0;
/// How much closer to its edge a chevron stands than words.
const CHEVRON_INSET: f32 = 4.0;
/// A PC's name is cut here however much room there is.
const NAME_MOST: f32 = 200.0;

/// The keys that open the search, where a keyboard is at hand.
fn search_keys(source: crate::input_source::InputSource) -> &'static str {
    use crate::input_source::InputSource;
    match source {
        // A pointer means a keyboard is there too; a pad or a remote has no such keys.
        InputSource::Keyboard | InputSource::None if cfg!(target_os = "macos") => "\u{2318}K",
        InputSource::Keyboard | InputSource::None => "Ctrl K",
        InputSource::Pad(_) | InputSource::Remote => "",
    }
}

impl Launcher {
    /// Whether the app can be left from here: a phone, a tablet and a TV have their own way out.
    pub(super) fn quits_here(&self) -> bool {
        !self.ios && !self.tv
    }

    pub(super) fn search_button(&mut self, ui: &mut Ui, rect: Rect, field: bool, sense: Sense) {
        let id = Id::unique("top-search-button");
        let response = if field {
            self.search_field(ui, rect, id, sense)
        } else {
            let face =
                Face::new(Some(Icon::Search), "", Tone::Quiet, Size::CONTROL).said(tr("Search"));
            button_in(ui, rect, id, face, sense.interactive()).on_hover_text(tr("Search"))
        };
        self.focus_chrome(&response, "top-search");
        if response.clicked() {
            self.open_search();
        }
    }

    /// Search as a field: it opens the page that searches, which has the one to type in.
    fn search_field(&self, ui: &mut Ui, rect: Rect, id: Id, sense: Sense) -> Response {
        const PAD: f32 = 14.0;
        const ICON: f32 = 19.0;
        let response = ui
            .interact(rect, id, sense)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, sense.interactive(), tr("Search"))
        });
        let ctx = ui.ctx().clone();
        let feel = glass::feel(&ctx, &response, 1.0, 1.0);
        let r = t::RADIUS_CONTROL;
        let mut out = Vec::new();
        glass::control(&mut out, &ctx, rect, r);
        paint_lift(&mut out, &ctx, rect, r, feel.lift);
        ui.painter().extend(out);
        let ink = *ON_SURFACE_VARIANT;
        let icon = Rect::from_min_size(
            pos2(rect.left() + PAD, rect.center().y - ICON / 2.0),
            Vec2::splat(ICON),
        );
        icons::paint(ui.painter(), Icon::Search, icon, ink);
        let line = |text: &str, size: f32, ink: Color32| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), regular(size), ink)
        };
        let keys = line(
            search_keys(self.input_source),
            t::TYPE_CAPTION_SIZE,
            *OUTLINE,
        );
        let end = rect.right() - PAD;
        let mut job = egui::text::LayoutJob::simple_singleline(
            tr("Search").to_owned(),
            regular(text::CONTROL),
            ink,
        );
        let left = icon.right() + 10.0;
        job.wrap = egui::text::TextWrapping::truncate_at_width(end - keys.size().x - 8.0 - left);
        let word = ui.painter().layout_job(job);
        let middle = |height: f32| rect.center().y - height / 2.0;
        let y = middle(word.size().y);
        ui.painter().galley(pos2(left, y), word, ink);
        let at = pos2(end - keys.size().x, middle(keys.size().y));
        ui.painter().galley(at, keys, *OUTLINE);
        focus_ring(ui, rect, &response, radius::CONTROL);
        response
    }

    /// The PC the bar speaks of: the page's, else the one Home is about, else the first that is up and
    /// paired, else the first.
    pub(in crate::ui) fn capsule_host<'a>(&self, view: &'a View<'_>) -> Option<&'a Host> {
        let page = match self.screen {
            Screen::Apps(id)
            | Screen::HostDetails(id)
            | Screen::Files(id)
            | Screen::HostSettings(id) => Some(id),
            Screen::Game { host, .. } => Some(host),
            Screen::Home => self.work_host,
            _ => None,
        };
        page.and_then(|id| view.hosts.get(id))
            .or_else(|| {
                self.hero
                    .as_ref()
                    .and_then(|hero| view.hosts.get(hero.host))
            })
            .or_else(|| {
                view.hosts
                    .list
                    .iter()
                    .find(|h| h.reach == Reach::Online && h.paired())
            })
            .or_else(|| view.hosts.list.first())
    }

    /// The picker's width with the whole of its PC's name.
    pub(super) fn picker_width(&self, ui: &Ui, view: &View<'_>) -> f32 {
        let name = self.capsule_host(view).map_or("", |h| h.display_name());
        let name = measure(ui, name, semibold(text::CONTROL)).min(NAME_MOST);
        2.0 * PICKER_PAD - CHEVRON_INSET + DOT + CHEVRON + 2.0 * PICKER_GAP + name
    }

    /// The selected PC: its state, its name, and the list of the others.
    pub(super) fn pc_picker(&mut self, ui: &mut Ui, rect: Rect, view: &View<'_>, sense: Sense) {
        let Some(host) = self.capsule_host(view) else {
            return;
        };
        let ctx = ui.ctx().clone();
        let r = t::RADIUS_CONTROL;
        let response = ui
            .interact(rect, Id::unique("top-pc"), sense)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let feel = glass::feel(&ctx, &response, 1.0, 1.0);
        let shown = glass::scaled_rect(rect, feel.scale);
        let (status, ..) = host_status(host);
        response.widget_info(|| {
            let said = format!("{}, {status}", host.display_name());
            egui::WidgetInfo::labeled(egui::Role::Button, sense.interactive(), said)
        });
        let mut out = Vec::new();
        glass::control(&mut out, &ctx, shown, r);
        paint_lift(&mut out, &ctx, shown, r, feel.lift);
        // A picker cut to its dot and chevron stands them closer.
        let pad = PICKER_PAD.min((rect.width() - DOT - PICKER_GAP - CHEVRON) / 2.0);
        let dot = pos2(shown.left() + pad + DOT / 2.0, shown.center().y);
        pc_dot(&mut out, dot, host);
        let chevron = Rect::from_min_size(
            pos2(
                shown.right() - pad + CHEVRON_INSET - CHEVRON,
                shown.center().y - CHEVRON / 2.0,
            ),
            Vec2::splat(CHEVRON),
        );
        out.extend(icons::shapes(Icon::Down, chevron, *ON_SURFACE));
        let left = dot.x + DOT / 2.0 + PICKER_GAP;
        let room = chevron.left() - PICKER_GAP - left;
        let mut whole = false;
        if room >= 24.0 {
            let mut job = egui::text::LayoutJob::simple_singleline(
                host.display_name().to_owned(),
                semibold(text::CONTROL),
                *ON_SURFACE,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(room + 0.5);
            let name = ui.painter().layout_job(job);
            whole = !name.elided;
            let at = pos2(left, shown.center().y - name.size().y / 2.0);
            out.push(Shape::galley(at, name, *ON_SURFACE));
        }
        ui.painter().extend(out);
        note_name(&ctx, whole);
        focus_ring(ui, rect, &response, radius::CONTROL);
        let response = if whole {
            response
        } else {
            response.on_hover_text(host.display_name())
        };
        let id = host.id;
        self.focus_chrome(&response, "top-pc");
        if response.clicked() {
            let many = view.hosts.list.len() >= 2;
            let dialog = if many {
                Dialog::PcSheet { current: id }
            } else {
                Dialog::HostOptions { host: id }
            };
            self.open_menu(dialog, Anchor::Below(rect), "top-pc".into());
            // The ring on its first row is for who came by keys; the next key starts there.
            if many && response.clicked_by(egui::PointerButton::Primary) {
                self.focus_dialog = false;
            }
        }
        if let Some(anchor) = menu_request(ui, &response, None) {
            self.open_menu(Dialog::HostOptions { host: id }, anchor, "top-pc".into());
        }
    }

    /// Help, `on` while it is the page. True when it was pressed.
    pub(super) fn help_button(&mut self, ui: &mut Ui, rect: Rect, on: bool, sense: Sense) -> bool {
        let tone = if on { Tone::Selected } else { Tone::Bare };
        let face = Face::new(Some(Icon::Help), "", tone, Size::CONTROL).said(tr("Help"));
        let id = Id::unique(("nav", "Help"));
        let response = button_in(ui, rect, id, face, sense.interactive()).on_hover_text(tr("Help"));
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, sense.interactive(), on, tr("Help"))
        });
        self.focus_chrome(&response, "top-Help");
        response.clicked()
    }

    /// Quit: asks first, and offers sleep and shutdown where the system does.
    pub(super) fn quit_button(&mut self, ui: &mut Ui, rect: Rect, sense: Sense) {
        let said = tr("Close Nightjar");
        let face = Face::new(Some(Icon::Power), "", Tone::Bare, Size::CONTROL).said(said);
        let id = Id::unique("top-power");
        let response = button_in(ui, rect, id, face, sense.interactive()).on_hover_text(said);
        self.focus_chrome(&response, "top-power");
        if response.clicked() {
            self.ask(Dialog::ConfirmExit);
        }
    }
}

fn name_id() -> Id {
    Id::unique("picker-name-whole")
}

fn note_name(ctx: &egui::Context, whole: bool) {
    ctx.data_mut(|d| d.insert_temp(name_id(), whole));
}

/// Whether the picker said the whole of its PC's name when it was last drawn: a page about that PC then
/// does not have to say it again.
pub(in crate::ui) fn picker_name_whole(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(name_id())).unwrap_or(false)
}

/// A PC's state as a dot. The words beside it or the button's own say the same.
pub(in crate::ui) fn pc_dot(out: &mut Vec<Shape>, at: Pos2, host: &Host) {
    let up = host.reach == Reach::Online && host.paired();
    let ink = if up { *OK } else { shade::COLOR_OFFLINE.get() };
    out.push(Shape::circle_filled(at, DOT / 2.0, ink));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input_source::InputSource;

    #[test]
    fn the_search_names_its_keys_only_where_a_keyboard_is_at_hand() {
        let keys = if cfg!(target_os = "macos") {
            "\u{2318}K"
        } else {
            "Ctrl K"
        };
        assert_eq!(search_keys(InputSource::Keyboard), keys);
        assert_eq!(search_keys(InputSource::None), keys);
        assert_eq!(search_keys(InputSource::Remote), "");
    }

    #[test]
    fn a_bar_gives_up_its_search_field_its_name_and_its_words_in_that_order() {
        let words = [60.0, 40.0, 40.0, 70.0];
        let parts = Parts {
            mark: 54.0,
            name: 92.0,
            words: &words,
            dest: 48.0,
            current: Some(0),
            field: FIELD_W,
            picker: 144.0,
            tools: 87.0,
        };
        let all = Fit {
            field: true,
            name: true,
            picker: 144.0,
            words: true,
        };
        assert_eq!(fit(&parts, 1200.0, true), all);
        assert_eq!(
            fit(&parts, 900.0, true),
            Fit {
                field: false,
                ..all
            }
        );
        let narrow = fit(&parts, 780.0, true);
        assert_eq!((narrow.name, narrow.picker), (false, 144.0));
        let cut = fit(&parts, 720.0, true);
        assert!(cut.words && cut.picker < 144.0 && cut.picker >= PICKER_LEAST);
        assert!(!fit(&parts, 560.0, true).words);
    }
}
