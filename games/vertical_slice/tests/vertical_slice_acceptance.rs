//! Acceptance tests for Milestone 8 (`games/vertical_slice`).

use std::path::{Path, PathBuf};

use gf_app::App;
use gf_assets::{ArchiveWriter, AssetServer};
use gf_audio::AudioEventQueue;
use gf_gpu::PresentPolicy;
use gf_gpu::config::GpuConfig;
use gf_sim::input::{ActionFrame, SimInput};
use gf_sim::replay::Replay;
use gf_ui::StringTable;
use gf_world::GraphicsSettings;
use gf_world::scene::SceneFile;
use vertical_slice::{
    BattleAction, SliceMode, SliceSim, VerticalSlicePlugin, plugin::register_loaders, sim::actions,
    verify_all_screens_readability,
};

#[test]
fn the_scene_and_the_strings_load_through_every_registered_loader() {
    // The loaders of the slice, all of them, over the dev roots: a
    // registry of one loader would hide the dispatch problem that left
    // the slice with no world (the theme loader read the scene file).
    let dev_roots = vec![
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
        PathBuf::from("games/vertical_slice/assets"),
        PathBuf::from("assets"),
    ];
    let candidates = AssetServer::default_archive_candidates(None);
    let mut server = AssetServer::from_bundle_or_dirs(&candidates, &dev_roots);
    register_loaders(&mut server);
    server.poll();

    let scene_handle =
        server.load::<SceneFile>(std::path::Path::new("scenes/ruins_outpost.scene.ron"));
    let scene = server
        .get(&scene_handle)
        .cloned()
        .expect("the scene loads through the full registry");
    assert!(
        !scene.entities.is_empty(),
        "the scene has its entities: the ruins are there"
    );
    let wanderer = scene
        .entities
        .iter()
        .find(|bp| bp.name.as_deref() == Some("wanderer"))
        .expect("the wanderer is in the scene");

    // The scene names its assets by their paths, and a path has one id on
    // every machine and in every build (docs/architecture.md 11.1). What
    // the scene says and what the game loads are the same asset, so the
    // world has its tiles and its sprites without the game patching them
    // in by name.
    let tileset_handle =
        server.load::<gf_render::TilesetAsset>(Path::new("tilesets/ruins_tileset.ron"));
    assert_eq!(
        wanderer
            .tile_layer
            .as_ref()
            .map(|layer| layer.tileset)
            .or_else(|| {
                scene
                    .entities
                    .iter()
                    .find_map(|bp| bp.tile_layer.as_ref().map(|layer| layer.tileset))
            }),
        Some(tileset_handle.id()),
        "the tile layer of the scene is the tileset the game loads"
    );
    let sheet_handle = server.load::<gf_render::SheetAsset>(Path::new("sprites/wanderer.ron"));
    assert_eq!(
        wanderer.sprite.as_ref().map(|sprite| sprite.sheet),
        Some(sheet_handle.id()),
        "the sprite of the scene is the sheet the game loads"
    );

    let strings_handle = server.load::<StringTable>(std::path::Path::new("strings/en.strings.ron"));
    let strings = server
        .get(&strings_handle)
        .cloned()
        .expect("the string table loads through the full registry");
    // `get` falls back to the key, so the check is against the file's text.
    assert_eq!(
        strings.get("title.heading"),
        "GLYPHFORGE: RUINS OUTPOST",
        "the strings are the file's"
    );
}

#[test]
fn vertical_slice_full_loop_determinism_and_readability() {
    verify_all_screens_readability(&GraphicsSettings::default())
        .expect("all UI screens pass WCAG readability");

    let mut sim_a = SliceSim::new(4242, None);
    let mut sim_b = SliceSim::new(4242, None);
    let mut audio = AudioEventQueue::new();

    let mut confirm = ActionFrame::default();
    confirm.pressed.push(actions::CONFIRM);
    sim_a.step(&confirm, &mut audio);
    sim_b.step(&confirm, &mut audio);
    assert_eq!(sim_a.mode, SliceMode::Explore);

    // Move right and engage battle.
    let mut right = ActionFrame::default();
    right.held.push(actions::RIGHT);
    for _ in 0..40 {
        sim_a.step(&right, &mut audio);
        sim_b.step(&right, &mut audio);
    }

    sim_a.start_battle(&mut audio);
    sim_b.start_battle(&mut audio);
    for _ in 0..10 {
        if sim_a.mode == SliceMode::Victory {
            break;
        }
        sim_a.apply_battle_action(BattleAction::RunicStrike, &mut audio);
        sim_b.apply_battle_action(BattleAction::RunicStrike, &mut audio);
        sim_a.apply_battle_action(BattleAction::Attack, &mut audio);
        sim_b.apply_battle_action(BattleAction::Attack, &mut audio);
    }

    assert_eq!(sim_a.state_hash(), sim_b.state_hash());
}

#[test]
fn vertical_slice_replay_round_trip_is_bit_identical() {
    let mut sim = SliceSim::new(2026_1213, None);
    let mut audio = AudioEventQueue::new();
    let mut replay = Replay::new(sim.seed);

    let mut confirm = ActionFrame::default();
    confirm.pressed.push(actions::CONFIRM);
    let mut right = ActionFrame::default();
    right.held.push(actions::RIGHT);

    let frames = [
        confirm,
        right.clone(),
        right.clone(),
        right.clone(),
        right.clone(),
        right,
    ];
    for frame in frames {
        replay.push(SimInput {
            tick: sim.tick,
            actions: frame.clone(),
            commands: Vec::new(),
        });
        sim.step(&frame, &mut audio);
    }
    let expected_hash = sim.state_hash();

    let tmp = std::env::temp_dir().join("gf_vs_replay_test.replay");
    replay.write(&tmp).expect("write replay");
    let loaded = Replay::read(&tmp).expect("read replay");
    let _ = std::fs::remove_file(&tmp);

    let mut replayed = SliceSim::new(loaded.seed, None);
    for input in &loaded.inputs {
        replayed.step(&input.actions, &mut audio);
    }
    assert_eq!(replayed.state_hash(), expected_hash);
}

#[test]
fn vertical_slice_plugin_runs_headless_in_app() {
    let mut app = App::new();
    app.add_plugin(VerticalSlicePlugin::new(
        GpuConfig::default(),
        PresentPolicy::default(),
        None,
        2026_1213,
        GraphicsSettings::default(),
    ));
    app.run_headless(4).expect("headless app ticks cleanly");
}

#[test]
fn vertical_slice_packed_bundle_runs_outside_workspace() {
    fn pack_dir(writer: &mut ArchiveWriter, root: &Path, dir: &Path) {
        for entry in std::fs::read_dir(dir).expect("read_dir") {
            let entry = entry.expect("dir entry");
            let p = entry.path();
            if p.is_dir() {
                pack_dir(writer, root, &p);
            } else if p.is_file() {
                let rel = p
                    .strip_prefix(root)
                    .expect("strip_prefix")
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = std::fs::read(&p).expect("read asset");
                writer.add_blob(rel, "asset", 1, bytes);
            }
        }
    }

    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let slice_assets = manifest_dir.join("assets");
    let shared_assets = manifest_dir.join("../../assets");

    let mut writer = ArchiveWriter::new();
    pack_dir(&mut writer, &shared_assets, &shared_assets);
    pack_dir(&mut writer, &slice_assets, &slice_assets);

    let pack_path = std::env::temp_dir().join("gf_vs_bundle_test.gfpack");
    let file = std::fs::File::create(&pack_path).expect("create pack");
    writer.write_to(file).expect("write pack");

    let exe = env!("CARGO_BIN_EXE_vertical_slice");
    let output = std::process::Command::new(exe)
        .current_dir(std::env::temp_dir())
        .arg("--headless-smoke")
        .arg("--assets-pack")
        .arg(&pack_path)
        .output()
        .expect("run packaged binary");
    let _ = std::fs::remove_file(&pack_path);

    assert!(
        output.status.success(),
        "packaged binary failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("vertical_slice headless smoke ok"));
}
