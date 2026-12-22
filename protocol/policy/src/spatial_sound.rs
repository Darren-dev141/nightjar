//! Spatial sound: who places a game's surround around the player, this device or the PC, and
//! what the stream asks the PC for. One of them does it, never both: sound that is placed twice
//! loses its direction.
//!
//! A device that places surround itself on the output in use gets the game's surround channels.
//! Any other headphones get the PC's own rendering (Rubylight's "Headphone surround") as stereo.
//! Loudspeakers get neither, since sound made for headphones is wrong there. With the setting off
//! the stream asks for exactly what it would without this module.

/// What the sound comes out of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Output {
    Headphones,
    Speakers,
    /// The system doesn't say. The player switched spatial sound on, so it counts as headphones.
    #[default]
    Unknown,
}

/// What this device says about the output in use, asked each time and never assumed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub output: Output,
    /// The system places 7.1 around the listener on this output, and that is switched on.
    pub renders: bool,
    /// It also places 7.1.4's four height channels.
    pub height: bool,
    /// The headphones report head movement to it.
    pub head_tracking: bool,
}

/// What the PC offers this device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pc {
    /// `audio.headphone_surround` in its native API.
    pub headphone_surround: bool,
    /// 7.1.4 sound.
    pub layout_714: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    Nobody,
    Device,
    Pc,
}

/// What a stream starts with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub by: By,
    /// The channels to ask for instead of the player's own choice; `None` keeps that.
    pub channels: Option<u8>,
    /// The PC's headphone surround for this stream; `None` leaves it to the PC.
    pub headphone_surround: Option<bool>,
}

pub fn plan(on: bool, device: Device, pc: Pc) -> Plan {
    if !on {
        return Plan::default();
    }
    if device.renders {
        return Plan {
            by: By::Device,
            channels: Some(if device.height && pc.layout_714 {
                12
            } else {
                8
            }),
            headphone_surround: pc.headphone_surround.then_some(false),
        };
    }
    if device.output == Output::Speakers || !pc.headphone_surround {
        return Plan::default();
    }
    Plan {
        by: By::Pc,
        channels: Some(2),
        headphone_surround: Some(true),
    }
}

/// The PC's headphone surround to write while a stream runs, after the output went from `was` to
/// `now`: off on loudspeakers and on again on headphones. `None` when the PC doesn't render this
/// stream or has it that way already (`pc_on`), and between two outputs of a kind, which leaves
/// what the player switched in the menu alone.
pub fn follow(by: By, was: Output, now: Output, pc_on: bool) -> Option<bool> {
    let wanted = now != Output::Speakers;
    (by == By::Pc && wanted != (was != Output::Speakers) && wanted != pc_on).then_some(wanted)
}

/// What the player reads about the running stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    Device,
    DeviceHeadTracking,
    Pc,
    /// Loudspeakers, or headphones neither side can do it for.
    NotHere,
    /// The output changed: the next stream can do it.
    NextStream,
}

impl State {
    pub const ALL: [Self; 6] = [
        Self::Off,
        Self::Device,
        Self::DeviceHeadTracking,
        Self::Pc,
        Self::NotHere,
        Self::NextStream,
    ];

    /// Its place in [`Self::ALL`], as Android reads it.
    pub fn code(self) -> i32 {
        self as i32
    }

    /// The English text; empty with the setting off.
    pub fn text(self) -> &'static str {
        match self {
            Self::Off => "",
            Self::Device => "Spatial sound: this device does it",
            Self::DeviceHeadTracking => "Spatial sound: this device does it, with head tracking",
            Self::Pc => "Spatial sound: your PC does it",
            Self::NotHere => "Spatial sound: not on this output",
            Self::NextStream => "Spatial sound: from the next stream",
        }
    }
}

/// The state of a stream that plays `channels`, with the output as it is now. `pc_active` is
/// the PC's answer: headphone surround is on and applies to this stream.
pub fn state(on: bool, channels: u8, device: Device, pc: Pc, pc_active: bool) -> State {
    if !on {
        return State::Off;
    }
    if channels > 2 && device.renders {
        return if device.head_tracking {
            State::DeviceHeadTracking
        } else {
            State::Device
        };
    }
    if channels == 2 && pc_active && device.output != Output::Speakers {
        return State::Pc;
    }
    if plan(on, device, pc).by == By::Nobody {
        State::NotHere
    } else {
        State::NextStream
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUBYLIGHT: Pc = Pc {
        headphone_surround: true,
        layout_714: true,
    };
    const OUTPUTS: [Output; 3] = [Output::Headphones, Output::Speakers, Output::Unknown];

    fn device(output: Output, renders: bool) -> Device {
        Device {
            output,
            renders,
            ..Default::default()
        }
    }

    fn every_case() -> impl Iterator<Item = (Device, Pc)> {
        (0..OUTPUTS.len() * 32).map(|i| {
            let (output, bits) = (OUTPUTS[i / 32], i % 32);
            (
                Device {
                    output,
                    renders: bits & 1 != 0,
                    height: bits & 2 != 0,
                    head_tracking: bits & 4 != 0,
                },
                Pc {
                    headphone_surround: bits & 8 != 0,
                    layout_714: bits & 16 != 0,
                },
            )
        })
    }

    #[test]
    fn switched_off_nothing_is_asked_for_or_shown() {
        for (device, pc) in every_case() {
            assert_eq!(plan(false, device, pc), Plan::default());
            assert_eq!(state(false, 8, device, pc, true), State::Off);
        }
    }

    #[test]
    fn a_device_that_can_gets_the_channels_and_the_pc_stays_out() {
        let phone = device(Output::Headphones, true);
        assert_eq!(
            plan(true, phone, RUBYLIGHT),
            Plan {
                by: By::Device,
                channels: Some(8),
                headphone_surround: Some(false),
            }
        );
        // A receiver behind Windows' own Atmos setting is no headphones, and can do it too.
        assert_eq!(
            plan(true, device(Output::Speakers, true), Pc::default()),
            Plan {
                by: By::Device,
                channels: Some(8),
                headphone_surround: None,
            }
        );
    }

    #[test]
    fn height_needs_the_device_and_the_pc() {
        let tall = Device {
            height: true,
            ..device(Output::Headphones, true)
        };
        assert_eq!(plan(true, tall, RUBYLIGHT).channels, Some(12));
        let plain = Pc {
            layout_714: false,
            ..RUBYLIGHT
        };
        assert_eq!(plan(true, tall, plain).channels, Some(8));
        assert_eq!(
            plan(true, device(Output::Headphones, true), RUBYLIGHT).channels,
            Some(8)
        );
    }

    #[test]
    fn other_headphones_get_the_pcs_rendering_and_speakers_nothing() {
        for output in [Output::Headphones, Output::Unknown] {
            assert_eq!(
                plan(true, device(output, false), RUBYLIGHT),
                Plan {
                    by: By::Pc,
                    channels: Some(2),
                    headphone_surround: Some(true),
                }
            );
            assert_eq!(
                plan(true, device(output, false), Pc::default()),
                Plan::default()
            );
        }
        assert_eq!(
            plan(true, device(Output::Speakers, false), RUBYLIGHT),
            Plan::default()
        );
    }

    #[test]
    fn the_device_and_the_pc_never_both_place_the_sound() {
        for (device, pc) in every_case() {
            let plan = plan(true, device, pc);
            match plan.by {
                By::Device => {
                    assert!(plan.channels > Some(2));
                    assert_ne!(plan.headphone_surround, Some(true));
                }
                By::Pc => {
                    assert!(!device.renders);
                    assert_eq!(plan.channels, Some(2));
                }
                By::Nobody => assert_eq!(plan, Plan::default()),
            }
        }
    }

    #[test]
    fn a_new_output_switches_the_pcs_rendering_but_nothing_else() {
        let (buds, speakers) = (Output::Headphones, Output::Speakers);
        assert_eq!(follow(By::Pc, buds, speakers, true), Some(false));
        assert_eq!(follow(By::Pc, buds, speakers, false), None);
        assert_eq!(follow(By::Pc, speakers, buds, false), Some(true));
        assert_eq!(follow(By::Pc, speakers, buds, true), None);
        assert_eq!(
            follow(By::Pc, buds, Output::Unknown, false),
            None,
            "the player switched it off in the menu"
        );
        for by in [By::Nobody, By::Device] {
            for was in OUTPUTS {
                for now in OUTPUTS {
                    assert_eq!(follow(by, was, now, true), None);
                    assert_eq!(follow(by, was, now, false), None);
                }
            }
        }
    }

    #[test]
    fn the_state_says_who_does_it_now() {
        let can = device(Output::Headphones, true);
        let tracked = Device {
            head_tracking: true,
            ..can
        };
        let plain = device(Output::Headphones, false);
        let speakers = device(Output::Speakers, false);
        let of = |channels, device, active| state(true, channels, device, RUBYLIGHT, active);
        assert_eq!(of(8, can, false), State::Device);
        assert_eq!(of(12, tracked, false), State::DeviceHeadTracking);
        assert_eq!(of(2, plain, true), State::Pc);
        // Pulled out: the speakers play the stream, nobody places it.
        assert_eq!(of(8, speakers, false), State::NotHere);
        assert_eq!(of(2, speakers, true), State::NotHere);
        // Plugged in after a start on speakers, or the PC says it doesn't apply yet.
        assert_eq!(of(2, can, false), State::NextStream);
        assert_eq!(of(2, plain, false), State::NextStream);
        assert_eq!(of(8, plain, false), State::NextStream);
        assert_eq!(
            state(true, 2, plain, Pc::default(), false),
            State::NotHere,
            "no next stream would do it either"
        );
    }

    #[test]
    fn a_state_keeps_its_number_and_says_something() {
        for (code, state) in State::ALL.into_iter().enumerate() {
            assert_eq!(state.code(), code as i32);
            assert_eq!(state.text().is_empty(), state == State::Off);
        }
    }
}
