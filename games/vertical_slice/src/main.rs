//! Entry point for `vertical_slice` (`docs/architecture.md` §17 M8).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result};
use gf_app::App;
use gf_assets::AssetServer;
use gf_audio::{AudioEngine, AudioEventQueue};
use gf_core::fixed::Vec2Fx;
use gf_core::logging;
use gf_gpu::PresentPolicy;
use gf_gpu::config::GpuConfig;
use gf_platform::config::{PlatformConfig, USAGE};
use gf_platform::error::PlatformError;
use gf_render::present_policy_for;
use gf_sim::input::ActionFrame;
use gf_sim::replay::Replay;
use gf_world::GraphicsSettings;
use gf_world::scene::{SceneFile, SceneLoader};
use gf_world::settings::GraphicsSettingsLoader;
use vertical_slice::plugin::gpu_backend_from_platform;
use vertical_slice::{
    BattleAction, SliceMode, SliceSim, VerticalSlicePlugin, sim::actions,
    verify_all_screens_readability,
};

fn main() -> ExitCode {
    #[cfg(feature = "editor")]
    let log_buffer = logging::LogBuffer::new();
    #[cfg(feature = "editor")]
    let _ = logging::init_with_buffer("info", log_buffer.clone());
    #[cfg(not(feature = "editor"))]
    logging::init("info");

    #[cfg(feature = "editor")]
    let res = run(log_buffer);
    #[cfg(not(feature = "editor"))]
    let res = run();

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(feature = "editor")]
fn run(log_buffer: logging::LogBuffer) -> Result<()> {
    run_inner(Some(log_buffer))
}

#[cfg(not(feature = "editor"))]
fn run() -> Result<()> {
    run_inner(None)
}

fn run_inner(
    #[cfg(feature = "editor")] log_buffer: Option<logging::LogBuffer>,
    #[cfg(not(feature = "editor"))] _log_buffer: Option<()>,
) -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let assets_pack = args
        .iter()
        .position(|a| a == "--assets-pack")
        .and_then(|pos| args.get(pos + 1))
        .map(PathBuf::from);
    let no_vsync = args.iter().any(|a| a == "--no-vsync");
    let gfx_settings = args
        .iter()
        .position(|a| a == "--gfx-settings")
        .and_then(|pos| args.get(pos + 1))
        .map(PathBuf::from);

    // The crash hook of §12.3 goes in before anything can panic; the
    // crash log lands in the user's Logs directory.
    #[cfg(feature = "editor")]
    let crash_buffer = log_buffer.clone();
    #[cfg(not(feature = "editor"))]
    let crash_buffer: Option<gf_core::logging::LogBuffer> = None;
    let dirs = gf_platform::dirs::UserDirs::new("glyphforge_vertical_slice");
    let logs_dir = dirs
        .as_ref()
        .and_then(|d| d.dir(gf_platform::fs::UserDirKind::Logs));
    gf_app::install_crash_hook(crash_buffer, logs_dir);

    #[cfg(debug_assertions)]
    assert!(
        !args.iter().any(|a| a == "--crash-test"),
        "the deliberate panic of --crash-test"
    );
    #[cfg(not(debug_assertions))]
    if args.iter().any(|a| a == "--crash-test") {
        eprintln!("--crash-test is a debug build flag; ignored");
    }

    if args.iter().any(|a| a == "--headless-smoke") {
        return run_headless_smoke(assets_pack.as_deref());
    }

    if let Some(pos) = args.iter().position(|a| a == "--verify-replay") {
        let path = args
            .get(pos + 1)
            .context("--verify-replay requires a path")?;
        return verify_replay_file(Path::new(path), assets_pack.as_deref());
    }

    let rest = strip_slice_flags(&args);
    let mut cfg = match PlatformConfig::from_args(rest) {
        Ok(cfg) => cfg,
        Err(PlatformError::HelpRequested) => {
            println!("{USAGE}");
            return Ok(());
        }
        Err(error) => anyhow::bail!("{error}"),
    };
    cfg.title = "Glyphforge — Ruins Outpost".to_string();

    let graphics = merged_settings(gfx_settings.as_deref(), assets_pack.as_deref())?;

    let gpu_config = GpuConfig {
        backend: gpu_backend_from_platform(cfg.backend),
        adapter_filter: cfg.adapter.clone(),
        debug: false,
        ..GpuConfig::default()
    };
    let present = if no_vsync {
        PresentPolicy::Immediate
    } else {
        present_policy_for(graphics.vsync)
    };

    let mut app = App::new();
    let plugin = VerticalSlicePlugin::new(
        gpu_config.clone(),
        present,
        assets_pack,
        2026_1213,
        graphics,
    );

    #[cfg(feature = "editor")]
    {
        let _ = cfg;
        let host = plugin.build_editor(&mut app);
        let editor = gf_editor::EditorApp::new(
            "Glyphforge Editor — Ruins Outpost",
            app,
            Box::new(host),
            gpu_config,
            log_buffer.unwrap_or_default(),
        );
        editor
            .run()
            .map_err(|error| anyhow::anyhow!("editor exited with error: {error}"))?;
        Ok(())
    }

    #[cfg(not(feature = "editor"))]
    {
        app.add_plugin(plugin);
        app.run(cfg)
            .map_err(|error| anyhow::anyhow!("app exited with error: {error}"))?;
        Ok(())
    }
}

fn strip_slice_flags(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--assets-pack" | "--gfx-settings" => {
                i += 2;
            }
            "--no-vsync" | "--crash-test" => {
                i += 1;
            }
            other => {
                out.push(other.to_owned());
                i += 1;
            }
        }
    }
    out
}

/// Where a `--gfx-settings` file may live, when the path is bare.
fn default_settings_roots() -> Vec<PathBuf> {
    vec![
        PathBuf::from("games/vertical_slice/assets"),
        PathBuf::from("assets"),
    ]
}

/// The settings, in the precedence of docs/architecture.md 12.4: engine
/// defaults, then the project's own file, then the user's config, then
/// the command line. The last layer that exists wins.
fn merged_settings(
    gfx_settings: Option<&Path>,
    assets_pack: Option<&Path>,
) -> Result<GraphicsSettings> {
    if let Some(path) = gfx_settings {
        return gf_app::read_settings_file(path, default_settings_roots())
            .map_err(|error| anyhow::anyhow!("--gfx-settings {}: {error}", path.display()));
    }
    let fs = gf_platform::fs::NativeFs::new("glyphforge_vertical_slice");
    if let Some(from_user) = gf_app::read_user_settings(&fs) {
        return Ok(from_user);
    }
    Ok(project_settings(assets_pack).unwrap_or_default())
}

/// The project's own settings file, when the project ships one.
#[allow(dead_code)]
fn project_settings(assets_pack: Option<&Path>) -> Option<GraphicsSettings> {
    let dev_roots = vec![
        Path::new(env!("CARGO_MANIFEST_DIR")).join("assets"),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
        PathBuf::from("games/vertical_slice/assets"),
        PathBuf::from("assets"),
    ];
    let candidates = AssetServer::default_archive_candidates(assets_pack);
    let mut server = AssetServer::from_bundle_or_dirs(&candidates, &dev_roots);
    server.add_loader(Box::new(GraphicsSettingsLoader));
    let handle = server.load::<GraphicsSettings>(Path::new("settings.gfx.ron"));
    server.get(&handle).cloned()
}

fn load_scene_from_server(assets_pack: Option<&Path>) -> Option<SceneFile> {
    let dev_roots = vec![
        Path::new(env!("CARGO_MANIFEST_DIR")).join("assets"),
        PathBuf::from("games/vertical_slice/assets"),
    ];
    let candidates = AssetServer::default_archive_candidates(assets_pack);
    let mut server = AssetServer::from_bundle_or_dirs(&candidates, &dev_roots);
    server.add_loader(Box::new(SceneLoader));
    let handle = server.load::<SceneFile>(Path::new("scenes/ruins_outpost.scene.ron"));
    server.get(&handle).cloned()
}

fn run_headless_smoke(assets_pack: Option<&Path>) -> Result<()> {
    verify_all_screens_readability(&GraphicsSettings::default()).map_err(|e| anyhow::anyhow!(e))?;

    let scene = load_scene_from_server(assets_pack);
    anyhow::ensure!(
        scene.is_some(),
        "failed to load scenes/ruins_outpost.scene.ron from bundle or dev roots"
    );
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

fn verify_replay_file(path: &Path, assets_pack: Option<&Path>) -> Result<()> {
    let replay = Replay::read(path)?;
    let scene = load_scene_from_server(assets_pack);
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
