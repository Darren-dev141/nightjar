//! The host's stream extras the Control Center offers on the TV, kept as the desktop keeps them
//! (`desktop-media/src/stream/quick_suspend.rs`, `dvr.rs`): Quick Suspend pauses the game on the
//! PC (control message 0x554B), Instant Replay saves the PC's last moments or records
//! (0x554A). Each is offered only when the stream announced its message. Also the PC's night
//! mode and headphone surround switches.

use nightjar_core::http::HostClient;
use nightjar_core::http::native_api::audio::{Audio, AudioWrite, HEADPHONE_SURROUND, NIGHT_MODE, reason};
use nightjar_core::http::native_api::radeon::{Change, ControlState, Value};
use nightjar_desktop_config::clips;
use nightjar_desktop_config::strings::{tr, trf};
use nightjar_policy::quick_suspend as policy;
use rubylight_protocol::quick_suspend::{
    ClientRequest, HostState as SuspendReport, Op as SuspendOp, State as Suspend,
};
use rubylight_protocol::stream_dvr::{
    ClipResult, HostState as ReplayReport, Op as ReplayOp, Request as ReplayRequest,
    State as Replay,
};

#[derive(Default)]
pub struct QuickSuspend {
    pub offered: bool,
    state: Option<Suspend>,
    last_id: u32,
}

fn suspend_name(state: Suspend) -> &'static str {
    match state {
        Suspend::Unavailable => "unavailable",
        Suspend::Ready => "ready",
        Suspend::Suspended => "suspended",
        Suspend::Resuming => "resuming",
        Suspend::Refused => "refused",
    }
}

impl QuickSuspend {
    pub fn request(&mut self, op: SuspendOp) -> ClientRequest {
        self.last_id = self.last_id.wrapping_add(1).max(1);
        ClientRequest {
            flags: 0,
            request_id: self.last_id,
            op,
        }
    }

    /// The Power card: `Some(false)` offers Suspend game, `Some(true)` Resume game.
    pub fn tile(&self) -> Option<bool> {
        let name = suspend_name(self.state?);
        policy::tile(name).map(|_| policy::paused(name))
    }

    pub fn op_for(id: &str) -> SuspendOp {
        if id == policy::RESUME_TILE {
            SuspendOp::Resume
        } else {
            SuspendOp::Suspend
        }
    }

    pub fn is_tile(id: &str) -> bool {
        id == policy::RESUME_TILE || id == policy::SUSPEND_TILE
    }

    /// Takes the host's answer; the line to show, if any.
    pub fn answered(&mut self, report: SuspendReport) -> Option<&'static str> {
        if report.state == Suspend::Refused {
            let ours = report.request_id != 0 && report.request_id == self.last_id;
            return ours.then(|| tr(policy::refusal(report.reason.as_str()).en));
        }
        let was_paused = self
            .state
            .is_some_and(|s| policy::paused(suspend_name(s)));
        self.state = Some(report.state);
        if policy::paused(suspend_name(report.state)) && !was_paused {
            return Some(tr(policy::PAUSED.en));
        }
        (was_paused && report.state == Suspend::Ready).then(|| tr(policy::RESUMED.en))
    }
}

#[derive(Default)]
pub struct InstantReplay {
    pub offered: bool,
    state: Option<Replay>,
    last_id: u32,
    /// The request that stops the recording: its clip is the recording.
    stop_id: Option<u32>,
}

impl InstantReplay {
    pub fn request(&mut self, op: ReplayOp) -> ReplayRequest {
        self.last_id = self.last_id.wrapping_add(1).max(1);
        if op == ReplayOp::StopRecord {
            self.stop_id = Some(self.last_id);
        }
        // 0: the clip length the host is set to.
        ReplayRequest {
            request_id: self.last_id,
            op,
            duration_secs: 0,
        }
    }

    /// The Clips cards: `Some(recording)` while the host offers clips for this stream.
    pub fn offer(&self) -> Option<bool> {
        let usable = !matches!(self.state, None | Some(Replay::Off | Replay::Unsupported));
        (self.offered && usable).then_some(self.state == Some(Replay::Recording))
    }

    pub fn recording(&self) -> bool {
        self.state == Some(Replay::Recording)
    }

    pub fn state(&mut self, report: ReplayReport) {
        self.state = Some(report.state);
    }

    pub fn clip(&self, clip: &ClipResult) -> String {
        clips::result_text(clip, self.stop_id == Some(clip.request_id))
    }
}

/// The PC's night mode and headphone surround (Rubylight's `/audio`), kept as the desktop keeps
/// them (`desktop-media/src/stream/menu_extras.rs`): read as the stream controls open, so they
/// show the PC's state, and changed live for this stream.
#[derive(Default)]
pub struct HostAudio {
    /// The switches the PC offers this device, from its native capabilities; None until read.
    offered: Option<Vec<&'static str>>,
    audio: Option<Audio>,
    /// The PC offers switches but didn't say their state.
    unread: bool,
    /// A read or a change is on its way.
    pub busy: bool,
}

/// What came back from the PC for [`HostAudio`].
pub enum AudioAnswer {
    Read {
        offered: Option<Vec<&'static str>>,
        audio: Result<Option<Audio>, String>,
    },
    Changed(Result<Audio, String>),
}

/// One switch as the stream controls show it.
pub struct Switch {
    pub id: &'static str,
    pub on: bool,
    pub enabled: bool,
    /// Why this stream doesn't apply it now.
    pub note: Option<String>,
}

pub fn audio_label(id: &str) -> &'static str {
    if id == NIGHT_MODE { tr("Night mode") } else { tr("Headphone surround") }
}

/// The switches the PC offers, read once per stream, and their state now.
pub fn read_host_audio(client: &HostClient, offered: Option<Vec<&'static str>>) -> AudioAnswer {
    let offered = match offered {
        Some(offered) => offered,
        None => match client.native_capabilities() {
            Ok(capabilities) => {
                let allowed = capabilities.permissions.view || capabilities.permissions.launch;
                [NIGHT_MODE, HEADPHONE_SURROUND]
                    .into_iter()
                    .filter(|id| allowed && capabilities.features.iter().any(|f| f == id))
                    .collect()
            }
            Err(e) => {
                return AudioAnswer::Read {
                    offered: None,
                    audio: Err(e.to_string()),
                };
            }
        },
    };
    let audio = if offered.is_empty() {
        Ok(None)
    } else {
        client.audio().map(Some).map_err(|e| e.to_string())
    };
    AudioAnswer::Read {
        offered: Some(offered),
        audio,
    }
}

/// Turns one switch on or off for this stream.
pub fn write_host_audio(client: &HostClient, id: &str, on: bool) -> AudioAnswer {
    let write = AudioWrite {
        changes: vec![Change {
            id: id.into(),
            value: Value::Bool(on),
        }],
    };
    AudioAnswer::Changed(client.write_audio(&write).map_err(|e| crate::power::native_error(&e)))
}

impl HostAudio {
    /// Whether opening the stream controls should read the switches: not while one is on its way,
    /// nor again once the PC said it offers none.
    pub fn wants_read(&self) -> bool {
        !self.busy && !self.offered.as_ref().is_some_and(Vec::is_empty)
    }

    pub fn offered(&self) -> Option<Vec<&'static str>> {
        self.offered.clone()
    }

    /// The offered switches the PC's answer has, in the PC's state.
    pub fn switches(&self) -> Vec<Switch> {
        let (Some(offered), Some(audio)) = (&self.offered, &self.audio) else {
            return Vec::new();
        };
        offered
            .iter()
            .filter_map(|&id| {
                let setting = audio.settings.iter().find(|s| s.id == id)?;
                Some(Switch {
                    id,
                    on: setting.value == Some(Value::Bool(true)),
                    enabled: setting.state == ControlState::Configurable && !self.busy,
                    note: match setting.reason.as_deref() {
                        None => None,
                        Some(reason::NEXT_STREAM) => Some(tr("Applies next stream").to_owned()),
                        Some(_) => setting.message.clone(),
                    },
                })
            })
            .collect()
    }

    /// The line the menu shows when the PC offers switches but their state couldn't be read.
    pub fn problem(&self) -> Option<&'static str> {
        self.unread.then(|| tr("The PC’s audio settings could not be read"))
    }

    pub fn shown(&self) -> bool {
        !self.switches().is_empty() || self.problem().is_some()
    }

    /// Takes the PC's answer; a failed change is the text to show.
    pub fn answered(&mut self, answer: AudioAnswer) -> Result<(), String> {
        self.busy = false;
        match answer {
            AudioAnswer::Read { offered, audio } => {
                if offered.is_some() {
                    self.offered = offered;
                }
                match audio {
                    Ok(audio) => {
                        self.audio = audio;
                        self.unread = false;
                    }
                    Err(error) => {
                        crate::logf!("the PC's audio settings were not read: {error}");
                        self.audio = None;
                        self.unread = self.offered.as_ref().is_some_and(|o| !o.is_empty());
                    }
                }
            }
            AudioAnswer::Changed(Ok(audio)) => self.audio = Some(audio),
            AudioAnswer::Changed(Err(error)) => {
                return Err(trf("Could not change the PC’s audio: {}", &[&error]));
            }
        }
        Ok(())
    }
}
