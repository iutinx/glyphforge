//! The fisch plugin: the runtime that loads the pond and draws it.
//!
//! A game is a plugin (docs/architecture.md 5.1). The state of the renderer
//! lives in [`FischRuntime`], which the systems of the frame share, and
//! nothing of it reaches back into the simulation.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gf_app::{App, FrameStage, Plugin, SimStage};
use gf_assets::AssetServer;
use gf_assets::project::{ProjectFile, read_project};
use gf_cellgrid::atlas::{AtlasAsset, AtlasLoader};
use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::cell::CellFlags;
use gf_cellgrid::glyphize::GlyphizeSettings;
use gf_cellgrid::material::{GlyphMaterialAsset, GlyphMaterialLoader};
use gf_core::glam::{IVec2, UVec2};
use gf_gpu::config::GpuConfig;
use gf_gpu::surface::AcquireOutcome;
use gf_gpu::{GpuContext, GpuSurface};
use gf_input::ActiveDevice;
use gf_input::bindings::BindingsLoader;
use gf_input::{PromptTable, PromptTableLoader};
use gf_render::present_policy_for;
use gf_render::{
    ExtractCtx, PipelineViewMode, RenderWorld, SheetAsset, SheetLoader, Sheets, TextureSetLoader,
    TextureSets, TilesetAsset, TilesetLoader, Tilesets, UiOverlay, WorldPipeline, extract,
};
use gf_sim::ids::SimIdAllocator;
use gf_ui::{StringTable, StringTableLoader, Theme, ThemeLoader, UiEvent, UiState};
use gf_world::GraphicsSettings;
use gf_world::components::TickInput;
use gf_world::ecs::{Query, Res, ResMut, Stored};
use gf_world::settings::{GraphicsSettingsLoader, WaterSettings, WaterSettingsLoader};
use gf_world::{
    Camera25, Name, Projection25, SceneFile, SceneLoader, Sprite, Transform25, spawn_scene,
};

use crate::sim::{FischMode, FischSim};
use crate::ui::{MenuCursors, build_ui_tree, remember_cursor};

/// The cell size of the world layer, in logical points.
///
/// The runner doubles it on a high-DPI screen, which is how the picture
/// stays crisp (docs/architecture.md 8.7).
const WORLD_CELL: UVec2 = UVec2::new(6, 12);

/// How many pixels a unit of the world is, before the zoom and the DPI.
///
/// The scale convention of fisch, settled against the mockup
/// (`docs/fisch_ascii_preview.html`): the mockup rasterises at 3x6 a cell
/// with `ppu: 50`, and the engine's cell is 6x12 — exactly twice — so
/// `ppu = 100` puts a model where the mockup puts it. The art rule of
/// `docs/new-plan.md` 7 is that a model stands at least six cell rows tall,
/// and at this scale that is a model of about 1.17 units of height, which
/// is what the fish of F3 is built to.
pub const PIXELS_PER_UNIT: f32 = 100.0;

/// The projection of the game: the ARPG pitch of ADR 0009 at yaw 0.
#[must_use]
pub fn fisch_projection() -> Projection25 {
    let mut projection = Projection25::pitch_52();
    projection.pixels_per_unit = PIXELS_PER_UNIT;
    projection
}

/// The plugin of the game.
#[derive(Default)]
pub struct FischPlugin;

impl FischPlugin {
    /// A game with nothing loaded yet.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl Plugin for FischPlugin {
    fn name(&self) -> &'static str {
        "fisch"
    }

    fn build(&self, app: &mut App) {
        let mut assets = AssetServer::from_bundle_or_dirs(
            &AssetServer::default_archive_candidates(None),
            &dev_roots(),
        );
        register_loaders(&mut assets);
        app.set_assets(assets);

        // The scene of the project is spawned before the first frame, so
        // the world has its tiles, its lights and its camera from the
        // start (docs/architecture.md 13.10).
        let project = project_file();
        let scene_path = project
            .as_ref()
            .map_or("scenes/pond.scene.ron".to_owned(), |project| {
                project.startup_scene.clone()
            });
        let scene_handle = app.assets_mut().load::<SceneFile>(Path::new(&scene_path));
        if let Some(scene) = app.assets().get(&scene_handle).cloned() {
            let mut allocator = SimIdAllocator::new();
            spawn_scene(app.world_mut(), &scene, &mut allocator);
        }

        let runtime = Rc::new(RefCell::new(FischRuntime::new(
            GraphicsSettings::default(),
            project.as_ref(),
        )));
        app.insert_resource(Stored(FischSimResource {
            sim: FischSim::new(1),
        }));

        app.add_sim_system(SimStage::Update, step_fisch_sim);

        let first = Rc::clone(&runtime);
        app.add_frame_system(FrameStage::First, move |app| {
            first.borrow_mut().on_first(app);
        });
        let pre = Rc::clone(&runtime);
        app.add_frame_system(FrameStage::PreRender, move |app| {
            pre.borrow_mut().on_pre_render(app);
        });
        let extract = Rc::clone(&runtime);
        app.add_frame_system(FrameStage::Extract, move |app| {
            extract.borrow_mut().on_extract(app);
        });
        let render = Rc::clone(&runtime);
        app.add_frame_system(FrameStage::Render, move |app| {
            render.borrow_mut().on_render(app);
        });
    }
}

/// The simulation, stored in the world so the systems share it.
pub(crate) struct FischSimResource {
    pub(crate) sim: FischSim,
}

type SyncEntityItem<'a> = (
    &'a Name,
    Option<&'a mut Transform25>,
    Option<&'a mut Sprite>,
    Option<&'a mut Camera25>,
);

/// Advances the simulation and writes where the fisher is back into the
/// world, so the camera and the sprite follow it.
#[allow(clippy::needless_pass_by_value)]
fn step_fisch_sim(
    mut sim_res: ResMut<Stored<FischSimResource>>,
    tick_input: Res<TickInput>,
    mut entities: Query<SyncEntityItem<'_>>,
) {
    let res = &mut sim_res.0;
    res.sim.step(&tick_input.0.actions);

    let tick = res.sim.tick.as_u64();
    let walk_frame = u32::try_from((tick / 24) % 2).unwrap_or(0);

    for (name, transform, sprite, camera) in &mut entities {
        match name.0.as_str() {
            "fisher" => {
                if let Some(mut transform) = transform {
                    transform.position = res.sim.player_pos;
                }
                if let Some(mut sprite) = sprite {
                    sprite.frame = walk_frame;
                }
            }
            "camera" => {
                if let Some(mut camera) = camera {
                    camera.position = res.sim.player_pos;
                }
                if let Some(mut transform) = transform {
                    transform.position = res.sim.player_pos;
                }
            }
            _ => {}
        }
    }
}

struct Gpu {
    context: GpuContext,
    surface: GpuSurface<'static>,
    pipeline: WorldPipeline,
}

/// The state of the game, between frames.
pub(crate) struct FischRuntime {
    /// The cell size the project asks for, in logical points.
    world_cell: UVec2,
    gpu: Option<Gpu>,
    atlas: Option<AtlasAsset>,
    atlas_dirty: bool,
    tilesets: Tilesets,
    sheets: Sheets,
    texture_sets: TextureSets,
    materials: Vec<GlyphMaterialAsset>,
    strings: StringTable,
    prompts: PromptTable,
    theme: Theme,
    theme_high_contrast: Theme,
    projection: Projection25,
    glyphize: GlyphizeSettings,
    graphics: GraphicsSettings,
    menu_cursors: MenuCursors,
    ui_state: UiState,
    ui_buffer: Option<CellBuffer>,
    ui_cell_px: UVec2,
    ui_origin_px: IVec2,
    render_world: Option<RenderWorld>,
    quit_requested: bool,
}

impl FischRuntime {
    fn new(graphics: GraphicsSettings, project: Option<&ProjectFile>) -> Self {
        let ui_cell_px = project
            .as_ref()
            .map_or(graphics.ui_cell_px, |project| project.layers.ui_cell_px)
            .max(UVec2::new(1, 1));
        let world_cell = project
            .as_ref()
            .map_or(WORLD_CELL, |project| project.layers.world_cell_px)
            .max(UVec2::new(1, 1));
        Self {
            world_cell,
            gpu: None,
            atlas: None,
            atlas_dirty: false,
            tilesets: Tilesets::new(),
            sheets: Sheets::new(),
            texture_sets: TextureSets::new(),
            materials: Vec::new(),
            strings: StringTable::default(),
            prompts: PromptTable::default_builtin(),
            theme: Theme::default_builtin(),
            theme_high_contrast: Theme::high_contrast_builtin(),
            projection: fisch_projection(),
            glyphize: GlyphizeSettings::default(),
            menu_cursors: MenuCursors::default(),
            ui_state: UiState::default(),
            ui_buffer: None,
            ui_cell_px,
            ui_origin_px: IVec2::ZERO,
            render_world: None,
            quit_requested: false,
            graphics,
        }
    }

    /// Loads what the game needs, once the assets are there.
    fn on_first(&mut self, app: &mut App) {
        app.assets_mut().poll();
        let _ = app.assets_mut().drain_events();

        let atlas_handle = app
            .assets_mut()
            .load::<AtlasAsset>(Path::new("fonts/bake/6x12/glyphs_regular.ron"));
        if let Some(atlas) = app.assets().get(&atlas_handle).cloned() {
            self.ui_cell_px = atlas.file.atlas.cell_px;
            self.atlas = Some(atlas);
            self.atlas_dirty = true;
        }

        let tileset_handle = app
            .assets_mut()
            .load::<TilesetAsset>(Path::new("tilesets/pond.ron"));
        if let Some(tileset) = app.assets().get(&tileset_handle).cloned() {
            self.tilesets.insert(tileset_handle.id(), tileset);
        }

        let sheet_handle = app
            .assets_mut()
            .load::<SheetAsset>(Path::new("sprites/fisher.ron"));
        if let Some(sheet) = app.assets().get(&sheet_handle).cloned() {
            self.sheets.insert(sheet_handle.id(), sheet);
        }

        // The glyph materials, in the order the tiles of the tileset name
        // them: the material id of a tile is the place of the material in
        // this list (docs/architecture.md 9.4).
        for name in ["default", "bank", "water", "wood", "stone"] {
            let path = format!("materials/{name}.glyphmat.ron");
            let handle = app
                .assets_mut()
                .load::<GlyphMaterialAsset>(Path::new(&path));
            if let Some(material) = app.assets().get(&handle).cloned() {
                self.materials.push(material);
            }
        }

        let strings_handle = app
            .assets_mut()
            .load::<StringTable>(Path::new("strings/en.strings.ron"));
        if let Some(strings) = app.assets().get(&strings_handle).cloned() {
            self.ui_state.strings = strings.clone();
            self.strings = strings;
        }

        // The look of the water of the biome: a file, the way the graphics
        // settings are, so a biome is data and not code (ADR 0009).
        let water_handle = app
            .assets_mut()
            .load::<WaterSettings>(Path::new("water/pond.water.ron"));
        if let Some(water) = app.assets().get(&water_handle).cloned() {
            app.world_mut().insert_resource(water);
        }
    }

    /// Builds the UI tree of the frame, feeds it the input, and renders it
    /// into the protected buffer that the renderer composites.
    fn on_pre_render(&mut self, app: &mut App) {
        let win_size = app.window_state().size;
        let scale = app.window_state().scale_factor.max(1.0);
        let ui_cell = if scale >= 1.5 {
            self.ui_cell_px * 2
        } else {
            self.ui_cell_px
        };

        // The events of the frame, from the tree that was built last time.
        let events = self
            .ui_state
            .tree
            .handle_input(app.input(), &[], UVec2::ZERO, ui_cell);

        let cols = u16::try_from((win_size.0 / ui_cell.x).max(40)).unwrap_or(u16::MAX);
        let rows = u16::try_from((win_size.1 / ui_cell.y).max(16)).unwrap_or(u16::MAX);

        let quit = {
            let Some(mut resource) = app
                .world_mut()
                .get_resource_mut::<Stored<FischSimResource>>()
            else {
                return;
            };
            let sim = &mut resource.0.sim;
            for event in &events {
                match event {
                    UiEvent::MenuMoved {
                        tag: Some(tag),
                        index,
                        ..
                    } => remember_cursor(&mut self.menu_cursors, tag, *index),
                    UiEvent::MenuSelected {
                        tag: Some(tag),
                        index,
                        ..
                    } => {
                        remember_cursor(&mut self.menu_cursors, tag, *index);
                        self.on_menu_selected(sim, tag, *index);
                    }
                    _ => {}
                }
            }
            self.ui_state.tree = build_ui_tree(sim, &self.menu_cursors);
            self.render_ui_buffer(cols, rows);
            self.quit_requested
        };
        if quit {
            app.fail_stage(FrameStage::PreRender, "quit requested");
        }
    }

    /// Acts on a menu confirmation.
    fn on_menu_selected(&mut self, sim: &mut FischSim, tag: &str, index: usize) {
        match (tag, index) {
            ("title_menu", 0) => sim.mode = FischMode::Dock,
            ("title_menu" | "pause_menu", 1) => self.quit_requested = true,
            ("pause_menu", 0) => sim.mode = sim.pre_pause_mode,
            _ => {}
        }
    }

    /// Lays the UI tree out and draws it into the buffer of the frame.
    fn render_ui_buffer(&mut self, cols: u16, rows: u16) {
        let Some(atlas) = self.atlas.as_ref() else {
            return;
        };
        let theme = if self.graphics.high_contrast_ui {
            &self.theme_high_contrast
        } else {
            &self.theme
        };
        let device = ActiveDevice::default();
        let mut buffer = CellBuffer::new(u32::from(cols), u32::from(rows));
        self.ui_state
            .tree
            .layout(cols, rows, &self.strings, Some((&self.prompts, device)));
        self.ui_state.tree.render(
            &mut buffer,
            atlas.table(),
            theme,
            &self.strings,
            Some((&self.prompts, device)),
        );
        // The UI is protected, so the glow and the CRT never blur it.
        for y in 0..buffer.height() {
            for x in 0..buffer.width() {
                if let Some(cell) = buffer.get_mut(x, y)
                    && (cell.glyph != 0 || cell.bg != 0)
                {
                    cell.flags |= CellFlags::PROTECTED.bits();
                }
            }
        }
        self.ui_buffer = Some(buffer);
    }

    /// Copies what the renderer needs out of the world.
    #[allow(clippy::cast_possible_truncation)]
    fn on_extract(&mut self, app: &mut App) {
        let size = app.window_state().size;
        let scale = app.window_state().scale_factor.max(1.0);
        let mut projection = self.projection;
        projection.pixels_per_unit = (f64::from(projection.pixels_per_unit) * scale) as f32;
        let context = ExtractCtx {
            projection,
            viewport_px: (size.0 > 0 && size.1 > 0).then_some(size),
            alpha: app.clock().alpha(),
        };
        self.render_world = Some(extract(app.world_mut(), &context));
    }

    /// Draws the frame.
    ///
    /// The GPU is made when the window is there, and the assets are given
    /// to the renderer once. A failure here is logged and the next frame
    /// is tried: the engine fails soft (docs/architecture.md 1.4).
    fn on_render(&mut self, app: &mut App) {
        let Some(handle) = app.window_handle().cloned() else {
            return;
        };
        let size = app.window_state().size;
        if size.0 == 0 || size.1 == 0 {
            return;
        }

        if self.gpu.is_none() {
            let Ok(context) = GpuContext::new(&GpuConfig::default()) else {
                return;
            };
            let policy = present_policy_for(self.graphics.vsync);
            let Ok(surface) = GpuSurface::create(&context, handle, policy) else {
                return;
            };
            let Ok(pipeline) = WorldPipeline::new(&context) else {
                return;
            };
            self.gpu = Some(Gpu {
                context,
                surface,
                pipeline,
            });
        }

        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        if self.atlas_dirty
            && let Some(atlas) = self.atlas.as_ref()
        {
            gpu.pipeline.set_atlas(&gpu.context, atlas);
            gpu.pipeline
                .set_materials(&gpu.context, atlas, &self.materials);
            self.atlas_dirty = false;
        }
        gpu.pipeline.set_sheets(&gpu.context, &self.sheets);
        gpu.pipeline
            .set_texture_sets(&gpu.context, &self.texture_sets);
        if gpu.surface.size() != size {
            gpu.surface.resize(size.0, size.1);
        }

        let Some(render_world) = self.render_world.as_ref() else {
            return;
        };
        match gpu.surface.acquire() {
            Ok(AcquireOutcome::Ready | AcquireOutcome::Suboptimal) => {}
            Ok(AcquireOutcome::Skipped(_)) => return,
            Err(error) => {
                tracing::warn!(%error, "the surface could not be acquired");
                return;
            }
        }
        let Some(target) = gpu.surface.view() else {
            return;
        };

        let scale = app.window_state().scale_factor.max(1.0);
        let cell_px = if scale >= 1.5 {
            self.world_cell * 2
        } else {
            self.world_cell
        };
        let ui_overlay = self.ui_buffer.as_ref().map(|buffer| UiOverlay {
            buffer,
            cell_px: self.ui_cell_px,
            origin_px: self.ui_origin_px,
            atlas: self.atlas.as_ref(),
        });
        let (width, height) = gpu.surface.size();
        if let Err(error) = gpu.pipeline.render_to_view(
            &gpu.context,
            target,
            gpu.surface.format(),
            UVec2::new(width, height),
            cell_px,
            render_world,
            &mut self.tilesets,
            &mut self.sheets,
            &mut self.texture_sets,
            &mut self.glyphize,
            &self.graphics,
            PipelineViewMode::FinalPicture,
            ui_overlay,
        ) {
            tracing::error!(%error, "the frame could not be drawn");
        }
        gpu.surface.present();
    }
}

/// The project file, from the directory the game runs in or from beside
/// the executable.
#[must_use]
pub fn project_file() -> Option<ProjectFile> {
    for candidate in project_file_paths() {
        let Ok(bytes) = std::fs::read(&candidate) else {
            continue;
        };
        if let Ok(project) = read_project(&bytes, &candidate, false) {
            return Some(project);
        }
    }
    None
}

/// Where `project.ron` may be: the directory the game runs in, and beside
/// the executable (the bundle of a packaged game).
fn project_file_paths() -> Vec<PathBuf> {
    let mut paths = vec![PathBuf::from("project.ron")];
    if let Ok(executable) = std::env::current_exe()
        && let Some(directory) = executable.parent()
    {
        paths.push(directory.join("project.ron"));
        paths.push(directory.join("../Resources/project.ron"));
    }
    paths
}

/// Where the assets of the project are, in the look-up order: the
/// `assets` directory of the game, the `assets` directory of the engine
/// (the font bake and the engine's own materials live there), and the
/// directories a game run from the repository root is found through.
fn dev_roots() -> Vec<PathBuf> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    vec![
        manifest.join("assets"),
        manifest.join("../../assets"),
        PathBuf::from("games/fisch/assets"),
        PathBuf::from("assets"),
    ]
}

/// Registers the loaders of every asset kind fisch reads.
///
/// Public so the acceptance tests stand up the same registry the game runs
/// with: a registry of one loader would hide a dispatch problem.
pub fn register_loaders(server: &mut AssetServer) {
    server.add_loader(Box::new(AtlasLoader));
    server.add_loader(Box::new(BindingsLoader));
    server.add_loader(Box::new(TilesetLoader));
    server.add_loader(Box::new(SheetLoader));
    server.add_loader(Box::new(TextureSetLoader));
    server.add_loader(Box::new(GlyphMaterialLoader));
    server.add_loader(Box::new(ThemeLoader));
    server.add_loader(Box::new(StringTableLoader));
    server.add_loader(Box::new(PromptTableLoader));
    server.add_loader(Box::new(SceneLoader));
    server.add_loader(Box::new(GraphicsSettingsLoader));
    server.add_loader(Box::new(WaterSettingsLoader));
}
