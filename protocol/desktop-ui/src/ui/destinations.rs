//! Games and Work: which side of Home or a PC's library shows.
//! The live host projection supplies eligibility. A remembered tab grants no access.

use super::*;
use nightjar_policy::workstation::home::{Destination, resolve};

impl Launcher {
    /// Resolve again on each frame, including the first after a capability or pairing change.
    /// The normal startup, game, search, settings and deep-link routes keep their own screens.
    pub(super) fn destination_pc<'a>(&self, view: &'a View<'_>) -> Option<&'a Host> {
        // A removed PC must never inherit the next PC's workspace or its remembered choice.
        match self.screen {
            Screen::Apps(id) => view.hosts.get(id),
            Screen::Home => match self.work_host {
                Some(id) => view.hosts.get(id),
                None => self.capsule_host(view),
            },
            _ => None,
        }
        .filter(|pc| pc.work_available())
    }

    pub(super) fn sync_destination(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        commands: &mut Vec<Command>,
    ) {
        let pc = self.destination_pc(view);
        let here = matches!(self.screen, Screen::Home | Screen::Apps(_));
        // On another page the bar speaks of the selected PC, and Work leads to that one.
        let offers = if here {
            pc
        } else {
            self.capsule_host(view).filter(|pc| pc.work_available())
        };
        self.work_offer = offers.map(|pc| pc.id);
        let mut works = pc.is_some_and(|pc| pc.record.last_home_work);
        if here
            && let Some(asked) = self.side_asked.take()
            && let Some(pc) = pc
            && asked != works
        {
            commands.push(Command::RememberHome {
                host: pc.id,
                work: asked,
            });
            works = asked;
        }
        let selected = resolve(pc.is_some(), works);
        let next = pc.filter(|_| selected == Destination::Work).map(|h| h.id);
        if self.work_host != next {
            self.workspace_panel.show_bound(ui, None);
            self.work_ui.reset();
            // A picker opened in Work must never change to a game launcher while open.
            if let Some(id) = self.work_host
                && matches!(self.dialog, Dialog::PcSheet { current } if current == id)
            {
                self.close_dialog();
            }
            if matches!(self.screen, Screen::Home | Screen::Apps(_)) {
                // Keep Back's focus when returning from Details to the same PC.
                if self.work_host.is_some() || next.is_none() {
                    self.restore_key = None;
                }
                self.focus_screen = true;
            }
            self.work_host = next;
            self.work_check = None;
        }
        if self.work_host.is_some() {
            self.pending_play = None;
        }
        let ctx = ui.ctx();
        let route = Id::unique((self.screen, self.work_host));
        let key = Id::unique("launcher-route");
        let previous = ctx.data(|d| d.get_temp::<Id>(key));
        let now = ctx.input(|i| i.time);
        if previous != Some(route) {
            ctx.data_mut(|d| {
                d.insert_temp(key, route);
                if previous.is_some() {
                    d.insert_temp(Id::unique("route-arrival"), now);
                }
            });
        }
    }

    /// Home opens on Games or Work next, whatever its PC showed last.
    pub(super) fn ask_side(&mut self, work: bool) {
        self.side_asked = Some(work);
        if work {
            self.work_host = self.work_offer;
        }
    }

    /// Shows a PC's Games or Work, and remembers it for that PC.
    pub(super) fn select_side(
        &mut self,
        ui: &mut Ui,
        host: u64,
        work: bool,
        commands: &mut Vec<Command>,
    ) {
        self.workspace_panel.show_bound(ui, None);
        self.work_ui.reset();
        self.work_host = work.then_some(host);
        self.work_check = None;
        self.pending_play = None;
        self.restore_key = None;
        self.focus_screen = true;
        self.page_to_top = true;
        commands.push(Command::RememberHome { host, work });
        ui.ctx().request_repaint();
    }
}
