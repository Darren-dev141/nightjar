//! Pictures of what stands over a stream outside the Control Center's own modules, for a look at them
//! side by side: `NIGHTJAR_SHOTS=<dir> cargo test -p nightjar-desktop-ui --lib overlay_screenshots --
//! --ignored`.

use egui::{Align2, Color32, Context, Rect, Ui, vec2};
use nightjar_policy::control_center::{Dock, Surface};
use rubylight_native_api::mcp_ipc::{
    AgentActionEntry, AgentActionOutcome, AgentHudSnapshot, AgentState,
};

use super::*;
use crate::input_source::InputSource;
use crate::theme::{self, Look};
use crate::ui::control_center as center;

fn folder() -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("NIGHTJAR_SHOTS")?);
    std::fs::create_dir_all(&dir).expect("the folder for the screenshots");
    Some(dir)
}

/// Draws `add` over a flat picture of `video`'s colour and saves it as `name`.
fn shoot(name: &str, size: egui::Vec2, look: Look, video: Color32, mut add: impl FnMut(&Context)) {
    let Some(dir) = folder() else {
        return;
    };
    theme::own_look(look);
    let ctx = Context::default();
    theme::apply(&ctx);
    theme::set_over_video(&ctx, true);
    // A dialog that still fades in would look dim.
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    let (mut shapes, mut textures) = (Vec::new(), egui::TexturesDelta::default());
    for _ in 0..5 {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            ui.painter().rect_filled(ctx.content_rect(), 0, video);
            add(&ctx);
        });
        textures.append(output.textures_delta);
        shapes = output.shapes;
    }
    let primitives = ctx.tessellate(shapes, 1.0);
    let mut canvas = crate::shot::Canvas::new(size.x as usize, size.y as usize);
    canvas.update_textures(&textures);
    canvas.paint(&primitives, 1.0);
    textures.clear();
    canvas.save(&dir.join(format!("{name}.png")));
    theme::own_palette();
}

/// `add` as a page one level down in the Control Center.
fn page(ctx: &Context, title: &str, state: &mut center::State, add: impl FnOnce(&mut Ui)) {
    let frame = center::Frame {
        title,
        line: "Open World · Living Room PC",
        telemetry_dot: None,
        surface: Surface::Baked,
        input: InputSource::Pad(crate::glyphs::Style::Xbox),
        sub_page: true,
        side: None,
        sides: None,
    };
    center::show(
        ctx,
        state,
        &Dock::default(),
        &frame,
        |ui, _| add(ui),
        |ui| {
            crate::menu_style::primary(ui, tr("Return to stream"), Some("B"));
        },
    );
}

const GRAY: Color32 = Color32::from_gray(150);
const CASES: [(&str, Look, Color32); 4] = [
    ("bright", Look::Night, Color32::WHITE),
    ("dark", Look::Night, Color32::from_gray(18)),
    ("day", Look::Day, GRAY),
    ("contrast", Look::HighContrast, GRAY),
];

#[test]
#[ignore = "writes PNGs; set NIGHTJAR_SHOTS"]
fn hud_overlay_screenshots() {
    let line = "120 FPS · 4 ms · HEVC";
    let lines: Vec<(String, String)> = [
        ("Video", "2560×1440 · 120 FPS · HEVC 10-bit HDR"),
        ("Network", "4 ms · 0.0% loss"),
        ("Decode", "1.8 ms"),
        ("Video encoder", "62%"),
    ]
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .to_vec();
    let health = [0x69, 0xdb, 0x7c];
    for (name, look, video) in CASES {
        shoot(
            &format!("hud-{name}"),
            vec2(1280.0, 720.0),
            look,
            video,
            |ctx| {
                let compact = Stats::Compact {
                    mark: "●",
                    health,
                    text: line,
                    notice: None,
                };
                stats(ctx, Align2::LEFT_TOP, vec2(12.0, 12.0), compact);
                toast(ctx, "The game started at 1920×1080.");
                sw_decode_badge(ctx, "");
                prompt(ctx, "prompt-shot", |ui| {
                    heading(ui, "Remote Input connected");
                    super::line(ui, "Keyboard, mouse and controllers control the PC.");
                });
                floating_orb(ctx, &mut FloatingOrbState::default());
            },
        );
        shoot(
            &format!("hud-lines-{name}"),
            vec2(640.0, 240.0),
            look,
            video,
            |ctx| {
                let what = Stats::Lines {
                    title: "Open World · Living Room PC",
                    lines: &lines,
                };
                stats(ctx, Align2::LEFT_TOP, vec2(12.0, 12.0), what);
            },
        );
        shoot(
            &format!("hud-micro-{name}"),
            vec2(640.0, 120.0),
            look,
            video,
            |ctx| {
                let what = Stats::Micro {
                    mark: "●",
                    health,
                    text: "120 · 4ms · 0%",
                    notice: Some("The PC lowered the bitrate"),
                };
                stats(ctx, Align2::LEFT_TOP, vec2(12.0, 12.0), what);
            },
        );
    }
}

#[test]
#[ignore = "writes PNGs; set NIGHTJAR_SHOTS"]
fn agent_overlay_screenshots() {
    let entry = |summary: &str, outcome| AgentActionEntry {
        timestamp_ms: 12_000,
        tool: "mouse_action".into(),
        summary: summary.into(),
        outcome,
    };
    let actions = vec![
        entry("move 640, 360", AgentActionOutcome::Allowed),
        entry("click", AgentActionOutcome::Denied),
    ];
    for (name, look, video) in CASES {
        for state in [
            AgentState::Active,
            AgentState::HumanPaused,
            AgentState::AwaitingApproval,
            AgentState::Killed,
        ] {
            let hud = AgentHudSnapshot {
                enabled: true,
                active: state == AgentState::Active,
                paused: state == AgentState::HumanPaused,
                state,
                takeover_hotkey: "Ctrl+Alt+Shift+K".into(),
                cooldown_remaining_ms: 2_400,
                recent_actions: actions.clone(),
            };
            let mut feed = state == AgentState::Active;
            shoot(
                &format!("agent-{state:?}-{name}"),
                vec2(1280.0, 260.0),
                look,
                video,
                |ctx| {
                    agent_banner(ctx, &hud, &mut feed);
                },
            );
        }
    }
}

#[test]
#[ignore = "writes PNGs; set NIGHTJAR_SHOTS"]
fn party_audio_overlay_screenshots() {
    use rubylight_native_api::party_audio::{
        DuckingLevel, HostOutputMode, HostOutputState, OwnMix, PartyAudioState, SlotMix,
    };
    let slot = |slot_id, name: &str, owner, speaking| SlotMix {
        slot_id,
        device_name: name.into(),
        is_owner: owner,
        is_self: owner,
        mic_active: speaking,
        speaking,
        muted_for_me: false,
        volume_pct: 100,
        pan: if owner { 0 } else { -40 },
    };
    let state = PartyAudioState {
        revision: 3,
        active: true,
        reason: None,
        caller_slot_id: 1,
        caller_is_owner: true,
        host_output: HostOutputState {
            mode: HostOutputMode::RemoteOnly,
            configurable: true,
            endpoint_name: Some("Speakers (Realtek)".into()),
            reason: None,
            message: None,
        },
        own_mix: OwnMix {
            game_volume_pct: 85,
            voice_volume_pct: 120,
            ducking: DuckingLevel::Subtle,
            muted: false,
        },
        slots: vec![
            slot(1, "Living Room PC", true, false),
            slot(2, "Mika’s laptop", false, true),
        ],
    };
    for (name, look, video) in CASES {
        let mut center = center::State::default();
        let title = tr("Party audio");
        shoot(
            &format!("party-audio-{name}"),
            vec2(1280.0, 1000.0),
            look,
            video,
            |ctx| {
                page(ctx, title, &mut center, |ui| {
                    crate::ui::party_audio::show(ui, Some(&state), false, None, false);
                });
            },
        );
    }
}

#[test]
#[ignore = "writes PNGs; set NIGHTJAR_SHOTS"]
fn editor_overlay_screenshots() {
    use crate::ui::{numpad, onscreen_pad as pad};
    use nightjar_policy::onscreen_pad::{ControlId, PadBounds, PadLayout};
    for (name, look, video) in CASES {
        let mut layout = PadLayout::default_landscape();
        let mut editor = pad::EditorState {
            active: true,
            selected: Some(ControlId::LeftStick),
            ..Default::default()
        };
        shoot(
            &format!("pad-editor-{name}"),
            vec2(951.0, 669.0),
            look,
            video,
            |ctx| {
                let bounds = PadBounds {
                    x: 0.0,
                    y: 0.0,
                    w: 951.0,
                    h: 669.0,
                };
                pad::draw_editor(
                    ctx,
                    bounds,
                    &mut layout,
                    1.0,
                    65,
                    pad::FaceGlyphStyle::Xbox,
                    false,
                    &mut editor,
                );
            },
        );
        for (place, size) in [("tv", vec2(960.0, 540.0)), ("deck", vec2(1280.0, 800.0))] {
            let mut open = true;
            shoot(
                &format!("numpad-{place}-{name}"),
                size,
                look,
                video,
                |ctx| {
                    if std::mem::take(&mut open) {
                        let owner = Id::unique("numpad-shot");
                        numpad::open(ctx, owner, 120.0, 10.0, 500.0, 1.0, true);
                    }
                    numpad::show(ctx);
                },
            );
        }
        let mut center = center::State::default();
        let mut saved = crate::shortcuts::Shortcuts::default();
        let mut draft = crate::stream_menu::Draft {
            name: "Snip".into(),
            keys: vec!["WIN".into(), "SHIFT".into(), "S".into()],
            ..Default::default()
        };
        shoot(
            &format!("shortcut-editor-{name}"),
            vec2(1280.0, 800.0),
            look,
            video,
            |ctx| {
                page(ctx, tr("New shortcut"), &mut center, |ui| {
                    crate::stream_menu::editor(ui, &mut draft, &mut saved, false);
                });
            },
        );
    }
}
