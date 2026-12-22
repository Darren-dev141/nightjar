//! Spatial sound in a stream (`nightjar_policy::spatial_sound` decides): what this device says
//! about its output, what the launch asks the PC for, and what happens when the output changes.
//!
//! Windows' spatial sound and Apple's spatial mixer place surround themselves. SDL has no word
//! for it, so on Linux and webOS the PC's headphone surround does it.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use nightjar_core::http::native_api::audio::{Audio, HEADPHONE_SURROUND};
use nightjar_core::http::native_api::radeon::{ControlState, Value};
use nightjar_core::http::{AppRole, Feature, HostCapabilities};
use nightjar_policy::spatial_sound::{self as policy, By, Device, Output, Pc, Plan, State};

use super::Streaming;
use super::menu_extras::audio_write;
use super::pipeline::Notice;
use crate::config::Settings;

/// How long outputs may come and go before the system is asked: it lists several at once, and
/// moves the sound a moment later.
const SETTLES: Duration = Duration::from_millis(500);

/// What a stream started with, part of its `Facts`.
#[derive(Clone, Debug, Default)]
pub struct Start {
    on: bool,
    pc: Pc,
    device: Device,
    pub plan: Plan,
    /// The channels the stream has.
    channels: u8,
    output_device: String,
    microphone: bool,
}

impl Start {
    /// Asks the device and decides, before the launch. Off, and for a stream without sound of its
    /// own, nothing is asked and nothing changes.
    pub fn of(settings: &Settings, role: AppRole, capabilities: &HostCapabilities) -> Self {
        if !settings.spatial_sound || settings.mute_audio || role != AppRole::Stream {
            return Self::default();
        }
        let device = probe(&settings.audio_output_device, settings.microphone);
        let start = Self {
            output_device: settings.audio_output_device.clone(),
            microphone: settings.microphone,
            ..Self::with(
                device,
                Pc {
                    headphone_surround: capabilities.has(Feature::HeadphoneSurround),
                    layout_714: capabilities.has(Feature::Surround714),
                },
            )
        };
        eprintln!("nightjar: spatial sound: {}", start.line());
        start
    }

    fn with(device: Device, pc: Pc) -> Self {
        Self {
            on: true,
            pc,
            device,
            plan: policy::plan(true, device, pc),
            ..Self::default()
        }
    }

    fn line(&self) -> String {
        let Device {
            output, renders, ..
        } = self.device;
        let who = match (self.plan.by, self.plan.channels) {
            (By::Device, Some(channels)) => format!("this device places {channels} channels"),
            (By::Pc, _) => "the PC renders for headphones".into(),
            _ if self.pc.headphone_surround => "nobody places it, as on any stream".into(),
            _ => "nobody places it, and the PC offers no headphone surround".into(),
        };
        format!("output {output:?}, places surround itself: {renders}; {who}")
    }

    /// Told once the stream's channels are settled.
    pub fn plays(mut self, channels: u8) -> Self {
        self.channels = channels;
        self
    }

    /// The stream's own output places the channels.
    pub fn on_device(&self) -> bool {
        self.plan.by == By::Device
    }

    /// Somebody places the sound, so it comes in the form that side takes.
    pub fn placed(&self) -> bool {
        self.plan.by != By::Nobody
    }
}

/// What this device says about the output named `wanted` (empty is the default one).
/// `microphone`: on iOS a microphone leaves the sound to SDL, which places nothing.
fn probe(wanted: &str, microphone: bool) -> Device {
    #[cfg(windows)]
    {
        let _ = microphone;
        super::wasapi::probe(wanted)
    }
    #[cfg(target_vendor = "apple")]
    {
        super::coreaudio::probe(wanted, microphone)
    }
    #[cfg(not(any(windows, target_vendor = "apple")))]
    {
        let _ = (wanted, microphone);
        Device::default()
    }
}

/// What a look at the output while the stream runs came to.
pub struct Look {
    device: Device,
    /// The output the PC's rendering now fits; the old one when the PC couldn't be told.
    followed: Output,
    /// The PC's last word, when it was asked.
    audio: Option<Audio>,
}

/// The output as it is now.
#[derive(Debug)]
pub struct Live {
    device: Device,
    followed: Output,
    /// The last `audio_devices_changed` generation looked at.
    generation: u64,
    due: Option<Instant>,
    busy: bool,
}

impl Live {
    pub fn new(start: &Start, generation: u64) -> Self {
        Self {
            device: start.device,
            followed: start.device.output,
            generation,
            due: None,
            busy: false,
        }
    }

    /// Whether to look now; every change of the outputs puts it off until they have settled.
    fn due(&mut self, generation: u64, now: Instant) -> bool {
        if generation != self.generation {
            self.generation = generation;
            self.due = Some(now + SETTLES);
        }
        if self.busy || self.due.is_none_or(|at| now < at) {
            return false;
        }
        self.due = None;
        true
    }

    fn looked(&mut self, look: &Look) {
        self.busy = false;
        self.device = look.device;
        self.followed = look.followed;
    }

    /// What the player reads. `placing`: the output places the channels right now. `surround`:
    /// the PC's headphone surround is on and applies; `None` before it answered.
    fn state(&self, start: &Start, placing: bool, surround: Option<bool>) -> State {
        if start.on && start.channels > 2 && self.device.renders && !placing {
            // An output that was to do it and doesn't is no promise for the next stream.
            return if start.on_device() {
                State::NotHere
            } else {
                State::NextStream
            };
        }
        let active = surround.unwrap_or(start.plan.by == By::Pc);
        policy::state(start.on, start.channels, self.device, start.pc, active)
    }
}

/// The PC's headphone surround in its answer: whether it is on, where it can be switched.
fn switchable(audio: &Audio) -> Option<bool> {
    let setting = audio.settings.iter().find(|s| s.id == HEADPHONE_SURROUND)?;
    (setting.state == ControlState::Configurable)
        .then_some(setting.value == Some(Value::Bool(true)))
}

/// Has the PC's rendering fit the output `device` describes, for a stream the PC renders.
fn follow(
    by: By,
    was: Output,
    device: Device,
    read: impl FnOnce() -> Result<Audio, String>,
    write: impl FnOnce(bool) -> Result<Audio, String>,
) -> Look {
    let mut look = Look {
        device,
        followed: was,
        audio: None,
    };
    if by != By::Pc {
        look.followed = device.output;
        return look;
    }
    let answer = read().and_then(|audio| {
        let wanted = switchable(&audio).and_then(|on| policy::follow(by, was, device.output, on));
        look.audio = Some(audio);
        let Some(on) = wanted else { return Ok(()) };
        eprintln!(
            "nightjar: spatial sound: the output changed; the PC's headphone surround goes {}",
            if on { "on" } else { "off" }
        );
        look.audio = Some(write(on)?);
        Ok(())
    });
    match answer {
        Ok(()) => look.followed = device.output,
        Err(error) => {
            eprintln!("nightjar: spatial sound: the PC's headphone surround stays: {error}");
        }
    }
    look
}

impl Streaming {
    /// Looks at the output again after a change, on a thread; called with the notices.
    pub(super) fn poll_spatial_sound(&mut self) {
        if !self.facts.spatial_sound.on {
            return;
        }
        let generation = self.shared.audio_devices_changed.load(Ordering::Acquire);
        if self.spatial_sound.due(generation, Instant::now()) {
            self.look_at_output();
        }
    }

    /// Asks the device about its output, and the PC to follow it. Also as the stream controls
    /// open: not every system tells of a new default output.
    pub(super) fn look_at_output(&mut self) {
        let start = &self.facts.spatial_sound;
        if !start.on || self.spatial_sound.busy {
            return;
        }
        let (by, was) = (start.plan.by, self.spatial_sound.followed);
        let (wanted, microphone) = (start.output_device.clone(), start.microphone);
        let (shared, client) = (self.shared.clone(), self.audio_client());
        self.spatial_sound.busy = true;
        if let Err(error) = std::thread::Builder::new()
            .name("spatial-sound".into())
            .spawn(move || {
                let device = probe(&wanted, microphone);
                let no_client = || "the PC can't be asked".to_owned();
                let look = follow(
                    by,
                    was,
                    device,
                    || {
                        let client = client.as_ref().ok_or_else(no_client)?;
                        client.audio().map_err(|e| e.to_string())
                    },
                    |on| {
                        let client = client.as_ref().ok_or_else(no_client)?;
                        client
                            .write_audio(&audio_write(HEADPHONE_SURROUND, on))
                            .map_err(|e| e.to_string())
                    },
                );
                shared.notify(Notice::SpatialSound(look));
            })
        {
            self.spatial_sound.busy = false;
            eprintln!("nightjar: could not look at the audio output: {error}");
        }
    }

    pub(super) fn looked_at_output(&mut self, look: Look) {
        self.spatial_sound.looked(&look);
        if let Some(audio) = look.audio {
            self.host_audio.now(audio);
        }
        self.needs_redraw = true;
    }

    /// The stream menu's line; empty with the setting off.
    pub fn spatial_sound_text(&self) -> &'static str {
        self.spatial_sound
            .state(
                &self.facts.spatial_sound,
                self.shared.sound_placed.load(Ordering::Acquire),
                self.host_audio.headphone_surround(),
            )
            .text()
    }

    /// This device was asked to place the sound, so the PC's headphone surround isn't offered.
    pub fn device_places_sound(&self) -> bool {
        self.facts.spatial_sound.on_device()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUBYLIGHT: Pc = Pc {
        headphone_surround: true,
        layout_714: true,
    };

    fn device(output: Output, renders: bool) -> Device {
        Device {
            output,
            renders,
            height: renders,
            head_tracking: false,
        }
    }

    fn answer(on: bool, state: &str) -> Audio {
        serde_json::from_value(serde_json::json!({
            "revision": 3,
            "settings": [{ "id": "audio.headphone_surround", "group": "sound", "kind": "toggle",
                "state": state, "value": on }],
        }))
        .unwrap()
    }

    #[test]
    fn a_stream_without_the_setting_or_without_sound_asks_for_nothing() {
        let capabilities = HostCapabilities::default();
        let mut settings = Settings::default();
        assert!(!settings.spatial_sound, "off by default");
        let untouched = |settings: &Settings, role| {
            let start = Start::of(settings, role, &capabilities);
            !start.on && start.plan == Plan::default()
        };
        assert!(untouched(&settings, AppRole::Stream));
        settings.spatial_sound = true;
        assert!(untouched(&settings, AppRole::InputOnly));
        settings.mute_audio = true;
        assert!(untouched(&settings, AppRole::Stream));
    }

    #[test]
    fn a_run_of_changes_is_looked_at_once_after_it_settled() {
        let start = Start::with(device(Output::Headphones, false), RUBYLIGHT);
        let mut live = Live::new(&start, 4);
        let now = Instant::now();
        assert!(!live.due(4, now + SETTLES * 10), "nothing changed");
        assert!(!live.due(5, now));
        assert!(!live.due(6, now + SETTLES / 2), "another one puts it off");
        assert!(!live.due(6, now + SETTLES));
        assert!(live.due(6, now + SETTLES * 2));
        assert!(!live.due(6, now + SETTLES * 3), "once");
        // A change while a look runs is looked at after it.
        live.busy = true;
        assert!(!live.due(7, now + SETTLES * 4));
        assert!(!live.due(7, now + SETTLES * 6));
        live.busy = false;
        assert!(live.due(7, now + SETTLES * 6));
    }

    #[test]
    fn headphones_pulled_out_switch_the_pcs_rendering_off() {
        let look = follow(
            By::Pc,
            Output::Headphones,
            device(Output::Speakers, false),
            || Ok(answer(true, "configurable")),
            |on| {
                assert!(!on);
                Ok(answer(on, "configurable"))
            },
        );
        assert_eq!(look.followed, Output::Speakers);
        assert_eq!(look.audio.as_ref().and_then(switchable), Some(false));
    }

    #[test]
    fn a_pc_that_refuses_or_is_silent_is_asked_again_after_the_next_change() {
        let speakers = device(Output::Speakers, false);
        let silent = follow(
            By::Pc,
            Output::Headphones,
            speakers,
            || Err("timed out".into()),
            |_| panic!("nothing is written unread"),
        );
        assert_eq!(silent.followed, Output::Headphones);
        assert!(silent.audio.is_none());
        let refused = follow(
            By::Pc,
            Output::Headphones,
            speakers,
            || Ok(answer(true, "configurable")),
            |_| Err("refused".into()),
        );
        assert_eq!(refused.followed, Output::Headphones);
        assert_eq!(refused.audio.as_ref().and_then(switchable), Some(true));
        let locked = follow(
            By::Pc,
            Output::Headphones,
            speakers,
            || Ok(answer(true, "read_only")),
            |_| panic!("the PC doesn't let it be switched"),
        );
        assert_eq!(locked.followed, Output::Speakers);
    }

    #[test]
    fn the_pc_is_never_asked_for_a_stream_it_does_not_render() {
        for by in [By::Nobody, By::Device] {
            let look = follow(
                by,
                Output::Headphones,
                device(Output::Speakers, false),
                || panic!("not asked"),
                |_| panic!("not written"),
            );
            assert_eq!(look.followed, Output::Speakers);
        }
    }

    #[test]
    fn the_menu_says_what_the_output_does_not_what_was_planned() {
        let can = device(Output::Headphones, true);
        let start = Start::with(can, RUBYLIGHT).plays(12);
        assert_eq!(start.plan.channels, Some(12));
        let live = Live::new(&start, 0);
        assert_eq!(live.state(&start, true, None), State::Device);
        assert_eq!(live.state(&start, false, None), State::NotHere);
        // The player's own 7.1, started on speakers; headphones came later.
        let own = Start::with(device(Output::Speakers, false), RUBYLIGHT).plays(8);
        let mut live = Live::new(&own, 0);
        assert_eq!(live.state(&own, false, None), State::NotHere);
        live.device = can;
        assert_eq!(live.state(&own, false, None), State::NextStream);
        // The PC renders: so it was asked, until it says otherwise.
        let pc = Start::with(device(Output::Unknown, false), RUBYLIGHT).plays(2);
        let live = Live::new(&pc, 0);
        assert_eq!(live.state(&pc, false, None), State::Pc);
        assert_eq!(live.state(&pc, false, Some(true)), State::Pc);
        assert_eq!(live.state(&pc, false, Some(false)), State::NextStream);
        let off = Start::default().plays(2);
        assert_eq!(Live::new(&off, 0).state(&off, false, None), State::Off);
    }
}
