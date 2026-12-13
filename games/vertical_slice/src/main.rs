//! Entry point for `vertical_slice` (`docs/architecture.md` §17 M8).

use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context as _, Result};
use gf_audio::{AudioEngine, AudioEventQueue};
use gf_core::fixed::Vec2Fx;
use gf_core::glam::UVec2;
use gf_core::logging;
use gf_input::{ActionMap, Actions, Bindings};
use gf_platform::{
    config::PlatformConfig,
    dirs::UserDirs,
    events::WindowEvent,
    fs::UserDirKind,
    platform::{Flow, Platform},
};
use gf_sim::{
    input::{ActionFrame, SimInput},
    replay::Replay,
};
use gf_ui::{UiEvent, UiState};
use gf_world::scene::SceneFile;
use vertical_slice::{
    BattleAction, SliceMode, SliceSim, build_ui_tree, sim::actions, verify_all_screens_readability,
};

fn main() -> ExitCode {
    logging::init("info");
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--headless-smoke") {
        return run_headless_smoke();
    }

    if let Some(pos) = args.iter().position(|a| a == "--verify-replay") {
        let path = args
            .get(pos + 1)
            .context("--verify-replay requires a path")?;
        return verify_replay_file(Path::new(path));
    }

    let record_replay_path = args
        .iter()
        .position(|a| a == "--record-replay")
        .and_then(|pos| args.get(pos + 1))
        .map(std::path::PathBuf::from);

    let scene = load_default_scene();
    let mut sim = SliceSim::new(2026_1213, scene.as_ref());
    let mut audio_queue = AudioEventQueue::new();
    let mut audio_engine = AudioEngine::new();
    let mut input_actions = load_actions();
    let mut replay = Replay::new(sim.seed);
    let mut ui_state = UiState {
        tree: build_ui_tree(&sim),
        active: true,
        ..UiState::default()
    };
    let mut last_mode = sim.mode;
    let dirs = UserDirs::new("glyphforge_vertical_slice");

    let mut cfg = PlatformConfig::from_args(std::iter::empty::<String>()).unwrap_or_default();
    cfg.title = "Glyphforge — Ruins Outpost".to_string();

    Platform::new(cfg)?.run(move |event, ctx| match event {
        WindowEvent::CloseRequested => {
            if let Some(path) = &record_replay_path {
                let _ = replay.write(path);
            }
            Flow::Exit
        }
        WindowEvent::RedrawRequested => {
            let raw = ctx.take_input_events();
            for ev in &raw {
                input_actions.handle_event(ev);
            }
            let frame = input_actions.frame();
            if record_replay_path.is_some() {
                replay.push(SimInput {
                    tick: sim.tick,
                    actions: frame.clone(),
                    commands: Vec::new(),
                });
            }

            sim.step(&frame, &mut audio_queue);
            if sim.mode != last_mode {
                ui_state.tree = build_ui_tree(&sim);
                last_mode = sim.mode;
            }

            let ui_events =
                ui_state
                    .tree
                    .handle_input(&input_actions, &raw, UVec2::ZERO, UVec2::new(10, 20));
            input_actions.end_frame();

            if handle_ui_events(&ui_events, &mut sim, &mut audio_queue, dirs.as_ref()) {
                return Flow::Exit;
            }

            let drained = audio_queue.drain();
            audio_engine.process_events(&drained, sim.player_pos);
            ctx.request_redraw();
            Flow::Poll
        }
        _ => Flow::Wait,
    })?;
    Ok(())
}

fn handle_ui_events(
    events: &[UiEvent],
    sim: &mut SliceSim,
    audio_queue: &mut AudioEventQueue,
    dirs: Option<&UserDirs>,
) -> bool {
    for ev in events {
        if let UiEvent::MenuSelected { tag, index, .. } = ev {
            match (tag.as_deref(), *index) {
                (Some("title_menu"), 0) => sim.mode = SliceMode::Explore,
                (Some("title_menu"), 1) | (Some("pause_menu"), 3) => return true,
                (Some("battle_menu"), 0) => {
                    sim.apply_battle_action(BattleAction::Attack, audio_queue);
                }
                (Some("battle_menu"), 1) => {
                    sim.apply_battle_action(BattleAction::RunicStrike, audio_queue);
                }
                (Some("battle_menu"), 2) => {
                    sim.apply_battle_action(BattleAction::Potion, audio_queue);
                }
                (Some("battle_menu"), 3) => {
                    sim.apply_battle_action(BattleAction::Guard, audio_queue);
                }
                (Some("battle_menu"), _) => {
                    sim.apply_battle_action(BattleAction::Flee, audio_queue);
                }
                (Some("pause_menu"), 0) => sim.mode = sim.pre_pause_mode,
                (Some("pause_menu"), 1) => {
                    if let Some(d) = dirs
                        && let Some(save_dir) = d.dir(UserDirKind::Saves)
                        && let Ok(bytes) = sim.save_to_bytes()
                    {
                        let _ = std::fs::create_dir_all(&save_dir);
                        let _ = std::fs::write(save_dir.join("quicksave.gfsav"), bytes);
                    }
                    sim.mode = sim.pre_pause_mode;
                }
                (Some("pause_menu"), 2) => {
                    if let Some(d) = dirs
                        && let Some(save_dir) = d.dir(UserDirKind::Saves)
                        && let Ok(bytes) = std::fs::read(save_dir.join("quicksave.gfsav"))
                    {
                        let _ = sim.load_from_bytes(&bytes);
                    }
                }
                _ => {}
            }
        }
    }
    false
}

fn load_default_scene() -> Option<SceneFile> {
    let path = Path::new("games/vertical_slice/assets/scenes/ruins_outpost.scene.ron");
    let bytes = std::fs::read(path).ok()?;
    ron::de::from_bytes::<SceneFile>(&bytes).ok()
}

fn load_actions() -> Actions {
    let path = Path::new("games/vertical_slice/assets/bindings.ron");
    if let Ok(bytes) = std::fs::read(path)
        && let Ok(bindings) = ron::de::from_bytes::<Bindings>(&bytes)
    {
        let mut map = ActionMap::new();
        for action in &bindings.actions {
            map.add(action.clone());
        }
        let mut actions = Actions::new(map);
        for ctx in bindings.contexts {
            actions.push_context(ctx);
        }
        return actions;
    }
    Actions::new(ActionMap::new())
}

fn run_headless_smoke() -> Result<()> {
    verify_all_screens_readability().map_err(|e| anyhow::anyhow!(e))?;

    let scene = load_default_scene();
    let mut sim = SliceSim::new(2026_1213, scene.as_ref());
    let mut audio_queue = AudioEventQueue::new();
    let mut audio_engine = AudioEngine::headless();

    let mut confirm = ActionFrame::default();
    confirm.pressed.push(actions::CONFIRM);
    sim.step(&confirm, &mut audio_queue);
    anyhow::ensure!(sim.mode == SliceMode::Explore, "expected Explore mode");

    let mut right = ActionFrame::default();
    right.held.push(actions::RIGHT);
    for _ in 0..80 {
        sim.step(&right, &mut audio_queue);
        if sim.mode == SliceMode::Battle {
            break;
        }
    }
    sim.start_battle(&mut audio_queue);
    for _ in 0..8 {
        if sim.mode != SliceMode::Battle {
            break;
        }
        sim.apply_battle_action(BattleAction::Attack, &mut audio_queue);
    }

    let saved = sim.save_to_bytes()?;
    let hash_before = sim.state_hash();
    sim.load_from_bytes(&saved)?;
    anyhow::ensure!(sim.state_hash() == hash_before, "save/load hash mismatch");

    let drained = audio_queue.drain();
    audio_engine.process_events(&drained, Vec2Fx::ZERO);

    println!(
        "vertical_slice headless smoke ok (tick={}, hash={})",
        sim.tick.as_u64(),
        hash_before
    );
    Ok(())
}

fn verify_replay_file(path: &Path) -> Result<()> {
    let replay = Replay::read(path)?;
    let scene = load_default_scene();
    let mut sim = SliceSim::new(replay.seed, scene.as_ref());
    let mut audio = AudioEventQueue::new();
    for input in &replay.inputs {
        sim.step(&input.actions, &mut audio);
    }
    println!(
        "replay verified: {} ticks, final hash={}",
        replay.len(),
        sim.state_hash()
    );
    Ok(())
}
