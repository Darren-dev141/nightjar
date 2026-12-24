//! What a controller's stick does with this device's pointer, as far as it needs no SDL: whether
//! it may move it, how fast it goes, where it starts from, and how the PC's cursor states are read
//! meanwhile. `automatic_mouse.rs` has the window and calls these once a pass; whether the PC's
//! cursor goes along with the stick is `nightjar_policy::cursor_mode`'s, shared with Android.

use nightjar_policy::cursor_mode::HostMoved;
use nightjar_policy::stick_pointer::StickPointer;
use rubylight_protocol::cursor_shape::CursorState;

use super::direct_motion::WARP_ECHO_SLOP;
use super::mouse_mode::{AutoMouse, PointerMap, host_state};

/// What decides whether a stick may move this device's pointer now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct StickFacts {
    /// An app can put the pointer elsewhere here ([`can_place_pointer`]).
    pub placeable: bool,
    /// Absolute input, the stream has the mouse, and nothing of ours is in front of it.
    pub absolute_here: bool,
    /// Automatic mouse mode runs: its word (`AutomaticMouse::stick_may_point`).
    pub automatic: Option<bool>,
    /// Desktop pointer: the pointer is drawn with the PC's cursor and no hide of the PC's waits
    /// (`HIDE_DELAY`).
    pub shown: bool,
}

impl StickFacts {
    pub fn may_point(self) -> bool {
        self.placeable && self.absolute_here && self.automatic.unwrap_or(self.shown)
    }
}

/// Whether SDL can move the pointer: not on an iPad or Apple TV, nor on X11 while it is confined,
/// where SDL leaves a pointer behind its barriers alone (`X11_WarpMouse`).
pub(super) fn can_place_pointer(confined: bool, driver: impl FnOnce() -> String) -> bool {
    !cfg!(any(target_os = "ios", target_os = "tvos")) && !(confined && driver() == "x11")
}

/// The picture's lines the controller mouse's speed goes by, its shorter side, where the stick is
/// known to move a desktop's pointer: `automatic` as automatic mouse mode sees it
/// (`AutomaticMouse::stick_moves_desktop`), or Desktop pointer with the PC's cursor `shown`.
/// 0, the pace a game's view expects, wherever that is not known.
pub(super) fn mouse_lines(automatic: Option<bool>, shown: bool, picture: (i32, i32)) -> i32 {
    if automatic.unwrap_or(shown) {
        picture.0.min(picture.1)
    } else {
        0
    }
}

/// Where this device's pointer is as a stick takes it, or goes on with it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seat {
    /// The pointer as SDL knows it, in window units, and whether a warp of it is still to show.
    pub pointer: (f32, f32),
    pub warping: bool,
    /// The PC's cursor, where automatic mouse mode knows it: a warp under way takes the pointer
    /// there.
    pub host: Option<(u16, u16)>,
    /// The PC's clip.
    pub clip: Option<[u16; 4]>,
}

/// Gives a stick the pointer where it is, or keeps it there.
pub(super) fn seat(stick: &mut Option<StickPointer>, map: &PointerMap, at: Seat) {
    let (x, y) = at.pointer;
    let kept = stick
        .take()
        .filter(|stick| stick.picture() == map.picture)
        .map(|mut stick| {
            // Moved without the PC hearing of it (over something of ours): it goes on from where
            // the player sees it.
            let (at_x, at_y) = map.stick_point(stick.at());
            let elsewhere = (at_x - x).abs().max((at_y - y).abs()) > WARP_ECHO_SLOP;
            if elsewhere && !at.warping && !stick.has_moved() {
                stick.place(map.nearest(x, y));
            }
            stick
        });
    let mut seated = kept.unwrap_or_else(|| {
        let host = at.host.filter(|_| at.warping);
        let from = host.unwrap_or_else(|| map.nearest(x, y));
        StickPointer::new(map.picture, from)
    });
    seated.confine(at.clip);
    *stick = Some(seated);
}

/// What a pass knows as it reads the PC's states.
#[derive(Clone, Copy, Debug)]
pub(super) struct Reading {
    pub now: u64,
    /// Where this device's pointer is, while it is over the picture.
    pub local: Option<(u16, u16)>,
    /// Where a stick has it, which knows best: SDL still hears of the places it was moved to
    /// before.
    pub stick: Option<(u16, u16)>,
    pub controller_mouse: bool,
    pub tolerance: (u16, u16),
    /// For the controller mouse's relative moves (`controller_follow_tolerance`).
    pub follow_tolerance: (u16, u16),
}

impl AutoMouse {
    /// Applies the states the PC sent since the last pass, in order, each shown to `drawn` too.
    /// Where the pointer goes when the PC moved its cursor itself.
    pub fn read_states(
        &mut self,
        at: Reading,
        mut drawn: impl FnMut(&CursorState),
    ) -> Option<HostMoved> {
        let now = at.now;
        let mut stick = at.stick.filter(|_| self.policy.stick_may_point(now));
        if let Some(stick) = stick {
            self.policy.settle_stick(now, stick, at.tolerance);
        }
        let mut local = stick.or(at.local);
        let mut follow: Option<HostMoved> = None;
        for state in std::mem::take(&mut self.pending) {
            let host = host_state(&state);
            stick = stick.filter(|_| self.policy.stick_may_point(now));
            let moved = if let Some(stick) = stick {
                self.policy.on_stick_state(now, host, stick, at.tolerance)
            } else {
                if at.controller_mouse {
                    self.policy.on_controller_mouse_state(
                        now,
                        host,
                        local,
                        at.tolerance,
                        at.follow_tolerance,
                    )
                } else {
                    self.policy.on_state(now, host, local, at.tolerance)
                }
                .map(|to| HostMoved { to, send: false })
            };
            if let Some(moved) = moved {
                // The pointer goes there: a later state of this pass is read against it.
                local = Some(moved.to);
                follow = Some(HostMoved {
                    to: moved.to,
                    send: moved.send || follow.is_some_and(|before| before.send),
                });
            }
            drawn(&state);
        }
        follow
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightjar_policy::cursor_mode::{HostState, STICK_SETTLES_MS};

    fn map() -> PointerMap {
        PointerMap {
            rect: (0.0, 0.0, 3840.0, 2160.0),
            flipped: false,
            density: 2.0,
            window: (1920.0, 1080.0),
            picture: (3840, 2160),
        }
    }

    fn at(pointer: (f32, f32)) -> Seat {
        Seat {
            pointer,
            warping: false,
            host: None,
            clip: None,
        }
    }

    #[test]
    fn a_stick_points_only_where_nothing_speaks_against_it() {
        let desktop = StickFacts {
            placeable: true,
            absolute_here: true,
            automatic: None,
            shown: true,
        };
        assert!(desktop.may_point(), "Desktop pointer");
        let automatic = StickFacts {
            automatic: Some(true),
            shown: false,
            ..desktop
        };
        assert!(
            automatic.may_point(),
            "automatic mode decides, not the shape"
        );
        for no in [
            StickFacts {
                placeable: false,
                ..desktop
            },
            StickFacts {
                absolute_here: false,
                ..desktop
            },
            StickFacts {
                shown: false,
                ..desktop
            },
            StickFacts {
                automatic: Some(false),
                ..desktop
            },
            StickFacts {
                placeable: false,
                ..automatic
            },
            StickFacts {
                absolute_here: false,
                ..automatic
            },
        ] {
            assert!(!no.may_point(), "{no:?}");
        }
    }

    #[test]
    fn a_confined_pointer_on_x11_is_left_alone() {
        let on = |driver: &'static str| move || driver.to_owned();
        let device = !cfg!(any(target_os = "ios", target_os = "tvos"));
        assert!(!can_place_pointer(true, on("x11")));
        assert_eq!(can_place_pointer(true, on("wayland")), device);
        assert_eq!(can_place_pointer(true, on("windows")), device);
        let unasked = can_place_pointer(false, || unreachable!("asked for nothing"));
        assert_eq!(unasked, device);
    }

    /// The picture's speed only where the stick is known to move a pointer.
    #[test]
    fn a_stick_is_as_fast_as_the_picture_only_over_a_desktop() {
        let picture = (3840, 2160);
        assert_eq!(mouse_lines(Some(true), false, picture), 2160);
        assert_eq!(mouse_lines(None, true, picture), 2160, "Desktop pointer");
        assert_eq!(mouse_lines(None, true, (1080, 1920)), 1080, "upright");
        // A game's cursor, hidden or put back; Captured, or a PC that reports nothing.
        assert_eq!(mouse_lines(Some(false), true, picture), 0);
        assert_eq!(mouse_lines(None, false, picture), 0);
    }

    #[test]
    fn a_stick_takes_the_pointer_where_it_is_and_goes_on_with_it() {
        let map = map();
        let px = |stick: &Option<StickPointer>| {
            let (x, y) = map.stick_point(stick.as_ref().expect("seated").at());
            (x, y)
        };
        let mut stick = None;
        seat(&mut stick, &map, at((100.0, 200.0)));
        assert_eq!(px(&stick), (100.0, 200.0));
        // Moved by the stick, its warp still to come: the old place takes nothing back.
        stick.as_mut().expect("seated").step(300.0, 0.0);
        seat(&mut stick, &map, at((100.0, 200.0)));
        assert_eq!(px(&stick), (250.0, 200.0));
        assert!(stick.as_mut().expect("seated").take_moved().is_some());
        let warping = Seat {
            warping: true,
            ..at((100.0, 200.0))
        };
        seat(&mut stick, &map, warping);
        assert_eq!(px(&stick), (250.0, 200.0));
        // Over something of ours the mouse moved it, and the PC heard nothing.
        seat(&mut stick, &map, at((900.0, 40.0)));
        assert_eq!(px(&stick), (900.0, 40.0));
        // Another picture starts anew: where the pointer is, or is on its way to.
        let smaller = PointerMap {
            picture: (1920, 1080),
            ..map
        };
        let host = Seat {
            host: Some((0, 65535)),
            ..at((900.0, 40.0))
        };
        seat(&mut stick, &smaller, host);
        assert_ne!(stick.as_ref().expect("seated").at(), (0, 65535));
        stick = None;
        seat(
            &mut stick,
            &smaller,
            Seat {
                warping: true,
                ..host
            },
        );
        let seated = stick.as_ref().expect("seated");
        assert_eq!((seated.picture(), seated.at()), ((1920, 1080), (0, 65535)));
        // And the PC's clip holds it.
        let clip = Seat {
            clip: Some([0, 0, 32767, 65535]),
            ..at((0.0, 1079.0))
        };
        seat(&mut stick, &smaller, clip);
        let seated = stick.as_mut().expect("seated");
        seated.step(5000.0, 0.0);
        assert!((32700..32800).contains(&seated.at().0), "{:?}", seated.at());
    }

    /// One pass brings a move of the PC's own and the reports of what the stick sent before it:
    /// the first is followed, and said again after them; the others count for nothing.
    #[test]
    fn a_pass_reads_its_states_in_order() {
        let mut auto = AutoMouse::new((3840, 2160), None);
        let state = |x_norm: u16, seq: u32| CursorState {
            visible: true,
            composited: false,
            x_norm,
            y_norm: 30_000,
            clip: None,
            seq,
        };
        let reading = |now, local: u16, stick: Option<u16>| Reading {
            now,
            local: Some((local, 30_000)),
            stick: stick.map(|x| (x, 30_000)),
            controller_mouse: true,
            tolerance: (164, 164),
            follow_tolerance: (8, 8),
        };
        let (mut now, mut x) = (0, 10_000u16);
        auto.pending.push(state(x, 0));
        assert_eq!(auto.read_states(reading(now, x, None), |_| ()), None);
        while !auto.policy.stick_may_point(now) {
            now += 8;
            x += 170;
            auto.policy.note_stick_move(now, 10, 0);
            auto.pending.push(state(x, 1));
            let moved = auto.read_states(reading(now, x - 170, None), |_| ());
            assert_eq!(
                moved,
                Some(HostMoved {
                    to: (x, 30_000),
                    send: false
                })
            );
            assert!(now < 1000, "it went along all the time");
        }
        now += STICK_SETTLES_MS;
        for step in 1..=4u16 {
            auto.policy.note_sent(x + step * 1000, 30_000);
        }
        auto.pending = [60_000, x + 2000, x + 3000].map(|x| state(x, 2)).into();
        let mut drawn = 0;
        let moved = auto.read_states(reading(now, x, Some(x + 4000)), |_| drawn += 1);
        assert_eq!(
            moved,
            Some(HostMoved {
                to: (60_000, 30_000),
                send: true
            })
        );
        assert_eq!((drawn, auto.pending.len()), (3, 0));
        assert!(!auto.policy.stick_may_point(now));
        let shown = HostState {
            visible: true,
            ..Default::default()
        };
        assert!(
            auto.policy
                .state()
                .is_some_and(|state| state.visible == shown.visible)
        );
    }
}
