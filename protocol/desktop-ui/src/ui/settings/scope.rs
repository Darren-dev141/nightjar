//! Who the settings are for. The control beside the title names them (all PCs and games, one PC, one
//! game) and opens the choice. The page it leads to keeps its own inheritance, save on leaving and
//! confirmations.

use super::*;
use crate::ui::popover::{self, PopoverItem, PopoverLeading};
use nightjar_policy::http::App;

/// An entry of the menu.
#[derive(Clone)]
pub(super) enum Scope {
    All,
    Pc(u64),
    Game(u64, App),
    /// Not settings of its own, but where the sets of settings per network are made.
    Profiles,
}

impl Scope {
    fn icon(&self) -> Icon {
        match self {
            Self::All => Icon::Sliders,
            Self::Pc(_) => Icon::Monitor,
            Self::Game(..) => Icon::Controller,
            Self::Profiles => Icon::Folder,
        }
    }
}

fn scope_id() -> Id {
    Id::unique("settings-scope")
}

/// `words` cut to `width`, with an ellipsis where it had to be.
fn fitted(ui: &Ui, words: &str, width: f32) -> String {
    let wide = |s: &str| popover::trigger_width(ui, PopoverLeading::None, s);
    if wide(words) <= width {
        return words.to_owned();
    }
    let mut kept: Vec<char> = words.chars().collect();
    while kept.len() > 1 {
        kept.pop();
        let short = kept.iter().collect::<String>().trim_end().to_owned() + "…";
        if wide(&short) <= width {
            return short;
        }
    }
    "…".to_owned()
}

impl Launcher {
    /// The name on the control: whose settings the page shows.
    fn scope_name(&self, view: &View<'_>) -> String {
        match self.screen {
            Screen::HostSettings(id) => view.hosts.get(id).map(|h| h.display_name().to_owned()),
            Screen::AppSettings(_) => self.editing_app.as_ref().map(|app| app.name.clone()),
            Screen::ProfileSettings(id) => self
                .profiles
                .entries
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.name.clone()),
            _ => None,
        }
        .unwrap_or_else(|| tr("All PCs and games").to_owned())
    }

    /// What the menu offers: everything, the paired PCs, their games, and Profiles on the main
    /// settings.
    fn scopes(&self, view: &View<'_>) -> Vec<(Scope, PopoverItem)> {
        let item = |scope: Scope, id: String, label: String, selected: bool| {
            let leading = PopoverLeading::Icon(scope.icon());
            let item = PopoverItem {
                id,
                label,
                count: None,
                selected,
                leading,
            };
            (scope, item)
        };
        let pcs = test_pcs(Screen::Settings, view.hosts, |_| true);
        let mut out = vec![item(
            Scope::All,
            "all".into(),
            tr("All PCs and games").to_owned(),
            self.screen == Screen::Settings,
        )];
        for host in &pcs {
            out.push(item(
                Scope::Pc(host.id),
                format!("pc-{}", host.id),
                host.display_name().to_owned(),
                self.screen == Screen::HostSettings(host.id),
            ));
        }
        for host in &pcs {
            let Apps::Loaded(apps) = &host.apps else {
                continue;
            };
            let source = Source::of(host);
            for app in apps.iter().filter(|app| {
                !app.is_control_action()
                    && !console::is_hidden(&source, &app.uuid, app.id as u32, &self.hidden_games)
            }) {
                // The PC only where there is more than one it could be on.
                let label = if pcs.len() > 1 {
                    format!("{} · {}", app.name, host.display_name())
                } else {
                    app.name.clone()
                };
                let selected = self.screen == Screen::AppSettings(host.id)
                    && self
                        .editing_app
                        .as_ref()
                        .is_some_and(|open| open.id == app.id && open.uuid == app.uuid);
                out.push(item(
                    Scope::Game(host.id, app.clone()),
                    format!("game-{}-{}-{}", host.id, app.id, app.uuid),
                    label,
                    selected,
                ));
            }
        }
        if self.screen == Screen::Settings {
            out.push(item(
                Scope::Profiles,
                "profiles".into(),
                tr("Manage profiles").to_owned(),
                false,
            ));
        }
        out
    }

    /// The control and, while it is open, its menu. At most `width` wide.
    pub(super) fn scope_control(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        width: f32,
        commands: &mut Vec<Command>,
    ) {
        let name = self.scope_name(view);
        let open = self.settings_view.scope_open;
        let label = fitted(ui, &name, width);
        let id = scope_id();
        let trigger = popover::trigger(ui, id, PopoverLeading::None, &label, open, false);
        ui.ctx().accesskit_node_builder(trigger.id, |node| {
            node.set_label(name.as_str());
            node.set_expanded(open);
        });
        self.focus_item(&trigger, "settings-scope", false);
        if std::mem::take(&mut self.settings_view.scope_refocus) {
            popover::reset_focus_state(ui.ctx(), id);
            trigger.request_focus();
        }
        if trigger.clicked() {
            self.settings_view.scope_open = !open;
            popover::reset_focus_state(ui.ctx(), id);
        }
        if !self.settings_view.scope_open {
            return;
        }
        let scopes = self.scopes(view);
        let items: Vec<PopoverItem> = scopes.iter().map(|(_, item)| item.clone()).collect();
        // The menu starts at its anchor's left: this one ends where the control ends.
        let anchor = trigger
            .rect
            .with_min_x(trigger.rect.left().min(trigger.rect.right() - MENU_W));
        let chosen = popover::menu(
            ui.ctx(),
            id,
            anchor,
            &items,
            &mut self.settings_view.scope_open,
        );
        if let Some((scope, item)) = chosen.and_then(|at| scopes.into_iter().nth(at))
            && !item.selected
        {
            self.choose_scope(scope, commands);
            ui.ctx().request_repaint();
        }
    }

    /// Saves this page. The next one opens with the next frame: until then the save still reads
    /// what was edited here, and a game's page needs its PC's settings as saved.
    fn choose_scope(&mut self, scope: Scope, commands: &mut Vec<Command>) {
        commands.extend(self.screen.save_command());
        if matches!(scope, Scope::Profiles) {
            self.focused_key = Some("settings-scope".into());
            self.open(Screen::Profiles);
        } else {
            self.settings_view.scope_next = Some((self.screen, scope));
        }
    }

    /// Opens the page chosen in the menu the frame before.
    pub(super) fn enter_scope(&mut self, view: &View<'_>) {
        let Some((from, scope)) = self.settings_view.scope_next.take() else {
            return;
        };
        if from != self.screen {
            return;
        }
        // Back leads where it led from the first of the pages, not through each of them.
        let back = self.settings_return;
        match scope {
            Scope::All => self.open_settings(),
            Scope::Pc(id) => {
                if let Some(host) = view.hosts.get(id) {
                    self.open_host_settings(id, host);
                }
            }
            Scope::Game(id, app) => {
                if let Some(host) = view.hosts.get(id) {
                    self.open_app_settings(id, host, app);
                }
            }
            Scope::Profiles => {}
        }
        if from != Screen::Settings && self.screen != Screen::Settings {
            self.settings_return = back;
        }
    }
}

/// The menu's width where the control is narrower.
const MENU_W: f32 = 264.0;
