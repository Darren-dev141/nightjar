//! The settings an AI assistant may read and propose in Nightjar: the ones that
//! shape the stream's picture and its way here. Never a permission, a PC, a
//! shortcut, an account or a folder. The host's list is
//! `rust/core/session/src/assist/tunables.rs`.
//!
//! A value travels as short text (`true`, `60`, `Hevc`). An empty one is the
//! default. The settings are this app's own: a PC, game or profile with its own
//! value keeps it, and a running stream keeps what it started with.

use rubylight_native_api::mcp_ipc::assist::proposals::{Change, MAX_CHANGES, Step};
use rubylight_native_api::mcp_ipc::assist::{AssistChange, shown};
use serde_json::{Value, json};

use crate::config::{Settings, apply_field, capture_field};
use crate::stream_types::{NATIVE_SCALES, normalize_native_scale};
use crate::strings::en;

/// The longest reason the player reads with a proposal.
const MAX_REASON: usize = 300;
/// One setting to the assistant that is three in the file.
const RESOLUTION: &str = "resolution";

enum Kind {
    Switch,
    /// 0 is Automatic, else a number in this range.
    Number(u32, u32),
    /// The file's value and the word the settings page shows.
    Choice(&'static [(&'static str, &'static str)]),
    Resolution,
}

struct Tunable {
    setting: &'static str,
    /// The name on the settings page.
    label: &'static str,
    /// For the assistant only.
    about: &'static str,
    kind: Kind,
}

const fn tunable(
    setting: &'static str,
    label: &'static str,
    about: &'static str,
    kind: Kind,
) -> Tunable {
    Tunable {
        setting,
        label,
        about,
        kind,
    }
}

/// The frame pacing's choices, Ultra low latency first: Apple's displays go without it.
const PACINGS: &[(&str, &str)] = if cfg!(target_vendor = "apple") {
    ALL_PACINGS.split_at(1).1
} else {
    ALL_PACINGS
};
const ALL_PACINGS: &[(&str, &str)] = &[
    ("Ultra", en("Ultra low latency")),
    ("Latency", en("Low latency")),
    ("Balanced", en("Balanced")),
    ("CapFps", en("Balanced with FPS limit")),
    ("Smoothness", en("Smoothest video (more delay)")),
];

const TUNABLES: [Tunable; 15] = [
    tunable(
        RESOLUTION,
        en("Resolution"),
        "native, a share of it (85%, 75%, 67%, 50%) or a size such as 1920x1080. Fewer pixels need less bitrate, encoding and decoding.",
        Kind::Resolution,
    ),
    tunable(
        "fps",
        en("Frame rate"),
        "Frames a second; 0 follows this display.",
        Kind::Number(10, 500),
    ),
    tunable(
        "bitrate_kbps",
        en("Bitrate"),
        "In kbit/s; 0 picks one for the size, rate and codec. Lower it when the network loses packets, raise it when the picture is blocky without loss.",
        Kind::Number(2_000, 500_000),
    ),
    tunable(
        "lower_bitrate",
        en("Adaptive bitrate"),
        "Who lowers the bitrate when the network struggles.",
        Kind::Choice(&[
            ("pc", en("PC default")),
            ("sooner", en("Aggressive")),
            ("keep", en("Off (fixed bitrate)")),
        ]),
    ),
    tunable(
        "codec",
        en("Video codec"),
        "H.264 decodes on nearly everything, HEVC and AV1 look better at the same bitrate.",
        Kind::Choice(&[
            ("Auto", en("Automatic")),
            ("H264", "H.264"),
            ("Hevc", "HEVC"),
            ("Av1", "AV1"),
        ]),
    ),
    tunable(
        "decoder",
        en("Video decoding"),
        "Software decodes on the processor: only for a graphics driver that fails.",
        Kind::Choice(&[("Auto", en("Automatic")), ("Software", en("Software"))]),
    ),
    tunable(
        "hdr",
        en("HDR"),
        "Needs an HDR display here and HDR on the PC. Off cures washed-out colors.",
        Kind::Switch,
    ),
    tunable(
        "prefer_yuv444",
        en("4:4:4 full color"),
        "Crisp colored text, for more bitrate and decoding work.",
        Kind::Switch,
    ),
    tunable(
        "frame_pacing",
        en("Frame pacing"),
        "How decoded frames wait for the display when it has no variable refresh rate.",
        Kind::Choice(PACINGS),
    ),
    tunable(
        "vsync",
        en("V-Sync"),
        "No tearing, for up to one refresh of delay.",
        Kind::Switch,
    ),
    tunable(
        "vrr",
        en("Variable refresh rate"),
        "For a G-Sync, FreeSync or HDMI VRR display: the display follows the stream.",
        Kind::Switch,
    ),
    tunable(
        "phase_lock",
        en("Display phase lock"),
        "The PC times its captures to this display's refresh.",
        Kind::Switch,
    ),
    tunable(
        "error_correction",
        en("Error correction (FEC)"),
        "Host, Auto, or a fixed share in percent. Repairs lost packets with a part of the bitrate.",
        Kind::Choice(&[
            ("Host", en("PC’s setting")),
            ("Auto", en("Automatic")),
            ("10", "10 %"),
            ("20", "20 %"),
            ("30", "30 %"),
            ("50", "50 %"),
        ]),
    ),
    tunable(
        "wifi_keepawake",
        en("Keep Wi-Fi awake"),
        "Against short, regular hitches because this device's Wi-Fi sleeps between pictures. Off by default. Not for a stutter every few seconds: that is usually the router looking for a channel.",
        Kind::Switch,
    ),
    tunable(
        "audio",
        en("Audio channels"),
        "Stereo is the safe choice when there is no sound or a channel is missing.",
        Kind::Choice(&[
            ("Stereo", en("Stereo")),
            ("Surround51", "5.1"),
            ("Surround71", "7.1"),
        ]),
    ),
];

fn find(setting: &str) -> Option<&'static Tunable> {
    TUNABLES.iter().find(|tunable| tunable.setting == setting)
}

/// The settings file's value as the assistant and [`Change`] write it.
fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        // `{"Percent": 20}`
        Value::Object(fields) => fields.values().next().map(text).unwrap_or_default(),
        other => other.to_string(),
    }
}

/// What `setting` is now.
pub fn read(settings: &Settings, setting: &str) -> Option<String> {
    let tunable = find(setting)?;
    Some(match tunable.kind {
        Kind::Resolution if settings.width != 0 && settings.height != 0 => {
            format!("{}x{}", settings.width, settings.height)
        }
        Kind::Resolution => match normalize_native_scale(settings.native_scale) {
            100 => "native".to_owned(),
            percent => format!("{percent}%"),
        },
        _ => text(&capture_field(settings, setting)),
    })
}

/// `1920x1080` as a stream may be: even and within what encoders take.
fn size(value: &str) -> Option<(u32, u32)> {
    let (width, height) = value.split_once('x')?;
    let (width, height) = (width.parse().ok()?, height.parse().ok()?);
    ((640..=7680).contains(&width)
        && (360..=4320).contains(&height)
        && width % 2 == 0
        && height % 2 == 0)
        .then_some((width, height))
}

fn write(settings: &mut Settings, setting: &str, value: &str) -> Result<(), String> {
    let tunable =
        find(setting).ok_or("that setting is not one an assistant may propose; see settings")?;
    let refused = || format!("{setting} does not take that value");
    let field = match tunable.kind {
        Kind::Resolution => {
            (settings.width, settings.height, settings.native_scale) = if value == "native" {
                (0, 0, 100)
            } else if let Some(percent) = value.strip_suffix('%') {
                let percent = percent.parse().map_err(|_| refused())?;
                if !NATIVE_SCALES.contains(&percent) {
                    return Err(refused());
                }
                (0, 0, percent)
            } else {
                let (width, height) = size(value).ok_or_else(refused)?;
                (width, height, 100)
            };
            return Ok(());
        }
        Kind::Switch => json!(value.parse::<bool>().map_err(|_| refused())?),
        Kind::Number(least, most) => {
            let number: u32 = value.parse().map_err(|_| refused())?;
            if number != 0 && !(least..=most).contains(&number) {
                return Err(format!("{setting} takes 0 or {least} to {most}"));
            }
            json!(number)
        }
        Kind::Choice(choices) => {
            if !choices.iter().any(|(choice, _)| *choice == value) {
                return Err(refused());
            }
            match value.parse::<u8>() {
                Ok(percent) => json!({"Percent": percent}),
                Err(_) => json!(value),
            }
        }
    };
    apply_field(settings, setting, &field).map_err(|_| refused())
}

/// `value` as the settings page says it, in English: the page translates it.
fn in_words(tunable: &Tunable, value: &str) -> String {
    match (&tunable.kind, value) {
        (Kind::Switch, "true") => en("On").to_owned(),
        (Kind::Switch, _) => en("Off").to_owned(),
        (Kind::Number(..), "0") => en("Automatic").to_owned(),
        (Kind::Resolution, "native") => en("Native resolution").to_owned(),
        (Kind::Number(..), number) if tunable.setting == "bitrate_kbps" => {
            number.parse::<f64>().map_or_else(
                |_| number.to_owned(),
                |kbps| format!("{} Mbps", kbps / 1000.0),
            )
        }
        (Kind::Choice(choices), value) => choices
            .iter()
            .find(|(choice, _)| *choice == value)
            .map_or(value, |(_, word)| *word)
            .to_owned(),
        (_, value) => value.to_owned(),
    }
}

/// Every setting with its value, default and choices, for the assistant.
pub fn overview(settings: &Settings) -> Value {
    let defaults = Settings::default();
    let list: Vec<_> = TUNABLES
        .iter()
        .map(|tunable| {
            let mut entry = json!({
                "setting": tunable.setting,
                "label": tunable.label,
                "about": tunable.about,
                "value": read(settings, tunable.setting),
                "default": read(&defaults, tunable.setting),
            });
            match tunable.kind {
                Kind::Choice(choices) => {
                    entry["choices"] = choices
                        .iter()
                        .map(|(value, means)| json!({"value": value, "means": means}))
                        .collect();
                }
                Kind::Number(least, most) => entry["range"] = json!([least, most]),
                Kind::Switch | Kind::Resolution => {}
            }
            entry
        })
        .collect();
    json!({
        "settings": list,
        "note": "These are Nightjar's own settings on this device. A PC, game or profile with its own value keeps it. A change counts from the next stream.",
    })
}

/// The proposal the player will read, or why it cannot be one.
pub fn propose(
    settings: &Settings,
    changes: &[AssistChange],
    reason: &str,
) -> Result<(Vec<Change>, String), String> {
    if changes.is_empty() || changes.len() > MAX_CHANGES {
        return Err(format!(
            "propose between 1 and {MAX_CHANGES} settings at a time"
        ));
    }
    let reason = shown(reason, MAX_REASON);
    if reason.is_empty() {
        return Err("say in one sentence what this will improve".to_owned());
    }
    let mut list: Vec<Change> = Vec::with_capacity(changes.len());
    for change in changes {
        if change.device.is_some() {
            return Err("Nightjar's settings are for this device; leave the device out".to_owned());
        }
        let tunable = find(&change.setting)
            .ok_or("that setting is not one an assistant may propose; see settings")?;
        if list.iter().any(|other| other.setting == tunable.setting) {
            return Err("name each setting once".to_owned());
        }
        let mut next = settings.clone();
        match change.value.trim() {
            "" => {
                let default = read(&Settings::default(), tunable.setting).unwrap_or_default();
                write(&mut next, tunable.setting, &default)?;
            }
            value => write(&mut next, tunable.setting, value)?,
        }
        let from = read(settings, tunable.setting).unwrap_or_default();
        let to = read(&next, tunable.setting).unwrap_or_default();
        if from == to {
            return Err(format!("{} already has that value", tunable.setting));
        }
        list.push(Change {
            setting: tunable.setting,
            label: tunable.label.to_owned(),
            from_words: in_words(tunable, &from),
            to_words: in_words(tunable, &to),
            from: Some(from),
            to: Some(to),
        });
    }
    Ok((list, reason))
}

/// `settings` with a proposal's values, all of them or none. The settings live on one
/// thread, so nothing changes between the proposal's own check and this.
pub fn with(settings: &Settings, steps: &[Step]) -> Result<Settings, String> {
    let mut next = settings.clone();
    for step in steps {
        restore(
            &mut next,
            step.setting,
            step.next.as_deref().unwrap_or_default(),
        )?;
    }
    Ok(next)
}

/// As [`write`], but takes back whatever the player had, in range or not.
fn restore(settings: &mut Settings, setting: &str, value: &str) -> Result<(), String> {
    if write(settings, setting, value).is_ok() {
        return Ok(());
    }
    let refused = || format!("{setting} does not take that value");
    if setting == RESOLUTION {
        let numbers = |text: &str| -> Option<(u32, u32)> {
            let (width, height) = text.split_once('x')?;
            Some((width.parse().ok()?, height.parse().ok()?))
        };
        (settings.width, settings.height, settings.native_scale) =
            match value.strip_suffix('%').map(str::parse) {
                Some(percent) => (0, 0, percent.map_err(|_| refused())?),
                None => {
                    let (width, height) = numbers(value).ok_or_else(refused)?;
                    (width, height, 100)
                }
            };
        return Ok(());
    }
    let field = match value.parse::<u32>() {
        Ok(percent) if setting == "error_correction" => json!({"Percent": percent}),
        Ok(number) => json!(number),
        Err(_) => json!(value),
    };
    apply_field(settings, setting, &field).map_err(|_| refused())
}

#[cfg(test)]
mod tests;
