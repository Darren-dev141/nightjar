//! What the PC says is wrong with the running stream ([`HostProblem`], from `GET /stream/doctor`),
//! as the top of the Control Center's first page shows it. The apps keep warnings off the picture
//! by default, so this is where a player with no sound, a controller the game ignores or a picture
//! that stands still finds the reason and the way out. Shared by desktop and Android; each says a
//! problem in its own text for [`key`]. Nothing here acts: the page offers Reconnect where
//! [`reconnect_helps`].

use rubylight_native_api::doctor::HostProblem;

/// How long an answer counts: older problems may be over, so a page reopened later, or one whose
/// reads fail, says nothing.
pub const FRESH_MS: u64 = 10_000;
/// How often the open page reads the PC again.
pub const READ_EVERY_MS: u64 = 3_000;

/// What this device takes from the stream and gives it. A problem of a part it does not use is
/// none of the player's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    /// The stream's picture shows here.
    pub picture: bool,
    /// The stream's sound plays here.
    pub sound: bool,
    /// This device controls the PC.
    pub input: bool,
    /// A controller, connected or on the screen, plays through it.
    pub controller: bool,
}

/// The part of the stream a problem breaks: only the first problem of each is shown, as the others
/// follow from it or say the same.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Picture,
    Sound,
    Input,
    Place,
    /// A controller that works, as another type.
    PadType,
}

fn part(problem: HostProblem) -> Option<Part> {
    Some(match problem {
        HostProblem::PictureStopped | HostProblem::DisplayLost | HostProblem::WindowLost => {
            Part::Picture
        }
        HostProblem::SoundStopped
        | HostProblem::SoundUnavailable
        | HostProblem::AppSoundMissing
        | HostProblem::SoundNotConnected => Part::Sound,
        HostProblem::ControllerDriver
        | HostProblem::InputNotReady
        | HostProblem::InputBlocked
        | HostProblem::InputNotAllowed => Part::Input,
        HostProblem::GamesOnMonitor => Part::Place,
        HostProblem::XboxControllersFull => Part::PadType,
        HostProblem::Unknown => return None,
    })
}

/// The problems to show, in the PC's order.
pub fn shown(problems: &[HostProblem], uses: Uses) -> Vec<HostProblem> {
    let mut parts = Vec::new();
    problems
        .iter()
        .copied()
        .filter(|&problem| {
            let Some(part) = part(problem) else {
                return false;
            };
            let used = match part {
                Part::Picture | Part::Place => uses.picture,
                Part::Sound => uses.sound,
                Part::Input if problem == HostProblem::ControllerDriver => uses.controller,
                Part::Input => uses.input,
                Part::PadType => uses.controller,
            };
            let first = used && !parts.contains(&part);
            if first {
                parts.push(part);
            }
            first
        })
        .collect()
}

/// The problem's name for the apps' texts, as on the wire.
pub fn key(problem: HostProblem) -> &'static str {
    match problem {
        HostProblem::PictureStopped => "picture_stopped",
        HostProblem::DisplayLost => "display_lost",
        HostProblem::WindowLost => "window_lost",
        HostProblem::SoundStopped => "sound_stopped",
        HostProblem::SoundUnavailable => "sound_unavailable",
        HostProblem::AppSoundMissing => "app_sound_missing",
        HostProblem::SoundNotConnected => "sound_not_connected",
        HostProblem::ControllerDriver => "controller_driver",
        HostProblem::InputNotReady => "input_not_ready",
        HostProblem::InputBlocked => "input_blocked",
        HostProblem::InputNotAllowed => "input_not_allowed",
        HostProblem::GamesOnMonitor => "games_on_monitor",
        HostProblem::XboxControllersFull => "xbox_controllers_full",
        HostProblem::Unknown => "unknown",
    }
}

/// Whether the texts end in a reconnect, so the page offers one: all but a PC that is locked or
/// asks for permission, where the new stream would meet the same screen, and a fifth Xbox
/// controller, which would be the fifth again.
pub fn reconnect_helps(shown: &[HostProblem]) -> bool {
    shown.iter().any(|&problem| {
        !matches!(
            problem,
            HostProblem::InputBlocked | HostProblem::XboxControllersFull
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use HostProblem::*;

    const PLAYER: Uses = Uses {
        picture: true,
        sound: true,
        input: true,
        controller: true,
    };

    #[test]
    fn each_part_of_the_stream_is_named_once_with_its_first_problem() {
        let all = [
            PictureStopped,
            DisplayLost,
            SoundStopped,
            SoundUnavailable,
            ControllerDriver,
            InputNotAllowed,
            GamesOnMonitor,
            Unknown,
        ];
        assert_eq!(
            shown(&all, PLAYER),
            [
                PictureStopped,
                SoundStopped,
                ControllerDriver,
                GamesOnMonitor
            ]
        );
        assert!(shown(&[Unknown], PLAYER).is_empty());
        assert!(shown(&[], PLAYER).is_empty());
    }

    #[test]
    fn a_part_this_device_does_not_use_is_not_its_problem() {
        let keyboard_only = Uses {
            controller: false,
            ..PLAYER
        };
        assert_eq!(
            shown(&[ControllerDriver, InputNotAllowed], keyboard_only),
            [InputNotAllowed],
            "a missing controller driver hides nothing from a player without a controller"
        );
        let muted = Uses {
            sound: false,
            ..PLAYER
        };
        assert!(shown(&[SoundNotConnected], muted).is_empty());
        let controller_for_the_tv = Uses {
            picture: false,
            sound: false,
            ..PLAYER
        };
        assert_eq!(
            shown(
                &[PictureStopped, SoundStopped, InputNotReady, GamesOnMonitor],
                controller_for_the_tv
            ),
            [InputNotReady]
        );
    }

    /// It says something else than a broken driver, so neither hides the other.
    #[test]
    fn a_fifth_xbox_controller_is_told_to_players_with_a_controller() {
        let problems = [ControllerDriver, XboxControllersFull];
        assert_eq!(shown(&problems, PLAYER), problems);
        let keyboard_only = Uses {
            controller: false,
            ..PLAYER
        };
        assert!(shown(&[XboxControllersFull], keyboard_only).is_empty());
    }

    #[test]
    fn a_reconnect_is_offered_unless_the_pc_waits_for_someone_to_sign_in() {
        assert!(!reconnect_helps(&[]));
        assert!(!reconnect_helps(&[InputBlocked]));
        assert!(!reconnect_helps(&[XboxControllersFull]));
        assert!(reconnect_helps(&[SoundStopped, InputBlocked]));
    }

    #[test]
    fn the_keys_are_the_wire_names() {
        for problem in [
            PictureStopped,
            DisplayLost,
            WindowLost,
            SoundStopped,
            SoundUnavailable,
            AppSoundMissing,
            SoundNotConnected,
            ControllerDriver,
            InputNotReady,
            InputBlocked,
            InputNotAllowed,
            GamesOnMonitor,
            XboxControllersFull,
            Unknown,
        ] {
            assert_eq!(serde_json::to_value(problem).unwrap(), key(problem));
        }
    }
}
