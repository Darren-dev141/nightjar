//! The stream tips between the launcher and its files, the same for every app that draws this
//! launcher: a stream's record goes into the book, Home gets its tip, and an answer changes the
//! PC's own settings. The apps give what only they know: the PC and the stream that ended.

use std::time::{SystemTime, UNIX_EPOCH};

use rubylight_native_api::advice::{Answer, Finding, Here, Record};

use super::tip::{TipAction, TipSays, TipView};
use super::*;
use crate::config::{HostRecord, Overrides, QualityMode, Store};
use crate::network_types::Network;
use nightjar_desktop_config::tips::{Ran, Tips, codecs, here};
use nightjar_policy::choices::LowerBitrate;

/// The PC a tip is about, as the app keeps it.
pub struct TipPc<'a> {
    pub record: &'a mut HostRecord,
    pub name: String,
    /// The codecs it encodes: its `ServerCodecModeSupport`, 0 before it answered.
    pub codec_modes: u32,
    /// It lowers the bitrate by itself when pictures are lost.
    pub lowers_bitrate: bool,
}

/// A stream that ended.
pub struct TipStream<'a> {
    pub record: Record,
    pub decoder: String,
    /// The address it came from.
    pub address: String,
    pub network: Network,
    /// The played game's own settings.
    pub game: Option<&'a Overrides>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

fn save(store: &Store, tips: &Tips) {
    if let Err(error) = store.save_tips(tips) {
        eprintln!("nightjar: saving the stream tips failed: {error}");
    }
}

impl Launcher {
    /// The settings in force for `pc`, without its games' own.
    fn tip_settings(&self, pc: &HostRecord) -> Settings {
        let kind = self.network.kind(&self.profiles.home_wifi);
        pc.settings(&self.profiles.settings(&self.settings, kind))
    }

    fn tip_display(&self) -> (u32, u32, u32) {
        let display = self.display;
        (
            display.width,
            display.height,
            display.refresh_hz.round().max(0.0) as u32,
        )
    }

    fn tip_here(&self, pc: &TipPc<'_>) -> Here {
        let settings = self.tip_settings(pc.record);
        let automatic = settings.adaptive_quality != QualityMode::Off
            || match settings.lower_bitrate {
                LowerBitrate::Off => pc.lowers_bitrate,
                LowerBitrate::WhenFramesLost => true,
                LowerBitrate::Keep => false,
            };
        here(
            &settings,
            &codecs(pc.codec_modes),
            self.tip_display(),
            automatic,
        )
    }

    /// Keeps a stream that ended. The caller saves nothing: the tips have a file of their own.
    pub fn add_tip_stream(&self, store: &Store, pc: &HostRecord, stream: TipStream<'_>) {
        if !self.settings.stream_tips {
            return;
        }
        let settings = self.tip_settings(pc);
        let mut tips = store.tips();
        tips.add(Ran {
            record: stream.record,
            decoder: &stream.decoder,
            host: pc,
            address: &stream.address,
            network: &stream.network,
            display: self.tip_display(),
            settings: &settings,
            game: stream.game,
            now: now(),
        });
        save(store, &tips);
    }

    /// Reads what Home has to say on coming back to it. `pc` is the one `tips` are about
    /// ([`Tips::about`]), if it is still there. With the tips off their file goes.
    pub fn refresh_tip(&mut self, store: &Store, tips: &Tips, pc: Option<TipPc<'_>>) {
        if !self.settings.stream_tips {
            self.tip = None;
            if let Err(error) = store.delete_tips() {
                eprintln!("nightjar: deleting the stream tips failed: {error}");
            }
            return;
        }
        let next = pc.and_then(|pc| self.read_tip(tips, &pc));
        self.tip = match self.tip.take() {
            Some(shown) => shown.replaced_by(next),
            None => next,
        };
    }

    /// [`Self::refresh_tip`] when nothing asked for it: a tip that was not there yet waits until
    /// Home opens again.
    pub fn refresh_tip_late(&mut self, store: &Store, tips: &Tips, pc: Option<TipPc<'_>>) {
        let was_there = self.tip.is_some();
        self.refresh_tip(store, tips, pc);
        if let Some(tip) = self.tip.as_mut().filter(|_| !was_there) {
            tip.late = self.screen == Screen::Home;
        }
    }

    fn read_tip(&self, tips: &Tips, pc: &TipPc<'_>) -> Option<TipView> {
        let says = match tips.peek(&self.tip_here(pc), now()) {
            Some(finding) => TipSays::Finding(Box::new(finding)),
            None => TipSays::Done(tips.just_changed(pc.record)?),
        };
        Some(TipView::new(pc.name.clone(), says))
    }

    /// Carries out what the player did with the tip on Home. True when `pc`'s settings changed and
    /// its record needs saving.
    pub fn tip_action(&mut self, store: &Store, action: TipAction, pc: Option<TipPc<'_>>) -> bool {
        let Some(tip) = self.tip.clone() else {
            return false;
        };
        let Some(pc) = pc else {
            // The PC was removed meanwhile: there is nothing left to say about it.
            self.tip = None;
            return false;
        };
        let mut tips = store.tips();
        let (here, now) = (self.tip_here(&pc), now());
        let answered = |tips: &mut Tips, finding: &Finding, answer, pc: &mut HostRecord| {
            // The tip is on the screen; a book saved by another window may not know that yet.
            tips.show(&here, now)
                .is_some_and(|shown| shown.id == finding.id)
                && tips.answer(finding, answer, pc, now)
        };
        let changed = match (action, &tip.says) {
            (TipAction::Seen, TipSays::Finding(_)) => {
                tips.show(&here, now);
                save(store, &tips);
                return false;
            }
            (TipAction::Accept, TipSays::Finding(finding)) => {
                answered(&mut tips, finding, Answer::Accept, pc.record)
            }
            (TipAction::NotNow, TipSays::Finding(finding)) => {
                answered(&mut tips, finding, Answer::NotNow, pc.record)
            }
            (TipAction::Never, TipSays::Finding(finding)) => {
                answered(&mut tips, finding, Answer::Never, pc.record)
            }
            (TipAction::Undo, TipSays::Done(_)) => tips.undo(pc.record, now),
            (TipAction::Close, TipSays::Done(_)) => {
                tips.close();
                false
            }
            _ => return false,
        };
        // Before the PC's record: a change without its undo is worse than an undo without a change,
        // which finds another value and leaves it alone.
        save(store, &tips);
        self.tip = self.read_tip(&tips, &pc);
        changed
    }
}
