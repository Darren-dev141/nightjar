//! A controller's stick beside automatic mouse mode. It sends relative moves until the host's
//! cursor was seen to go along with it (`goes_along`); then the client may move its own cursor
//! with it at once and send positions ([`AutomaticMouse::stick_may_point`]). The first thing that
//! speaks against it, a move of the host's own above all, takes the cursor from the stick again:
//! it costs a fifth of a second of today's pace on a desktop, and saves a game's view a jump.

use super::{AutomaticMouse, Classified, HostState, Mode, near};
use crate::goes_along::GoesAlong;

/// How long what a stick sent may still show in the host's reports: the round trip and a few
/// pictures, with room to spare.
pub const STICK_SETTLES_MS: u64 = 350;

#[derive(Clone, Debug, Default)]
pub(super) struct Stick {
    goes: GoesAlong,
    /// When its last relative move went out.
    moved_ms: u64,
    /// When the last position went out, and whether one did since [`AutomaticMouse::settle_stick`].
    sent_ms: u64,
    sent: bool,
}

impl Stick {
    /// An absolute position went out, the mouse's or its own.
    pub(super) fn note_sent(&mut self) {
        self.sent = true;
        self.goes.interrupted();
    }

    pub(super) fn reported(&mut self, now_ms: u64, at: (f64, f64)) {
        self.goes.reported(now_ms, at);
    }

    pub(super) fn forget(&mut self) {
        self.goes = GoesAlong::default();
    }
}

/// The host moved its cursor itself while a stick moved the client's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostMoved {
    /// Where the client's cursor goes.
    pub to: (u16, u16),
    /// Positions of the stick's are still on their way and would take the host's cursor away from
    /// there again: the client sends this place after them.
    pub send: bool,
}

impl AutomaticMouse {
    /// The host's cursor in stream pixels, while the client can see it.
    pub(super) fn reported_at(&self) -> Option<(f64, f64)> {
        let state = self.state.filter(|_| self.shows_separated())?;
        let axis =
            |at: u16, extent: u32| f64::from(at) / 65535.0 * f64::from(extent.saturating_sub(1));
        Some((
            axis(state.x_norm, self.picture.0),
            axis(state.y_norm, self.picture.1),
        ))
    }

    /// The controller mouse sent the relative move `(dx, dy)` since the last call.
    pub fn note_stick_move(&mut self, now_ms: u64, dx: i32, dy: i32) {
        self.stick.moved_ms = now_ms;
        if let Some(at) = self.reported_at() {
            let by = (f64::from(dx), f64::from(dy));
            self.stick.goes.moved(now_ms, by, at);
        }
    }

    /// The controller mouse is off, or its input is not the stream's.
    pub fn forget_stick(&mut self) {
        self.stick.forget();
    }

    /// Whether a stick moves the pointer of a desktop, as far as the host's reports show, and not
    /// a game's view: its speed then follows the picture's size.
    pub fn stick_moves_desktop(&self, now_ms: u64) -> bool {
        self.stick.goes.seen() && self.shows_separated() && !self.policy.host_wants_relative(now_ms)
    }

    /// Whether a stick may move the client's own cursor and send positions.
    pub fn stick_may_point(&self, now_ms: u64) -> bool {
        self.decision.mode == Mode::Absolute && self.stick_moves_desktop(now_ms)
    }

    /// Once a pass while a stick moves the client's cursor, now at `local`, and before the states
    /// of that pass. Some time after the last position nothing of the stick's is on its way: what
    /// it sent is no echo any more, and the host's cursor has to be where the stick left it.
    pub fn settle_stick(&mut self, now_ms: u64, local: (u16, u16), tolerance: (u16, u16)) {
        if std::mem::take(&mut self.stick.sent) {
            self.stick.sent_ms = now_ms;
        }
        let last = self.stick.sent_ms.max(self.stick.moved_ms);
        if !self.stick_may_point(now_ms) || now_ms.saturating_sub(last) < STICK_SETTLES_MS {
            return;
        }
        self.echoes.clear();
        let there = self.state.map(|state| (state.x_norm, state.y_norm));
        if there.is_some_and(|there| !near(there, local, tolerance)) {
            self.stick.forget();
        }
    }

    /// Variant of [`Self::on_state`] while a stick moves the client's cursor, at `local`: after a
    /// move of the host's own the stick has to earn it again. The positions it sent before stay
    /// known: forgotten, each one's report would look like another move of the host's.
    pub fn on_stick_state(
        &mut self,
        now_ms: u64,
        state: HostState,
        local: (u16, u16),
        tolerance: (u16, u16),
    ) -> Option<HostMoved> {
        let repeated = self.state == Some(state);
        self.state = Some(state);
        self.apply_state();
        let position = (state.x_norm, state.y_norm);
        // Relative moves sent before the stick had the cursor still move the host's.
        let settled = now_ms.saturating_sub(self.stick.moved_ms) >= STICK_SETTLES_MS;
        let mut moved = false;
        if settled && self.shows_separated() {
            // The host tells an unchanged state again only of a cursor that something holds where
            // it is: no echo then, though the stick may have passed there.
            let held = repeated && !near(position, local, tolerance);
            moved = held
                || self.echoes.classify(position, Some(local), tolerance) == Classified::HostMove;
        }
        self.update(now_ms);
        if !moved {
            return None;
        }
        self.stick.forget();
        let follows =
            self.decision.mode == Mode::Absolute && !self.policy.awaiting_relative(now_ms);
        follows.then(|| HostMoved {
            to: position,
            send: self.stick.sent || now_ms.saturating_sub(self.stick.sent_ms) < STICK_SETTLES_MS,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{TOL, automatic, visible};
    use super::*;

    /// A stick pushed to the right at the middle of the picture until the host's cursor was seen
    /// to go along, with the time and where the cursor is then.
    fn pointing() -> (AutomaticMouse, u64, (u16, u16)) {
        let mut m = automatic();
        let mut x = 20_000u16;
        for now in (0..2000u64).step_by(8) {
            if m.stick_may_point(now) {
                return (m, now, (x, 32_768));
            }
            m.note_stick_move(now, 8, 0);
            x += 270;
            let state = visible(x, 32_768);
            m.on_controller_mouse_state(now, state, Some((x - 270, 32_768)), TOL, (10, 10));
        }
        panic!("the cursor went along all the time");
    }

    #[test]
    fn a_stick_may_point_once_the_hosts_cursor_goes_along() {
        let (mut m, now, at) = pointing();
        assert!((100..300).contains(&now), "{now}");
        assert!(m.stick_moves_desktop(now));
        // A game hides it: relative at once, and it has to be seen anew after that.
        let hidden = HostState {
            visible: false,
            ..visible(at.0, at.1)
        };
        m.on_stick_state(now, hidden, at, TOL);
        assert!(!m.stick_may_point(now) && !m.stick_moves_desktop(now));
        m.on_controller_mouse_state(now, visible(at.0, at.1), Some(at), TOL, (10, 10));
        assert!(!m.stick_may_point(now));
        // So it has to when the controller mouse was off, the picture changed or the player
        // locked relative input meanwhile.
        for forget in [
            (|m, _| m.forget_stick()) as fn(&mut AutomaticMouse, u64),
            |m, _| m.set_picture((1280, 720)),
            |m, now| assert!(m.flip_and_lock(now).is_some() && m.flip_and_lock(now).is_some()),
        ] {
            let (mut m, now, _) = pointing();
            forget(&mut m, now);
            assert!(!m.stick_may_point(now));
        }
    }

    /// Relative moves sent just before are still arriving, then the stick's own positions come
    /// back: neither takes the cursor from it.
    #[test]
    fn reports_of_what_the_stick_sent_change_nothing() {
        let (mut m, now, at) = pointing();
        for step in 1..=4u16 {
            let late = visible(at.0 + step * 900, at.1);
            let seen = m.on_stick_state(now + u64::from(step) * 8, late, at, TOL);
            assert_eq!(seen, None);
        }
        let now = now + STICK_SETTLES_MS;
        for step in 1..=9u16 {
            m.note_sent(at.0 + step * 1000, at.1);
        }
        let local = (at.0 + 9000, at.1);
        m.settle_stick(now, local, TOL);
        for step in 3..=9u16 {
            let echo = visible(at.0 + step * 1000, at.1);
            assert_eq!(m.on_stick_state(now, echo, local, TOL), None);
        }
        assert!(m.stick_may_point(now));
        m.settle_stick(now + 2 * STICK_SETTLES_MS, local, TOL);
        assert!(m.stick_may_point(now), "it is where the stick left it");
    }

    /// A held stick's positions are on their way when the host puts its cursor elsewhere. The
    /// client's cursor goes there once and says so after them; their reports do not take it back.
    #[test]
    fn a_host_move_under_a_held_stick_is_followed_once() {
        let (mut m, now, at) = pointing();
        let now = now + STICK_SETTLES_MS;
        for step in 1..=6u16 {
            m.note_sent(at.0 + step * 1000, at.1);
        }
        let local = (at.0 + 6000, at.1);
        let there = (60_000, 5_000);
        let moved = m.on_stick_state(now, visible(there.0, there.1), local, TOL);
        assert_eq!(
            moved,
            Some(HostMoved {
                to: there,
                send: true
            })
        );
        assert!(!m.stick_may_point(now), "the stick has to earn it again");
        m.note_sent(there.0, there.1);
        for x in [3u16, 4, 6].map(|step| at.0 + step * 1000) {
            let late = visible(x, at.1);
            let seen = m.on_controller_mouse_state(now + 20, late, Some(there), TOL, (10, 10));
            assert_eq!(seen, None);
        }
        let back = visible(there.0, there.1);
        let seen = m.on_controller_mouse_state(now + 30, back, Some(there), TOL, (10, 10));
        assert_eq!(seen, None);
        // Its next relative move is followed as ever.
        let next = visible(there.0 + 40, there.1);
        let seen = m.on_controller_mouse_state(now + 40, next, Some(there), TOL, (10, 10));
        assert_eq!(seen, Some((there.0 + 40, there.1)));
        // With the stick at rest nothing is on its way, and nothing goes to the PC.
        let (mut m, now, at) = pointing();
        let moved = m.on_stick_state(now + 5000, visible(100, 100), at, TOL);
        let to = (100, 100);
        assert_eq!(moved, Some(HostMoved { to, send: false }));
    }

    /// The host says an unchanged state again only while something holds its cursor there, so a
    /// place the stick passed is no echo the second time, unless the stick is still there.
    #[test]
    fn a_state_told_again_is_no_echo() {
        let (mut m, now, at) = pointing();
        let now = now + STICK_SETTLES_MS;
        for step in 1..=20u16 {
            m.note_sent(at.0 + step * 20, at.1);
        }
        let there = visible(at.0 + 20, at.1);
        assert_eq!(m.on_stick_state(now, there, (at.0 + 100, at.1), TOL), None);
        assert_eq!(m.on_stick_state(now, there, (at.0 + 100, at.1), TOL), None);
        let local = (at.0 + 400, at.1);
        for step in 1..=20u16 {
            m.note_sent(at.0 + step * 20, at.1);
        }
        let moved = m.on_stick_state(now, there, local, TOL);
        assert_eq!(moved.map(|moved| moved.to), Some((at.0 + 20, at.1)));
        assert!(!m.stick_may_point(now));
    }

    /// Nothing is on its way any more: what the stick sent long ago is no echo, and a cursor that
    /// is not where the stick left it did not go along.
    #[test]
    fn a_stick_at_rest_is_compared_with_the_hosts_cursor() {
        let (mut m, now, at) = pointing();
        let now = now + STICK_SETTLES_MS;
        // To the right and a little back: the report of where it stays is taken for the first
        // position there, and those after it stay unanswered.
        let end = (at.0 + 2000, at.1);
        for step in [1000, 2000, 3000, 2000] {
            m.note_sent(at.0 + step, at.1);
        }
        m.settle_stick(now, end, TOL);
        assert_eq!(
            m.on_stick_state(now + 20, visible(end.0, end.1), end, TOL),
            None
        );
        m.settle_stick(now + STICK_SETTLES_MS - 1, end, TOL);
        assert_eq!(m.echoes.len(), 2, "one may still be on its way");
        m.settle_stick(now + STICK_SETTLES_MS, end, TOL);
        assert!(m.echoes.is_empty() && m.stick_may_point(now));
        // A game puts it where the stick passed before: a move of its own now.
        let back = visible(at.0 + 3000, at.1);
        assert!(m.on_stick_state(now + 900, back, end, TOL).is_some());

        let (mut m, now, at) = pointing();
        let now = now + STICK_SETTLES_MS;
        m.note_sent(at.0 + 9000, at.1);
        let end = (at.0 + 9000, at.1);
        m.settle_stick(now, end, TOL);
        assert!(m.stick_may_point(now), "its report may still come");
        m.settle_stick(now + STICK_SETTLES_MS, end, TOL);
        assert!(!m.stick_may_point(now));
    }
}
