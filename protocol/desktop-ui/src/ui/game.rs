//! A game's page: the stage with its state, Play, Favourite and Options, then how it streams beside what it
//! is.

use super::design_tokens as t;
use super::dialogs::hide_keys_of;
use super::frame::{self, Form};
use super::glass;
use super::home::{Known, MainAction, game_lines, live_running};
use super::stage::{ACTION_GAP, Line, Picture, Placed, Stage};
use super::*;
use egui::Shape;

mod about;
mod rows;

/// What a row of the page does when chosen.
enum RowAct {
    Settings(nightjar_policy::http::App),
    QuitOnLeave {
        uuid: String,
        id: i32,
        on: bool,
    },
    Hide {
        games: Vec<crate::config::Favourite>,
        on: bool,
    },
    InputOnly {
        app: i32,
        resume: bool,
    },
    Copy {
        host: u64,
        app: u32,
    },
    /// The profile the next stream uses: a list of the profiles, or, when the network's rule picks
    /// the profile (`decided`), the Profiles page where the rules are.
    Profile {
        decided: bool,
    },
    /// Settings' Controller section, the controller editor every game shares.
    ControllerEditor,
    Nothing,
}

/// One row of how the game streams. A row with a switch has it from its `act`.
struct GameRow {
    key: String,
    label: String,
    /// The line under the label, with its ink. It wraps rather than being cut.
    sub: Option<(String, Color32)>,
    /// What a screen reader gets instead of that line, where it says more.
    said: Option<String>,
    enabled: bool,
    act: RowAct,
}

impl GameRow {
    fn switch(&self) -> Option<bool> {
        match self.act {
            RowAct::QuitOnLeave { on, .. } | RowAct::Hide { on, .. } => Some(on),
            _ => None,
        }
    }
}

/// Under this width the two columns stand under each other.
const COLUMNS_FROM: f32 = 680.0;
/// The widest the rows get when nothing stands beside them.
const ROWS_MOST: f32 = t::LAYOUT_SETTINGS_MAX_WIDTH;

impl Launcher {
    pub(super) fn game(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        host_id: u64,
        app_id: u32,
        commands: &mut Vec<Command>,
    ) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let Some(host) = view.hosts.get(host_id) else {
            self.leave();
            return;
        };
        let sources: Vec<Source> = view.hosts.list.iter().map(Source::of).collect();
        let source = sources
            .iter()
            .find(|s| s.id == host_id)
            .expect("source of a listed host");
        let Some(game) = source
            .library
            .and_then(|l| l.games.iter().find(|g| g.app_id == app_id))
        else {
            self.game_gone(ui, view, host_id, app_id);
            return;
        };
        let state = self.play_state(host, source, game);
        // Play starts from the PC's app list: read it while the player is here, not on the press.
        if state.detail.can_start && matches!(host.apps, Apps::NotLoaded) {
            commands.push(Command::LoadApps(host_id));
        }
        let store_ref = game
            .store
            .as_ref()
            .map(|s| (s.source.as_str(), s.id.as_str()));
        let looked_up = crate::hosts::game_of(&game.title, game.game_id.as_deref(), store_ref);
        let facts_key = nightjar_policy::game_info::names::key(&looked_up.name, looked_up.steam);
        if view.hosts.facts_offered() && !view.hosts.facts_asked(&facts_key) {
            commands.push(Command::WantFacts(vec![looked_up]));
        }

        let running = live_running(host, &state);
        let minutes = source
            .playtime_minutes
            .and_then(|minutes| minutes.get(&game.install_id).copied());
        let known = Known::of(game, minutes, view.hosts);
        let (status, facts_line) = game_lines(host, &state, running, known, String::new());
        let problem = state.list_problem(host);
        let note = state
            .other_running
            .as_ref()
            .filter(|_| problem.is_none() && state.detail.can_start)
            .map(|other| {
                let words = trf(
                    "{} is running. Playing this game quits it.",
                    &[&at_sentence_start(other)],
                );
                Line::new(words, *ON_SURFACE_VARIANT).dot(*WARN).rows(2)
            });
        // That it ends another game is the one fact that matters then.
        let mut lines: Vec<Line> = note.or(facts_line).into_iter().collect();
        if let Some(why) = &problem {
            lines.push(Line::new(why.clone(), *ERROR).rows(3));
        }
        let picture = self.stage_picture(ui, view, host, app_id, &game.title, Some(game), commands);
        let placed = Stage {
            id: Id::unique("game-stage"),
            game: Id::unique(("stage", host_id, app_id)),
            picture,
            status,
            title: &game.title,
            lines,
            over: if self.way_back_shows(ui.ctx()) {
                t::SIZE_TOUCH_MIN + space::XS
            } else {
                0.0
            },
        }
        .show(ui);
        let heading = ui.interact(placed.title, Id::unique("game-title"), Sense::hover());
        heading.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, &game.title));
        self.way_back(ui, view, placed.stage.top());
        self.game_actions(
            ui,
            host,
            source,
            game,
            &state,
            problem.is_some(),
            &placed,
            commands,
        );
        if let Some(cover) = placed.cover {
            let cover = ui.interact(cover, Id::unique("game-cover"), Sense::CLICK);
            if let Some(anchor) = menu_request(ui, &cover, None) {
                let key = self.focused_key.clone().unwrap_or_default();
                self.open_menu(options_of(host_id, app_id), anchor, key);
            }
        }

        let form = Form::of(ui.ctx());
        ui.add_space(match form {
            _ if placed.upright => space::XXL,
            Form::Desktop => space::L,
            _ => space::S,
        });
        let facts = view.hosts.facts(&facts_key);
        let page = ui.available_rect_before_wrap();
        let gap = if form == Form::Desktop {
            space::XXXL
        } else {
            space::XXL
        };
        let about = facts.is_some_and(about::says_something);
        let beside = about && page.width() >= COLUMNS_FROM;
        // iPhone Duo open and held sideways: a column at each side of its fold.
        let columns = safe_area::duo_columns(ui.ctx(), page.left(), page.right());
        let (left, right) = match columns {
            Some([left, right]) if beside => (
                Rect::from_x_y_ranges(left, page.y_range()),
                Rect::from_x_y_ranges(right, page.y_range()),
            ),
            _ if beside => {
                let half = ((page.width() - gap) / 2.0).floor();
                (
                    page.with_max_x(page.left() + half),
                    page.with_min_x(page.left() + half + gap),
                )
            }
            _ => (page, page),
        };
        let mut bottom = page.top();
        let room = |rect: Rect| {
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min))
        };
        ui.scope_builder(room(left), |ui| {
            ui.set_max_width(if beside { left.width() } else { ROWS_MOST });
            column_heading(ui, tr("Stream & controls"));
            let rows = self.game_rows(host, source, game, &state, &sources);
            self.paint_rows(ui, &rows, host, commands);
            flush_group_run(ui.ctx());
            let end = ui.cursor().top();
            let notice = crate::ui::hub_conflict::draw_override_notice(
                ui,
                &host.native.hub,
                game.app_id,
                left.left(),
                left.left() + ui.available_width(),
                end,
            );
            bottom = notice.max(end);
        });
        if let Some(facts) = facts.filter(|_| about) {
            let right = if beside {
                right
            } else {
                right.with_min_y(bottom + space::XXL)
            };
            ui.scope_builder(room(right), |ui| {
                about::show(ui, facts, self.tv);
                bottom = bottom.max(ui.min_rect().bottom());
            });
        }
        ui.advance_cursor_after_rect(Rect::from_min_max(page.min, pos2(page.right(), bottom)));
    }

    /// The page of a game its PC no longer lists, opened from an old link or shortcut.
    fn game_gone(&mut self, ui: &mut Ui, view: &View<'_>, host: u64, app: u32) {
        let title = tr("This game is no longer in the PC’s library.");
        let placed = Stage {
            id: Id::unique("game-stage"),
            game: Id::unique(("stage", host, app)),
            picture: Picture::Plain,
            status: None,
            title,
            lines: Vec::new(),
            over: t::SIZE_TOUCH_MIN,
        }
        .show(ui);
        self.way_back(ui, view, placed.stage.top());
        let face = Face::new(None, tr("Back"), Tone::Quiet, Size::STAGE);
        let rect =
            Rect::from_min_size(placed.actions.min, vec2(face.width(ui), Size::STAGE.height));
        let back = button_in(ui, rect, Id::unique("game-gone-back"), face, true);
        self.focus_item(&back, "play", true);
        if back.clicked() {
            self.back_pressed = true;
        }
    }

    /// Whether the stage carries the way back in words: not on a TV, whose remote has a key for it, nor
    /// where it stands fixed on the window (a phone, iPhone Duo's rail).
    fn way_back_shows(&self, ctx: &egui::Context) -> bool {
        !self.tv && Form::of(ctx) != Form::Phone && safe_area::duo(ctx).is_none()
    }

    /// Back at the top of the stage, saying where it leads.
    fn way_back(&mut self, ui: &mut Ui, view: &View<'_>, top: f32) {
        const REACH: f32 = 14.0;
        if self.tv {
            return;
        }
        let ctx = ui.ctx().clone();
        let page = ui.available_rect_before_wrap();
        let words = match self.trail.last() {
            Some((Screen::AllGames, _)) => tr("All games"),
            Some((Screen::Apps(id), _)) => {
                view.hosts.get(*id).map_or(tr("PCs"), |h| h.display_name())
            }
            Some((Screen::Home, _)) | None => tr("Games"),
            Some(_) => tr("Back"),
        };
        let back = if self.way_back_shows(&ctx) {
            let size = Size {
                pad: 13.0,
                ..Size::CONTROL
            };
            let face = Face::new(Some(Icon::Back), words, Tone::Plain, size).said(tr("Back"));
            let at = pos2(page.left() - REACH, top + frame::bar_end(&ctx));
            let rect = Rect::from_min_size(at, vec2(face.width(ui).min(320.0), size.height));
            button_in(ui, rect, Id::unique("back"), face, true)
        } else {
            let slot = Rect::from_min_size(page.min, Vec2::splat(chrome::BACK_SIZE));
            self.back_button(ui, slot, tr("Back"))
        };
        if back.clicked() {
            self.back_pressed = true;
        }
    }

    /// Resume or Play, or what the PC needs first, then Favourite and Options. Where there is no room for
    /// their words the two are icons.
    #[allow(clippy::too_many_arguments)]
    fn game_actions(
        &mut self,
        ui: &mut Ui,
        host: &Host,
        source: &Source<'_>,
        game: &rubylight_native_api::library::Game,
        state: &PlayState,
        problem: bool,
        placed: &Placed,
        commands: &mut Vec<Command>,
    ) {
        let room = placed.actions;
        let height = Size::STAGE.height;
        let main: MainAction = self.main_action(host, game, state);
        let star = console::favourite_of(source, game);
        let starred = console::is_starred(source, game, &self.favourites);
        let star_said = if starred {
            tr("Remove from favourites")
        } else {
            tr("Add to favourites")
        };
        let star_icon = if starred { Icon::StarOn } else { Icon::Star };
        let quiet = |icon: Icon, words: &'static str, said: &'static str| {
            Face::new(Some(icon), words, Tone::Quiet, Size::STAGE).said(said)
        };
        let retry = quiet(Icon::Refresh, tr("Try again"), tr("Try again"));
        let retry_w = if problem {
            retry.width(ui) + ACTION_GAP
        } else {
            0.0
        };
        let worded = [
            quiet(star_icon, tr("Favourite"), star_said),
            quiet(Icon::Sliders, tr("Options"), tr("Options")),
        ];
        let words_w: f32 = worded.iter().map(|face| face.width(ui) + ACTION_GAP).sum();
        let phone = Form::of(ui.ctx()) == Form::Phone;
        let main_w = main.face().width(ui);
        let fits = !phone && main_w + retry_w + words_w <= room.width();
        let faces = if fits {
            worded
        } else {
            [
                quiet(star_icon, "", star_said),
                quiet(Icon::Sliders, "", tr("Options")),
            ]
        };
        let rest = retry_w
            + if fits {
                words_w
            } else {
                2.0 * (height + ACTION_GAP)
            };
        let left = (room.width() - rest).max(height);
        let width = if phone { left } else { main_w.min(left) };
        let mut x = room.left();
        let mut place = |width: f32| {
            let rect = Rect::from_min_size(pos2(x, room.top()), vec2(width, height));
            x = rect.right() + ACTION_GAP;
            rect
        };

        let play_rect = place(width);
        let play = button_in(
            ui,
            play_rect,
            Id::unique("game-play"),
            main.face(),
            main.enabled,
        );
        self.focus_item(&play, "play", main.enabled);
        if game_action_clicked(&play, host, game, main.label, main.working) {
            match main.needs {
                Some(action) => commands.push(action.command(host.id)),
                None => self.press_play(host, game, state, commands),
            }
        }
        let options = options_of(host.id, game.app_id);
        if main.needs.is_none()
            && let Some(anchor) = menu_request_going(ui, &play, None, main.said)
        {
            self.open_menu(options.clone(), anchor, "play".into());
        }
        // With Play off, the first button that does something takes the focus: the D-pad has somewhere to
        // start.
        let mut first = !main.enabled;
        if problem {
            let rect = place(retry_w - ACTION_GAP);
            let r = button_in(ui, rect, Id::unique("game-retry"), retry, true);
            self.focus_item(&r, "game-retry", std::mem::take(&mut first));
            if r.clicked() {
                commands.push(Command::ReadAppsAgain(host.id));
            }
        }
        let rect = place(faces[0].width(ui));
        let r = button_in(ui, rect, Id::unique("game-star"), faces[0], star.is_some())
            .on_hover_text(star_said);
        self.focus_item(
            &r,
            "favourite",
            star.is_some() && std::mem::take(&mut first),
        );
        if r.clicked()
            && let Some(star) = star
        {
            commands.push(Command::ToggleFavourite(star));
        }
        let rect = place(faces[1].width(ui));
        let r = button_in(ui, rect, Id::unique("game-options"), faces[1], true);
        self.focus_item(&r, "options", std::mem::take(&mut first));
        if r.clicked() {
            self.open_menu(options, Anchor::Below(rect), "options".into());
        }
    }
}

/// The menu with everything else a game offers.
fn options_of(host: u64, app: u32) -> Dialog {
    Dialog::GameMenu {
        host,
        game: GameTarget::Library {
            app,
            favourite: false,
        },
    }
}

/// The heading of one of the page's columns, 12 over what it names.
fn column_heading(ui: &mut Ui, words: &str) -> Rect {
    let galley =
        ui.painter()
            .layout_no_wrap(words.to_owned(), bold(t::TYPE_SECTION_SIZE), *ON_SURFACE);
    let size = vec2(ui.available_width(), t::TYPE_SECTION_LINE);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, words));
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, *ON_SURFACE);
    ui.add_space(space::M);
    rect
}
