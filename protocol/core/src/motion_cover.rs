//! Motion cover (`0x5559`): how the picture moved, so that a client can keep its last whole
//! picture moving while the next ones are missing.
//!
//! The host measures one camera move for each picture (a homography, [`Move`]) and sends the
//! last few with every frame it tags. A client that lost pictures composes the moves from the
//! picture it holds to the one that should be on its screen, and draws the held one there.
//! 16 bytes a picture do what a picture of the same few bytes cannot: the client already has
//! the detail.
//!
//! Frame, little-endian: version u8 ([`VERSION`]), kind u8, then by kind:
//!
//! - Request (1, client to host, reliable): flags u8 (bit 0: on), reserved u8. 4 bytes.
//! - Moves (2, host to client, unreliable): count u8 (at most [`MAX_STEPS`]), skip u8, the number
//!   of the video frame it goes out with u32, then `count` steps of 17 bytes, newest first: kind
//!   u8 ([`Step`]) and eight i16 in [`UNIT`]s (0 for a step without a move). The first step leads
//!   to frame `number - skip` from the one before it, the next one to the frame before that.
//!
//! Trailing bytes are ignored and an unknown step kind reads as [`Step::Unknown`], so newer
//! peers can add to both. The host lists the id in `a=x-rl-control` only for a stream whose launch
//! asked with [`LAUNCH_PARAMETER`], a client sends the request only when it is listed, and the host
//! sends moves only while it is asked to.

use alloc::vec::Vec;

/// Control-stream message type (`client/protocol/core/src/ids.rs`).
pub const MOTION_COVER_MESSAGE_TYPE: u16 = 0x5559;
/// The serverinfo element of a host that offers it.
pub const SERVERINFO_FIELD: &str = "MotionCoverVersion";
/// Its value: this frame version.
pub const SERVERINFO_VERSION: u8 = 1;
/// The `/launch` and `/resume` parameter that asks for it (`rlMotionCover=1`): only such a stream
/// lists the id.
pub const LAUNCH_PARAMETER: &str = "rlMotionCover";
/// The frame version this crate reads and writes.
pub const VERSION: u8 = 1;
/// Size of a v1 request.
pub const REQUEST_BYTES: usize = 4;
/// Size of a v1 moves message without its steps.
pub const HEADER_BYTES: usize = 8;
const STEP_BYTES: usize = 17;
/// The most steps one message carries: a message that arrives fills the gap of the ones lost
/// before it.
pub const MAX_STEPS: usize = 6;
/// The most frames the first step may lie behind the frame a message goes out with.
pub const MAX_SKIP: u8 = 8;
/// What one unit of a sent coefficient is worth.
pub const UNIT: f32 = 1.0 / 65_536.0;

const REQUEST: u8 = 1;
const MOVES: u8 = 2;
/// The largest a coefficient may differ from the picture standing still.
const MAX_CHANGE: f32 = 32_767.0 * UNIT;
/// The least depth a point of the picture may get ([`Move::is_sane`]).
const MIN_DEPTH: f32 = 0.25;

/// Whether a launch asked for it: exactly `1`.
pub fn requested(value: Option<&str>) -> bool {
    value == Some("1")
}

/// Where the points of one picture lay in an earlier one: a camera's move over a still scene.
///
/// A point is `[x, y]` in fractions of the picture from its centre, -0.5 to 0.5. It lay at
/// `[a x + b y + c, d x + e y + f] / (1 + g x + h y)`, the coefficients in this order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move(pub [f32; 8]);

impl Default for Move {
    fn default() -> Self {
        Self::STILL
    }
}

impl Move {
    /// The picture stands still.
    pub const STILL: Self = Self([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);

    /// Where the point `p` lay in the earlier picture.
    pub fn apply(&self, p: [f32; 2]) -> [f32; 2] {
        let [a, b, c, d, e, f, g, h] = self.0;
        let depth = (1.0 + g * p[0] + h * p[1]).max(MIN_DEPTH);
        [
            (a * p[0] + b * p[1] + c) / depth,
            (d * p[0] + e * p[1] + f) / depth,
        ]
    }

    /// This move and then `earlier`, which leads from the picture this one ends at to one
    /// before it. `None` when the two no longer make a move a picture can take.
    pub fn then(&self, earlier: &Self) -> Option<Self> {
        let row = |m: &[f32; 8], i: usize| match i {
            2 => [m[6], m[7], 1.0],
            _ => [m[3 * i], m[3 * i + 1], m[3 * i + 2]],
        };
        let (first, second) = (&self.0, &earlier.0);
        let cell = |i: usize, j: usize| {
            let left = row(second, i);
            left[0] * row(first, 0)[j] + left[1] * row(first, 1)[j] + left[2] * row(first, 2)[j]
        };
        let scale = cell(2, 2);
        if scale.is_nan() || scale < MIN_DEPTH {
            return None;
        }
        let mut out = [0.0; 8];
        for (at, value) in out.iter_mut().enumerate() {
            *value = cell(at / 3, at % 3) / scale;
        }
        Some(Self(out)).filter(Self::is_sane)
    }

    /// This share of the move: a half for the picture midway.
    pub fn scaled(&self, share: f32) -> Self {
        let mut out = self.0;
        for (value, still) in out.iter_mut().zip(Self::STILL.0) {
            *value = still + (*value - still) * share;
        }
        Self(out)
    }

    /// The move midway between this one and `other`.
    pub fn mean(&self, other: &Self) -> Self {
        let mut out = self.0;
        for (value, other) in out.iter_mut().zip(other.0) {
            *value = (*value + other) * 0.5;
        }
        Self(out)
    }

    /// Whether every coefficient is within what the wire carries and no point of the picture
    /// comes near the camera's plane.
    pub fn is_sane(&self) -> bool {
        let within = self
            .0
            .iter()
            .zip(Self::STILL.0)
            .all(|(value, still)| (value - still).abs() <= MAX_CHANGE);
        within && 1.0 - (self.0[6].abs() + self.0[7].abs()) * 0.5 >= MIN_DEPTH
    }

    fn encode(&self, out: &mut Vec<u8>) {
        for (value, still) in self.0.iter().zip(Self::STILL.0) {
            let units = (value - still) / UNIT;
            let rounded = units + if units < 0.0 { -0.5 } else { 0.5 };
            out.extend_from_slice(&(rounded as i16).to_le_bytes());
        }
    }

    fn decode(bytes: &[u8]) -> Self {
        let mut out = Self::STILL;
        for (value, units) in out.0.iter_mut().zip(bytes.as_chunks::<2>().0) {
            *value += f32::from(i16::from_le_bytes(*units)) * UNIT;
        }
        out
    }
}

/// How a picture follows from the one before it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Step {
    /// Not measured, or not yet.
    #[default]
    Unknown,
    /// The same picture, or one no camera move explains: it is best left where it is.
    Still,
    Moved(Move),
    /// Another scene: nothing of the picture before belongs in it.
    Cut,
}

/// A client's request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub enabled: bool,
}

impl Request {
    pub fn encode(&self) -> [u8; REQUEST_BYTES] {
        [VERSION, REQUEST, u8::from(self.enabled), 0]
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        match data {
            [VERSION, REQUEST, flags, _, ..] => Some(Self {
                enabled: flags & 1 != 0,
            }),
            _ => None,
        }
    }
}

/// The host's moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Moves {
    /// The video frame the message goes out with.
    pub frame: u32,
    /// How many frames before it the first step leads to.
    pub skip: u8,
    /// How each frame follows from the one before it, newest first.
    pub steps: Vec<Step>,
}

impl Moves {
    /// The wire form, or `None` for more than [`MAX_STEPS`], a skip over [`MAX_SKIP`] or a move
    /// that is not sane.
    pub fn encode(&self) -> Option<Vec<u8>> {
        if self.steps.len() > MAX_STEPS || self.skip > MAX_SKIP {
            return None;
        }
        let mut out = Vec::with_capacity(HEADER_BYTES + self.steps.len() * STEP_BYTES);
        out.extend_from_slice(&[VERSION, MOVES, self.steps.len() as u8, self.skip]);
        out.extend_from_slice(&self.frame.to_le_bytes());
        for step in &self.steps {
            let (kind, by) = match step {
                Step::Unknown => (0, Move::STILL),
                Step::Still => (1, Move::STILL),
                Step::Moved(by) if by.is_sane() => (2, *by),
                Step::Moved(_) => return None,
                Step::Cut => (3, Move::STILL),
            };
            out.push(kind);
            by.encode(&mut out);
        }
        Some(out)
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        let (header, steps) = data.split_at_checked(HEADER_BYTES)?;
        let (count, skip) = (usize::from(header[2]), header[3]);
        if header[..2] != [VERSION, MOVES] || count > MAX_STEPS || skip > MAX_SKIP {
            return None;
        }
        let steps = steps
            .get(..count * STEP_BYTES)?
            .as_chunks::<STEP_BYTES>()
            .0
            .iter()
            .map(|step| match step[0] {
                1 => Some(Step::Still),
                2 => Some(Move::decode(&step[1..]))
                    .filter(Move::is_sane)
                    .map(Step::Moved),
                3 => Some(Step::Cut),
                _ => Some(Step::Unknown),
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            frame: u32::from_le_bytes([header[4], header[5], header[6], header[7]]),
            skip,
            steps,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const TURN: Move = Move([1.002, 0.001, 0.031, -0.001, 1.001, -0.004, 0.06, -0.01]);

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 2e-4 && (a[1] - b[1]).abs() < 2e-4
    }

    #[test]
    fn a_request_is_four_bytes_and_ignores_what_follows() {
        for enabled in [false, true] {
            let wire = Request { enabled }.encode();
            assert_eq!(wire, [1, 1, u8::from(enabled), 0]);
            assert_eq!(Request::decode(&wire), Some(Request { enabled }));
        }
        assert_eq!(
            Request::decode(&[1, 1, 0xFF, 9, 9, 9]),
            Some(Request { enabled: true })
        );
        for refused in [&[][..], &[1, 1, 1], &[2, 1, 1, 0], &[1, 2, 1, 0]] {
            assert_eq!(Request::decode(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn a_launch_asks_with_exactly_one() {
        assert!(requested(Some("1")));
        for other in [None, Some(""), Some("0"), Some("true"), Some("11")] {
            assert!(!requested(other), "{other:?}");
        }
    }

    #[test]
    fn moves_keep_their_layout() {
        let moves = Moves {
            frame: 0x0102_0304,
            skip: 1,
            steps: vec![Step::Moved(Move([
                1.0 + UNIT,
                0.0,
                -UNIT,
                0.0,
                1.0,
                0.25,
                0.0,
                0.0,
            ]))],
        };
        let wire = moves.encode().unwrap();
        assert_eq!(
            wire,
            [
                1, 2, 1, 1, 4, 3, 2, 1, 2, 1, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0x40, 0, 0, 0, 0
            ]
        );
        assert_eq!(Moves::decode(&wire), Some(moves));
    }

    #[test]
    fn every_step_survives_the_wire() {
        let moves = Moves {
            frame: u32::MAX,
            skip: MAX_SKIP,
            steps: vec![
                Step::Unknown,
                Step::Still,
                Step::Cut,
                Step::Moved(TURN),
                Step::Moved(Move::STILL),
            ],
        };
        let mut wire = moves.encode().unwrap();
        wire.extend_from_slice(&[7, 7]);
        let back = Moves::decode(&wire).unwrap();
        assert_eq!((back.frame, back.skip), (moves.frame, moves.skip));
        assert_eq!(back.steps[..3], moves.steps[..3]);
        let Step::Moved(turn) = back.steps[3] else {
            panic!("{back:?}");
        };
        for (sent, came) in TURN.0.iter().zip(turn.0) {
            assert!((sent - came).abs() <= UNIT);
        }
        // A kind from a later version is a step this one does not know.
        wire[HEADER_BYTES] = 9;
        assert_eq!(Moves::decode(&wire).unwrap().steps[0], Step::Unknown);
    }

    #[test]
    fn malformed_moves_are_refused() {
        let good = Moves {
            frame: 9,
            skip: 0,
            steps: vec![Step::Moved(TURN); 2],
        }
        .encode()
        .unwrap();
        assert!(Moves::decode(&good).is_some());
        for length in 0..good.len() {
            assert_eq!(Moves::decode(&good[..length]), None, "{length}");
        }
        for (at, value) in [(0, 2), (1, 1), (2, MAX_STEPS as u8 + 1), (3, MAX_SKIP + 1)] {
            let mut bad = good.clone();
            bad[at] = value;
            assert_eq!(Moves::decode(&bad), None, "byte {at}");
        }
        // Two perspective terms that put a corner behind the camera.
        let mut bad = good.clone();
        let terms = HEADER_BYTES + 1 + 12;
        bad[terms..terms + 4].copy_from_slice(&[0xFF, 0x7F, 0xFF, 0x7F]);
        assert!(
            Moves::decode(&bad).is_some(),
            "half and half is still in front"
        );
        assert!(!Move([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.8, 0.8]).is_sane());
        assert!(!Move([f32::NAN, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]).is_sane());
        let wild = Step::Moved(Move([1.0, 0.0, 0.7, 0.0, 1.0, 0.0, 0.0, 0.0]));
        for moves in [
            Moves {
                frame: 1,
                skip: 0,
                steps: vec![wild],
            },
            Moves {
                frame: 1,
                skip: 0,
                steps: vec![Step::Still; MAX_STEPS + 1],
            },
            Moves {
                frame: 1,
                skip: MAX_SKIP + 1,
                steps: vec![],
            },
        ] {
            assert_eq!(moves.encode(), None);
        }
    }

    #[test]
    fn composed_moves_lead_where_one_after_the_other_does() {
        let earlier = Move([0.99, -0.002, -0.02, 0.003, 0.995, 0.01, -0.03, 0.02]);
        let both = TURN.then(&earlier).unwrap();
        for p in [[0.0, 0.0], [0.5, 0.5], [-0.5, 0.3], [0.2, -0.5]] {
            assert!(near(both.apply(p), earlier.apply(TURN.apply(p))), "{p:?}");
        }
        assert_eq!(TURN.then(&Move::STILL), Some(TURN));
        assert_eq!(Move::STILL.then(&TURN), Some(TURN));
        // Turning on and on leaves the picture, and says so.
        let mut far = Some(Move::STILL);
        for _ in 0..40 {
            far = far.and_then(|m| m.then(&TURN));
        }
        assert_eq!(far, None);
    }

    #[test]
    fn a_share_and_the_mean_lie_between() {
        assert_eq!(TURN.scaled(0.0), Move::STILL);
        assert_eq!(TURN.scaled(1.0), TURN);
        let half = TURN.scaled(0.5);
        for (a, b) in half.0.iter().zip(TURN.mean(&Move::STILL).0) {
            assert!((a - b).abs() < 1e-6);
        }
        let twice = half.then(&half).unwrap();
        for p in [[0.0, 0.0], [0.4, -0.4]] {
            let (a, b) = (twice.apply(p), TURN.apply(p));
            assert!((a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3);
        }
    }
}
