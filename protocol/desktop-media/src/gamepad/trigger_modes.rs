//! A DualSense's trigger effect as Apple's GameController framework takes it: iPhone, iPad and Apple
//! TV let no app send a controller raw reports, so `ios_bridge.m` sets the framework's own modes. The
//! ten positions of a trigger and the eight strengths are the controller's; the framework counts both
//! from 0 to 1.

/// The positions along a trigger's travel an effect names one by one.
pub(crate) const POSITIONS: usize = 10;

/// What one trigger does from now on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Trigger {
    Off,
    /// Resistance at each position.
    Feedback([f32; POSITIONS]),
    /// Resistance from `start` that gives way at `end`.
    Weapon {
        start: f32,
        end: f32,
        strength: f32,
    },
    /// Vibration at each position. `frequency` 1 stands for 255 Hz.
    Vibration {
        amplitudes: [f32; POSITIONS],
        frequency: f32,
    },
}

/// Reads the effect a game sent: its mode byte and that mode's ten bytes. A mode the framework has
/// nothing for lets the trigger go rather than leave the effect before it on.
pub(crate) fn decode(mode: u8, bytes: &[u8; 10]) -> Trigger {
    let zones = u16::from_le_bytes([bytes[0], bytes[1]]) & 0x3FF;
    let (first, last) = (zones.trailing_zeros(), zones.checked_ilog2().unwrap_or(0));
    match mode {
        0x21 => strengths(zones, bytes).map_or(Trigger::Off, Trigger::Feedback),
        0x26 if bytes[8] > 0 => {
            strengths(zones, bytes).map_or(Trigger::Off, |amplitudes| Trigger::Vibration {
                amplitudes,
                frequency: part(bytes[8]),
            })
        }
        // A weapon's pull, and a bow's, whose string snaps back at the same place.
        0x22 | 0x25 if first < last => Trigger::Weapon {
            start: place(first),
            end: place(last),
            strength: strength(u32::from(bytes[2])),
        },
        // The simple modes count positions and strengths from 0 to 255.
        0x01 if bytes[1] > 0 => Trigger::Feedback(from_position(bytes[0], part(bytes[1]))),
        0x02 if bytes[0] < bytes[1] && bytes[2] > 0 => Trigger::Weapon {
            start: part(bytes[0]),
            end: part(bytes[1]),
            strength: part(bytes[2]),
        },
        0x06 if bytes[0] > 0 && bytes[1] > 0 => Trigger::Vibration {
            amplitudes: from_position(bytes[2], part(bytes[1])),
            frequency: part(bytes[0]),
        },
        _ => Trigger::Off,
    }
}

/// Whether [`decode`] has a mode for this byte, letting the trigger go included.
fn known(mode: u8) -> bool {
    matches!(
        mode,
        0x00 | 0x01 | 0x02 | 0x05 | 0x06 | 0x21 | 0x22 | 0x25 | 0x26
    )
}

/// The log's line about an effect, the first time each outcome comes up: a report then tells whether
/// the system took it. Letting a trigger go says nothing.
fn outcome(mode: u8, set: bool, said: &mut [bool; 3]) -> Option<String> {
    if matches!(mode, 0x00 | 0x05) {
        return None;
    }
    let (at, line) = match (set, known(mode)) {
        (false, _) => (
            0,
            "the system has no DualSense for this controller".to_owned(),
        ),
        (true, false) => (
            1,
            format!("mode {mode:#04x} has no counterpart, the trigger is let go"),
        ),
        (true, true) => (2, format!("mode {mode:#04x} set through GameController")),
    };
    (!std::mem::replace(&mut said[at], true)).then_some(line)
}

#[cfg_attr(test, allow(dead_code))]
pub(crate) fn log_once(mode: u8, set: bool) {
    static SAID: std::sync::Mutex<[bool; 3]> = std::sync::Mutex::new([false; 3]);
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(line) = outcome(mode, set, &mut said) {
        eprintln!("nightjar: trigger effects: {line}");
    }
}

fn part(byte: u8) -> f32 {
    f32::from(byte) / 255.0
}

fn place(position: u32) -> f32 {
    position as f32 / (POSITIONS - 1) as f32
}

/// The lowest three bits: 0 is the weakest of eight strengths, not none.
fn strength(bits: u32) -> f32 {
    ((bits & 7) + 1) as f32 / 8.0
}

/// The strength of each position in `zones`, three bits each from the third byte on.
fn strengths(zones: u16, bytes: &[u8; 10]) -> Option<[f32; POSITIONS]> {
    let packed = u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]);
    (zones != 0).then(|| {
        std::array::from_fn(|at| {
            if zones & (1 << at) != 0 {
                strength(packed >> (3 * at))
            } else {
                0.0
            }
        })
    })
}

fn from_position(start: u8, strength: f32) -> [f32; POSITIONS] {
    std::array::from_fn(|at| {
        if place(at as u32) >= part(start) {
            strength
        } else {
            0.0
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resistance_and_vibration_keep_each_positions_strength() {
        // Positions 1 and 9, at the weakest and the full strength.
        let packed = (7u32 << 27).to_le_bytes();
        let mut bytes = [
            0x02, 0x02, packed[0], packed[1], packed[2], packed[3], 0, 0, 0, 0,
        ];
        let mut expected = [0.0; POSITIONS];
        (expected[1], expected[9]) = (0.125, 1.0);
        assert_eq!(decode(0x21, &bytes), Trigger::Feedback(expected));
        assert_eq!(decode(0x26, &bytes), Trigger::Off, "0 Hz moves nothing");
        bytes[8] = 51;
        assert_eq!(
            decode(0x26, &bytes),
            Trigger::Vibration {
                amplitudes: expected,
                frequency: 0.2
            }
        );
    }

    #[test]
    fn the_log_says_once_what_became_of_an_effect() {
        let mut said = [false; 3];
        assert_eq!(outcome(0x05, false, &mut said), None, "a stream's end");
        assert!(outcome(0x21, true, &mut said).unwrap().contains("0x21 set"));
        assert_eq!(outcome(0x26, true, &mut said), None, "said before");
        assert!(outcome(0x27, true, &mut said).unwrap().contains("let go"));
        assert!(
            outcome(0x21, false, &mut said)
                .unwrap()
                .contains("no DualSense")
        );
        assert_eq!(outcome(0x27, false, &mut said), None);
        for mode in 0..=u8::MAX {
            assert!(known(mode) || decode(mode, &[0x55; 10]) == Trigger::Off);
        }
    }

    #[test]
    fn a_weapon_pulls_between_its_two_positions() {
        let bytes = [0b0100_1000, 0, 3, 0, 0, 0, 0, 0, 0, 0];
        for mode in [0x25, 0x22] {
            assert_eq!(
                decode(mode, &bytes),
                Trigger::Weapon {
                    start: 3.0 / 9.0,
                    end: 6.0 / 9.0,
                    strength: 0.5
                }
            );
        }
        let one_position = [0b0100_0000, 0, 3, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(decode(0x25, &one_position), Trigger::Off);
    }

    #[test]
    fn the_simple_modes_start_at_their_position() {
        let Trigger::Feedback(strengths) = decode(0x01, &[128, 255, 0, 0, 0, 0, 0, 0, 0, 0]) else {
            panic!("resistance");
        };
        assert_eq!(strengths[..5], [0.0; 5]);
        assert_eq!(strengths[5..], [1.0; 5]);
        assert_eq!(
            decode(0x02, &[0, 255, 255, 0, 0, 0, 0, 0, 0, 0]),
            Trigger::Weapon {
                start: 0.0,
                end: 1.0,
                strength: 1.0
            }
        );
    }

    #[test]
    fn whatever_a_game_sends_stays_between_0_and_1() {
        for mode in 0..=u8::MAX {
            for fill in [0, 1, 0x55, 0xAA, 0xFF] {
                let values = match decode(mode, &[fill; 10]) {
                    Trigger::Off => vec![],
                    Trigger::Feedback(strengths) => strengths.to_vec(),
                    Trigger::Weapon {
                        start,
                        end,
                        strength,
                    } => {
                        assert!(start < end, "{mode:#x}");
                        vec![start, end, strength]
                    }
                    Trigger::Vibration {
                        amplitudes,
                        frequency,
                    } => [&amplitudes[..], &[frequency]].concat(),
                };
                assert!(
                    values.iter().all(|v| (0.0..=1.0).contains(v)),
                    "{mode:#x} {fill:#x}: {values:?}"
                );
            }
        }
        for released in [0x00, 0x05, 0x23, 0x27, 0xFF] {
            assert_eq!(decode(released, &[0xFF; 10]), Trigger::Off);
        }
    }
}
