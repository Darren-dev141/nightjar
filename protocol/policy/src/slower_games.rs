//! What the PC does about a game that runs steadily at a half, a third or a quarter of the
//! stream's rate: sends its latest picture again on each beat of the stream between two new ones,
//! or not ([`SlowerGames`], in the host timing request).
//!
//! A display that takes one picture per refresh from a queue shows such a game unevenly: the queue
//! runs dry between two pictures, and one that arrives a little early or late moves by a whole
//! refresh. With the pictures between it stays filled, as with a game at the stream's rate. They
//! cost the stream's full bitrate, so a display without such a queue asks for none.

pub use rubylight_protocol::control::SlowerGames;

use crate::video_pacing::FramePacingMode;

/// Where a client's pictures go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PicturePath {
    Android,
    Windows,
    X11,
    Wayland,
    /// Straight to the display, without a desktop (`--kms`).
    Kms,
    /// Mac, iPhone, iPad and Apple TV.
    Apple,
}

/// What a client asks for. `waits` is whether a picture waits for the display's refresh: not where
/// the display follows the pictures (variable refresh rate), nor without V-Sync.
///
/// A row that keeps a slower game's rhythm itself changes to [`SlowerGames::Even`] here, and only
/// with a measurement on a device that shows it more even than the PC's pictures between.
pub fn slower_games(path: PicturePath, mode: FramePacingMode, waits: bool) -> SlowerGames {
    use FramePacingMode::*;
    use PicturePath::*;
    if !waits {
        return SlowerGames::Even;
    }
    match (path, mode) {
        // The newest picture at each refresh. Where the compositor, the display plane or the layer
        // queues even then, the pictures between would make the default of these paths slower.
        (Android | Windows | X11 | Wayland | Kms | Apple, MinLatency) => SlowerGames::Even,
        (_, Balanced | CapFps | MaxSmoothness) => SlowerGames::Repeat,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_path_and_mode_has_its_answer() {
        use FramePacingMode::*;
        use PicturePath::*;
        use SlowerGames::{Even, Repeat};
        //            Lowest latency, Balanced, frame rate limit, Smoothest.
        for (path, answers) in [
            (Android, [Even, Repeat, Repeat, Repeat]),
            (Windows, [Even, Repeat, Repeat, Repeat]),
            (X11, [Even, Repeat, Repeat, Repeat]),
            (Wayland, [Even, Repeat, Repeat, Repeat]),
            (Kms, [Even, Repeat, Repeat, Repeat]),
            (Apple, [Even, Repeat, Repeat, Repeat]),
        ] {
            for (mode, answer) in [MinLatency, Balanced, CapFps, MaxSmoothness]
                .into_iter()
                .zip(answers)
            {
                assert_eq!(slower_games(path, mode, true), answer, "{path:?} {mode:?}");
                assert_eq!(
                    slower_games(path, mode, false),
                    Even,
                    "{path:?} {mode:?}, no waiting"
                );
            }
        }
    }
}
