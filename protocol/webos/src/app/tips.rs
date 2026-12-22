//! Stream tips on the TV (`nightjar_desktop_ui`'s card on Home), as the desktop app has them: each
//! stream leaves its numbers when it ends, Home reads its tip once no stream runs. The TV's decoder
//! says nothing about the time to the screen, so lost pictures are all a tip can be about here.

use nightjar_desktop_config::tips;
use nightjar_desktop_ui::hosts_model::Host;
use nightjar_desktop_ui::network_types::Network;
use nightjar_desktop_ui::ui::{TipAction, TipPc, TipStream};
use nightjar_policy::advice::{Extra, Meter};
use nightjar_policy::http::Feature;
use nightjar_policy::stats::Stats;
use rubylight_native_api::advice::{Codec, Pacing, Setup};

use super::App;
use crate::stream::Running;

const _: () = assert!(
    tips::HEVC_MODE == nightjar_core::sdp::SCM_HEVC
        && tips::AV1_MODE == nightjar_core::sdp::SCM_AV1_MAIN8
);

/// When Home looks for a tip again: after a stream, and as long as it has none, when one more PC
/// answered, whose answer says what it can do.
#[derive(Default)]
pub(super) struct Due {
    pub(super) now: bool,
    answered: usize,
    /// The stream came back from a lost connection with a bitrate the player set in it before:
    /// that one is not the settings'.
    pub(super) temporary_bitrate: bool,
}

fn codec(name: &str) -> Codec {
    match name {
        "H.264" => Codec::H264,
        "HEVC" => Codec::Hevc,
        "AV1" => Codec::Av1,
        _ => Codec::Unknown,
    }
}

/// The Stream Doctor's tick, once a second.
pub(super) fn tick(meter: &mut Meter, running: &Running, stats: &Stats) {
    let setup = Setup {
        codec: codec(running.codec),
        width: running.width,
        height: running.height,
        fps: running.fps,
        hdr: running.media.hdr_asked(),
        // What was set: a lower one the PC chose on its own does not make it another setting.
        bitrate_kbps: running.bitrate_kbps,
        // The TV shows pictures as they come, whatever is set.
        pacing: Pacing::Other,
    };
    meter.tick(stats, &Extra::default(), setup);
}

fn tip_pc(host: &mut Host) -> TipPc<'_> {
    let info = host.info.as_ref();
    TipPc {
        codec_modes: info.map_or(0, |info| info.trusted_codec_mode_support()),
        lowers_bitrate: info.is_some_and(|info| info.capabilities.has(Feature::RuntimeBitrate)),
        name: host.display_name().to_owned(),
        record: &mut host.record,
    }
}

fn about(tips: &tips::Tips, host: &Host) -> bool {
    host.paired() && tips.about(&host.record)
}

impl App<'_> {
    /// The numbers of a stream that is about to end.
    pub(super) fn keep_tip_stream(&mut self, running: &Running) {
        // Whatever Home said was about the streams before this one.
        self.launcher.tip = None;
        let Some(mut record) = std::mem::take(&mut self.overlay.tips).finish() else {
            return;
        };
        record.own_settings |= self.tip_due.temporary_bitrate;
        let (Some(host), Some(address)) = (
            self.id_of(&running.uuid).and_then(|id| self.model.get(id)),
            running.session.remote_address(),
        ) else {
            return;
        };
        let app = self.running_launch.map_or(0, |launch| launch.app);
        let stream = TipStream {
            record,
            decoder: format!("{:?}", crate::ndl::media_path()),
            address: address.ip().to_string(),
            // The TV does not say how it is connected.
            network: Network::default(),
            game: host.record.app_settings(&running.app_uuid, app),
        };
        self.launcher
            .add_tip_stream(&self.store, &host.record, stream);
    }

    /// Reads Home's tip when it is due and no stream runs or starts.
    pub(super) fn tip_step(&mut self) {
        if self.running.is_some() || self.connecting.is_some() {
            return;
        }
        let answered = self.model.list.iter().filter(|h| h.info.is_some()).count();
        let late = answered > self.tip_due.answered && self.launcher.tip.is_none();
        self.tip_due.answered = self.tip_due.answered.max(answered);
        let now = std::mem::take(&mut self.tip_due.now);
        if !now && !late {
            return;
        }
        let tips = self.store.tips();
        let host = self.model.list.iter_mut().find(|host| about(&tips, host));
        let pc = host.map(tip_pc);
        if now {
            self.launcher.refresh_tip(&self.store, &tips, pc);
        } else {
            // Home is on the screen already: its tip waits until it opens again.
            self.launcher.refresh_tip_late(&self.store, &tips, pc);
        }
        self.dirty = true;
    }

    /// The player's answer to the tip.
    pub(super) fn tip_action(&mut self, action: TipAction) {
        let tips = self.store.tips();
        let host = self.model.list.iter_mut().find(|host| about(&tips, host));
        if self
            .launcher
            .tip_action(&self.store, action, host.map(tip_pc))
        {
            self.save_records();
        }
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_codec_the_tv_names_is_known() {
        for (name, expected) in [
            ("H.264", Codec::H264),
            ("HEVC", Codec::Hevc),
            ("AV1", Codec::Av1),
            ("", Codec::Unknown),
        ] {
            assert_eq!(codec(name), expected, "{name}");
        }
    }
}
