//! What becomes of split screen's two sides when a stream ends, a start ends without a stream, or
//! a start's stream begins after the other side's has ended. [`after`] only decides, for every
//! combination alike; `app::split` does it.
//!
//! Three things hold however split screen ends: no side stays alone at half a screen's size, a
//! side that waits for its reconnect gets it, and every controller comes back to one set
//! (`App::split_over`).

use nightjar_policy::split_screen::Side;

/// Where a side stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    /// Its first start comes after the other side's.
    NotYet,
    /// It starts or reconnects.
    Connects,
    Plays,
    /// Its stream dropped while the other side connects: it reconnects once that start has ended.
    Waits,
    /// Its stream ended for good while the other side connects.
    Gone,
}

/// Both sides, first then second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sides {
    pub states: [State; 2],
    /// Split screen began beside the first side's stream: alone again, that has the size it had.
    pub first_as_it_was: bool,
    /// It still has it: it was not cut to its half yet, and plays on alone without a reconnect.
    pub first_uncut: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    /// Its stream dropped, or was ended to start again.
    Drops,
    /// It ended for good: left, or ended by its PC.
    ForGood,
    /// The window was closed, on both.
    Window,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    /// The side that connects plays now.
    Began,
    /// The side that connects does not start: it failed, or was cancelled.
    NotStarted,
    /// A side's stream ended. `start_goes_on`: the other side's start is on its way and lives
    /// through it (not while it asks the player something, nor on a lost graphics device).
    Ended {
        side: Side,
        end: End,
        start_goes_on: bool,
    },
}

/// The size, bitrate and window mode a side's stream starts with (`SplitScreen::shape`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Size {
    /// Its half of the screen, and its share of the bitrate.
    Half,
    /// The whole screen, and the whole bitrate.
    Whole,
    /// What it streamed with before split screen began beside it.
    AsItWas,
}

/// What a side does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// Its stream plays on.
    Plays,
    /// It starts or reconnects at this size, or goes on doing so.
    Connects(Size),
    /// It reconnects once the other side's start has ended.
    Waits,
    /// Nothing more of it: its stream is over, and so is its start.
    Over,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct After {
    /// Split screen goes on. It is over otherwise, and a side that is left has the screen alone.
    pub split: bool,
    /// What each side does next, first then second.
    pub next: [Next; 2],
}

impl After {
    pub(super) fn of(self, side: Side) -> Next {
        self.next[side.index()]
    }
}

impl Sides {
    fn of(self, side: Side) -> State {
        self.states[side.index()]
    }

    /// The size a side goes on with once split screen is over.
    fn alone(self, side: Side) -> Size {
        if self.first_as_it_was && side == Side::First {
            Size::AsItWas
        } else {
            Size::Whole
        }
    }

    /// Whether a side that plays has what it goes on with alone already.
    fn stays(self, side: Side) -> bool {
        self.first_uncut && self.alone(side) == Size::AsItWas
    }
}

/// What becomes of the sides after `event`.
pub(super) fn after(sides: Sides, event: Event) -> After {
    // The side the event is about, what it does next, and what the other one does.
    let connects = if sides.of(Side::First) == State::Connects {
        Side::First
    } else {
        Side::Second
    };
    let (side, split, next, other) = match event {
        Event::Began => match sides.of(connects.other()) {
            // (Never two starts at once.) A side still at another size reconnects in its half
            // from here (`App::split_began`).
            State::Plays | State::Connects => (connects, true, Next::Plays, Next::Plays),
            State::NotYet | State::Waits => {
                (connects, true, Next::Plays, Next::Connects(Size::Half))
            }
            State::Gone => {
                let alone = Next::Connects(sides.alone(connects));
                (connects, false, alone, Next::Over)
            }
        },
        Event::NotStarted => {
            let left = connects.other();
            let other = match sides.of(left) {
                State::Plays if sides.stays(left) => Next::Plays,
                State::Plays | State::Waits => Next::Connects(sides.alone(left)),
                _ => Next::Over,
            };
            (connects, false, Next::Over, other)
        }
        Event::Ended {
            side,
            end,
            start_goes_on,
        } => {
            let other = sides.of(side.other());
            let start_goes_on = other == State::Connects && start_goes_on;
            let (split, next, other) = match end {
                End::Window => (false, Next::Over, Next::Over),
                End::Drops if other == State::Plays => {
                    (true, Next::Connects(Size::Half), Next::Plays)
                }
                End::Drops if start_goes_on => (true, Next::Waits, Next::Connects(Size::Half)),
                End::Drops => (false, Next::Connects(sides.alone(side)), Next::Over),
                End::ForGood if other == State::Plays => {
                    (false, Next::Over, Next::Connects(sides.alone(side.other())))
                }
                End::ForGood if start_goes_on => (true, Next::Over, Next::Connects(Size::Half)),
                End::ForGood => (false, Next::Over, Next::Over),
            };
            (side, split, next, other)
        }
    };
    let next = match side {
        Side::First => [next, other],
        Side::Second => [other, next],
    };
    After { split, next }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Side::{First, Second};

    const HALF: Next = Next::Connects(Size::Half);
    const WHOLE: Next = Next::Connects(Size::Whole);
    const AS_IT_WAS: Next = Next::Connects(Size::AsItWas);

    /// `beside`: split screen began beside the first side's stream, which was not cut to its half
    /// yet.
    fn sides(first: State, second: State, beside: bool) -> Sides {
        Sides {
            states: [first, second],
            first_as_it_was: beside,
            first_uncut: true,
        }
    }

    /// Later: that stream has been in its half.
    fn cut(first: State, second: State) -> Sides {
        Sides {
            first_uncut: false,
            ..sides(first, second, true)
        }
    }

    fn goes_on(first: Next, second: Next) -> After {
        After {
            split: true,
            next: [first, second],
        }
    }

    fn over(first: Next, second: Next) -> After {
        After {
            split: false,
            next: [first, second],
        }
    }

    #[test]
    fn a_start_that_ends_without_a_stream_leaves_the_other_side_the_screen() {
        use State::*;
        let ends =
            |first, second, as_it_was| after(sides(first, second, as_it_was), Event::NotStarted);
        // The second side of a split screen from its page, or either side's reconnect.
        assert_eq!(ends(Plays, Connects, false), over(WHOLE, Next::Over));
        assert_eq!(ends(Connects, Plays, false), over(Next::Over, WHOLE));
        // The side left dropped meanwhile and waits: it reconnects, alone.
        assert_eq!(ends(Waits, Connects, false), over(WHOLE, Next::Over));
        assert_eq!(ends(Connects, Waits, false), over(Next::Over, WHOLE));
        // The other one is gone, or never started.
        for left in [Gone, NotYet] {
            assert_eq!(ends(left, Connects, false), over(Next::Over, Next::Over));
            assert_eq!(ends(Connects, left, false), over(Next::Over, Next::Over));
        }
    }

    #[test]
    fn a_stream_a_second_pc_was_added_to_is_as_it_was_once_alone() {
        use State::*;
        let ends = |first, second| after(sides(first, second, true), Event::NotStarted);
        // It plays on, without a reconnect.
        assert_eq!(ends(Plays, Connects), over(Next::Plays, Next::Over));
        // It dropped while the second PC connected, which then did not start.
        assert_eq!(ends(Waits, Connects), over(AS_IT_WAS, Next::Over));
        // It dropped, the second PC plays, and the first does not come back: the second plays in
        // its half, and takes the whole screen.
        assert_eq!(ends(Connects, Plays), over(Next::Over, WHOLE));
        assert_eq!(ends(Connects, Waits), over(Next::Over, WHOLE));
        // It comes back, and the second PC's stream ended for good meanwhile.
        assert_eq!(
            after(sides(Connects, Gone, true), Event::Began),
            over(AS_IT_WAS, Next::Over)
        );
        // The second PC asks something, and the first side drops: its reconnect is its own.
        let ended = Event::Ended {
            side: First,
            end: End::Drops,
            start_goes_on: false,
        };
        assert_eq!(
            after(sides(Plays, Connects, true), ended),
            over(AS_IT_WAS, Next::Over)
        );
    }

    /// Once both have played, that stream has been cut to its half: it reconnects for what it had,
    /// however it comes to be alone. The second PC takes the whole screen, as it has no size of
    /// its own.
    #[test]
    fn a_stream_a_second_pc_was_added_to_goes_back_to_its_own_size_after_both_played() {
        use State::*;
        assert_eq!(
            after(cut(Plays, Connects), Event::NotStarted),
            over(AS_IT_WAS, Next::Over)
        );
        assert_eq!(
            after(cut(Connects, Plays), Event::NotStarted),
            over(Next::Over, WHOLE)
        );
        let left = |side| Event::Ended {
            side,
            end: End::ForGood,
            start_goes_on: false,
        };
        assert_eq!(
            after(cut(Plays, Plays), left(Second)),
            over(AS_IT_WAS, Next::Over)
        );
        assert_eq!(
            after(cut(Plays, Plays), left(First)),
            over(Next::Over, WHOLE)
        );
    }

    #[test]
    fn a_side_that_begins_brings_the_other_one_that_waits() {
        use State::*;
        for as_it_was in [false, true] {
            let began = |first, second| after(sides(first, second, as_it_was), Event::Began);
            assert_eq!(began(Connects, NotYet), goes_on(Next::Plays, HALF));
            assert_eq!(began(Connects, Waits), goes_on(Next::Plays, HALF));
            assert_eq!(began(Waits, Connects), goes_on(HALF, Next::Plays));
            for both in [began(Connects, Plays), began(Plays, Connects)] {
                assert_eq!(both, goes_on(Next::Plays, Next::Plays));
            }
            assert_eq!(began(Gone, Connects), over(Next::Over, WHOLE));
        }
        assert_eq!(
            after(sides(Connects, Gone, false), Event::Began),
            over(WHOLE, Next::Over)
        );
    }

    #[test]
    fn a_stream_that_ends_leaves_the_other_side_or_waits_for_its_start() {
        use State::*;
        let ended = |other, end, start_goes_on| {
            let of_first = Event::Ended {
                side: First,
                end,
                start_goes_on,
            };
            let of_second = Event::Ended {
                side: Second,
                end,
                start_goes_on,
            };
            let first = after(sides(Plays, other, false), of_first);
            let second = after(sides(other, Plays, false), of_second);
            // The same whichever side it is.
            assert_eq!(first.split, second.split);
            assert_eq!(first.next, [second.next[1], second.next[0]]);
            first
        };
        for on_its_way in [false, true] {
            assert_eq!(
                ended(Plays, End::Drops, on_its_way),
                goes_on(HALF, Next::Plays)
            );
            assert_eq!(
                ended(Plays, End::ForGood, on_its_way),
                over(Next::Over, WHOLE)
            );
            for other in [Plays, Connects] {
                assert_eq!(
                    ended(other, End::Window, on_its_way),
                    over(Next::Over, Next::Over)
                );
            }
        }
        assert_eq!(
            ended(Connects, End::Drops, true),
            goes_on(Next::Waits, HALF)
        );
        assert_eq!(
            ended(Connects, End::ForGood, true),
            goes_on(Next::Over, HALF)
        );
        // The other side's start ends with it.
        assert_eq!(ended(Connects, End::Drops, false), over(WHOLE, Next::Over));
        assert_eq!(
            ended(Connects, End::ForGood, false),
            over(Next::Over, Next::Over)
        );
    }

    /// Every state with every event, for what must hold in all of them.
    #[test]
    fn no_side_stays_alone_in_half_a_screen_and_none_that_waits_is_forgotten() {
        let states = [
            State::NotYet,
            State::Connects,
            State::Plays,
            State::Waits,
            State::Gone,
        ];
        let mut events = vec![Event::Began, Event::NotStarted];
        for side in Side::BOTH {
            for end in [End::Drops, End::ForGood, End::Window] {
                events.extend([false, true].map(|start_goes_on| Event::Ended {
                    side,
                    end,
                    start_goes_on,
                }));
            }
        }
        let mut seen = 0;
        for first in states {
            for second in states {
                for (as_it_was, sides) in [
                    (false, sides(first, second, false)),
                    (true, sides(first, second, true)),
                    (true, cut(first, second)),
                ] {
                    for event in &events {
                        let starts = sides.states.iter().filter(|s| **s == State::Connects);
                        let possible = match event {
                            Event::Ended { side, .. } => {
                                sides.of(*side) == State::Plays
                                    && matches!(
                                        sides.of(side.other()),
                                        State::Plays | State::Connects
                                    )
                            }
                            _ => starts.count() == 1,
                        };
                        if !possible {
                            continue;
                        }
                        seen += 1;
                        let after = after(sides, *event);
                        let case = format!("{sides:?} {event:?} -> {after:?}");
                        let mut connecting = 0;
                        for side in Side::BOTH {
                            match after.of(side) {
                                Next::Connects(size) => {
                                    connecting += 1;
                                    assert_eq!(size == Size::Half, after.split, "{case}");
                                    if size == Size::AsItWas {
                                        assert!(as_it_was && side == First, "{case}");
                                    }
                                }
                                Next::Plays => assert!(
                                    after.split
                                        || (as_it_was && sides.first_uncut && side == First),
                                    "{case}"
                                ),
                                Next::Waits => assert!(after.split, "{case}"),
                                Next::Over => assert_ne!(sides.of(side), State::Waits, "{case}"),
                            }
                        }
                        assert!(connecting <= 1, "one start at a time: {case}");
                    }
                }
            }
        }
        // 2 * 4 pairs with one start, for two events; a playing side beside one that plays or
        // connects, for either side, three ends and either answer of its start.
        assert_eq!(seen, 3 * (8 * 2 + 2 * 2 * 3 * 2));
    }
}
