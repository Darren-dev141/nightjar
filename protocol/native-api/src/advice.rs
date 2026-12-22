//! Advice from a device's own streams: which codec, bitrate, frame rate or pacing did better here,
//! as one [`Finding`] with its numbers, and whether a change kept its promise.
//!
//! Host and Nightjar share this. Each keeps a [`Book`] of its own: one [`Record`] per stream (no
//! pictures, names or addresses) and the player's answers. [`Book::peek`] is the whole decision: it
//! reads no clock, file or device. Nothing here changes a setting. The client shows the finding and
//! applies it when the player says so.
//!
//! It never goes back and forth. What a change left behind is not suggested again for
//! [`SETTLED_DAYS`], in either direction, whether it helped or not ([`book`]).
use serde::{Deserialize, Serialize};

pub mod book;
mod compare;
mod find;
mod verdict;
mod words;

pub use book::{Answer, Book};
pub use words::{Arg, English, ROUTER_HINT, Sentence, Template};

/// A stream shorter than this shows too little to count.
pub const MIN_SECONDS: u32 = 5 * 60;
/// Evenings each side of a comparison needs. The streams of one evening share its circumstances
/// (the same game, the same neighbours' Wi-Fi), so an evening counts once, however many they are.
pub const MIN_EVENINGS: usize = 5;
/// Evenings after a change before its promise is judged.
pub const CHECK_EVENINGS: usize = 4;
/// How long a change stays settled, in both directions.
pub const SETTLED_DAYS: u64 = 180;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Codec {
    H264,
    Hevc,
    Av1,
    Pyrowave,
    /// A codec of a newer version. Nothing is advised about it.
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pacing {
    /// Lowest latency.
    Latency,
    Balanced,
    /// Balanced with FPS limit.
    Capped,
    /// Smoothest video.
    Smoothest,
    /// Variable refresh rate or a mode of a newer version: no pacing to choose.
    #[default]
    #[serde(other)]
    Other,
}

/// The way to the PC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Wired,
    Wifi,
    /// Mobile data or another connection that costs by volume.
    Metered,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Where a stream ran. Streams are only compared within one place. The marks come from [`mark`],
/// so the book holds no address, network name or serial number.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// The PC; in the PC's own book, the device.
    pub peer: String,
    pub network: String,
    pub screen: String,
    /// The system version, where an update brings other decoders: it starts over.
    pub system: String,
    /// The decoder that ran. Each codec has its own, so it only has to stay the same among the
    /// streams with one value, not between the two sides.
    pub decoder: String,
    pub link: Link,
}

impl Place {
    /// Whether streams of the two can be compared: all but the decoder is the same.
    pub fn matches(&self, other: &Self) -> bool {
        self.peer == other.peer
            && self.network == other.network
            && self.screen == other.screen
            && self.system == other.system
            && self.link == other.link
    }
}

/// A short stable mark for `parts` (64-bit FNV-1a): equal parts, equal mark. It keeps names out of
/// the file; it is no secret.
pub fn mark(parts: &[&str]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for part in parts {
        for byte in part.bytes().chain([0xff]) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

/// What a stream ran with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub hdr: bool,
    /// The bitrate that was set, not what an automatic made of it.
    pub bitrate_kbps: u32,
    pub pacing: Pacing,
}

impl Setup {
    /// The time a picture lasts, or `None` without a frame rate.
    pub fn frame_ms(&self) -> Option<f32> {
        (self.fps > 0).then(|| 1000. / self.fps as f32)
    }
}

/// Up to where [`Record::shown_ms`] was measured. The two are never compared with each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShownAt {
    /// The app handed the picture to the system.
    #[default]
    HandOff,
    /// The system reported it on the screen.
    Screen,
}

/// One stream in numbers. What was not measured is `None`, and supports no finding.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// When it ended, in Unix seconds.
    pub ended: u64,
    pub seconds: u32,
    pub place: Place,
    pub setup: Setup,
    /// A mark of the settings in force for this PC when the stream started.
    pub settings: String,
    /// The game has settings of its own, or most of the stream ran with something the player set
    /// for that evening only: it does not show what this PC's settings do.
    pub own_settings: bool,
    /// The stream's usual time from the complete picture's arrival to [`ShownAt`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shown_ms: Option<f32>,
    pub shown_at: ShownAt,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decode_ms: Option<f32>,
    /// Seconds with a moving picture in which pictures were missing on the screen, per thousand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uneven: Option<u16>,
    /// Seconds in which a picture was lost on the way, per thousand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lossy: Option<u16>,
    /// How fast large pictures arrived in seconds without loss: three quarters came faster.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_kbps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heat: Option<Heat>,
    /// The Wi-Fi router left its channel again and again, once in so many milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub router_scan_ms: Option<u32>,
}

/// What the device's temperature did. Absent on a device that does not report it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Heat {
    /// Seconds until the device was hot, if it got hot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hot_after: Option<u32>,
}

/// One setting's change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "setting", rename_all = "snake_case")]
pub enum Change {
    Codec {
        from: Codec,
        to: Codec,
    },
    /// In kbps.
    Bitrate {
        from: u32,
        to: u32,
    },
    FrameRate {
        from: u32,
        to: u32,
    },
    Pacing {
        from: Pacing,
        to: Pacing,
    },
    Hdr {
        from: bool,
        to: bool,
    },
    /// Nothing Nightjar can set: the router's own channel setting.
    Router,
}

impl Change {
    pub fn back(self) -> Self {
        match self {
            Self::Codec { from, to } => Self::Codec { from: to, to: from },
            Self::Bitrate { from, to } => Self::Bitrate { from: to, to: from },
            Self::FrameRate { from, to } => Self::FrameRate { from: to, to: from },
            Self::Pacing { from, to } => Self::Pacing { from: to, to: from },
            Self::Hdr { from, to } => Self::Hdr { from: to, to: from },
            Self::Router => Self::Router,
        }
    }

    /// `setup` with the new value.
    pub fn applied(self, mut setup: Setup) -> Setup {
        match self {
            Self::Codec { to, .. } => setup.codec = to,
            Self::Bitrate { to, .. } => setup.bitrate_kbps = to,
            Self::FrameRate { to, .. } => setup.fps = to,
            Self::Pacing { to, .. } => setup.pacing = to,
            Self::Hdr { to, .. } => setup.hdr = to,
            Self::Router => {}
        }
        setup
    }

    /// Whether `setup` runs with the new value rather than the old one; `None` for neither.
    pub fn taken(self, setup: &Setup) -> Option<bool> {
        fn pick<T: PartialEq>(value: T, from: T, to: T) -> Option<bool> {
            (value == to)
                .then_some(true)
                .or((value == from).then_some(false))
        }
        match self {
            Self::Codec { from, to } => pick(setup.codec, from, to),
            Self::FrameRate { from, to } => pick(setup.fps, from, to),
            Self::Pacing { from, to } => pick(setup.pacing, from, to),
            Self::Hdr { from, to } => pick(setup.hdr, from, to),
            Self::Router => None,
            Self::Bitrate { from, to } => {
                let near = |rate| compare::same_bitrate(setup.bitrate_kbps, rate);
                match (near(from), near(to)) {
                    (true, true) => {
                        Some(setup.bitrate_kbps.abs_diff(to) < setup.bitrate_kbps.abs_diff(from))
                    }
                    (false, false) => None,
                    (_, to) => Some(to),
                }
            }
        }
    }
}

/// What speaks for the change, the most urgent first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The Wi-Fi router keeps leaving its channel, and the picture stalls. A hint without a
    /// setting: only the router can stop it.
    Router,
    /// Pictures are lost on the way at this bitrate.
    Loss,
    /// The decoder needs longer than a picture lasts.
    Decoder,
    /// The device gets hot.
    Heat,
    /// Fewer seconds with missing pictures.
    Steadier,
    /// Pictures are shown sooner.
    Sooner,
    /// The network carries more than is used.
    Room,
}

/// One side of a finding: the streams with one value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Side {
    pub streams: u32,
    pub minutes: u32,
    /// The usual stream's value of each measurement, as in [`Record`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shown_ms: Option<f32>,
    pub shown_at: ShownAt,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decode_ms: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uneven: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lossy: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_kbps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub router_scan_ms: Option<u32>,
    /// Streams that had the finding's problem: lost pictures, a slow decoder, heat or the router.
    pub troubled: u32,
    /// Minutes until the device was hot, in the streams that got hot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hot_after_minutes: Option<u32>,
}

/// One thing worth telling the player, with the numbers it rests on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// Stable while the finding stands; an answer names it.
    pub id: String,
    pub kind: Kind,
    /// The change was made and did not keep its promise: `change` is the way back.
    #[serde(default)]
    pub missed: bool,
    pub change: Change,
    /// What the streams of the `now` side ran with.
    pub setup: Setup,
    pub place: Place,
    /// The streams with the value in use.
    pub now: Side,
    /// The streams with the suggested value; without them the change is a try.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<Side>,
    /// What the change is expected to bring, or brought when `missed`: milliseconds sooner
    /// ([`Kind::Sooner`]) or fewer uneven seconds per thousand ([`Kind::Steadier`]). 0 for others.
    pub gain: f32,
}

/// What can be suggested here, as the client knows it for the PC of the last stream.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Here {
    /// [`Record::settings`] as the settings are now. After any change by hand nothing is said
    /// until a stream ran with it.
    pub settings: String,
    /// What both the device and the PC can do.
    pub codecs: Vec<Codec>,
    pub frame_rates: Vec<u32>,
    /// The refresh rates the screen can be switched to. Without [`Self::vrr`] only frame rates that
    /// fit one of them evenly are suggested, so none at all when nothing is known.
    pub screen_hz: Vec<u32>,
    /// The screen follows the stream's frame rate.
    pub vrr: bool,
    pub pacings: Vec<Pacing>,
    /// The bitrate the app picks by itself for the last stream's picture. More than a little above
    /// it is never suggested; 0 suggests no higher bitrate at all.
    pub usual_kbps: u32,
    /// An automatic lowers the bitrate by itself when pictures get lost.
    pub automatic_bitrate: bool,
}

#[cfg(test)]
mod tests;
