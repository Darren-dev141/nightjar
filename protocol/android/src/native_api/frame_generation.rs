//! Generated frames for Java (`session.frame_generation` and `session.frame_generation.set`):
//! reads and switches Lossless Scaling for the game the device streams, answered as the stream
//! menu shows it, by the rules every client shares ([`nightjar_policy::frame_generation`]).
//! [`super::request`] tries these before [`super::execute`].

use super::{argument_error, ok};
use nightjar_core::http::native_api::frame_generation::{
    FrameGenerationRequest, FrameGenerationStatus,
};
use nightjar_core::http::{Error, HostClient};
use nightjar_policy::frame_generation as menu;
use serde::Serialize;

/// The calls of `HostClient` generated frames make, so dispatch is testable without a host.
pub trait FrameGenerationHost {
    fn frame_generation(&self) -> Result<FrameGenerationStatus, Error>;
    fn set_frame_generation(
        &self,
        request: &FrameGenerationRequest,
    ) -> Result<FrameGenerationStatus, Error>;
}

impl FrameGenerationHost for HostClient {
    fn frame_generation(&self) -> Result<FrameGenerationStatus, Error> {
        HostClient::frame_generation(self)
    }

    fn set_frame_generation(
        &self,
        request: &FrameGenerationRequest,
    ) -> Result<FrameGenerationStatus, Error> {
        HostClient::set_frame_generation(self, request)
    }
}

/// What the menu shows. `note` names the `frame_generation_<note>` string, which takes
/// `target_fps`; a base rate of 0 is `half` of that. `why` names the string that says why
/// it does not run. With `replaces`, `frame_generation_replaces` stands beside the switch.
#[derive(Serialize)]
struct Shown {
    shown: bool,
    on: bool,
    can_change: bool,
    note: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    replaces: bool,
    target_fps: u32,
    half: String,
    base_fps: u32,
    bases: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<&'static str>,
}

fn shown(status: FrameGenerationStatus) -> Shown {
    Shown {
        shown: menu::shown(&status),
        on: menu::is_on(&status),
        can_change: status.can_change,
        note: menu::note(&status).key,
        replaces: menu::replaces(&status),
        target_fps: status.target_fps,
        half: menu::half(&status),
        base_fps: status.base_fps.unwrap_or(0),
        bases: menu::bases(&status)
            .into_iter()
            .map(|base| base.unwrap_or(0))
            .collect(),
        why: menu::why(&status).map(|words| words.key),
    }
}

/// The envelope for an operation on generated frames, or `None` for any other.
pub fn execute(host: &dyn FrameGenerationHost, op: &str, argument: &str) -> Option<String> {
    Some(match op {
        "session.frame_generation" => ok(host.frame_generation().map(shown)),
        "session.frame_generation.set" => {
            match serde_json::from_str::<FrameGenerationRequest>(argument) {
                Ok(request) => ok(host.set_frame_generation(&request).map(shown)),
                Err(e) => argument_error(format!("frame generation: {e}")),
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightjar_core::http::native_api::frame_generation::FrameGenerationState;
    use serde_json::json;
    use std::sync::Mutex;

    const SNAPSHOT: &str = include_str!("../../../native-api/tests/fixtures/frame_generation.json");

    #[derive(Default)]
    struct Fake {
        asked: Mutex<Vec<FrameGenerationRequest>>,
    }

    impl FrameGenerationHost for Fake {
        fn frame_generation(&self) -> Result<FrameGenerationStatus, Error> {
            Ok(serde_json::from_str(SNAPSHOT).unwrap())
        }

        fn set_frame_generation(
            &self,
            request: &FrameGenerationRequest,
        ) -> Result<FrameGenerationStatus, Error> {
            self.asked.lock().unwrap().push(request.clone());
            Ok(FrameGenerationStatus {
                base_fps: request.base_fps,
                ..serde_json::from_str(SNAPSHOT).unwrap()
            })
        }
    }

    fn parse(envelope: Option<String>) -> serde_json::Value {
        serde_json::from_str(&envelope.expect("an operation on generated frames")).unwrap()
    }

    #[test]
    fn java_gets_what_the_menu_shows_and_sends_only_the_switch_and_the_rate() {
        let fake = Fake::default();
        assert_eq!(
            parse(execute(&fake, "session.frame_generation", ""))["ok"],
            json!({
                "shown": true, "on": true, "can_change": true, "note": "on",
                "target_fps": 165, "half": "82.5", "base_fps": 60,
                "bases": [0, 30, 40, 45, 48, 50, 60, 72, 80, 90, 100, 120],
            })
        );
        // Before the game's own frames are replaced, the menu says so.
        let mut own: FrameGenerationStatus = serde_json::from_str(SNAPSHOT).unwrap();
        own.state = FrameGenerationState::Off;
        own.replaces_game_frames = true;
        assert_eq!(serde_json::to_value(shown(own)).unwrap()["replaces"], true);
        let failed = r#"{"state":"failed","enabled":false,"reason":"never_opened"}"#;
        let failed = shown(serde_json::from_str(failed).unwrap());
        assert_eq!((failed.note, failed.why), ("failed", Some("never_opened")));
        let set = |argument: &str| parse(execute(&fake, "session.frame_generation.set", argument));
        assert_eq!(set(r#"{"enabled":true}"#)["ok"]["base_fps"], 0);
        assert_eq!(
            set(r#"{"enabled":true,"base_fps":72}"#)["ok"]["base_fps"],
            72
        );
        for bad in ["", "{}", r#"{"enabled":true,"profile":"x"}"#] {
            assert_eq!(set(bad)["error"]["kind"], "invalid_argument", "{bad}");
        }
        let asked = fake.asked.lock().unwrap();
        assert_eq!(
            asked.iter().map(|r| r.base_fps).collect::<Vec<_>>(),
            [None, Some(72)]
        );
        assert!(execute(&fake, "session", "").is_none());
    }
}
