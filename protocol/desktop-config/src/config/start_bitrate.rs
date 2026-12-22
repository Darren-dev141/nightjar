//! Keeping a bitrate the player set during a stream for the next ones.

use super::{HostRecord, Profile, Settings};

const KEY: &[&str] = &["bitrate_kbps"];

/// The layer that holds the bitrate a stream started with, highest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartBitrateLayer {
    Game,
    Pc,
    Profile,
    Main,
}

/// Makes `kbps` the bitrate the next streams start with. It goes where this stream's came from: the
/// own bitrate of the game (`app`: its UUID and ID), of its PC or of the profile in use, else the
/// main settings. Returns the layer, whose file the caller saves.
pub fn keep_start_bitrate(
    kbps: u32,
    app: (&str, i32),
    pc: Option<&mut HostRecord>,
    profile: Option<&mut Profile>,
    main: &mut Settings,
) -> StartBitrateLayer {
    let chosen = Settings {
        bitrate_kbps: kbps,
        ..main.clone()
    };
    if let Some(pc) = pc {
        if let Some(mut own) = pc
            .app_settings(app.0, app.1)
            .filter(|own| own.has(KEY))
            .cloned()
        {
            own.capture(&chosen, KEY);
            pc.save_app_settings(app.0, app.1, own);
            return StartBitrateLayer::Game;
        }
        if let Some(own) = pc.settings.as_mut().filter(|own| own.has(KEY)) {
            own.capture(&chosen, KEY);
            return StartBitrateLayer::Pc;
        }
    }
    if let Some(profile) = profile.filter(|profile| profile.settings.has(KEY)) {
        profile.settings.capture(&chosen, KEY);
        return StartBitrateLayer::Profile;
    }
    main.bitrate_kbps = kbps;
    StartBitrateLayer::Main
}

#[cfg(test)]
mod tests {
    use super::super::Overrides;
    use super::*;

    fn own_bitrate(kbps: u32) -> Overrides {
        let mut own = Overrides::default();
        let settings = Settings {
            bitrate_kbps: kbps,
            fps: 90,
            ..Settings::default()
        };
        own.capture(&settings, &["bitrate_kbps", "fps"]);
        own
    }

    #[test]
    fn a_kept_bitrate_goes_where_the_streams_came_from() {
        let app = ("game", 7);
        let starts = |pc: &HostRecord, profile: &Profile, main: &Settings| {
            let settings = pc.settings(&profile.settings.apply(main));
            pc.app_settings(app.0, app.1)
                .map_or(settings.clone(), |own| own.apply(&settings))
        };
        for layer in [
            StartBitrateLayer::Game,
            StartBitrateLayer::Pc,
            StartBitrateLayer::Profile,
            StartBitrateLayer::Main,
        ] {
            let mut main = Settings::default();
            let mut profile = Profile::new(1, "Travel", Overrides::default());
            let mut pc = HostRecord::default();
            // Each layer below the one that decides has its own value too, which stays as it is.
            if layer != StartBitrateLayer::Main {
                profile.settings = own_bitrate(10_000);
            }
            if matches!(layer, StartBitrateLayer::Game | StartBitrateLayer::Pc) {
                pc.settings = Some(own_bitrate(20_000));
            }
            if layer == StartBitrateLayer::Game {
                pc.save_app_settings(app.0, app.1, own_bitrate(30_000));
            }
            let before = (profile.clone(), pc.settings.clone(), main.clone());
            assert_eq!(
                keep_start_bitrate(55_000, app, Some(&mut pc), Some(&mut profile), &mut main),
                layer
            );
            let next = starts(&pc, &profile, &main);
            assert_eq!(next.bitrate_kbps, 55_000, "{layer:?}");
            if layer != StartBitrateLayer::Main {
                assert_eq!(next.fps, 90, "the layer's other values stay");
                assert_eq!(main, before.2);
            }
            if layer == StartBitrateLayer::Game {
                assert_eq!((profile, pc.settings), (before.0, before.1));
            }
        }
    }

    #[test]
    fn a_layer_without_an_own_bitrate_gets_none() {
        let mut fps_only = Overrides::default();
        fps_only.capture(&Settings::default(), &["fps"]);
        let mut pc = HostRecord {
            settings: Some(fps_only.clone()),
            ..HostRecord::default()
        };
        pc.save_app_settings("game", 7, fps_only.clone());
        let mut main = Settings::default();
        assert_eq!(
            keep_start_bitrate(55_000, ("game", 7), Some(&mut pc), None, &mut main),
            StartBitrateLayer::Main
        );
        assert_eq!(main.bitrate_kbps, 55_000);
        assert_eq!(pc.settings, Some(fps_only.clone()));
        assert_eq!(pc.app_settings("game", 7), Some(&fps_only));
    }
}
