//! What the PC's answer to Save clip or Stop recording (instant replay, control message 0x554A)
//! says to the player. The desktop's stream engine and the webOS app both speak from here.

use rubylight_protocol::stream_dvr::{ClipResult, Outcome, Reason};

use crate::strings::{tr, trf};

/// The line a clip result shows. `recording`: it answers Stop recording, not Save clip.
pub fn result_text(clip: &ClipResult, recording: bool) -> String {
    match clip.outcome {
        Outcome::Saved if recording => trf(
            "Recording saved ({0}, {1})",
            &[
                &clock(u32::from(clip.duration_secs)),
                &size(clip.file_bytes),
            ],
        ),
        Outcome::Saved => trf(
            "Clip saved ({0} s, {1})",
            &[&clip.duration_secs, &size(clip.file_bytes)],
        ),
        Outcome::Refused | Outcome::Failed => reason_text(clip.reason).to_owned(),
    }
}

/// The plain-English reason the host gave for a DVR that is off or a clip it did not save.
pub fn reason_text(reason: Reason) -> &'static str {
    match reason {
        Reason::Disabled => tr(
            "Instant Replay is turned off on the host PC. Turn on “Instant replay & clips” in the host PC’s settings to save clips.",
        ),
        Reason::Pyrowave => tr(
            "Clips cannot be saved while streaming with PyroWave. Switch to H.264, HEVC, or AV1 to use “Instant replay & clips”.",
        ),
        Reason::DiskFull | Reason::QuotaExceeded => tr(
            "Not enough free disk space on the host PC to save this clip. Free up space or delete older clips.",
        ),
        Reason::NoKeyframeYet => {
            tr("Waiting for the stream to capture a full frame. Try saving again in a moment.")
        }
        Reason::AudioCodecUnsupported => tr(
            "Clips require Opus audio. Switch audio codec from passthrough to Opus to record clips.",
        ),
        Reason::Busy => tr("The host PC is still saving the last clip. Try again in a moment."),
        Reason::PermissionDenied => tr("Only the device that started this stream can save clips."),
        Reason::IoError => tr("The host PC could not write the clip to its disk."),
        Reason::NotStreaming => tr("Clips can be saved only while a stream is running."),
        Reason::None | Reason::Unknown => tr("The host PC could not save the clip."),
    }
}

/// A recording's time: 02:14, or 1:02:14 past an hour.
pub fn clock(secs: u32) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// A clip's size in decimal units: 84 MB, 1.2 GB.
pub fn size(bytes: u64) -> String {
    const MB: u64 = 1_000_000;
    if bytes >= 1000 * MB {
        format!("{:.1} GB", bytes as f64 / (1000 * MB) as f64)
    } else {
        format!("{} MB", bytes.div_ceil(MB).max(1))
    }
}
