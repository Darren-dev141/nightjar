//! `GET` and `POST /session/frame-generation`: frames Lossless Scaling generates on the PC for
//! the game the caller streams, on or off, and the frame rate the game itself is held at.
//!
//! Advertised by [`crate::feature::FRAME_GENERATION`] while the PC has Lossless Scaling.
use serde::{Deserialize, Serialize};

/// The base frame rates a request may name, in fps: the console's own upper end, and nothing so
/// slow that a slip of the finger makes a game unplayable.
pub const BASE_FPS: std::ops::RangeInclusive<u32> = 10..=480;

/// Where generated frames are in the running game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameGenerationState {
    /// The caller streams nothing that could take generated frames.
    Unavailable,
    Off,
    /// Lossless Scaling starts, or waits for the game to.
    Starting,
    On,
    /// Chosen, and running once the game starts again.
    NextStart,
    /// Lossless Scaling does not run for the game: `message` says why. The switch is off.
    Failed,
    #[serde(other)]
    Unknown,
}

/// The answer to both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameGenerationStatus {
    pub state: FrameGenerationState,
    /// The choice saved for the game on the PC.
    pub enabled: bool,
    /// The saved frame rate the game is held at; none for half of `target_fps`.
    #[serde(default)]
    pub base_fps: Option<u32>,
    /// The frame rate frames are generated up to: the stream's or the screen's, whichever is
    /// lower, or the one set for the game on the PC.
    #[serde(default)]
    pub target_fps: u32,
    /// Whether the PC can hold the game at a base frame rate at all.
    #[serde(default)]
    pub holds_base: bool,
    /// The game is set on the PC to generate its own frames. Switching on replaces that until it
    /// is switched off again, which a client says beforehand.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replaces_game_frames: bool,
    /// Whether the caller may change it.
    #[serde(default)]
    pub can_change: bool,
    /// What the PC says about a failed start, in English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The game's name.
    #[serde(default)]
    pub app: String,
}

/// `POST /session/frame-generation` request body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameGenerationRequest {
    pub enabled: bool,
    /// Within [`BASE_FPS`]; none for half of what is generated up to.
    #[serde(default)]
    pub base_fps: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reads_the_documented_shape_and_what_a_later_host_adds() {
        let status: FrameGenerationStatus =
            serde_json::from_str(include_str!("../tests/fixtures/frame_generation.json")).unwrap();
        assert_eq!(status.state, FrameGenerationState::On);
        assert!(status.enabled && status.holds_base && status.can_change);
        assert_eq!((status.base_fps, status.target_fps), (Some(60), 165));
        assert_eq!(status.message, None);
        assert!(!status.replaces_game_frames);
        let own = r#"{"state":"off","enabled":false,"replaces_game_frames":true}"#;
        let own: FrameGenerationStatus = serde_json::from_str(own).unwrap();
        assert!(own.replaces_game_frames);

        let later: FrameGenerationStatus =
            serde_json::from_str(r#"{"state":"paused","enabled":true,"provider":"other"}"#)
                .unwrap();
        assert_eq!(later.state, FrameGenerationState::Unknown);
        assert_eq!(later.base_fps, None);
        assert!(!later.can_change);
    }

    #[test]
    fn a_request_holds_the_switch_and_the_base_rate_and_nothing_else() {
        let read = |body: &str| serde_json::from_str::<FrameGenerationRequest>(body);
        let half = read(r#"{"enabled":true}"#).unwrap();
        assert_eq!(half, read(r#"{"enabled":true,"base_fps":null}"#).unwrap());
        assert_eq!(half.base_fps, None);
        for more in ["path", "program", "profile", "target_fps"] {
            let body = format!(r#"{{"enabled":true,"{more}":"C:\\x.exe"}}"#);
            assert!(read(&body).is_err(), "{more}");
        }
        for wrong in [
            r#"{}"#,
            r#"{"enabled":true,"base_fps":-1}"#,
            r#"{"enabled":1}"#,
        ] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }
}
