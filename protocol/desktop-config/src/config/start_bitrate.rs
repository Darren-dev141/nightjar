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
/// main settings; but never below a layer that chose PyroWave or left it ([`bitrate_layer`]).
/// Returns the layer, whose file the caller saves.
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
    let layer = bitrate_layer(app, pc.as_deref(), profile.as_deref(), main);
    match (layer, pc, profile) {
        (StartBitrateLayer::Game, Some(pc), _) => {
            let mut own = pc.app_settings(app.0, app.1).cloned().unwrap_or_default();
            own.capture(&chosen, KEY);
            pc.save_app_settings(app.0, app.1, own);
        }
        (StartBitrateLayer::Pc, Some(pc), _) => {
            pc.settings.get_or_insert_default().capture(&chosen, KEY)
        }
        (StartBitrateLayer::Profile, _, Some(profile)) => profile.settings.capture(&chosen, KEY),
        _ => main.bitrate_kbps = kbps,
    }
    layer
}

/// The highest layer that sets a bitrate, or that moves the stream between PyroWave and the other
/// codecs. PyroWave takes several times their bitrate, so a number set under one says nothing to
/// the layers below, which start the other. As Android's `StreamLayers.bitrateLayer`.
fn bitrate_layer(
    app: (&str, i32),
    pc: Option<&HostRecord>,
    profile: Option<&Profile>,
    main: &Settings,
) -> StartBitrateLayer {
    let layers = [
        (
            StartBitrateLayer::Profile,
            profile.map(|profile| &profile.settings),
        ),
        (
            StartBitrateLayer::Pc,
            pc.and_then(|pc| pc.settings.as_ref()),
        ),
        (
            StartBitrateLayer::Game,
            pc.and_then(|pc| pc.app_settings(app.0, app.1)),
        ),
    ];
    let mut layer = StartBitrateLayer::Main;
    let mut below = main.clone();
    for (at, own) in layers {
        let Some(own) = own else {
            continue;
        };
        let settings = own.apply(&below);
        if own.has(KEY) || settings.codec.is_pyrowave() != below.codec.is_pyrowave() {
            layer = at;
        }
        below = settings;
    }
    layer
}

#[cfg(test)]
mod tests {
    use super::super::{CodecPreference, Overrides};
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

    /// Only one PC, or one game, plays PyroWave: the bitrate set there must not reach the HEVC
    /// starts of all the others, nor the other way round.
    #[test]
    fn a_bitrate_stays_with_the_layer_that_chose_pyrowave_or_left_it() {
        let app = ("game", 7);
        let codec = |codec: CodecPreference| {
            let mut own = Overrides::default();
            let settings = Settings {
                codec,
                ..Settings::default()
            };
            own.capture(&settings, &["codec"]);
            own
        };
        let mut pc = HostRecord {
            settings: Some(codec(CodecPreference::PyroWave)),
            ..HostRecord::default()
        };
        let mut main = Settings::default();
        assert_eq!(
            keep_start_bitrate(300_000, app, Some(&mut pc), None, &mut main),
            StartBitrateLayer::Pc
        );
        assert_eq!(pc.settings(&main).bitrate_kbps, 300_000);
        assert_eq!(
            HostRecord::default().settings(&main),
            Settings::default(),
            "a start on another PC stays as it was"
        );

        // A game that leaves PyroWave again keeps its bitrate too.
        pc.save_app_settings(app.0, app.1, codec(CodecPreference::Hevc));
        assert_eq!(
            keep_start_bitrate(30_000, app, Some(&mut pc), None, &mut main),
            StartBitrateLayer::Game
        );
        assert_eq!(pc.settings(&main).bitrate_kbps, 300_000);

        // Another choice among the other codecs moves nothing: their bitrate is one setting.
        let mut hevc = HostRecord {
            settings: Some(codec(CodecPreference::Hevc)),
            ..HostRecord::default()
        };
        assert_eq!(
            keep_start_bitrate(55_000, app, Some(&mut hevc), None, &mut main),
            StartBitrateLayer::Main
        );
        assert_eq!(hevc.settings, Some(codec(CodecPreference::Hevc)));
    }
}
