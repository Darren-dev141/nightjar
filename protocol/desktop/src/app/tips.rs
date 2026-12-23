//! Stream tips in the app (`ui::home`'s card): each video stream leaves its numbers when it ends,
//! and Home reads its tip on coming back. Never from the second screen, whose process shares this
//! one's files, and never after a stream that failed: its own card says what to do.

use nightjar_desktop_config::tips;
use ui::{TipAction, TipPc, TipStream};

use super::*;

const _: () = assert!(
    tips::HEVC_MODE == nightjar_core::sdp::SCM_HEVC
        && tips::AV1_MODE == nightjar_core::sdp::SCM_AV1_MAIN8
);

fn tip_pc(host: &mut hosts::Host) -> TipPc<'_> {
    let info = host.info.as_ref();
    TipPc {
        codec_modes: info.map_or(0, |info| info.trusted_codec_mode_support()),
        lowers_bitrate: info.is_some_and(|info| {
            info.capabilities
                .has(nightjar_core::http::Feature::RuntimeBitrate)
        }),
        name: host.display_name().to_owned(),
        record: &mut host.record,
    }
}

fn about(tips: &tips::Tips, host: &hosts::Host) -> bool {
    host.paired() && tips.about(&host.record)
}

impl App {
    /// The numbers of a stream that is about to end.
    pub(super) fn keep_tip_stream(&mut self, streaming: &mut Streaming) {
        // Half a screen at a share of a bitrate says nothing about the settings of a stream alone.
        if second_screen::this_process() || streaming.split_view().is_some() {
            return;
        }
        let Some((record, decoder)) = streaming.take_tips_record() else {
            return;
        };
        let (Some(host), Some(address)) = (
            self.hosts.get(streaming.host_id),
            streaming.session.remote_address(),
        ) else {
            return;
        };
        let address = address.ip().to_string();
        let app = streaming.app();
        let stream = TipStream {
            record,
            decoder,
            network: self
                .launcher
                .network
                .toward(crate::network::toward(&address)),
            address,
            game: host.record.app_settings(&app.uuid, app.id),
        };
        self.launcher
            .add_tip_stream(&self.store, &host.record, stream);
    }

    /// Home's tip as it stands now: after a stream and after a settings change.
    pub(crate) fn refresh_tip(&mut self) {
        if second_screen::this_process() {
            return;
        }
        let tips = self.store.tips();
        let host = self.hosts.list.iter_mut().find(|host| about(&tips, host));
        self.launcher
            .refresh_tip(&self.store, &tips, host.map(tip_pc));
    }

    /// The same when nothing asked for it: Home is on the screen, and its tip waits until it opens
    /// again.
    fn refresh_tip_late(&mut self) {
        if second_screen::this_process() {
            return;
        }
        let tips = self.store.tips();
        let host = self.hosts.list.iter_mut().find(|host| about(&tips, host));
        self.launcher
            .refresh_tip_late(&self.store, &tips, host.map(tip_pc));
    }

    /// The start's tip needs its PC's answer, which says what the PC can do: reads the tip again
    /// each time one more PC answered, until there is one.
    pub(super) fn tip_step(&mut self) {
        let answered = self.hosts.list.iter().filter(|h| h.info.is_some()).count();
        if answered <= self.tip_pcs {
            return;
        }
        self.tip_pcs = answered;
        if self.launcher.tip.is_none() {
            self.refresh_tip_late();
        }
    }

    /// The player's answer to the tip.
    pub(super) fn tip_action(&mut self, action: TipAction) {
        let tips = self.store.tips();
        let host = self.hosts.list.iter_mut().find(|host| about(&tips, host));
        if self
            .launcher
            .tip_action(&self.store, action, host.map(tip_pc))
        {
            self.save_hosts();
        }
    }
}
