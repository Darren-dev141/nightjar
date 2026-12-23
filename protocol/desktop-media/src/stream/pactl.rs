//! What kind of output the sound comes out of on Linux, from `pactl`, which PipeWire's and
//! PulseAudio's desktops have. SDL has no word for it. Without `pactl`, and for all it doesn't
//! say, the output is of an unknown kind.

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use nightjar_policy::spatial_sound::{Device, Output};
use serde::Deserialize;

/// A sound server that hangs doesn't hold up the start of a stream for longer, however many
/// questions there are.
const PATIENCE: Duration = Duration::from_millis(500);

#[derive(Default, Deserialize)]
#[serde(default)]
struct Sink {
    name: String,
    description: String,
    active_port: Option<String>,
    ports: Vec<Port>,
    properties: Properties,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Port {
    name: String,
    r#type: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Properties {
    #[serde(rename = "device.form_factor")]
    form: String,
    #[serde(rename = "device.bus")]
    bus: String,
}

/// The kind a name stands for: a port's type or name, a device's form or a sink's name.
fn named(name: &str) -> Output {
    let name = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["headphone", "headset", "hands-free", "handsfree"]) {
        Output::Headphones
    } else if has(&["speaker", "hdmi", "displayport", "spdif", "iec958"])
        || ["tv", "hifi", "car", "portable"].contains(&name.as_str())
    {
        Output::Speakers
    } else {
        Output::Unknown
    }
}

impl Sink {
    fn kind(&self) -> Output {
        let form = named(&self.properties.form);
        if form != Output::Unknown {
            return form;
        }
        let port = self.active_port.as_deref().unwrap_or_default();
        let port_type = self.ports.iter().find(|p| p.name == port);
        let kind = [port_type.map_or("", |p| &p.r#type), port, &self.name]
            .into_iter()
            .map(named)
            .find(|kind| *kind != Output::Unknown)
            .unwrap_or_default();
        // Many USB headsets call their only output a speaker.
        if kind == Output::Speakers && self.properties.bus == "usb" {
            return Output::Unknown;
        }
        kind
    }
}

/// The kind of the output `wanted` (SDL's name for it, empty for the default one) in `pactl`'s
/// list of sinks.
fn kind(sinks: &[u8], default: &str, wanted: &str) -> Output {
    let sinks: Vec<Sink> = serde_json::from_slice(sinks).unwrap_or_default();
    let wanted = wanted.trim();
    sinks
        .iter()
        .find(|sink| {
            if wanted.is_empty() {
                sink.name == default.trim()
            } else {
                sink.description == wanted
            }
        })
        .map_or(Output::Unknown, Sink::kind)
}

fn pactl(args: &[&str]) -> Command {
    let mut command = Command::new("pactl");
    // Numbers with a comma make its JSON invalid, and its words for events are translated. Names
    // of outputs come as they are.
    crate::amd_decode::for_child(&mut command)
        .env("LC_ALL", "C")
        .args(args);
    command
}

fn ask(question: Command, until: Instant) -> Vec<u8> {
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Vec::new();
    }
    crate::clipboard_files::run_with_timeout(question, left)
        .filter(|answer| answer.status.success())
        .map(|answer| answer.stdout)
        .unwrap_or_default()
}

/// What the sound server says about the output named `wanted` (empty is the default one).
pub(super) fn probe(wanted: &str) -> Device {
    probe_with(wanted, PATIENCE, pactl)
}

fn probe_with(wanted: &str, patience: Duration, pactl: impl Fn(&[&str]) -> Command) -> Device {
    let until = Instant::now() + patience;
    let default = if wanted.trim().is_empty() {
        ask(pactl(&["get-default-sink"]), until)
    } else {
        Vec::new()
    };
    let sinks = ask(pactl(&["-f", "json", "list", "sinks"]), until);
    Device {
        output: kind(&sinks, &String::from_utf8_lossy(&default), wanted),
        ..Device::default()
    }
}

/// `pactl` telling of every change until it is killed. None without it.
pub(super) fn events() -> Option<Child> {
    pactl(&["subscribe"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// Whether an event may mean another output: a sink, its card, or the server's default. The
/// streams that play ("sink-input") are none.
fn about_outputs(event: &str) -> bool {
    [" on sink #", " on card #", " on server"]
        .iter()
        .any(|what| event.contains(what))
}

/// Calls `look` for every event about outputs, until it says false or `events` ends.
pub(super) fn forward(events: Option<impl Read>, look: impl Fn() -> bool) {
    let Some(events) = events else { return };
    for event in BufReader::new(events).lines() {
        let Ok(event) = event else { return };
        if about_outputs(&event) && !look() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sinks(port: &str, port_type: &str, form: &str, bus: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!([
            { "index": 1, "name": "other", "description": "Other", "ports": [], "active_port": null,
              "properties": {} },
            { "index": 2, "name": "alsa_output.pci.analog-stereo", "description": "Built-in Audio",
              "active_port": port,
              "ports": [
                { "name": "another", "type": "HDMI", "availability": "not available" },
                { "name": port, "type": port_type, "availability": "available" },
              ],
              "properties": { "device.form_factor": form, "device.bus": bus } },
        ]))
        .unwrap()
    }

    #[test]
    fn the_port_in_use_tells_headphones_from_loudspeakers() {
        let of = |port, port_type, form, bus| {
            let sinks = sinks(port, port_type, form, bus);
            let default = kind(&sinks, "alsa_output.pci.analog-stereo\n", "");
            assert_eq!(
                kind(&sinks, "", "Built-in Audio"),
                default,
                "picked by name"
            );
            default
        };
        for (port, port_type, form, bus, output) in [
            (
                "analog-output-headphones",
                "Headphones",
                "internal",
                "pci",
                Output::Headphones,
            ),
            (
                "analog-output-speaker",
                "Speaker",
                "internal",
                "pci",
                Output::Speakers,
            ),
            (
                "[Out] Headphones",
                "Unknown",
                "internal",
                "pci",
                Output::Headphones,
            ),
            ("hdmi-output-1", "HDMI", "", "pci", Output::Speakers),
            (
                "headset-output",
                "Headset",
                "headset",
                "bluetooth",
                Output::Headphones,
            ),
            (
                "speaker-output",
                "Speaker",
                "speaker",
                "bluetooth",
                Output::Speakers,
            ),
            ("analog-output", "Analog", "", "usb", Output::Unknown),
            (
                "analog-output-speaker",
                "Speaker",
                "",
                "usb",
                Output::Unknown,
            ),
            (
                "analog-output-speaker",
                "Speaker",
                "headset",
                "usb",
                Output::Headphones,
            ),
            (
                "analog-output-lineout",
                "Line",
                "internal",
                "pci",
                Output::Unknown,
            ),
        ] {
            assert_eq!(
                of(port, port_type, form, bus),
                output,
                "{port} {form} {bus}"
            );
        }
    }

    #[test]
    fn an_answer_that_is_none_leaves_the_kind_unknown() {
        for answer in ["", "[", "{}", "[{}]", r#"[{"name":"a","ports":null}]"#] {
            assert_eq!(kind(answer.as_bytes(), "a", ""), Output::Unknown);
        }
        let list = sinks("hdmi-output-1", "HDMI", "", "pci");
        assert_eq!(kind(&list, "gone", ""), Output::Unknown);
        assert_eq!(
            kind(&list, "alsa_output.pci.analog-stereo", "Gone"),
            Output::Unknown
        );
    }

    /// A `pactl` that answers every question with a script of `sh`.
    fn answering(script: impl Fn(&str) -> String) -> impl Fn(&[&str]) -> Command {
        move |args| {
            let mut command = Command::new("sh");
            command.arg("-c").arg(script(args[0]));
            command
        }
    }

    #[test]
    fn a_sound_server_that_hangs_is_given_up_once_for_all_questions() {
        let list = String::from_utf8(sinks("hdmi-output-1", "HDMI", "", "pci")).unwrap();
        let answers = |question: &str| match question {
            "get-default-sink" => "echo alsa_output.pci.analog-stereo".to_owned(),
            _ => format!("echo '{list}'"),
        };
        let quick = probe_with("", Duration::from_secs(20), answering(answers));
        assert_eq!(quick.output, Output::Speakers);
        // The first question takes nearly all of the time, so the second has only the rest.
        let started = Instant::now();
        let slow = answering(|question| match question {
            "get-default-sink" => "sleep 1.8; echo a".into(),
            _ => "sleep 20".into(),
        });
        assert_eq!(
            probe_with("", Duration::from_secs(2), slow).output,
            Output::Unknown
        );
        let took = started.elapsed();
        assert!(took < Duration::from_millis(3500), "{took:?}");
    }

    #[test]
    fn the_players_locale_changes_nothing_in_its_answers() {
        let command = pactl(&["subscribe"]);
        let all = command.get_envs().find(|(name, _)| *name == "LC_ALL");
        assert_eq!(all.and_then(|(_, value)| value), Some("C".as_ref()));
    }

    #[test]
    fn only_events_about_outputs_lead_to_a_look() {
        let events = "Event 'change' on sink-input #81\n\
            Event 'change' on sink #56\n\
            Event 'new' on source #57\n\
            Event 'change' on server #0\n\
            Event 'new' on client #90\n\
            Event 'change' on card #44\n";
        let looks = std::cell::Cell::new(0);
        forward(Some(events.as_bytes()), || {
            looks.set(looks.get() + 1);
            true
        });
        assert_eq!(looks.get(), 3);
        forward(Some(events.as_bytes()), || {
            looks.set(looks.get() + 1);
            false
        });
        assert_eq!(looks.get(), 4, "nobody listens any more");
    }
}
