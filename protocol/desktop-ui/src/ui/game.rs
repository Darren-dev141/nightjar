//! A game's page: the stage with its state, Play, Favourite and Options, then how it streams beside what it
//! is.

use super::design_tokens as t;
use super::dialogs::{hide_keys_of, open_game_of, picture_of};
use super::frame::Form;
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
    /// Another cover for the game on this device.
    Picture(Box<crate::cover_choice::PictureOf>),
    /// A link that opens this page.
    CopyLink(crate::config::OpenGame),
    /// A shortcut on this device that starts the game.
    Shortcut(nightjar_policy::http::App),
    /// The profile the next stream uses: a list of the profiles, or, when the network's rule picks
    /// the profile (`decided`), the Profiles page where the rules are.
    Profile {
        decided: bool,
    },
    /// Asks the game's store on the PC to update it.
    Update {
        app: u32,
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
    /// The part of that line that matters most, shown alone where all of it would wrap.
    brief: Option<String>,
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

    /// The mark at the row's end: an act done on the spot has its own, any other leads on.
    fn mark(&self) -> Option<Icon> {
        match self.act {
            RowAct::Nothing => None,
            RowAct::CopyLink(_) => Some(Icon::Link),
            RowAct::Picture(_) => Some(Icon::Picture),
            RowAct::Shortcut(_) => Some(Icon::Plus),
            RowAct::Update { .. } => Some(Icon::Download),
            _ => Some(Icon::Right),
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
        let mut known = Known::of(game, minutes, view.hosts);
        let update = console::update_line(source, game)
            .filter(|_| state.detail.state == GameState::Idle && !game.running);
        known.update = update;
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
            over: self.over_stage(ui.ctx()),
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
        let beside = about && page.width() >= COLUMNS_FROM && !frame::is_narrow(ui.ctx());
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
            ui.set_max_width(left.width().min(ROWS_MOST));
            column_heading(ui, tr("Stream & controls"));
            let rows = self.game_rows(host, source, game, &state, update, &sources);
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
            over: self.over_stage(ui.ctx()),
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

    /// What the way back takes of a stage under the bar.
    pub(super) fn over_stage(&self, ctx: &egui::Context) -> f32 {
        if self.back_takes_a_line(ctx) {
            t::SIZE_TOUCH_MIN + space::XS
        } else {
            0.0
        }
    }

    /// Resume or Play, or what the PC needs first, then Favourite and Options. Where there is no room for
    /// their words the two are icons, and on a phone they go under a main button that needs the width.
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
        let star = console::favourite_of(source, game);
        let starred = console::is_starred(source, game, &self.favourites);
        let star_does = if starred {
            en("Remove from favourites")
        } else {
            en("Add to favourites")
        };
        let star_said = tr(star_does);
        let star_icon = if starred { Icon::StarOn } else { Icon::Star };
        let quiet = |icon: Icon, words: &'static str, said: &'static str| {
            Face::new(Some(icon), words, Tone::Quiet, Size::STAGE)
                .said(said)
                .on_art(placed.over_art)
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
        let words_w = worded.map(|face| face.width(ui));
        let phone = Form::of(ui.ctx()) == Form::Phone;
        let whole = room.width() - retry_w;
        let beside_icons = whole - 2.0 * (height + ACTION_GAP);
        let most = if phone { whole } else { beside_icons };
        let main: MainAction = self.main_action(ui, host, game, state, most);
        let main_w = main.face().width(ui);
        let under = phone && MainAction::least_width(ui, main.label) > beside_icons;
        let half = (room.width() - ACTION_GAP) / 2.0;
        let fits = if under {
            words_w.iter().all(|width| *width <= half)
        } else {
            !phone && main_w + words_w.iter().sum::<f32>() + 2.0 * ACTION_GAP <= whole
        };
        let faces = if fits {
            worded
        } else {
            [
                quiet(star_icon, "", star_said),
                quiet(Icon::Sliders, "", tr("Options")),
            ]
        };
        let widths = if under {
            [half; 2]
        } else {
            faces.map(|face| face.width(ui))
        };
        let width = if under {
            whole
        } else {
            let left = (whole - widths[0] - widths[1] - 2.0 * ACTION_GAP).max(height);
            if phone { left } else { main_w.min(left) }
        };
        let mut next = room.min;
        let mut place = |width: f32, on_next_row: bool| {
            if on_next_row {
                next = pos2(room.left(), room.top() + height + ACTION_GAP);
            }
            let rect = Rect::from_min_size(next, vec2(width, height));
            next.x = rect.right() + ACTION_GAP;
            rect
        };

        let play_rect = place(width, false);
        let play = button_in(
            ui,
            play_rect,
            Id::unique("game-play"),
            main.face().on_art(placed.over_art),
            main.enabled,
        );
        self.focus_item(&play, "play", main.enabled);
        if game_action_clicked(&play, host, game, main.label, main.working) {
            self.press_main(ui.ctx(), host, game, state, &main, commands);
        }
        let options = || options_of(host.id, game.app_id);
        if main.needs.is_none()
            && let Some(anchor) = menu_request_going(ui, &play, None, main.said)
        {
            self.open_menu(options(), anchor, "play".into());
        }
        // With Play off, the first button that does something takes the focus: the D-pad has somewhere to
        // start.
        let mut first = !main.enabled;
        if problem {
            let rect = place(retry_w - ACTION_GAP, false);
            let r = button_in(ui, rect, Id::unique("game-retry"), retry, true);
            self.focus_item(&r, "game-retry", std::mem::take(&mut first));
            if r.clicked() {
                commands.push(Command::ReadAppsAgain(host.id));
            }
        }
        let rect = place(widths[0], under);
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
        if let Some(anchor) = menu_request_going(ui, &r, None, star_does) {
            self.open_menu(options(), anchor, "favourite".into());
        }
        let rect = place(widths[1], false);
        let r = button_in(ui, rect, Id::unique("game-options"), faces[1], true);
        self.focus_item(&r, "options", std::mem::take(&mut first));
        if r.clicked() {
            self.open_menu(options(), Anchor::Below(rect), "options".into());
        }
        if under {
            ui.advance_cursor_after_rect(Rect::from_min_max(room.min, rect.max));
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
