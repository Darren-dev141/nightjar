//! Browser invitation among the workstation's viewers. Only an explicit reveal draws the code.

use super::rows::{self, Act, Line};
use super::{BrowserAction, WorkAttachmentTag, WorkHostState, WorkIntent, WorkSessionPhase};
use crate::hosts::Host;
use crate::strings::{tr, trf};
use crate::ui::{Icon, widgets::Tone};
use egui::{Id, Ui};
use rubylight_native_api::workstation::BrowserGrant;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// `BrowserGrant` redacts its token from debug output. A projection never outlives its tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    pub attachment: WorkAttachmentTag,
    pub issued: Option<(Arc<BrowserGrant>, Instant)>,
    pub pending: bool,
    pub notice: Option<&'static str>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Panel {
    invite: Option<Invite>,
    expanded: bool,
    reveal_until: Option<Instant>,
    address_notice: Option<&'static str>,
}

impl Panel {
    pub(super) fn collapse(&mut self) {
        self.expanded = false;
        self.reveal_until = None;
        self.address_notice = None;
    }

    pub(super) fn update(&mut self, invite: Option<Invite>) -> bool {
        if self.invite == invite {
            return false;
        }
        if invite.is_none() {
            self.collapse();
        } else if self.invite.as_ref().and_then(|i| i.issued.as_ref())
            != invite.as_ref().and_then(|i| i.issued.as_ref())
        {
            self.reveal_until = None;
        }
        self.invite = invite;
        true
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        pc: &Host,
        work: &WorkHostState,
        intents: &mut Vec<WorkIntent>,
    ) {
        let Some(invite) = self.invite.as_ref().filter(|i| {
            i.attachment.host_id == pc.id
                && i.attachment.generation == work.generation
                && work.phase == WorkSessionPhase::Active
        }) else {
            return;
        };
        let Some(address) =
            nightjar_policy::workstation::browser::address(&pc.record.address, pc.record.http_port)
        else {
            return;
        };
        let now = Instant::now();
        let grant = invite
            .issued
            .as_ref()
            .filter(|(_, deadline)| *deadline > now);
        let label = if let Some((_, deadline)) = grant {
            let remaining = *deadline - now;
            ui.ctx()
                .request_repaint_after(remaining.min(Duration::from_secs(60)));
            let minutes = remaining.as_millis().div_ceil(60_000);
            trf("Browser access · {} min left", &[&minutes])
        } else {
            tr("Invite browser").to_owned()
        };
        let fold = if self.expanded { Icon::Up } else { Icon::Down };
        let panel = [Act::lone(Id::unique("work-browser-panel"), fold, &label)];
        if rows::row(ui, &label, &[], &panel).is_some() {
            self.expanded = !self.expanded;
            self.reveal_until = None;
        }
        if !self.expanded {
            return;
        }
        rows::note_row(
            ui,
            tr(
                "Open this page on a trusted device. A one-use code lets it view your session for up to an hour. Control needs approval on the PC.",
            ),
        );
        let note = self.address_notice.map(Line::facts);
        let copy = [Act::new(
            Id::unique("work-browser-copy-address"),
            tr("Copy address"),
        )];
        if rows::row(ui, address.as_str(), note.as_slice(), &copy).is_some() {
            self.address_notice = Some(
                if (crate::platform_hooks::hooks().copy_text)(address.as_str()) {
                    tr("Address copied.")
                } else {
                    tr("Could not copy the address.")
                },
            );
        }
        if !ui.input(|i| i.focused) || invite.pending {
            self.reveal_until = None;
        }
        let enabled = !invite.pending;
        let mut lines = Vec::new();
        let Some((grant, _)) = grant else {
            lines.extend(invite.notice.map(|message| Line::facts(tr(message))));
            let issue = Act::new(Id::unique("work-browser-issue"), tr("Create code"))
                .icon(Icon::Key)
                .enabled(enabled);
            if rows::row(ui, "", &lines, &[issue]).is_some() {
                intents.push(WorkIntent::Browser(BrowserAction::Issue));
            }
            return;
        };
        let shown_until = self.reveal_until.filter(|until| *until > now);
        if let Some(until) = shown_until {
            ui.ctx().request_repaint_after(until - now);
            lines.push(Line::code(&grant.token));
        }
        lines.extend(invite.notice.map(|message| Line::facts(tr(message))));
        let (eye, reveal) = if shown_until.is_some() {
            (Icon::EyeOff, tr("Hide code"))
        } else {
            (Icon::Eye, tr("Show code"))
        };
        let acts = [
            Act::new(Id::unique("work-browser-copy"), tr("Copy code")).enabled(enabled),
            Act::new(Id::unique("work-browser-reveal"), reveal)
                .icon(eye)
                .enabled(enabled),
            Act::new(Id::unique("work-browser-revoke"), tr("End browser access"))
                .tone(Tone::Danger)
                .enabled(enabled),
        ];
        match rows::row(ui, "", &lines, &acts) {
            Some(0) => intents.push(WorkIntent::Browser(BrowserAction::Copy)),
            Some(1) => {
                self.reveal_until = shown_until.is_none().then(|| now + Duration::from_secs(30));
            }
            Some(_) => {
                self.reveal_until = None;
                intents.push(WorkIntent::Browser(BrowserAction::Revoke));
            }
            None => {}
        }
    }
}
