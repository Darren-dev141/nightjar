//! What a finding says: the sentence as a template with its values, which each client puts into the
//! player's language, and the English for logs and assistants.
use super::{Change, Codec, Finding, Kind, Link, Pacing, Side};
use serde::{Deserialize, Serialize};

/// The sentences, with their values in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Template {
    /// "On this device, {HEVC} pictures are shown {3} ms sooner than {AV1}."
    Sooner,
    /// "On this device, {Lowest latency} shows pictures {4} ms sooner than {Smoothest}, and as evenly."
    SoonerPacing,
    /// "On this device, the picture is steadier with {90 fps} than with {120 fps}."
    Steadier,
    /// "Pictures were lost in {4} of the last {5} streams at {80} Mbps."
    Loss,
    /// "This device needs {19} ms for a {AV1} picture, but a new one comes every {16.7} ms."
    Decoder,
    /// "This device gets hot after {20} minutes at {120} fps."
    Heat,
    /// "This device gets hot after {20} minutes at {120} fps. {90} fps held steady."
    HeatSteady,
    /// "Your Wi-Fi carries {60} Mbps without loss. You use {20}."
    RoomWifi,
    /// "Your network carries {600} Mbps without loss. You use {20}."
    Room,
    /// "{HEVC} did not bring what was expected here. Go back to {AV1}?"
    Missed,
    /// "Your Wi-Fi router leaves its channel every {5} seconds to look at others, and the picture
    /// stalls each time."
    Router,
}

/// What to do about [`Template::Router`]. "May": the router's maker decides.
pub const ROUTER_HINT: &str = "A fixed Wi-Fi channel in the router’s settings may stop this.";

impl Template {
    pub const ALL: [Self; 11] = [
        Self::Sooner,
        Self::SoonerPacing,
        Self::Steadier,
        Self::Loss,
        Self::Decoder,
        Self::Heat,
        Self::HeatSteady,
        Self::RoomWifi,
        Self::Room,
        Self::Missed,
        Self::Router,
    ];

    pub fn english(self) -> &'static str {
        match self {
            Self::Sooner => "On this device, {} pictures are shown {} ms sooner than {}.",
            Self::SoonerPacing => {
                "On this device, “{}” shows pictures {} ms sooner than “{}”, and as evenly."
            }
            Self::Steadier => "On this device, the picture is steadier with {} than with {}.",
            Self::Loss => "Pictures were lost in {} of the last {} streams at {}.",
            Self::Decoder => {
                "This device needs {} ms for one {} picture, but a new one comes every {} ms."
            }
            Self::Heat => "This device gets hot after {} minutes at {}.",
            Self::HeatSteady => "This device gets hot after {} minutes at {}. {} held steady.",
            Self::RoomWifi => "Your Wi-Fi carries {} without loss. You use {}.",
            Self::Room => "Your network carries {} without loss. You use {}.",
            Self::Missed => "{} did not bring what was expected here. Go back to {}?",
            Self::Router => {
                "Your Wi-Fi router leaves its channel every {} seconds to look at others, and the picture stalls each time."
            }
        }
    }
}

/// A value in a sentence. Names of settings are the client's own, in its language.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", content = "value", rename_all = "snake_case")]
pub enum Arg {
    /// Milliseconds: one decimal below 10, else whole.
    Ms(f32),
    /// Minutes or streams.
    Count(u32),
    Codec(Codec),
    Pacing(Pacing),
    Fps(u32),
    Kbps(u32),
    Hdr(bool),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sentence {
    pub template: Template,
    pub args: Vec<Arg>,
}

impl Change {
    /// The value before and the value after; `None` where Nightjar sets nothing.
    pub fn values(self) -> Option<(Arg, Arg)> {
        Some(match self {
            Self::Codec { from, to } => (Arg::Codec(from), Arg::Codec(to)),
            Self::Bitrate { from, to } => (Arg::Kbps(from), Arg::Kbps(to)),
            Self::FrameRate { from, to } => (Arg::Fps(from), Arg::Fps(to)),
            Self::Pacing { from, to } => (Arg::Pacing(from), Arg::Pacing(to)),
            Self::Hdr { from, to } => (Arg::Hdr(from), Arg::Hdr(to)),
            Self::Router => return None,
        })
    }
}

/// A number a player reads: one decimal below 10, where a tenth still says something.
pub fn number(value: f32) -> String {
    if value.abs() < 9.95 {
        format!("{value:.1}").trim_end_matches(".0").to_owned()
    } else {
        format!("{value:.0}")
    }
}

impl Arg {
    /// In English, with a decimal point.
    pub fn english(self) -> String {
        match self {
            Self::Ms(ms) => number(ms),
            Self::Count(count) => count.to_string(),
            Self::Codec(codec) => match codec {
                Codec::H264 => "H.264",
                Codec::Hevc => "HEVC",
                Codec::Av1 => "AV1",
                Codec::Pyrowave => "PyroWave",
                Codec::Unknown => "?",
            }
            .into(),
            Self::Pacing(pacing) => match pacing {
                Pacing::Latency => "Lowest latency",
                Pacing::Balanced => "Balanced",
                Pacing::Capped => "Balanced with FPS limit",
                Pacing::Smoothest => "Smoothest video",
                Pacing::Other => "?",
            }
            .into(),
            Self::Fps(fps) => format!("{fps} fps"),
            Self::Kbps(kbps) => format!("{} Mbps", number(kbps as f32 / 1000.)),
            Self::Hdr(on) => if on { "HDR" } else { "SDR" }.into(),
        }
    }
}

impl Finding {
    /// What the card says, before its button.
    pub fn sentence(&self) -> Sentence {
        let sentence = |template, args: &[Arg]| Sentence {
            template,
            args: args.to_vec(),
        };
        let Some((from, to)) = self.change.values() else {
            let every_ms = self.now.router_scan_ms.unwrap_or(0);
            let seconds = every_ms.saturating_add(500) / 1_000;
            return sentence(Template::Router, &[Arg::Count(seconds.max(1))]);
        };
        if self.missed {
            return sentence(Template::Missed, &[from, to]);
        }
        let now = &self.now;
        match self.kind {
            Kind::Sooner if matches!(self.change, Change::Pacing { .. }) => {
                sentence(Template::SoonerPacing, &[to, Arg::Ms(self.gain), from])
            }
            Kind::Sooner => sentence(Template::Sooner, &[to, Arg::Ms(self.gain), from]),
            Kind::Steadier => sentence(Template::Steadier, &[to, from]),
            Kind::Loss => sentence(
                Template::Loss,
                &[Arg::Count(now.troubled), Arg::Count(now.streams), from],
            ),
            Kind::Decoder => sentence(
                Template::Decoder,
                &[
                    Arg::Ms(now.decode_ms.unwrap_or(0.)),
                    Arg::Codec(self.setup.codec),
                    Arg::Ms(self.setup.frame_ms().unwrap_or(0.)),
                ],
            ),
            Kind::Heat => {
                let after = Arg::Count(now.hot_after_minutes.unwrap_or(0));
                if self.other.is_some() {
                    sentence(Template::HeatSteady, &[after, from, to])
                } else {
                    sentence(Template::Heat, &[after, from])
                }
            }
            // A kind and its change always belong together; a damaged file may not.
            Kind::Router => sentence(Template::Router, &[Arg::Count(0)]),
            Kind::Room => sentence(
                if self.place.link == Link::Wifi {
                    Template::RoomWifi
                } else {
                    Template::Room
                },
                &[Arg::Kbps(now.room_kbps.unwrap_or(0)), from],
            ),
        }
    }

    /// The sentence and its numbers in English, for an assistant or the log.
    pub fn in_english(&self) -> English {
        let sentence = self.sentence();
        let mut parts = sentence.template.english().split("{}");
        let mut what = parts.next().unwrap_or_default().to_owned();
        for (part, arg) in parts.zip(&sentence.args) {
            what += &arg.english();
            what += part;
        }
        let Some((from, to)) = self.change.values() else {
            return English {
                what,
                evidence: vec![format!(
                    "seen in {} of the last {} streams",
                    self.now.troubled, self.now.streams
                )],
                suggestion: ROUTER_HINT.to_owned(),
                tried: false,
            };
        };
        let mut evidence = vec![side_in_english(from, &self.now)];
        evidence.extend(self.other.as_ref().map(|other| side_in_english(to, other)));
        English {
            what,
            evidence,
            suggestion: format!("{} instead of {}", to.english(), from.english()),
            tried: self.other.is_some(),
        }
    }
}

/// [`Finding::in_english`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct English {
    pub what: String,
    /// One line for each side that was measured.
    pub evidence: Vec<String>,
    pub suggestion: String,
    /// Streams with the suggested value were measured as well; otherwise it is a try.
    pub tried: bool,
}

fn side_in_english(value: Arg, side: &Side) -> String {
    let mut line = format!(
        "{}: {} streams, {} minutes",
        value.english(),
        side.streams,
        side.minutes
    );
    let share = |share: u16| number(f32::from(share) / 10.);
    let numbers = [
        side.shown_ms
            .map(|ms| format!("shown after {} ms", number(ms))),
        side.decode_ms
            .map(|ms| format!("decoded in {} ms", number(ms))),
        side.uneven
            .map(|s| format!("pictures missing in {} % of the seconds", share(s))),
        side.lossy
            .map(|s| format!("pictures lost in {} % of the seconds", share(s))),
        side.hot_after_minutes
            .map(|minutes| format!("hot after {minutes} minutes")),
        side.room_kbps
            .map(|kbps| format!("large pictures arrived at {}", Arg::Kbps(kbps).english())),
    ];
    for number in numbers.into_iter().flatten() {
        line += ", ";
        line += &number;
    }
    line
}
