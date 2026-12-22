//! What the PC sees of a controller with combos assigned, as the exact order of reports.

use super::*;
use crate::controller::state_machine::{menu_combo_mask, quit_combo_mask};
use button::{A, B, BACK, LB, LEFT, PLAY, RB, SPECIAL, UP, X, Y};

const X_ONLY: u8 = 1;
const ALL: u8 = 0x7f;

/// A controller whose every change is reported as an app reports it: `before`, then what is visible.
struct Pad {
    gate: Gate,
    assigned: u8,
    held: u32,
    now: u64,
    sent: Vec<u32>,
    fired: Vec<Combo>,
}

impl Pad {
    fn new(assigned: u8) -> Self {
        Self {
            gate: Gate::new(&MOONLIGHT),
            assigned,
            held: 0,
            now: 10_000,
            sent: Vec::new(),
            fired: Vec::new(),
        }
    }

    fn send(&mut self, buttons: u32) {
        if self.sent.last().copied().unwrap_or(0) != buttons {
            self.sent.push(buttons);
        }
    }

    /// The controller holds `held`, `after` ms later.
    fn at(&mut self, after: u64, held: u32) -> &mut Self {
        self.now += after;
        self.held = held;
        let step = self.gate.step(held, self.assigned, self.now);
        if let Some(before) = step.before {
            self.send(before);
        }
        self.fired.extend(step.fired);
        self.send(self.gate.visible(held));
        self
    }

    /// `after` ms pass with the app's timer running.
    fn wait(&mut self, after: u64) -> &mut Self {
        self.now += after;
        if self.gate.tick(self.now) {
            self.send(self.gate.visible(self.held));
        }
        self
    }

    fn off(&mut self) -> &mut Self {
        self.gate.off(self.held);
        self.send(self.gate.visible(self.held));
        self
    }
}

#[test]
fn nothing_assigned_leaves_every_report_as_it_was() {
    let mut pad = Pad::new(0);
    let reports = [
        BACK,
        BACK | X,
        X,
        0,
        X | BACK,
        BACK,
        0,
        BACK | LB | RB | Y,
        BACK | UP,
        0,
    ];
    for held in reports {
        pad.at(5, held);
        assert_eq!(pad.gate.due_in(pad.now), None);
        assert!(pad.gate.idle());
    }
    assert_eq!(pad.sent, reports);
    assert!(pad.fired.is_empty());
}

#[test]
fn a_short_select_is_a_tap_and_a_long_one_a_hold() {
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK);
    assert!(pad.sent.is_empty(), "the PC does not know yet");
    assert_eq!(pad.gate.due_in(pad.now), Some(HOLD_MS));
    pad.at(100, 0);
    assert_eq!(pad.sent, [BACK]);
    pad.wait(TAP_MS - 1);
    assert_eq!(pad.sent, [BACK]);
    pad.wait(1);
    assert_eq!(pad.sent, [BACK, 0]);

    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).wait(HOLD_MS - 1);
    assert!(pad.sent.is_empty());
    pad.wait(1);
    assert_eq!(pad.sent, [BACK]);
    // It is a real hold from here: X joins it on the PC, and nothing fires.
    pad.at(10, BACK | X).at(TAP_MS, X).at(10, 0);
    assert_eq!(pad.sent, [BACK, BACK | X, X, 0]);
    assert!(pad.fired.is_empty());
}

#[test]
fn another_button_passes_select_on_at_once_and_first() {
    for other in [LB, RB, PLAY, SPECIAL, Y, A, B, UP] {
        let mut pad = Pad::new(X_ONLY);
        pad.at(0, BACK).at(20, BACK | other).at(TAP_MS, other);
        pad.at(20, 0);
        assert_eq!(pad.sent, [BACK, BACK | other, other, 0], "{other:#x}");
        assert!(pad.fired.is_empty());
    }
    // A combo's button with a second one in the same report is not the combo either.
    let mut pad = Pad::new(ALL);
    pad.at(0, BACK).at(20, BACK | X | LB).at(TAP_MS, 0);
    assert_eq!(pad.sent, [BACK, BACK | X | LB, 0]);
    assert!(pad.fired.is_empty());
}

#[test]
fn a_select_let_go_right_after_it_was_passed_on_still_lasts() {
    // A press a little longer than the wait.
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).wait(HOLD_MS).at(5, 0);
    assert_eq!(pad.sent, [BACK]);
    assert_eq!(pad.gate.due_in(pad.now), Some(TAP_MS - 5));
    pad.wait(TAP_MS - 6);
    assert_eq!(pad.sent, [BACK]);
    pad.wait(1);
    assert_eq!(pad.sent, [BACK, 0]);
    assert!(pad.gate.idle());
    // Long enough already: it ends when it is let go.
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).wait(HOLD_MS).at(TAP_MS, 0);
    assert_eq!(pad.sent, [BACK, 0]);
    // Passed on by another button and let go at once.
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).at(100, BACK | LB).at(5, LB);
    assert_eq!(pad.sent, [BACK, BACK | LB]);
    pad.wait(TAP_MS - 5).at(10, 0);
    assert_eq!(pad.sent, [BACK, BACK | LB, LB, 0]);
    // Pressed again meanwhile: the PC sees the first one end, and the second can start a combo.
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).wait(HOLD_MS).at(5, 0).at(10, BACK);
    assert_eq!(pad.sent, [BACK, 0]);
    pad.at(10, BACK | X);
    assert_eq!(pad.fired, [Combo::X]);
}

#[test]
fn a_trigger_passes_a_waiting_select_on() {
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK);
    assert!(pad.gate.pass_on(pad.now + 100));
    assert_eq!(pad.gate.visible(BACK), BACK);
    assert!(!pad.gate.pass_on(pad.now + 101), "once");
    pad.at(150, BACK | X);
    assert!(pad.fired.is_empty(), "it is a real hold");
    // Nothing waits: nothing to pass on.
    let mut pad = Pad::new(X_ONLY);
    assert!(!pad.gate.pass_on(pad.now));
    pad.at(0, BACK).at(10, BACK | X);
    assert!(!pad.gate.pass_on(pad.now));
    assert_eq!(pad.gate.visible(BACK | X), 0);

    assert!(trigger_pulled(0, 255) && trigger_pulled(25, 26));
    assert!(!trigger_pulled(26, 255) && !trigger_pulled(0, 25) && !trigger_pulled(255, 0));
}

#[test]
fn every_combo_fires_once_and_the_pc_never_sees_it() {
    for combo in Combo::ALL {
        let button = MOONLIGHT.partners[combo.index()];
        for release_select_first in [true, false] {
            let mut pad = Pad::new(ALL);
            pad.at(0, BACK).at(30, BACK | button);
            // Repeats of the same report, and either button up and down again under the other.
            pad.at(5, BACK | button).wait(1000);
            let (first, last) = if release_select_first {
                (button, BACK)
            } else {
                (BACK, button)
            };
            pad.at(5, first).at(5, BACK | button).at(5, last);
            pad.at(5, BACK | button).at(5, first).at(5, 0).wait(1000);
            assert_eq!(pad.fired, [combo], "{combo:?}");
            assert!(pad.sent.is_empty(), "{combo:?}: {:?}", pad.sent);
            // Both up: the next press is a new one.
            pad.at(5, BACK).at(5, BACK | button).at(5, 0);
            assert_eq!(pad.fired, [combo, combo]);
            assert!(pad.sent.is_empty());
        }
    }
}

#[test]
fn a_fired_combo_leaves_the_other_buttons_alone() {
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).at(10, BACK | X).at(10, BACK | X | LB);
    pad.at(10, X | LB).at(10, LB).at(10, 0);
    assert_eq!(pad.sent, [LB, 0]);
}

#[test]
fn a_thumb_rolling_off_a_direction_moves_nothing() {
    let mut pad = Pad::new(Combo::Up.bit());
    pad.at(0, BACK).at(10, BACK | UP).at(10, BACK | UP | LEFT);
    pad.at(10, BACK | LEFT).at(10, LEFT).at(10, 0);
    assert_eq!(pad.fired, [Combo::Up]);
    assert!(pad.sent.is_empty());
}

#[test]
fn the_combo_button_first_is_not_a_combo() {
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, X).at(10, X | BACK).at(10, BACK).at(10, BACK | X);
    pad.at(10, 0);
    assert_eq!(pad.sent, [X, X | BACK, BACK, BACK | X, 0]);
    assert!(pad.fired.is_empty());
    assert!(pad.gate.idle());
}

#[test]
fn both_in_one_report_are_the_combo_and_a_third_button_makes_it_none() {
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK | X).at(10, 0);
    assert_eq!(pad.fired, [Combo::X]);
    assert!(pad.sent.is_empty());

    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK | X | A).at(10, 0).at(10, BACK | B).at(10, 0);
    assert_eq!(pad.sent, [BACK | X | A, 0, BACK | B, 0]);
    assert!(pad.fired.is_empty());
}

#[test]
fn select_up_and_another_down_in_one_report_keep_their_order() {
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).at(10, X).wait(TAP_MS).at(10, 0);
    assert_eq!(pad.sent, [BACK, BACK | X, X, 0]);
    assert!(pad.fired.is_empty());
}

#[test]
fn two_quick_presses_are_two_taps_and_the_second_can_start_a_combo() {
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK)
        .at(10, 0)
        .at(10, BACK)
        .at(10, 0)
        .wait(TAP_MS);
    assert_eq!(pad.sent, [BACK, 0, BACK, 0]);
    pad.sent.clear();
    pad.at(10, BACK).at(10, 0).at(10, BACK).at(10, BACK | X);
    assert_eq!(pad.sent, [BACK, 0]);
    assert_eq!(pad.fired, [Combo::X]);
}

#[test]
fn a_late_timer_changes_no_outcome() {
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).at(HOLD_MS + 40, BACK | X).at(TAP_MS, 0);
    assert_eq!(pad.sent, [BACK, BACK | X, 0]);
    assert!(pad.fired.is_empty());
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).at(HOLD_MS + 40, 0);
    assert_eq!(pad.sent, [BACK], "not back to back with its release");
    pad.wait(TAP_MS);
    assert_eq!(pad.sent, [BACK, 0]);
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).at(10, 0).at(TAP_MS + 40, LB);
    assert_eq!(pad.sent, [BACK, 0, LB]);
}

#[test]
fn turned_off_in_the_middle_nothing_turns_up_afterwards() {
    // Waiting when the menu opens: held back until let go.
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK)
        .off()
        .at(500, BACK | A)
        .at(10, BACK)
        .at(10, 0);
    assert_eq!(pad.sent, [A, 0]);
    // Fired: each button until it is up, also with the gate in use again.
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).at(10, BACK | X).off();
    pad.at(10, BACK | X).at(10, X).at(10, 0);
    assert!(pad.sent.is_empty());
    assert_eq!(pad.fired, [Combo::X]);
    // A new Select over an X that never came up still works.
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).at(10, BACK | X).off().at(10, X);
    pad.at(10, BACK | X).wait(HOLD_MS);
    assert_eq!(pad.sent, [BACK]);
    // A tap in progress ends.
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, BACK).at(10, 0).off();
    assert_eq!(pad.sent, [BACK, 0]);
    // Buttons the PC had stay as they are.
    let mut pad = Pad::new(X_ONLY);
    pad.at(0, LB | BACK).off();
    assert_eq!(pad.sent, [LB | BACK]);
}

#[test]
fn the_menu_and_quit_combos_reach_their_buttons_in_any_order() {
    let quits = [
        "select_lb_rb_y",
        "start_lb_rb_a",
        "start_lb_rb_b",
        "lb_rb_x_y",
        "lb_rb_a_b",
        "start_select_lb_rb",
    ];
    let masks = quits
        .iter()
        .flat_map(|quit| [quit_combo_mask(quit), menu_combo_mask(quit, "off")])
        .chain([PLAY | BACK]);
    for mask in masks.filter(|mask| *mask != 0) {
        for combo in Combo::ALL {
            let button = MOONLIGHT.partners[combo.index()];
            assert_ne!(mask & (BACK | button), BACK | button, "{combo:?} {mask:#x}");
        }
        let mut pad = Pad::new(ALL);
        let mut held = 0;
        for bit in (0..32).map(|i| 1u32 << i).filter(|bit| mask & bit != 0) {
            held |= bit;
            pad.at(10, held);
        }
        assert_eq!(pad.sent.last(), Some(&mask));
        assert!(pad.fired.is_empty());
    }
}

#[test]
fn packing_keeps_the_gate_through_every_state() {
    let mut gate = Gate::new(&MOONLIGHT);
    let far = u64::from(u32::MAX) + 7;
    let check = |gate: &Gate| assert_eq!(Gate::unpack(&MOONLIGHT, gate.pack()), *gate);
    gate.step(BACK, X_ONLY, far);
    check(&gate);
    gate.step(0, X_ONLY, far + 1);
    check(&gate);
    gate.step(BACK, X_ONLY, far + 2);
    gate.step(BACK | X, X_ONLY, far + 3);
    check(&gate);
    gate.off(BACK | X);
    check(&gate);
    gate.step(0, X_ONLY, far + 4);
    gate.step(BACK, X_ONLY, far + 5);
    gate.pass_on(far + 6);
    check(&gate);
}

#[test]
fn names_follow_the_controller() {
    assert_eq!(Combo::X.label(Style::Xbox, ""), "Select+X");
    assert_eq!(Combo::X.label(Style::PlayStation, ""), "Share+□");
    assert_eq!(Combo::X.label(Style::Nintendo, ""), "− + Y");
    assert_eq!(Combo::Up.label(Style::Xbox, "D-pad up"), "Select+D-pad up");
    for combo in Combo::ALL {
        assert_eq!(Combo::from_key(combo.key()), Some(combo));
        assert_eq!(Combo::from_index(combo.index()), Some(combo));
        assert_eq!(SDL.partners[combo.index()].count_ones(), 1);
    }
}
