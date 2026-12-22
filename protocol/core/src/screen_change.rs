//! Screen change (`0x555E`), both ways, reliable and in order: a foldable tells the PC which of
//! its two screens it plays on now, so the PC's virtual display takes that size too.
//!
//! The client names both sizes before the stream starts: the one it launches with is panel A, the
//! other one ([`OTHER_PARAMETER`]) panel B. During the stream it only picks one of the two, once
//! the picture already has the new size. A request never carries a size for Windows to use, and a
//! result never one for the decoder: the picture's size stays with the 0x5532 reconfigure.
//!
//! Every message is [`BYTES`] long, little-endian: version u8 ([`VERSION`]), kind u8, panel u8
//! (0 A, 1 B, 255 none), reason u8 ([`Reason`]), sequence u32 (never 0, never repeated for
//! another request), width u16, height u16. Both sides send it only on a stream whose launch
//! asked with [`LAUNCH_PARAMETER`] and whose host announced the id in `a=x-rl-control`.

use alloc::format;
use alloc::string::String;

/// Control-stream message type (`client/protocol/core/src/ids.rs`).
pub const SCREEN_CHANGE_MESSAGE_TYPE: u16 = 0x555E;
/// The serverinfo element of a host whose virtual display can take a second size.
pub const SERVERINFO_FIELD: &str = "ScreenChangeVersion";
/// Its value: this message version.
pub const SERVERINFO_VERSION: u8 = 1;
/// The `/launch` and `/resume` parameter a client sends, with `1`, to use it.
pub const LAUNCH_PARAMETER: &str = "rlScreenChange";
/// The parameter with the size of the screen that is not in use at the start.
pub const OTHER_PARAMETER: &str = "rlOtherScreen";
/// The message version this crate writes.
pub const VERSION: u8 = 1;
/// Size of every message.
pub const BYTES: usize = 12;
/// The host answers every request within this time, in milliseconds. The longest way: an earlier
/// change goes back first, then this one is tried and goes back too. The host keeps its own
/// limits below it, and a client gives up only after it.
pub const ANSWER_WITHIN_MS: u32 = 20_000;

const SELECT: u8 = 1;
const CANCEL: u8 = 2;
const RESULT: u8 = 3;
const NO_PANEL: u8 = 255;

/// One of the two screens named at the start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Panel {
    /// The screen the stream started on.
    A = 0,
    /// The one named with [`OTHER_PARAMETER`].
    B = 1,
}

impl Panel {
    fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::A),
            1 => Some(Self::B),
            _ => None,
        }
    }
}

/// Why a request ended as it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    /// The PC's display has that screen's size now, or had it already.
    Applied = 0,
    Cancelled = 1,
    /// A later request took its place.
    Superseded = 2,
    /// The display is not this stream's own, or a setting fixes its size.
    Ineligible = 3,
    OwnershipChanged = 4,
    /// The display is being set up or recovered.
    Busy = 5,
    /// The picture does not have the size the client reported.
    VideoMismatch = 6,
    /// Windows does not offer that size at the display's refresh rate.
    UnavailableTiming = 7,
    /// The way back could not be saved, so nothing was changed.
    JournalFailure = 8,
    /// Windows refused the size, or took another one.
    WindowsRefused = 9,
    /// No picture of the new size came in time.
    CaptureTimeout = 10,
    EncoderFailed = 11,
    /// The earlier size could not be confirmed either.
    RollbackUnverified = 12,
    /// HDR, scale or layout changed along with the size.
    Drift = 13,
    /// A reason of a later version. It is a failure.
    Unknown = 255,
}

impl Reason {
    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Applied,
            1 => Self::Cancelled,
            2 => Self::Superseded,
            3 => Self::Ineligible,
            4 => Self::OwnershipChanged,
            5 => Self::Busy,
            6 => Self::VideoMismatch,
            7 => Self::UnavailableTiming,
            8 => Self::JournalFailure,
            9 => Self::WindowsRefused,
            10 => Self::CaptureTimeout,
            11 => Self::EncoderFailed,
            12 => Self::RollbackUnverified,
            13 => Self::Drift,
            _ => Self::Unknown,
        }
    }
}

/// Client to host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// The client plays on `panel` and shows a picture of `width` x `height`. The size is there
    /// to compare with the stream's, never to set on the PC.
    Select {
        sequence: u32,
        panel: Panel,
        width: u16,
        height: u16,
    },
    /// Drops every request with a lower sequence.
    Cancel { sequence: u32 },
}

impl Request {
    pub fn sequence(&self) -> u32 {
        match *self {
            Self::Select { sequence, .. } | Self::Cancel { sequence } => sequence,
        }
    }

    pub fn encode(&self) -> [u8; BYTES] {
        match *self {
            Self::Select {
                sequence,
                panel,
                width,
                height,
            } => message(SELECT, panel as u8, 0, sequence, (width, height)),
            Self::Cancel { sequence } => message(CANCEL, NO_PANEL, 0, sequence, (0, 0)),
        }
    }

    /// Exact in every field: a message with anything else in it is dropped.
    pub fn decode(data: &[u8]) -> Option<Self> {
        let raw = Raw::read(data)?;
        match (raw.kind, raw.reason) {
            (SELECT, 0) if raw.width != 0 && raw.height != 0 => Some(Self::Select {
                sequence: raw.sequence,
                panel: Panel::from_u8(raw.panel)?,
                width: raw.width,
                height: raw.height,
            }),
            (CANCEL, 0) if raw.panel == NO_PANEL && (raw.width, raw.height) == (0, 0) => {
                Some(Self::Cancel {
                    sequence: raw.sequence,
                })
            }
            _ => None,
        }
    }
}

/// Host to client: how request `sequence` ended, and which size the PC's display really has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub sequence: u32,
    pub reason: Reason,
    /// The display's screen and size as read back from Windows, none when that is not known.
    pub display: Option<(Panel, u16, u16)>,
}

impl Outcome {
    pub fn encode(&self) -> [u8; BYTES] {
        let (panel, size) = match self.display {
            Some((panel, width, height)) => (panel as u8, (width, height)),
            None => (NO_PANEL, (0, 0)),
        };
        message(RESULT, panel, self.reason as u8, self.sequence, size)
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        let raw = Raw::read(data)?;
        if raw.kind != RESULT {
            return None;
        }
        let display = match (raw.panel, raw.width, raw.height) {
            (NO_PANEL, 0, 0) => None,
            (_, 0, _) | (_, _, 0) => return None,
            (panel, width, height) => Some((Panel::from_u8(panel)?, width, height)),
        };
        Some(Self {
            sequence: raw.sequence,
            reason: Reason::from_u8(raw.reason),
            display,
        })
    }
}

struct Raw {
    kind: u8,
    panel: u8,
    reason: u8,
    sequence: u32,
    width: u16,
    height: u16,
}

impl Raw {
    fn read(data: &[u8]) -> Option<Self> {
        let data: &[u8; BYTES] = data.try_into().ok()?;
        let sequence = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        (data[0] == VERSION && sequence != 0).then_some(Self {
            kind: data[1],
            panel: data[2],
            reason: data[3],
            sequence,
            width: u16::from_le_bytes([data[8], data[9]]),
            height: u16::from_le_bytes([data[10], data[11]]),
        })
    }
}

fn message(kind: u8, panel: u8, reason: u8, sequence: u32, size: (u16, u16)) -> [u8; BYTES] {
    let mut out = [0; BYTES];
    out[..4].copy_from_slice(&[VERSION, kind, panel, reason]);
    out[4..8].copy_from_slice(&sequence.to_le_bytes());
    out[8..10].copy_from_slice(&size.0.to_le_bytes());
    out[10..].copy_from_slice(&size.1.to_le_bytes());
    out
}

/// Whether two sizes can be one stream's two screens: even, within what a virtual display takes,
/// the same way up and of different shapes.
pub fn fits(first: (u16, u16), other: (u16, u16)) -> bool {
    let valid = |(width, height): (u16, u16)| {
        width.is_multiple_of(2)
            && height.is_multiple_of(2)
            && (320..=7680).contains(&width)
            && (256..=4320).contains(&height)
    };
    let wide = |(width, height): (u16, u16)| width >= height;
    let across = |a: (u16, u16), b: (u16, u16)| u32::from(a.0) * u32::from(b.1);
    valid(first)
        && valid(other)
        && wide(first) == wide(other)
        && across(first, other) != across(other, first)
}

/// The value of [`OTHER_PARAMETER`] for a size.
pub fn format_size((width, height): (u16, u16)) -> String {
    format!("{width}x{height}")
}

/// The size in an [`OTHER_PARAMETER`] value: two decimal numbers with `x` between them and
/// nothing else, none in any other case.
pub fn parse_size(value: &str) -> Option<(u16, u16)> {
    let (width, height) = value.split_once('x')?;
    let number = |text: &str| {
        let plain = !text.starts_with('0') && text.bytes().all(|b| b.is_ascii_digit());
        plain.then(|| text.parse().ok()).flatten()
    };
    Some((number(width)?, number(height)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_have_their_documented_bytes() {
        let select = Request::Select {
            sequence: 1,
            panel: Panel::B,
            width: 2448,
            height: 1848,
        };
        assert_eq!(
            select.encode(),
            [1, 1, 1, 0, 1, 0, 0, 0, 0x90, 0x09, 0x38, 0x07]
        );
        let cancel = Request::Cancel {
            sequence: 0x0102_0304,
        };
        assert_eq!(cancel.encode(), [1, 2, 255, 0, 4, 3, 2, 1, 0, 0, 0, 0]);
        let applied = Outcome {
            sequence: 1,
            reason: Reason::Applied,
            display: Some((Panel::B, 2448, 1848)),
        };
        assert_eq!(
            applied.encode(),
            [1, 3, 1, 0, 1, 0, 0, 0, 0x90, 0x09, 0x38, 0x07]
        );
        let lost = Outcome {
            sequence: 9,
            reason: Reason::RollbackUnverified,
            display: None,
        };
        assert_eq!(lost.encode(), [1, 3, 255, 12, 9, 0, 0, 0, 0, 0, 0, 0]);
        for request in [select, cancel] {
            assert_eq!(Request::decode(&request.encode()), Some(request));
            assert_eq!(Outcome::decode(&request.encode()), None, "a request");
        }
        for outcome in [applied, lost] {
            assert_eq!(Outcome::decode(&outcome.encode()), Some(outcome));
            assert_eq!(Request::decode(&outcome.encode()), None, "a result");
        }
    }

    #[test]
    fn anything_else_is_dropped() {
        let select = [1, 1, 1, 0, 1, 0, 0, 0, 0x90, 0x09, 0x38, 0x07];
        assert!(Request::decode(&select).is_some());
        assert!(Request::decode(&select[..11]).is_none(), "short");
        assert!(
            Request::decode(&[&select[..], &[0]].concat()).is_none(),
            "long"
        );
        for (at, value, what) in [
            (0, 2, "another version"),
            (1, 4, "another kind"),
            (2, 2, "a third screen"),
            (2, 255, "no screen"),
            (3, 1, "a reason"),
            (4, 0, "sequence 0"),
        ] {
            let mut changed = select;
            changed[at] = value;
            assert_eq!(Request::decode(&changed), None, "{what}");
        }
        let mut no_width = select;
        no_width[8..10].fill(0);
        assert_eq!(Request::decode(&no_width), None);
        let cancel = [1, 2, 255, 0, 4, 0, 0, 0, 0, 0, 0, 0];
        assert!(Request::decode(&cancel).is_some());
        for (at, value) in [(2, 0), (3, 1), (8, 1), (11, 1)] {
            let mut changed = cancel;
            changed[at] = value;
            assert_eq!(Request::decode(&changed), None, "byte {at}");
        }
        for (panel, size) in [(255, [1, 0, 1, 0]), (0, [0; 4]), (7, [0, 5, 0, 4])] {
            let mut result = [1, 3, panel, 0, 1, 0, 0, 0, 0, 0, 0, 0];
            result[8..].copy_from_slice(&size);
            assert_eq!(Outcome::decode(&result), None, "screen {panel}");
        }
        // A later host's reason is a failure, not a message to drop.
        let later = [1, 3, 255, 200, 1, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(Outcome::decode(&later).unwrap().reason, Reason::Unknown);
    }

    #[test]
    fn every_reason_survives_the_wire() {
        for value in 0..=13u8 {
            let reason = Reason::from_u8(value);
            assert_ne!(reason, Reason::Unknown, "{value}");
            assert_eq!(reason as u8, value);
        }
    }

    #[test]
    fn sizes_are_plain_numbers_of_two_different_screens() {
        assert_eq!(parse_size("2448x1848"), Some((2448, 1848)));
        assert_eq!(format_size((2448, 1848)), "2448x1848");
        for bad in [
            "",
            "x",
            "2448",
            "2448x",
            "x1848",
            "2448X1848",
            "2448x1848x60",
            "2448x1848 ",
            " 2448x1848",
            "+2448x1848",
            "02448x1848",
            "0x1848",
            "70000x1848",
            "2448\u{d7}1848",
        ] {
            assert_eq!(parse_size(bad), None, "{bad:?}");
        }
        let (cover, inner) = ((1972, 1248), (2448, 1848));
        assert!(fits(cover, inner) && fits(inner, cover));
        assert!(!fits(cover, cover), "the same screen");
        assert!(!fits((1280, 720), (2560, 1440)), "the same shape");
        assert!(!fits((1248, 1972), inner), "turned");
        assert!(!fits(cover, (2447, 1848)), "odd");
        assert!(!fits(cover, (8192, 4096)), "too wide");
        assert!(!fits((318, 256), inner), "too narrow");
    }
}
