//! What a start that failed tells the player: what happened, and what to do about it. The same
//! sentences as Nightjar Android's (`NvConnectionLaunch.launchFailure`, `GameStatusText`), so the
//! translations are shared. The engine's own words go to the log, or under them as a detail where
//! nothing here explains the failure.

use super::*;
use nightjar_core::http::{Error as HttpError, LaunchUnanswered};
use nightjar_policy::connect_text::{
    LaunchFailureKind, StartupFailureKind, classify_launch_failure, classify_startup_failure,
};

/// The ports of the stream's own connections, as moonlight-common-c names them for a stage
/// (`LiGetPortFlagsFromStage`, without the UDP RTSP port only an old host uses), counted from the PC's HTTP port.
fn stage_ports(stage: Stage, http_port: u16) -> Vec<String> {
    let port = |transport: &str, default: u16| {
        let offset = i32::from(default) - i32::from(nightjar_core::http::DEFAULT_HTTP_PORT);
        u16::try_from(i32::from(http_port) + offset)
            .ok()
            .map(|port| format!("{transport} {port}"))
    };
    match stage {
        Stage::RtspHandshake => vec![port("TCP", 48010), port("UDP", 48000)],
        Stage::ControlStreamStart => vec![port("UDP", 47999)],
        _ => Vec::new(),
    }
    .into_iter()
    .flatten()
    .collect()
}

/// `lead` with the ports a firewall has to let through, one per line.
fn with_ports(lead: &str, ports: &[String]) -> String {
    if ports.is_empty() {
        return lead.to_owned();
    }
    format!(
        "{lead}\n\n{}\n{}",
        tr(
            "Ports to allow in the PC’s firewall, and to forward on the router if you play over the internet:"
        ),
        ports.join("\n")
    )
}

/// The stream started and no video packet ever came. The ports are the default ones: an ended
/// stream's code says nothing about the PC it came from.
pub(super) fn no_video_text() -> String {
    with_ports(
        tr("The PC answered, but no video arrived. A firewall is probably blocking the stream."),
        &["UDP 47998".to_owned(), "UDP 48000".to_owned()],
    )
}

fn unreachable_text() -> &'static str {
    tr(
        "Could not connect to the PC. Check that its streaming app is running, both devices can reach each other, and the PC firewall allows streaming. Then try again.",
    )
}

fn app_did_not_start_text() -> &'static str {
    tr("Could not start the app. Check that it opens on the PC, then try again.")
}

/// The PC answered without starting the app and gave no reason.
pub(super) fn declined_text() -> String {
    app_did_not_start_text().to_owned()
}

/// A launch or resume the PC refused with a status `code` and its own `message`.
pub(super) fn refused_text(code: i32, message: &str) -> String {
    let message = message.trim();
    match classify_launch_failure(false, code, message) {
        LaunchFailureKind::PermissionDenied { has_reason } => {
            let denied = tr(
                "The PC denied this request. In the PC’s web UI, enable this device and allow viewing or launching apps.",
            );
            if has_reason {
                format!("{denied}\n\n{message}")
            } else {
                denied.to_owned()
            }
        }
        LaunchFailureKind::HostMessage { code } => trf(
            "The PC could not start this stream: {} (error {})",
            &[&message, &code],
        ),
        LaunchFailureKind::HostError { code } => host_error_text(code),
        LaunchFailureKind::LocalOverride => app_did_not_start_text().to_owned(),
    }
}

fn host_error_text(code: i32) -> String {
    trf(
        "The PC could not start this stream (error {}). Check the status in the PC’s web UI, refresh the app list and try again.",
        &[&code],
    )
}

fn not_started_text(code: i32) -> String {
    trf(
        "The stream could not start (error {}). Try again. If it keeps happening, update Nightjar and the PC’s streaming app.",
        &[&nightjar_policy::connect_text::format_error_code(code)],
    )
}

/// A request to the PC that failed before the stream's own connections were made.
pub(super) fn request_text(error: &HttpError) -> String {
    match error {
        HttpError::CertificateMismatch => {
            tr("The PC presented a different certificate. Pair it again.").to_owned()
        }
        HttpError::NotPaired => not_paired_text(),
        HttpError::Status { code, message } => refused_text(*code, message),
        HttpError::Api { error, .. } => trf("The PC reported: {}", &[&error.message]),
        HttpError::Io(io) => io
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<LaunchUnanswered>())
            .map_or_else(
                || unreachable_text().to_owned(),
                |unanswered| {
                    trf(
                        "The PC didn’t answer the start within {} seconds. Try again, or check what the PC is doing.",
                        &[&unanswered.seconds],
                    )
                },
            ),
        // An odd answer or a broken secure connection: nothing here explains it, so the detail
        // goes along for whoever helps.
        other => format!(
            "{}\n\n{}",
            app_did_not_start_text(),
            trf("Technical details: {}", &[other])
        ),
    }
}

/// A stage of the stream's own start that failed with `code`, on a PC whose HTTP port is
/// `http_port`. `reason` asks the PC why it refused the stream; a failure it had no part in does
/// not ask.
pub(super) fn stage_failed_text(
    stage: Stage,
    code: i32,
    http_port: u16,
    reason: impl FnOnce() -> Option<String>,
) -> String {
    let reason = nightjar_policy::launch::refused_in_handshake(Some(stage.name()))
        .then(reason)
        .flatten()
        .filter(|reason| !reason.trim().is_empty());
    let body = match classify_startup_failure(false, Some(stage.name()), false, code) {
        StartupFailureKind::ConnectionFailed => unreachable_text().to_owned(),
        // A PC that says why it gave up was reached: the ports are open.
        StartupFailureKind::StreamBlocked if reason.is_some() => not_started_text(code),
        StartupFailureKind::StreamBlocked => with_ports(
            tr(
                "The PC answered, but the stream could not connect to it. A firewall is probably blocking the stream.",
            ),
            &stage_ports(stage, http_port),
        ),
        StartupFailureKind::VideoStart => tr(
            "Video could not start on this device. Choose a lower resolution or another video codec in the settings, then try again.",
        )
        .to_owned(),
        StartupFailureKind::AudioStart => {
            tr("Audio could not start on this device. Check its sound output, then try again.")
                .to_owned()
        }
        StartupFailureKind::HostError(code) => host_error_text(code),
        StartupFailureKind::NotStarted(code) => not_started_text(code),
        // This device's decoder failures and connection messages have their own notices here.
        StartupFailureKind::DecoderFailure | StartupFailureKind::ConnectionMessage => {
            unreachable_text().to_owned()
        }
    };
    doctor::with_host_reason(body, reason.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::{Lang, set};
    use std::io::{Error as IoError, ErrorKind};

    /// Nothing the player reads names a stage of the protocol, an OS error or Rust's own words.
    fn plain(text: &str) -> bool {
        !["RTSP", "os error", "handshake", "ENet", "failed ("]
            .iter()
            .any(|word| text.contains(word))
    }

    #[test]
    fn a_pc_that_cannot_be_reached_says_what_to_check() {
        for kind in [
            ErrorKind::TimedOut,
            ErrorKind::ConnectionRefused,
            ErrorKind::HostUnreachable,
        ] {
            let text = request_text(&HttpError::Io(IoError::from(kind)));
            assert!(text.starts_with("Could not connect to the PC."), "{text}");
            assert!(plain(&text), "{text}");
        }
        let name = stage_failed_text(Stage::NameResolution, 110, 47989, || None);
        assert_eq!(name, unreachable_text());
    }

    #[test]
    fn a_stream_the_firewall_blocks_names_the_ports_of_this_pc() {
        let text = stage_failed_text(Stage::ControlStreamStart, -1, 47989, || None);
        assert!(text.contains("A firewall is probably blocking"), "{text}");
        assert!(text.ends_with("\nUDP 47999"), "{text}");
        assert!(plain(&text), "{text}");
        // A PC on another base port listens on ports moved by as much.
        let moved = stage_failed_text(Stage::RtspHandshake, 110, 48989, || None);
        assert!(moved.ends_with("\nTCP 49010\nUDP 49000"), "{moved}");
    }

    #[test]
    fn a_refusal_keeps_the_pcs_own_reason_and_names_no_ports() {
        let refused = stage_failed_text(Stage::RtspHandshake, 503, 47989, || {
            Some("No encoder on this PC can stream HEVC".into())
        });
        assert!(refused.contains("(error 503)"), "{refused}");
        assert!(
            refused.ends_with("The PC reported: No encoder on this PC can stream HEVC"),
            "{refused}"
        );
        assert!(!refused.contains("TCP"), "{refused}");
        let blank = stage_failed_text(Stage::RtspHandshake, 503, 47989, || Some(" ".into()));
        assert!(!blank.contains("reported"), "{blank}");
        // Only the handshake asks the PC.
        let video = stage_failed_text(Stage::VideoStreamStart, -1, 47989, || {
            panic!("the PC had no part in this")
        });
        assert!(video.starts_with("Video could not start on this device."));
    }

    #[test]
    fn an_answer_that_cannot_be_used_and_a_local_error_blame_no_firewall() {
        let unusable = nightjar_core::session::error::UNUSABLE_ANSWER;
        for (stage, code) in [
            (Stage::RtspHandshake, unusable),
            (Stage::ControlStreamInit, unusable),
            (Stage::InputStreamStart, 13),
        ] {
            let text = stage_failed_text(stage, code, 47989, || None);
            assert!(text.starts_with("The stream could not start"), "{text}");
            assert!(plain(&text), "{text}");
        }
        let audio = stage_failed_text(Stage::AudioStreamStart, -1, 47989, || None);
        assert!(audio.starts_with("Audio could not start"), "{audio}");
        // The PC gave up on a slow encoder and says so: it was reached.
        let gave_up = stage_failed_text(Stage::RtspHandshake, -1, 47989, || {
            Some("The encoder did not start".into())
        });
        assert!(!gave_up.contains("firewall"), "{gave_up}");
        assert!(gave_up.ends_with("The PC reported: The encoder did not start"));
    }

    #[test]
    fn the_pcs_answer_to_a_launch_leads_with_what_it_said() {
        assert_eq!(
            refused_text(503, " Encoder busy "),
            "The PC could not start this stream: Encoder busy (error 503)"
        );
        assert!(refused_text(403, "Device disabled").ends_with("\n\nDevice disabled"));
        assert!(refused_text(500, "").contains("(error 500)"));
        assert_eq!(
            request_text(&HttpError::CertificateMismatch),
            "The PC presented a different certificate. Pair it again."
        );
        let unanswered = HttpError::Io(IoError::other(LaunchUnanswered { seconds: 60 }));
        assert!(request_text(&unanswered).contains("within 60 seconds"));
        let odd = request_text(&HttpError::Malformed("no status_code".into()));
        assert!(odd.ends_with("Technical details: no status_code"), "{odd}");
    }

    #[test]
    fn every_failure_is_translated() {
        set(Lang::De);
        let german = [
            request_text(&HttpError::Io(IoError::from(ErrorKind::TimedOut))),
            request_text(&HttpError::Io(IoError::other(LaunchUnanswered {
                seconds: 60,
            }))),
            stage_failed_text(Stage::ControlStreamStart, -1, 47989, || None),
            stage_failed_text(Stage::VideoStreamStart, -1, 47989, || None),
            stage_failed_text(Stage::AudioStreamStart, -1, 47989, || None),
            stage_failed_text(Stage::RtspHandshake, -110, 47989, || None),
            stage_failed_text(Stage::RtspHandshake, 503, 47989, || None),
            refused_text(503, "x"),
            refused_text(403, ""),
            declined_text(),
            no_video_text(),
        ];
        set(Lang::En);
        for text in german {
            assert!(
                !["ould not", "The PC", "Ports to"]
                    .iter()
                    .any(|english| text.contains(english)),
                "{text}"
            );
        }
    }
}
