//! The head of a page: the way back over it, its name, and its actions at the end.

use super::*;

impl Launcher {
    /// What names a page under the bar, None where a stage or the page itself does.
    fn page_name(&self, view: &View<'_>) -> Option<PageName> {
        let title = self.page_title(view)?;
        if self.screen != Screen::AllGames {
            return Some(PageName {
                title,
                ..Default::default()
            });
        }
        let sources: Vec<Source> = view.hosts.list.iter().map(Source::of).collect();
        let library = self.library.get(&sources, &self.hidden_games);
        let games = library.shown();
        let count = Some(games.len()).filter(|count| *count > 0);
        if !self.tv {
            return Some(PageName {
                title,
                count,
                ..Default::default()
            });
        }
        // On a TV the game that has the focus is named here and not under its cover.
        let focused = self
            .focused_key
            .as_deref()
            .and_then(|key| key.strip_prefix("game:"))
            .and_then(|key| games.iter().find(|game| game.key == key));
        Some(match (focused, count) {
            (Some(game), Some(count)) => PageName {
                over: Some(format!("{title} {count}")),
                title: game.title.clone(),
                count: None,
            },
            _ => PageName {
                over: Some(String::new()),
                title,
                count,
            },
        })
    }

    fn page_title(&self, view: &View<'_>) -> Option<String> {
        let pc = |id: u64| view.hosts.get(id).map_or("", |h| h.display_name());
        let said = match self.screen {
            Screen::Home | Screen::Settings | Screen::Help | Screen::Game { .. } => return None,
            // The search has its own heading beside its field.
            Screen::AllGames if self.search_open => return None,
            // With no PC yet the page is the first run's.
            Screen::Hosts if first_run::first_run_of(view.hosts).is_some() => return None,
            Screen::Hosts => tr("PCs"),
            Screen::AllGames => tr("All games"),
            // Work names its PC itself, with its state.
            Screen::Apps(id) if self.work_host == Some(id) => "",
            Screen::Apps(id) | Screen::HostDetails(id) | Screen::Files(id) => pc(id),
            Screen::HostSettings(_) | Screen::AppSettings(_) | Screen::ProfileSettings(_) => {
                &self.edit_name
            }
            Screen::Profiles => tr("Profiles"),
            Screen::Controllers => tr("Button remapping"),
            Screen::Shortcuts => tr("Keyboard shortcuts"),
            Screen::StreamHotkeys => tr("Stream hotkeys"),
            Screen::About => tr("About"),
            Screen::LatencyBenchmark => tr("Latency benchmark"),
            Screen::HdrCalibration => tr("HDR display calibration"),
        };
        Some(said.to_owned())
    }

    /// What the way back says to a screen reader: it names a destination it leads to, to tell it from
    /// that destination's own button.
    pub(super) fn back_said(&self) -> &'static str {
        match self.screen {
            Screen::Apps(_) if self.trail.last().is_none_or(|(s, _)| *s == Screen::Hosts) => {
                tr("Back to PCs")
            }
            Screen::Profiles if matches!(self.trail.last(), Some((Screen::Game { .. }, _))) => {
                tr("Back")
            }
            Screen::Profiles
            | Screen::Controllers
            | Screen::Shortcuts
            | Screen::StreamHotkeys
            | Screen::About
            | Screen::LatencyBenchmark
            | Screen::HdrCalibration => tr("Back to Settings"),
            _ => tr("Back"),
        }
    }

    /// The head of a page: the way back over it, then its name with the page's actions at the end. A phone has
    /// the way back in a row of its own on top, and Search beside it where the page lists games.
    pub(in crate::ui) fn header(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        commands: &mut Vec<Command>,
    ) {
        let Some(name) = self.page_name(view) else {
            return;
        };
        let ctx = ui.ctx().clone();
        let form = Form::of(&ctx);
        let (above, below) = form.head_gaps();
        let height = t::SIZE_TOUCH_MIN;
        // Where the window starts on the page, which scrolls.
        let top = ui.cursor().top() - frame::page_top(&ctx);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if self.way_back(ui, view, top) {
                ui.add_space(height - above);
            } else if form == Form::Phone && self.has_back() && safe_area::duo(&ctx).is_none() {
                if matches!(self.screen, Screen::AllGames | Screen::Apps(_)) {
                    self.phone_search(ui, top);
                }
                ui.add_space(height + space::L);
            }
            // Work names its PC itself.
            if name.title.is_empty() {
                return;
            }
            let over_h = if name.over.is_some() {
                t::TYPE_CONTROL_LINE
            } else {
                0.0
            };
            let height = height.max(over_h + t::TYPE_LARGE_TITLE_LINE);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.set_min_height(height);
                // A long name ends in an ellipsis before the page's actions, after it has given way in size.
                let gap = if self.header_width > 0.0 {
                    space::L
                } else {
                    0.0
                };
                let count = name.count.map(|count| {
                    let font = regular(text::LARGE_TITLE);
                    ui.painter()
                        .layout_no_wrap(count.to_string(), font, *ON_SURFACE_VARIANT)
                });
                let count_w = count.as_ref().map_or(0.0, |c| space::S + c.size().x);
                let room = ui.available_width() - self.header_width - gap - count_w;
                let title = title_galley(ui, &name.title, room.max(1.0));
                let size = vec2(title.size().x + count_w, height);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let heading = ui.interact(rect, Id::unique("page-title"), Sense::hover());
                heading.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Heading, true, title.text())
                });
                // Under the line over it, if there is one with words.
                let over = name.over.filter(|over| !over.is_empty()).map(|over| {
                    let font = regular(text::CONTROL);
                    ui.painter().layout_no_wrap(over, font, *ON_SURFACE_VARIANT)
                });
                let middle = rect.center().y + if over.is_some() { over_h / 2.0 } else { 0.0 };
                if let Some(over) = over {
                    ui.painter().galley(rect.min, over, *ON_SURFACE_VARIANT);
                }
                let at = pos2(rect.left(), middle - title.size().y / 2.0);
                let end = at.x + title.size().x + space::S;
                ui.painter().galley(at, title, *ON_SURFACE);
                if let Some(count) = count {
                    let at = pos2(end, middle - count.size().y / 2.0);
                    ui.painter().galley(at, count, *ON_SURFACE_VARIANT);
                }
                self.actions(ui, view, commands);
            });
            ui.add_space(below);
        });
    }
}

/// What a page's head says.
#[derive(Default)]
struct PageName {
    /// A small line over the title; an empty one keeps its room.
    over: Option<String>,
    title: String,
    /// How many of what the title names there are.
    count: Option<usize>,
}

/// A page's title in one line, a little smaller where `room` is short of it.
fn title_galley(ui: &Ui, title: &str, room: f32) -> std::sync::Arc<egui::Galley> {
    let wanted = chrome::measure(ui, title, bold(t::TYPE_LARGE_TITLE_SIZE));
    let size = (t::TYPE_LARGE_TITLE_SIZE * room / wanted.max(1.0))
        .clamp(text::TITLE, t::TYPE_LARGE_TITLE_SIZE);
    let format = egui::TextFormat {
        font_id: bold(size),
        color: *ON_SURFACE,
        extra_letter_spacing: t::TYPE_LARGE_TITLE_TRACK,
        line_height: Some(t::TYPE_LARGE_TITLE_LINE),
        ..Default::default()
    };
    let mut job = egui::text::LayoutJob::single_section(title.to_owned(), format);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    ui.painter().layout_job(job)
}
