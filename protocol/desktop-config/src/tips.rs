//! The stream tips on this device: the book of streams and answers with the change that can still
//! be undone (`tips.json`), and what surrounds the shared decision (`rubylight_native_api::advice`):
//! where a stream ran, what the settings offer, and one PC's setting changed and put back.
//!
//! A tip is written into the PC's own settings only. The main settings, profiles and games keep
//! theirs, and no other PC changes.

use rubylight_native_api::advice::{
    Answer, Book, Change, Codec, Finding, Here, Link, Pacing, Place, Record, mark,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{CodecPreference, FramePacing, HostRecord, Overrides, Settings};
use crate::network_types::Network;

/// The settings a tip changes, and those that decide what a stream shows with them. A change of
/// any of them by hand silences the tips until a stream ran with it.
const KEYS: &[&str] = &[
    "codec",
    "bitrate_kbps",
    "lower_bitrate",
    "adaptive_quality",
    "fps",
    "width",
    "height",
    "native_scale",
    "hdr",
    "frame_pacing",
    "vrr",
    "vsync",
    "fractional_vsync",
    "upscaling",
    "decoder",
    "native_decoders",
];

/// A setting of one PC that a tip changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Changed {
    /// [`HostRecord::server_id`].
    host: String,
    key: String,
    /// The PC's own value before; `None` when it had none and followed the main settings.
    before: Option<Value>,
    after: Value,
    /// The player has read that it was changed: Home says it no more.
    #[serde(default)]
    closed: bool,
}

/// `tips.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tips {
    book: Book,
    #[serde(skip_serializing_if = "Option::is_none")]
    changed: Option<Changed>,
}

/// Where a stream ran, as the app knows it when it ends.
pub struct Ran<'a> {
    pub record: Record,
    pub decoder: &'a str,
    pub host: &'a HostRecord,
    /// The address the stream used.
    pub address: &'a str,
    pub network: &'a Network,
    /// The display's size and refresh rate.
    pub display: (u32, u32, u32),
    /// The settings in force for the PC, without its games' own.
    pub settings: &'a Settings,
    /// The played game's own settings, if any.
    pub game: Option<&'a Overrides>,
    pub now: u64,
}

fn settings_mark(settings: &Settings) -> String {
    let mut values = Overrides::default();
    values.capture(settings, KEYS);
    let text = serde_json::to_string(&values).unwrap_or_default();
    mark(&["settings", &text])
}

fn peer(host: &HostRecord) -> String {
    mark(&["pc", host.server_id()])
}

/// The network toward `address`: its kind, its name where the system tells it, and the part of the
/// address that names the network. Only its mark is kept.
fn network_mark(network: &Network, address: &str) -> String {
    let address = address.trim_matches(['[', ']']);
    let prefix = match address.parse() {
        Ok(std::net::IpAddr::V4(ip)) => {
            let [a, b, c, _] = ip.octets();
            format!("{a}.{b}.{c}")
        }
        Ok(std::net::IpAddr::V6(ip)) => {
            let [a, b, c, d, ..] = ip.segments();
            format!("{a:x}:{b:x}:{c:x}:{d:x}")
        }
        Err(_) => address.to_ascii_lowercase(),
    };
    let ssid = network.ssid.as_deref().unwrap_or_default();
    mark(&["network", &format!("{:?}", link(network)), ssid, &prefix])
}

fn link(network: &Network) -> Link {
    if network.cellular || network.metered {
        Link::Metered
    } else if network.wifi {
        Link::Wifi
    } else if network.link_mbps > 0 {
        Link::Wired
    } else {
        Link::Unknown
    }
}

/// The setting `change` leads to, as the settings file spells it.
fn target(change: Change) -> Option<(&'static str, Value)> {
    let mut settings = Settings::default();
    let key = match change {
        Change::Codec { to, .. } => {
            settings.codec = match to {
                Codec::H264 => CodecPreference::H264,
                Codec::Hevc => CodecPreference::Hevc,
                Codec::Av1 => CodecPreference::Av1,
                Codec::Pyrowave | Codec::Unknown => return None,
            };
            "codec"
        }
        Change::Bitrate { to, .. } => {
            settings.bitrate_kbps = to;
            "bitrate_kbps"
        }
        Change::FrameRate { to, .. } => {
            settings.fps = to;
            "fps"
        }
        Change::Pacing { to, .. } => {
            settings.frame_pacing = match to {
                Pacing::Latency => FramePacing::Latency,
                Pacing::Balanced => FramePacing::Balanced,
                Pacing::Capped => FramePacing::CapFps,
                Pacing::Smoothest => FramePacing::Smoothness,
                Pacing::Other => return None,
            };
            "frame_pacing"
        }
        Change::Hdr { to, .. } => {
            settings.hdr = to;
            "hdr"
        }
        Change::Router => return None,
    };
    let mut one = Overrides::default();
    one.capture(&settings, &[key]);
    Some((key, one.value(key)?.clone()))
}

/// Sets or clears one of the PC's own values.
fn write(host: &mut HostRecord, key: &str, value: Option<Value>) {
    let mut own = host.settings.take().unwrap_or_default();
    own.set(key, value);
    host.settings = (!own.is_empty()).then_some(own);
}

fn own_value<'a>(host: &'a HostRecord, key: &str) -> Option<&'a Value> {
    host.settings.as_ref()?.value(key)
}

/// The bits of a PC's `ServerCodecModeSupport` for plain HEVC and AV1 (`nightjar_core::sdp`).
pub const HEVC_MODE: u32 = 0x0000_0100;
pub const AV1_MODE: u32 = 0x0001_0000;

/// The codecs a PC encodes. Every one encodes H.264.
pub fn codecs(modes: u32) -> Vec<Codec> {
    [
        (Codec::H264, true),
        (Codec::Hevc, modes & HEVC_MODE != 0),
        (Codec::Av1, modes & AV1_MODE != 0),
    ]
    .into_iter()
    .filter_map(|(codec, has)| has.then_some(codec))
    .collect()
}

/// What the settings and the PC offer for the tips. `codecs` are the ones the PC encodes.
pub fn here(
    settings: &Settings,
    codecs: &[Codec],
    display: (u32, u32, u32),
    automatic: bool,
) -> Here {
    let (width, height, hz) = display;
    Here {
        settings: settings_mark(settings),
        codecs: codecs.to_vec(),
        frame_rates: [60, 72, 90, 120, 144, 165, 240]
            .into_iter()
            .filter(|&rate| hz == 0 || rate <= hz)
            .collect(),
        pacings: if settings.vrr {
            Vec::new()
        } else {
            vec![Pacing::Latency, Pacing::Balanced, Pacing::Smoothest]
        },
        usual_kbps: nightjar_policy::bitrate::default_kbps(
            if settings.width == 0 {
                width
            } else {
                settings.width
            },
            if settings.height == 0 {
                height
            } else {
                settings.height
            },
            if settings.fps == 0 { hz } else { settings.fps },
        ),
        automatic_bitrate: automatic,
    }
}

impl Tips {
    /// The saved tips; damaged ones, or those of another version, are empty.
    pub fn read(text: &str) -> Self {
        let mut changed = None;
        let book = Book::read(text, |text| {
            let tips: Self = serde_json::from_str(text).ok()?;
            changed = tips.changed;
            Some(tips.book)
        });
        Self { book, changed }
    }

    /// Adds an ended stream.
    pub fn add(&mut self, ran: Ran<'_>) {
        let (width, height, hz) = ran.display;
        let record = Record {
            ended: ran.now,
            place: Place {
                peer: peer(ran.host),
                network: network_mark(ran.network, ran.address),
                screen: mark(&["screen", &format!("{width}x{height}@{hz}")]),
                decoder: mark(&["decoder", ran.decoder]),
                system: String::new(),
                link: link(ran.network),
            },
            settings: settings_mark(ran.settings),
            own_settings: ran.record.own_settings || ran.game.is_some_and(|own| own.has(KEYS)),
            ..ran.record
        };
        self.book.add(record, ran.now);
        // Judged, or changed by hand: there is nothing left to take back.
        if self.book.checking().is_none() {
            self.changed = None;
        }
    }

    /// Whether a tip would be about `host`: the newest stream that counts came from it, or a change
    /// made for it is being checked.
    pub fn about(&self, host: &HostRecord) -> bool {
        let place = match self.book.checking() {
            Some((place, _)) => Some(place),
            None => self.book.newest().map(|record| &record.place),
        };
        place.is_some_and(|place| place.peer == peer(host))
    }

    /// When a tip was last on the screen, in Unix seconds; 0 for never.
    pub fn last_shown(&self) -> u64 {
        self.book.last_shown()
    }

    pub fn peek(&self, here: &Here, now: u64) -> Option<Finding> {
        self.book.peek(here, now)
    }

    /// The tip is on the screen: counts the day.
    pub fn show(&mut self, here: &Here, now: u64) -> Option<Finding> {
        self.book.show(here, now)
    }

    /// The change made on a tip for `host`, while it can be undone.
    pub fn undoable(&self, host: &HostRecord) -> Option<Change> {
        let changed = self.changed.as_ref()?;
        let (place, change) = self.book.checking()?;
        (changed.host == host.server_id()
            && place.peer == peer(host)
            && own_value(host, &changed.key) == Some(&changed.after))
        .then_some(change)
    }

    /// [`Self::undoable`], until the player closed it.
    pub fn just_changed(&self, host: &HostRecord) -> Option<Change> {
        let open = self.changed.as_ref().is_some_and(|changed| !changed.closed);
        open.then(|| self.undoable(host)).flatten()
    }

    /// The player has read what was changed. The check goes on.
    pub fn close(&mut self) {
        if let Some(changed) = &mut self.changed {
            changed.closed = true;
        }
    }

    /// The player's answer to `finding`. True when `host`'s settings changed and need saving.
    pub fn answer(
        &mut self,
        finding: &Finding,
        answer: Answer,
        host: &mut HostRecord,
        now: u64,
    ) -> bool {
        // Nothing to write, nothing to accept.
        let target = match answer {
            Answer::Accept => match target(finding.change) {
                Some(target) if peer(host) == finding.place.peer => Some(target),
                _ => return false,
            },
            Answer::NotNow | Answer::Never => None,
        };
        if !self.book.answer(&finding.id, answer, now) {
            return false;
        }
        let taken = self.changed.take();
        let Some((key, value)) = target else {
            return false;
        };
        if finding.missed
            && let Some(taken) = taken
            && self.put_back(taken, host)
        {
            return true;
        }
        let before = own_value(host, key).cloned();
        write(host, key, Some(value.clone()));
        if !finding.missed {
            self.changed = Some(Changed {
                host: host.server_id().to_owned(),
                key: key.to_owned(),
                before,
                after: value,
                closed: false,
            });
        }
        true
    }

    /// Takes the last change back. True when `host`'s settings changed and need saving; false when
    /// the player has set something else since, which stays.
    pub fn undo(&mut self, host: &mut HostRecord, now: u64) -> bool {
        if self.undoable(host).is_none() {
            return false;
        }
        self.book.undo(now);
        self.changed
            .take()
            .is_some_and(|changed| self.put_back(changed, host))
    }

    fn put_back(&self, changed: Changed, host: &mut HostRecord) -> bool {
        if changed.host != host.server_id() || own_value(host, &changed.key) != Some(&changed.after)
        {
            return false;
        }
        write(host, &changed.key, changed.before);
        true
    }
}

#[cfg(test)]
mod tests;
