//! Acceptance tests for `games/fisch`.

use std::path::{Path, PathBuf};

use fisch::plugin::{fisch_projection, register_loaders};
use fisch::{FischMode, FischSim, verify_all_screens_readability};
use gf_assets::AssetServer;
use gf_assets::project::read_project;
use gf_cellgrid::atlas::AtlasAsset;
use gf_cellgrid::glyphize::GlyphizeSettings;
use gf_core::glam::UVec2;
use gf_gpu::GpuContext;
use gf_gpu::config::GpuConfig;
use gf_render::{
    ExtractCtx, Offscreen, PipelineViewMode, SheetAsset, Sheets, TextureSets, TilesetAsset,
    Tilesets, WorldPipeline, extract,
};
use gf_sim::ids::SimIdAllocator;
use gf_world::GraphicsSettings;
use gf_world::components::Name;
use gf_world::ecs::World;
use gf_world::scene::{SceneFile, spawn_scene};

/// The assets of the project, as the game looks for them.
fn dev_roots() -> Vec<PathBuf> {
    vec![
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
        PathBuf::from("games/fisch/assets"),
        PathBuf::from("assets"),
    ]
}

/// A registry with every loader fisch registers, over the assets of the
/// project: a registry of one loader would hide a dispatch problem.
fn server() -> AssetServer {
    let mut server = AssetServer::from_bundle_or_dirs(
        &AssetServer::default_archive_candidates(None),
        &dev_roots(),
    );
    register_loaders(&mut server);
    server
}

#[test]
fn the_project_and_its_assets_load_through_every_registered_loader() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("project.ron");
    let bytes = std::fs::read(&manifest).expect("the project file is there");
    let project = read_project(&bytes, &manifest, false).expect("the project reads");
    assert_eq!(project.name, "fisch");
    assert_eq!(project.startup_scene, "scenes/pond.scene.ron");

    let mut server = server();
    server.poll();

    let scene_handle = server.load::<SceneFile>(Path::new("scenes/pond.scene.ron"));
    let scene = server
        .get(&scene_handle)
        .cloned()
        .expect("the scene loads through the full registry");

    // The scene is of the format v3: it carries a body of water, which the
    // older formats do not know.
    assert_eq!(scene.version, 3);

    assert!(
        scene
            .entities
            .iter()
            .any(|entity| entity.name.as_deref() == Some("camera")),
        "the camera is in the scene"
    );
    let water = scene
        .entities
        .iter()
        .find(|entity| entity.name.as_deref() == Some("pond"))
        .and_then(|entity| entity.water_body.as_ref())
        .expect("the pond is a body of water");
    assert_eq!(water.tile_material, Some(2), "the water tiles are the pond");

    let fisher = scene
        .entities
        .iter()
        .find(|entity| entity.name.as_deref() == Some("fisher"))
        .expect("the fisher is in the scene");
    assert!(
        fisher.sprite.is_some(),
        "F1 stands in for the meshes with a sprite"
    );

    // The scene names its assets by their paths, and a path has one id on
    // every machine (docs/architecture.md 11.1).
    let tileset_handle = server.load::<TilesetAsset>(Path::new("tilesets/pond.ron"));
    assert!(
        server.get(&tileset_handle).is_some(),
        "the tileset loads through the registry"
    );
    let sheet_handle = server.load::<SheetAsset>(Path::new("sprites/fisher.ron"));
    assert!(
        server.get(&sheet_handle).is_some(),
        "the sprite sheet loads through the registry"
    );
    let atlas_handle = server.load::<AtlasAsset>(Path::new("fonts/bake/6x12/glyphs_regular.ron"));
    assert!(
        server.get(&atlas_handle).is_some(),
        "the font bake is there"
    );
}

#[test]
fn the_camera_is_the_arpg_pitch_of_the_plan() {
    // ADR 0009, D2: yaw 0 for F1–F5, and the pitch of the fisch plan is 52
    // degrees. The scale convention is `PIXELS_PER_UNIT`: the mockup's
    // ppu of 50 at a 3x6 cell, at the engine's 6x12 cell, is 100.
    let projection = fisch_projection();
    assert_eq!(projection.pixels_per_unit, 100.0);
    assert!((projection.k_depth - 0.788).abs() < 1.0e-3);
    assert!((projection.k_height - 0.616).abs() < 1.0e-3);
    assert!((projection.depth_a - 0.616).abs() < 1.0e-3);
    assert!((projection.depth_b + 0.788).abs() < 1.0e-3);

    // The art rule of docs/new-plan.md 7: a model stands at least six cell
    // rows tall. At this scale that is a model of about 1.17 units of
    // height, which is the number the fish of F3 is built to.
    let cell_px = UVec2::new(6, 12);
    let rows = |height: f32| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let cell_y = cell_px.y as f32;
        height * projection.k_height * projection.pixels_per_unit / cell_y
    };
    assert!((rows(1.17) - 6.0).abs() < 0.05, "a fish is six rows tall");

    // And the mockup's proportions: a fish two and a half units long is
    // about forty-one columns wide, which is what the mockup shows.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let columns = 2.5 * projection.pixels_per_unit / (cell_px.x as f32);
    assert!(
        (40.0..=43.0).contains(&columns),
        "a fish is {columns} columns wide"
    );
}

#[test]
fn every_screen_is_readable() {
    verify_all_screens_readability(&GraphicsSettings::default())
        .expect("every screen of fisch passes WCAG contrast");
}

#[test]
fn the_sim_starts_on_the_title_and_goes_to_the_dock() {
    let mut sim = FischSim::new(1);
    assert_eq!(sim.mode, FischMode::Title);

    let mut frame = gf_sim::input::ActionFrame::new();
    frame.pressed.push(fisch::actions::CONFIRM);
    sim.step(&frame);

    assert_eq!(sim.mode, FischMode::Dock);
}

/// The pond is drawn: the scene reaches the renderer, and the frame that
/// comes out of the pipeline has more than one colour in it. A world
/// without the fisher is a different picture, which is what says the
/// fisher stands on the dock.
///
/// A machine without a GPU skips the test, the way the device tests of the
/// renderer do.
#[test]
fn the_pond_is_drawn_on_the_gpu() {
    let Ok(context) = GpuContext::new(&GpuConfig::default()) else {
        return;
    };
    let mut server = server();
    server.poll();
    let projection = fisch_projection();
    let scene = scene(&mut server);
    let atlas = atlas(&mut server);
    let tileset = tileset(&mut server);
    let sheet = sheet(&mut server);

    let mut world = World::new();
    let mut allocator = SimIdAllocator::new();
    spawn_scene(&mut world, &scene, &mut allocator);

    // The scene reaches the renderer: the camera is the projection of the
    // game, and the pond has its tiles, its fisher and its lights.
    let reached = extract(
        &mut world,
        &ExtractCtx {
            projection,
            viewport_px: Some((320, 240)),
            alpha: 0.0,
        },
    );
    assert!(
        reached
            .camera
            .is_some_and(|camera| camera.projection == projection),
        "the camera of the scene is the projection of the game"
    );
    assert!(!reached.tile_layers.is_empty(), "the pond has its tiles");
    assert!(!reached.sprites.is_empty(), "the fisher is carried");
    assert!(!reached.lights.is_empty(), "the pond is lit");

    let size = UVec2::new(320, 240);
    let mut pipeline = WorldPipeline::new(&context).expect("the pipeline");
    pipeline.set_atlas(&context, &atlas);
    pipeline.set_materials(&context, &atlas, &materials(&mut server, &atlas));

    let mut tilesets = Tilesets::new();
    tilesets.insert(tileset_handle(), tileset);
    let mut sheets = Sheets::new();
    sheets.insert(sheet_handle(), sheet);
    pipeline.set_sheets(&context, &sheets);
    let mut texture_sets = TextureSets::new();
    let mut glyphize = GlyphizeSettings::default();
    let graphics = GraphicsSettings::default();

    let mut frame = |world: &mut World| {
        let render_world = extract(
            world,
            &ExtractCtx {
                projection,
                viewport_px: Some((size.x, size.y)),
                alpha: 0.0,
            },
        );
        let offscreen = Offscreen::new(context.device(), size);
        pipeline
            .render_to_view(
                &context,
                offscreen.view(),
                offscreen.format(),
                size,
                atlas.file.atlas.cell_px,
                &render_world,
                &mut tilesets,
                &mut sheets,
                &mut texture_sets,
                &mut glyphize,
                &graphics,
                PipelineViewMode::FinalPicture,
                None,
            )
            .expect("the frame is drawn");
        offscreen.read(&context).expect("the frame is read back")
    };

    let with_fisher = frame(&mut world);
    assert!(many_colours(&with_fisher), "the pond is drawn");

    let mut bare = World::new();
    let mut allocator = SimIdAllocator::new();
    spawn_scene(&mut bare, &scene, &mut allocator);
    let fisher = {
        let mut entities = bare.query::<(gf_world::ecs::Entity, &Name)>();
        entities
            .iter(&bare)
            .find(|(_, name)| name.0 == "fisher")
            .map(|(entity, _)| entity)
            .expect("the fisher is in the world")
    };
    bare.despawn(fisher);
    assert_ne!(
        with_fisher,
        frame(&mut bare),
        "the fisher stands on the dock and is drawn"
    );
}

/// Whether a frame holds more than a handful of colours.
fn many_colours(pixels: &[u8]) -> bool {
    let mut colours = std::collections::BTreeSet::new();
    for pixel in pixels.as_chunks::<4>().0 {
        colours.insert((pixel[0], pixel[1], pixel[2]));
    }
    colours.len() > 8
}

/// The scene of the project.
fn scene(server: &mut AssetServer) -> SceneFile {
    let handle = server.load::<SceneFile>(Path::new("scenes/pond.scene.ron"));
    server.get(&handle).cloned().expect("the scene loads")
}

/// The font bake of the project.
fn atlas(server: &mut AssetServer) -> AtlasAsset {
    let handle = server.load::<AtlasAsset>(Path::new("fonts/bake/6x12/glyphs_regular.ron"));
    server.get(&handle).cloned().expect("the atlas loads")
}

/// The tileset of the project.
fn tileset(server: &mut AssetServer) -> TilesetAsset {
    let handle = server.load::<TilesetAsset>(Path::new("tilesets/pond.ron"));
    server.get(&handle).cloned().expect("the tileset loads")
}

/// The sprite sheet of the project.
fn sheet(server: &mut AssetServer) -> SheetAsset {
    let handle = server.load::<SheetAsset>(Path::new("sprites/fisher.ron"));
    server.get(&handle).cloned().expect("the sheet loads")
}

/// The identity of the tileset, which is the id of its path.
fn tileset_handle() -> gf_assets::AssetId {
    gf_assets::AssetId::from_path("tilesets/pond.ron")
}

/// The identity of the sprite sheet, which is the id of its path.
fn sheet_handle() -> gf_assets::AssetId {
    gf_assets::AssetId::from_path("sprites/fisher.ron")
}

/// The glyph materials of the pond, loaded through the registry in the
/// order the tileset names them.
fn materials(
    server: &mut AssetServer,
    _atlas: &AtlasAsset,
) -> Vec<gf_cellgrid::material::GlyphMaterialAsset> {
    ["default", "bank", "water", "wood", "stone"]
        .iter()
        .map(|name| {
            let handle = server.load::<gf_cellgrid::material::GlyphMaterialAsset>(Path::new(
                &format!("materials/{name}.glyphmat.ron"),
            ));
            server
                .get(&handle)
                .cloned()
                .unwrap_or_else(|| panic!("{name} loads"))
        })
        .collect()
}

/// The scene's camera is a real component, so the editor and the play-in-
/// editor see it too.
#[test]
fn the_scene_camera_is_a_component() {
    let mut server = server();
    server.poll();
    let handle = server.load::<SceneFile>(Path::new("scenes/pond.scene.ron"));
    let scene = server.get(&handle).cloned().expect("the scene loads");
    let camera = scene
        .entities
        .iter()
        .find_map(|entity| entity.camera)
        .expect("the camera is in the scene");
    assert_eq!(camera.position.x, 384);
    assert_eq!(camera.snap, gf_world::CameraSnap::ToQuarter);
}
