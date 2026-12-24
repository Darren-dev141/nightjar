//! The controller mouse's pointer while the PC's cursor is drawn on this device: the stick moves
//! it here at once and it goes to the PC as a position, as the physical mouse does, instead of
//! waiting for the PC to report where a relative move put its cursor. Pure: the caller sends the
//! positions, puts the device's pointer where [`StickPointer::take_moved`] says and tells
//! `cursor_mode::AutomaticMouse` which positions went out; that says when a stick may do so
//! (`stick_may_point`).

use crate::cursor_mode::{ECHO_HISTORY, to_pixels};

/// A position as `send_mouse_position` takes it: the point and the size it is measured in.
pub type SentPosition = (i16, i16, i16, i16);

#[derive(Clone, Debug)]
pub struct StickPointer {
    picture: (u32, u32),
    /// In stream pixels, with the fraction a slow stick adds up.
    at: (f64, f64),
    /// Where it may go, in stream pixels, inclusive: `[left, top, right, bottom]`.
    bounds: [f64; 4],
    /// The last position that went out.
    last: Option<(i16, i16)>,
    /// Positions that went out since [`Self::take_sent`], normalized like the wire.
    sent: Vec<(u16, u16)>,
    /// It moved since [`Self::take_moved`].
    moved: bool,
}

/// The place `at` (normalized like the wire) on a picture of this size, to send.
pub fn position_at(picture: (u32, u32), at: (u16, u16)) -> SentPosition {
    let axis = |at: u16, extent: u32| {
        let extent = extent.clamp(1, 32767);
        (to_pixels(at, extent) as i16, extent as i16)
    };
    let (x, w) = axis(at.0, picture.0);
    let (y, h) = axis(at.1, picture.1);
    (x, y, w, h)
}

fn norm(at: f64, extent: u32) -> u16 {
    let span = f64::from(extent.saturating_sub(1).max(1));
    (at / span * 65535.0).round().clamp(0.0, 65535.0) as u16
}

impl StickPointer {
    /// A pointer at `at` (normalized like the wire) on a picture of this size, at most 32767 each.
    pub fn new(picture: (u32, u32), at: (u16, u16)) -> Self {
        let picture = (picture.0.clamp(1, 32767), picture.1.clamp(1, 32767));
        let mut pointer = Self {
            picture,
            at: (0.0, 0.0),
            bounds: [0.0; 4],
            last: None,
            sent: Vec::new(),
            moved: false,
        };
        pointer.confine(None);
        pointer.place(at);
        pointer
    }

    pub fn picture(&self) -> (u32, u32) {
        self.picture
    }

    /// Something else put the pointer there: the mouse, or the PC moving its cursor itself.
    pub fn place(&mut self, at: (u16, u16)) {
        let span = |n: u16, extent: u32| f64::from(n) / 65535.0 * f64::from(extent - 1);
        self.at = (span(at.0, self.picture.0), span(at.1, self.picture.1));
        self.last = None;
        self.moved = false;
    }

    /// Keeps it inside the PC's clip (normalized, inclusive), or the whole picture.
    pub fn confine(&mut self, clip: Option<[u16; 4]>) {
        let [left, top, right, bottom] = clip.unwrap_or([0, 0, u16::MAX, u16::MAX]);
        let (w, h) = self.picture;
        let edge = |n, extent| to_pixels(n, extent) as f64;
        self.bounds = [edge(left, w), edge(top, h), edge(right, w), edge(bottom, h)];
    }

    /// Moves it by this many stream pixels. The position to send, when it reached another pixel.
    pub fn step(&mut self, dx: f32, dy: f32) -> Option<SentPosition> {
        let [left, top, right, bottom] = self.bounds;
        let to = (
            (self.at.0 + f64::from(dx)).clamp(left, right.max(left)),
            (self.at.1 + f64::from(dy)).clamp(top, bottom.max(top)),
        );
        self.moved |= to != self.at;
        self.at = to;
        let pixel = (to.0.round() as i16, to.1.round() as i16);
        if self.last == Some(pixel) {
            return None;
        }
        Some((
            pixel.0,
            pixel.1,
            self.picture.0 as i16,
            self.picture.1 as i16,
        ))
    }

    /// `position` went out to the PC.
    pub fn note_sent(&mut self, position: SentPosition) {
        self.last = Some((position.0, position.1));
        if self.sent.len() == ECHO_HISTORY {
            self.sent.remove(0);
        }
        self.sent.push((
            norm(f64::from(position.0), self.picture.0),
            norm(f64::from(position.1), self.picture.1),
        ));
    }

    /// The positions that went out since the last call, oldest first.
    pub fn take_sent(&mut self) -> Vec<(u16, u16)> {
        std::mem::take(&mut self.sent)
    }

    /// Where it is, normalized like the wire.
    pub fn at(&self) -> (u16, u16) {
        (
            norm(self.at.0, self.picture.0),
            norm(self.at.1, self.picture.1),
        )
    }

    /// Where the device's pointer goes, when the stick moved it since the last call.
    pub fn take_moved(&mut self) -> Option<(u16, u16)> {
        std::mem::take(&mut self.moved).then(|| self.at())
    }

    pub fn has_moved(&self) -> bool {
        self.moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: (u32, u32) = (3840, 2160);
    const MIDDLE: (u16, u16) = (32768, 32768);

    #[test]
    fn a_slow_stick_adds_up_and_sends_each_pixel_once() {
        let mut pointer = StickPointer::new(PICTURE, (0, 0));
        let mut sent = Vec::new();
        for _ in 0..20 {
            if let Some(position) = pointer.step(0.2, 0.0) {
                pointer.note_sent(position);
                sent.push(position.0);
            }
        }
        assert_eq!(sent, [0, 1, 2, 3, 4]);
        assert_eq!(pointer.take_sent().len(), 5);
        assert!(pointer.take_sent().is_empty());
        // The device's pointer follows the fraction too, once a pass.
        assert_eq!(pointer.take_moved(), Some((68, 0)));
        assert_eq!(pointer.take_moved(), None);
    }

    #[test]
    fn it_stops_at_the_pictures_edge_and_at_the_pcs_clip() {
        let mut pointer = StickPointer::new(PICTURE, MIDDLE);
        assert_eq!(
            pointer.step(9000.0, -9000.0),
            Some((3839, 0, 3840, 2160)),
            "the last pixel"
        );
        assert_eq!(pointer.at(), (65535, 0));
        pointer.confine(Some([0, 0, 32768, 32768]));
        assert_eq!(pointer.step(9000.0, 9000.0), Some((1920, 1080, 3840, 2160)));
        // A clip turned inside out still leaves it somewhere.
        pointer.confine(Some([40000, 40000, 100, 100]));
        assert!(pointer.step(1.0, 1.0).is_some());
        // Against an edge nothing moves and nothing more goes out.
        pointer.confine(None);
        let edge = pointer.step(9000.0, 9000.0).unwrap();
        pointer.note_sent(edge);
        pointer.take_moved();
        assert_eq!(pointer.step(50.0, 50.0), None);
        assert!(!pointer.has_moved());
    }

    #[test]
    fn it_goes_on_from_where_the_mouse_or_the_pc_put_it() {
        let mut pointer = StickPointer::new(PICTURE, (0, 0));
        let position = pointer.step(10.0, 10.0).unwrap();
        pointer.note_sent(position);
        pointer.place(MIDDLE);
        assert_eq!(pointer.take_moved(), None, "it is there already");
        assert_eq!(pointer.step(10.0, 0.0), Some((1930, 1080, 3840, 2160)));
        // What it reports as sent is what the wire says of that position.
        pointer.note_sent((1930, 1080, 3840, 2160));
        assert_eq!(pointer.take_sent()[1], (32947, 32783));
    }

    #[test]
    fn a_picture_without_a_size_does_no_harm() {
        let mut pointer = StickPointer::new((0, 0), MIDDLE);
        assert_eq!(pointer.step(5.0, 5.0), Some((0, 0, 1, 1)));
        assert_eq!(pointer.at(), (0, 0));
    }

    /// The place the host put its cursor, said back to it: the same pixel.
    #[test]
    fn a_place_to_send_is_the_pixel_it_names() {
        for (picture, at, sent) in [
            ((3840, 2160), (0, 65535), (0, 2159, 3840, 2160)),
            ((1920, 1080), (65535, 0), (1919, 0, 1920, 1080)),
            ((1, 1), (400, 400), (0, 0, 1, 1)),
        ] {
            assert_eq!(position_at(picture, at), sent);
        }
        let mut pointer = StickPointer::new((3840, 2160), (12_345, 54_321));
        let there = position_at((3840, 2160), (12_345, 54_321));
        assert_eq!(pointer.step(0.0, 0.0), Some(there));
    }
}
