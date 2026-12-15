//! The sandbox as a plugin.
//!
//! The playground used to run its own loop; it runs through the app
//! now, and everything it does happens in a stage of the frame
//! (docs/architecture.md 5.2):
//!
//! - **First** reads the events of the assets: the colours of the
//!   picture, the bindings and the atlas are loaded again when their
//!   files change (docs/architecture.md 11.6), and the atlas follows
//!   the scale factor of the screen.
//! - **`SimDriver`** is the app's own stage: it runs the ticks of the
//!   simulation. The sandbox has one system of the simulation, a
//!   counter of the ticks, so that the window shows that the
//!   simulation runs.
//! - **`PreRender`** builds the picture: the cells of it, the uniforms
//!   and the reading of the frame, which carries the tick and the
//!   actions the player holds.
//! - **Render** makes the GPU side when the window first has a handle,
//!   and draws the picture into it.
//! - **Present** takes the screenshot that was asked for, presents the
//!   frame and measures it.
//!
//! The GPU side is made when the window appears, because a surface
//! needs its handle. Everything before that works without one: a
//! headless run of the app builds the picture and ticks the simulation
//! and never opens a screen.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gf_app::{App, FrameStage, Plugin};
use gf_assets::{AssetEvent, Handle};
use gf_cellgrid::atlas::{AtlasAsset, AtlasLoader};
use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::glyphize::GlyphizeSettings;
use gf_cellgrid::layer::{GridSizing, grid_dimensions, grid_origin};
use gf_cellgrid::material::{GlyphMaterialAsset, GlyphMaterialLoader};
use gf_core::glam::{IVec2, UVec2};
use gf_gpu::config::GpuConfig;
use gf_gpu::{AcquireOutcome, FrameTimer, GpuContext, GpuError, GpuSurface, PresentPolicy};
use gf_input::{Actions, Bindings, BindingsLoader};
use gf_render::{
    AtlasTexture, CellFxParams, CellFxPass, CellFxRecordCtx, FreeGlyphPass, GBuffer, GBufferTarget,
    GlowPass, GlowRecordCtx, GlyphDescBuffer, GlyphizePass, GlyphizeRecordCtx, GlyphizeUniforms,
    Layer, LayerUniforms, LightingPass, LitTarget, MaterialRegistry, MaterialTable, ParticleSystem,
    PostFinalParams, PostFinalPass, PostFinalRecordCtx, PresentPass, RenderError, RenderWorld,
    SceneFrame, ScenePass, ScreenShake, SheetAsset, SheetLoader, SheetTexture, Sheets,
    TextureSetLoader, TextureSetTexture, TextureSets, TilesetAsset, TilesetLoader, Tilesets,
    ViewMode, ViewPass, WORLD_HDR_FORMAT, WorldCellBuffers, WorldColorTarget, build_scene,
};
use gf_world::GraphicsSettings;
use gf_world::components::{Light25, LightKind, Sprite, TickInput, Transform25};
use gf_world::ecs::{Query, Res, ResMut, Stored};
use gf_world::projection::Projection25;

use crate::demo::{demo, reading_only};
use crate::look::{Look, LookLoader};
use crate::scene;
use crate::write_png;

/// Where the baked atlases are, relative to the root of the repository.
pub(crate) const ATLAS_ROOT: &str = "assets/fonts/bake";

/// The file of the colours of the picture, relative to the root of the
/// repository.
///
/// Edit this file while the sandbox runs and the picture changes: that
/// is the hot reload of the milestone 2 (docs/architecture.md 11.6).
pub(crate) const LOOK_FILE: &str = "games/sandbox/assets/look.ron";

/// The file of the bindings, relative to the root of the repository.
///
/// Edit this file while the sandbox runs and the keys change too: the
/// file is watched, and the actions of it are installed again.
pub(crate) const BINDINGS_FILE: &str = "games/sandbox/assets/bindings.ron";

/// The context the sandbox plays in.
const GAMEPLAY: &str = "gameplay";

/// The size of the world cells, in logical pixels.
///
/// The cells are six by twelve logical pixels, so a screen that draws
/// twice as many pixels has cells that are twice as big, and the atlas
/// that goes with them.
pub(crate) const WORLD_CELL: UVec2 = UVec2::new(6, 12);

/// The projection the world is drawn with: the classic three-quarter
/// look, which is the look the engine is for.
///
/// The projection is a setting of the game, and the sandbox picks the
/// one the presets offer (docs/architecture.md 7.1).
const PROJECTION: Projection25 = Projection25::oblique();

/// The projection at the scale factor of the screen.
///
/// The projection is in pixels per unit, and the picture is in physical
/// pixels: a screen that draws twice as many of them draws a unit of the
/// world with twice as many, which is what the same world looks like on
/// the glass (docs/architecture.md 8.7).
fn projection_at(scale_factor: f64) -> Projection25 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let pixels_per_unit = PROJECTION.pixels_per_unit * scale_factor as f32;
    Projection25 {
        pixels_per_unit,
        ..PROJECTION
    }
}

/// How deep the depth view reads as white, in units of the world.
///
/// The world ahead of the camera of the demo reaches about forty units,
/// so a depth of this much is the brightest the view shows.
pub(crate) const DEPTH_VIEW_SCALE: f32 = 48.0;

/// How bright the lit world is before the view brings it down from HDR.
pub(crate) const LIT_EXPOSURE: f32 = 1.0;

/// What the window shows.
///
/// The picture of cells the sandbox has always drawn, or one of the
/// views of the world: the four targets of the G-buffer, and the lit
/// world. The key of the view (the `cycle_view` action of the bindings)
/// walks the six of them in this order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The picture of cells, as it has always been.
    #[default]
    Picture,
    /// The colour of the surfaces of the world, as it was authored.
    Albedo,
    /// The way the surfaces face, as the normal map they are stored as.
    Normal,
    /// How far away the surfaces are: near is dark, far is light.
    Depth,
    /// Which material the surfaces are: one colour per material.
    Material,
    /// The emissive glow source of the G-buffer.
    Emissive,
    /// The world lit, the way the lighting pass left it.
    Lit,
}

/// Which picture a view shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// One target of the G-buffer.
    Target(GBufferTarget),
    /// The lit world, which is not a target of the G-buffer.
    Lit,
}

impl Mode {
    /// The one that comes after this one, round the seven of them.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Picture => Self::Albedo,
            Self::Albedo => Self::Normal,
            Self::Normal => Self::Depth,
            Self::Depth => Self::Material,
            Self::Material => Self::Emissive,
            Self::Emissive => Self::Lit,
            Self::Lit => Self::Picture,
        }
    }

    /// The picture the mode shows, and the way the view shows it. The
    /// picture of cells is not a view of the world, and it has none.
    #[must_use]
    pub fn view(self) -> Option<(Source, ViewMode)> {
        match self {
            Self::Picture => None,
            Self::Albedo => Some((Source::Target(GBufferTarget::Albedo), ViewMode::Albedo)),
            Self::Normal => Some((Source::Target(GBufferTarget::Normal), ViewMode::Normal)),
            Self::Depth => Some((Source::Target(GBufferTarget::Depth), ViewMode::Depth)),
            Self::Material => Some((Source::Target(GBufferTarget::Material), ViewMode::Material)),
            Self::Emissive => Some((Source::Target(GBufferTarget::Emissive), ViewMode::Emissive)),
            Self::Lit => Some((Source::Lit, ViewMode::Lit)),
        }
    }

    /// A mode from the name the command line says, or nothing when the
    /// name is not one of the seven.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "picture" => Some(Self::Picture),
            "albedo" => Some(Self::Albedo),
            "normal" => Some(Self::Normal),
            "depth" => Some(Self::Depth),
            "material" => Some(Self::Material),
            "emissive" => Some(Self::Emissive),
            "lit" => Some(Self::Lit),
            _ => None,
        }
    }
}

/// The root of the repository, where the paths of the assets are
/// relative to.
///
/// The paths above are relative to the root, and the tool is run by
/// cargo, which knows where the sources are: so the paths work from
/// wherever the tool is run, and a test reads the same files the run
/// does.
pub(crate) fn repository_root() -> PathBuf {
    // The sandbox is two levels under the root: games/sandbox.
    let sandbox = Path::new(env!("CARGO_MANIFEST_DIR"));
    sandbox
        .parent()
        .and_then(Path::parent)
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// The file the atlas of a cell size is in.
pub(crate) fn atlas_path(cell_px: UVec2) -> PathBuf {
    repository_root()
        .join(ATLAS_ROOT)
        .join(format!("{}x{}", cell_px.x, cell_px.y))
        .join("glyphs_regular.ron")
}

/// The file the atlas of a cell size is watched in.
pub(crate) fn atlas_directory(cell_px: UVec2) -> PathBuf {
    atlas_path(cell_px)
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// The file of the colours of the picture.
pub(crate) fn look_path() -> PathBuf {
    repository_root().join(LOOK_FILE)
}

/// The file of the bindings.
pub(crate) fn bindings_path() -> PathBuf {
    repository_root().join(BINDINGS_FILE)
}

/// The size of the world cells, for a scale factor.
pub(crate) fn cell_px_for(scale_factor: f64) -> UVec2 {
    if scale_factor >= 1.5 {
        WORLD_CELL * 2
    } else {
        WORLD_CELL
    }
}

/// The plugin of the sandbox.
pub struct SandboxPlugin {
    /// How the GPU side is built.
    gpu_config: GpuConfig,
    /// The size of the world, when it is bigger than the window.
    world: Option<UVec2>,
    /// How the frames are presented.
    present: PresentPolicy,
    /// Where to write the picture of the window, when asked for.
    window_picture: Option<PathBuf>,
    /// What the window starts by showing.
    mode: Mode,
}

impl SandboxPlugin {
    /// A plugin with what the command line asked for.
    #[must_use]
    pub fn new(
        gpu_config: GpuConfig,
        world: Option<UVec2>,
        present: PresentPolicy,
        window_picture: Option<PathBuf>,
        mode: Mode,
    ) -> Self {
        Self {
            gpu_config,
            world,
            present,
            window_picture,
            mode,
        }
    }
    /// Builds the shared sandbox world, assets, simulation, and extract stages.
    fn build_shared(&self, app: &mut App) -> Rc<RefCell<State>> {
        // The loaders of the four kinds of file the sandbox has. They
        // are all RON, and the loaders do not confuse each other: the
        // loader of a file that is not its own refuses it, and the next
        // one is tried.
        app.assets_mut().add_loader(Box::new(AtlasLoader));
        app.assets_mut().add_loader(Box::new(LookLoader));
        app.assets_mut().add_loader(Box::new(BindingsLoader));
        app.assets_mut().add_loader(Box::new(TilesetLoader));
        app.assets_mut().add_loader(Box::new(SheetLoader));
        app.assets_mut().add_loader(Box::new(TextureSetLoader));
        app.assets_mut().add_loader(Box::new(GlyphMaterialLoader));
        app.assets_mut().add_loader(Box::new(gf_ui::ThemeLoader));
        app.assets_mut()
            .add_loader(Box::new(gf_ui::StringTableLoader));
        app.assets_mut().add_loader(Box::new(gf_ui::GlyphArtLoader));
        app.assets_mut()
            .add_loader(Box::new(gf_input::PromptTableLoader));

        let state = Rc::new(RefCell::new(State::new(self)));

        // The atlas of the base cells, the colours, the bindings and the
        // tileset: the data of the picture and of the world. The GPU
        // side waits for the window.
        load_atlas(app, &mut state.borrow_mut(), WORLD_CELL);
        load_look(app, &mut state.borrow_mut());
        load_bindings(app, &mut state.borrow_mut());
        load_materials(app, &mut state.borrow_mut());
        if let Some(tileset) = load_tileset(app, &mut state.borrow_mut()) {
            // The demo scene: a camera, and the layers of tiles that
            // name the tileset. It is spawned once, and it does not
            // move.
            scene::spawn(app, tileset);
        }
        if let Some(sheet) = load_sheet(app, &mut state.borrow_mut()) {
            // The wanderer stands on the grass, and he walks.
            scene::spawn_wanderer(app, sheet);
        }
        // The painted layer of the demo: a wall of rock behind the world,
        // whose colour, normal, depth and material come from the maps of
        // its texture set (docs/architecture.md 7.3).
        load_texture_sets(app, &mut state.borrow_mut());
        scene::spawn_painted_layer(app);

        // The simulation: a counter of the ticks, which the reading of
        // the frame shows, so that the window proves the simulation
        // runs.
        app.insert_resource(Stored(TickCounter::default()));
        app.add_sim_system(gf_app::SimStage::Update, tick_count);
        app.add_sim_system(gf_app::SimStage::Update, walk_light);
        app.add_sim_system(gf_app::SimStage::Update, walk_wanderer);

        // The stages of the frame. The state is shared by the systems
        // of the plugin: it is the plugin's own parts, not a resource
        // of the world.
        let refresh_state = Rc::clone(&state);
        app.add_frame_system(FrameStage::First, move |app| {
            refresh(app, &refresh_state);
        });
        let picture_state = Rc::clone(&state);
        app.add_frame_system(FrameStage::PreRender, move |app| {
            build_picture(app, &picture_state);
        });
        // The extract: the state of the simulation becomes the state of
        // the renderer (docs/architecture.md 8.10). It has sat empty
        // since milestone 2, and the scene pass is what fills it.
        let extract_state = Rc::clone(&state);
        app.add_frame_system(FrameStage::Extract, move |app| {
            run_extract(app, &extract_state);
        });

        state
    }

    /// Builds the sandbox simulation/extract stages for hosting inside `gf_editor`.
    #[cfg(feature = "editor")]
    pub(crate) fn build_editor(&self, app: &mut App) -> crate::editor_host::SandboxEditorHost {
        let state = self.build_shared(app);
        crate::editor_host::SandboxEditorHost::new(state)
    }
}

impl Plugin for SandboxPlugin {
    fn name(&self) -> &'static str {
        "sandbox"
    }

    fn build(&self, app: &mut App) {
        let state = self.build_shared(app);
        let draw_state = Rc::clone(&state);
        app.add_frame_system(FrameStage::Render, move |app| draw(app, &draw_state));
        let present_state = Rc::clone(&state);
        app.add_frame_system(FrameStage::Present, move |app| {
            present(app, &present_state);
        });
    }
}

/// The counter of the ticks of the simulation.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TickCounter(u64);

/// The system of the simulation: one tick is one more.
fn tick_count(mut counter: ResMut<Stored<TickCounter>>) {
    counter.0.0 += 1;
}

/// The system of the simulation that walks the lamp.
///
/// The lamp is a light of the scene, and where it stands is a pure
/// function of the tick of the simulation, so the picture is the same on
/// every machine (docs/architecture.md 6.2). The tick is the one the
/// `TickInput` resource carries, which is the same for every system of
/// the tick. Only the point lights walk: the ambient light has no place.
#[allow(clippy::needless_pass_by_value)]
fn walk_light(mut lamps: Query<(&mut Transform25, &Light25)>, tick: Res<TickInput>) {
    let tick = tick.0.tick.as_u64();
    for (mut transform, light) in &mut lamps {
        if light.kind == LightKind::Point {
            transform.position = scene::lamp_at(tick);
        }
    }
}

/// The system of the simulation that walks the wanderer.
///
/// The frame of the sprite is a pure function of the tick: the two
/// frames of the sheet, one with the feet apart and one with them
/// together, and a step every twenty ticks
/// (docs/architecture.md 6.2).
#[allow(clippy::needless_pass_by_value)]
fn walk_wanderer(mut sprites: Query<&mut Sprite>, tick: Res<TickInput>) {
    let step = tick.0.tick.as_u64() / 20;
    let frame = u32::try_from(step % 2).unwrap_or(0);
    for mut sprite in &mut sprites {
        sprite.frame = frame;
    }
}

/// Everything the plugin owns.
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct State {
    /// The atlas of the glyphs, on the CPU.
    pub(crate) atlas: Option<AtlasAsset>,
    /// The handle of the atlas.
    atlas_handle: Option<Handle<AtlasAsset>>,
    /// Whether the atlas changed on disk, or is new: the GPU side has
    /// to be made again.
    pub(crate) atlas_dirty: bool,
    /// The colours of the picture.
    look: Look,
    /// The handle of the colours.
    look_handle: Option<Handle<Look>>,
    /// The handle of the bindings.
    bindings_handle: Option<Handle<Bindings>>,
    /// The names of the actions of the bindings, for the reading.
    action_names: Vec<String>,
    /// The tileset of the map, by the identity of its asset.
    pub(crate) tilesets: Tilesets,
    /// The handle of the tileset, for the events of the assets.
    tileset_handle: Option<Handle<TilesetAsset>>,
    /// The sprite sheets, by the identity of their asset.
    pub(crate) sheets: Sheets,
    /// The handle of the sheet of the wanderer, for the events.
    sheet_handle: Option<Handle<SheetAsset>>,
    /// Whether the sheets changed on disk, or are new: the texture of
    /// them has to be made again.
    pub(crate) sheets_dirty: bool,
    /// The maps of the painted layers, by the identity of their asset.
    pub(crate) texture_sets: TextureSets,
    /// Whether the texture sets changed: the textures of them have to be
    /// made again.
    #[allow(dead_code)]
    pub(crate) texture_sets_dirty: bool,
    /// Handles to the demo glyph materials, in slot order.
    material_handles: Vec<Handle<GlyphMaterialAsset>>,
    /// Loaded glyph materials, in slot order.
    pub(crate) materials: Vec<GlyphMaterialAsset>,
    /// Whether the materials or atlas changed and the GPU table needs upload.
    pub(crate) materials_dirty: bool,
    /// The projection the world is drawn with.
    projection: Projection25,
    /// What the extract handed over, for the Render stage.
    pub(crate) render_world: Option<RenderWorld>,
    /// What the window shows.
    mode: Mode,
    /// The GPU side, made when the window first has a handle.
    gpu: Option<Gpu>,
    /// The picture the `PreRender` stage built, for the Render stage.
    pub(crate) picture: Option<Picture>,
    /// Whether the Render stage made a layer this frame: that is when
    /// the picture of the window is taken.
    made: bool,
    /// How the GPU side is built.
    gpu_config: GpuConfig,
    /// The size of the world, when it is bigger than the window.
    world: Option<UVec2>,
    /// How the frames are presented.
    present: PresentPolicy,
    /// Where to write the picture of the window, when asked for.
    window_picture: Option<PathBuf>,
    /// The size of the cells of the atlas that is loaded, in pixels.
    pub(crate) cell_px: UVec2,
    /// How many frames have been presented.
    frame: u32,
    /// When the last report was made.
    last_report: Instant,
    /// How many frames were presented since the last report.
    frames_since_report: u32,
    /// How many frames a second the last report measured.
    fps: Option<f64>,
    /// Pending wave toggle from input (`f`).
    wave_toggle_pending: bool,
    /// Pending screen shake impulse (`k`).
    shake_pending: bool,
    /// Pending palette toggle (`p`).
    palette_toggle_pending: bool,
    /// Interactive M6 Battle Menu + Dialog UI demo state.
    #[allow(clippy::struct_field_names)]
    ui_state: gf_ui::UiState,
    /// Modal dialog node ID inside `ui_state.tree`.
    ui_dialog_id: gf_ui::NodeId,
}

impl State {
    /// A state with what the plugin was asked for.
    fn new(plugin: &SandboxPlugin) -> Self {
        let (tree, ui_dialog_id) = crate::ui_demo::build_battle_demo_tree();
        let ui_state = gf_ui::UiState {
            tree,
            ..Default::default()
        };
        Self {
            atlas: None,
            atlas_handle: None,
            atlas_dirty: false,
            look: Look::default(),
            look_handle: None,
            bindings_handle: None,
            action_names: Vec::new(),
            tilesets: Tilesets::new(),
            tileset_handle: None,
            sheets: Sheets::new(),
            sheet_handle: None,
            sheets_dirty: false,
            texture_sets: TextureSets::new(),
            texture_sets_dirty: false,
            material_handles: Vec::new(),
            materials: Vec::new(),
            materials_dirty: false,
            projection: PROJECTION,
            render_world: None,
            mode: plugin.mode,
            gpu: None,
            picture: None,
            made: false,
            gpu_config: plugin.gpu_config.clone(),
            world: plugin.world,
            present: plugin.present,
            window_picture: plugin.window_picture.clone(),
            cell_px: WORLD_CELL,
            frame: 0,
            last_report: Instant::now(),
            frames_since_report: 0,
            fps: None,
            wave_toggle_pending: false,
            shake_pending: false,
            palette_toggle_pending: false,
            ui_state,
            ui_dialog_id,
        }
    }
}

/// The GPU side: what is made once the window exists.
struct Gpu {
    /// The context of the device.
    context: GpuContext,
    /// The surface of the window, recreated when it is lost.
    surface: Option<GpuSurface<'static>>,
    /// How the frame is measured.
    timer: FrameTimer,
    /// The pass that draws the cells.
    pass: PresentPass,
    /// The pass that draws the world into the G-buffer.
    scene: ScenePass,
    /// The pass that lights the G-buffer.
    lighting: LightingPass,
    /// The pass that shows one target of the G-buffer.
    view: ViewPass,
    /// The compute pass that turns the lit world into glyphs.
    glyphize: GlyphizePass,
    /// Cell-space compute effects (wave distortion / dissolve).
    cell_fx: CellFxPass,
    /// Offscreen HDR linear world target prior to glow and post-final.
    world_color: Option<WorldColorTarget>,
    /// Multi-level HDR bloom pass.
    glow: GlowPass,
    /// Instanced sub-cell free-glyph particles pass.
    free_glyphs: FreeGlyphPass,
    /// Fullscreen post-final composite (glow + optional CRT).
    post_final: PostFinalPass,
    /// Cosmetic particle simulator (render-side only).
    particles: ParticleSystem,
    /// Cosmetic screen shake controller (render-side only).
    shake: ScreenShake,
    /// Elapsed effect time in seconds.
    elapsed_secs: f32,
    /// Whether cell wave distortion is toggled on (`f`).
    wave_active: bool,
    /// Whether retro palette quantization is toggled on (`p`).
    palette_active: bool,
    /// Cached layer bound to `cells.world.fx` when `cell_fx` is active.
    world_fx_layer: Option<Layer>,
    /// The GPU material table.
    material_table: MaterialTable,
    /// Number of materials currently uploaded in `material_table`.
    material_count: u32,
    /// Baked glyph shape descriptors on the GPU.
    descriptors: Option<GlyphDescBuffer>,
    /// Ping-pong GPU-owned world cell buffers.
    world_cells: Option<WorldCellBuffers>,
    /// Present layers bound directly to `world_cells` (one per ping-pong slot).
    world_layers: Option<[Layer; 2]>,
    /// Grid dimensions of `world_layers`.
    world_grid: UVec2,
    /// The targets the scene pass draws into.
    gbuffer: Option<GBuffer>,
    /// The lit world, what the lighting pass leaves.
    lit: Option<LitTarget>,
    /// The sprite sheets on the GPU, one layer a sheet.
    sheets: SheetTexture,
    /// The maps of the painted layers on the GPU, one layer a set.
    texture_set_tex: TextureSetTexture,
    /// The atlas of the glyphs, on the GPU.
    atlas_texture: Option<AtlasTexture>,
    /// The cells of the layer, on the GPU.
    layer: Option<Layer>,
    /// How many cells the layer has.
    grid: UVec2,
}

impl Gpu {
    /// Creates the context, the surface and the passes.
    ///
    /// The atlas texture, the layer and the G-buffer wait for the data
    /// of theirs, which the Render stage makes when it has them.
    fn create(
        config: &GpuConfig,
        handle: gf_platform::window::NativeWindowHandle,
        present: PresentPolicy,
    ) -> anyhow::Result<Self> {
        let context = GpuContext::new(config)?;
        let surface = GpuSurface::create(&context, handle, present)?;
        tracing::info!(
            format = ?surface.format(),
            present_mode = ?surface.present_mode(),
            "surface ready"
        );
        // Four measured parts: scene, lighting, glyphize, and present.
        let timer = FrameTimer::new(&context, 4);
        tracing::info!(gpu_timestamps = timer.is_gpu(), "the frame is measured");
        let pass = PresentPass::new(&context)?;
        let scene = ScenePass::new(&context)?;
        let lighting = LightingPass::new(&context)?;
        let view = ViewPass::new(&context)?;
        let glyphize = GlyphizePass::new(&context)?;
        let cell_fx = CellFxPass::new(&context)?;
        let glow = GlowPass::new(&context)?;
        let free_glyphs = FreeGlyphPass::new(&context)?;
        let post_final = PostFinalPass::new(&context)?;
        let material_table = MaterialTable::new(context.device());
        // The sheets start empty: one layer of one transparent pixel,
        // which is what an empty store builds.
        let sheets = SheetTexture::new(context.device(), context.queue(), &Sheets::new());
        let texture_set_tex =
            TextureSetTexture::new(context.device(), context.queue(), &TextureSets::new());
        Ok(Self {
            context,
            surface: Some(surface),
            timer,
            pass,
            scene,
            lighting,
            view,
            glyphize,
            cell_fx,
            world_color: None,
            glow,
            free_glyphs,
            post_final,
            particles: ParticleSystem::default(),
            shake: ScreenShake::default(),
            elapsed_secs: 0.0,
            wave_active: false,
            palette_active: false,
            world_fx_layer: None,
            material_table,
            material_count: 1,
            descriptors: None,
            world_cells: None,
            world_layers: None,
            world_grid: UVec2::ZERO,
            gbuffer: None,
            lit: None,
            sheets,
            texture_set_tex,
            atlas_texture: None,
            layer: None,
            grid: UVec2::ZERO,
        })
    }
}

/// The picture of one frame, built by the `PreRender` stage.
pub(crate) struct Picture {
    /// The cells of the picture.
    pub(crate) buffer: CellBuffer,
    /// The uniforms the layer is drawn with.
    pub(crate) uniforms: LayerUniforms,
    /// The whole of the world, which can be bigger than the window.
    pub(crate) world: UVec2,
    /// The part of the world the window shows.
    pub(crate) visible: UVec2,
}

/// Reads the atlas of a cell size through the app's asset server.
///
/// The bake of the atlas is watched, so a change of it while the game
/// runs is noticed.
fn load_atlas(app: &mut App, state: &mut State, cell_px: UVec2) {
    if let Err(error) = app.assets_mut().watch(&atlas_directory(cell_px)) {
        tracing::error!(%error, ?cell_px, "the atlas cannot be watched");
        return;
    }
    let handle = app.assets_mut().load::<AtlasAsset>(&atlas_path(cell_px));
    let Some(atlas) = app.assets().get(&handle).cloned() else {
        tracing::error!(
            path = %atlas_path(cell_px).display(),
            ?cell_px,
            "the atlas was not loaded; no picture is built"
        );
        return;
    };
    tracing::info!(
        glyphs = atlas.file.atlas.glyph_count,
        ?cell_px,
        "the atlas is loaded"
    );
    state.atlas = Some(atlas);
    state.atlas_handle = Some(handle);
    state.atlas_dirty = true;
    state.cell_px = cell_px;
}

/// Reads the colours of the picture through the app's asset server.
///
/// The file of them is watched, so that the picture changes while the
/// game runs.
fn load_look(app: &mut App, state: &mut State) {
    let path = look_path();
    if let Err(error) = app
        .assets_mut()
        .watch(path.parent().unwrap_or(Path::new(".")))
    {
        tracing::error!(%error, "the colours cannot be watched");
    }
    let handle = app.assets_mut().load::<Look>(&path);
    if let Some(look) = app.assets().get(&handle).copied() {
        state.look = look;
    } else {
        tracing::warn!(path = %path.display(), "the colours were not loaded; the default ones are used");
    }
    state.look_handle = Some(handle);
}

/// Reads the bindings through the app's asset server, and installs
/// them: the actions of the file become the actions of the app, and
/// the context of the file is pushed on the stack of the app.
fn load_bindings(app: &mut App, state: &mut State) {
    let path = bindings_path();
    if let Err(error) = app
        .assets_mut()
        .watch(path.parent().unwrap_or(Path::new(".")))
    {
        tracing::error!(%error, "the bindings cannot be watched");
    }
    let handle = app.assets_mut().load::<Bindings>(&path);
    if let Some(bindings) = app.assets().get(&handle).cloned() {
        install_bindings(app, &bindings, state);
    } else {
        tracing::warn!(path = %path.display(), "the bindings were not loaded; no key does anything");
    }
    state.bindings_handle = Some(handle);
}

pub(crate) fn load_materials(app: &mut App, state: &mut State) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/materials");
    if let Err(error) = app.assets_mut().watch(&dir) {
        tracing::error!(%error, "the materials directory cannot be watched");
    }
    let names = [
        "default.glyphmat.ron",
        "grass.glyphmat.ron",
        "stone.glyphmat.ron",
        "water.glyphmat.ron",
        "earth.glyphmat.ron",
        "wall.glyphmat.ron",
        "wanderer.glyphmat.ron",
    ];
    state.material_handles.clear();
    state.materials.clear();
    for name in names {
        let path = dir.join(name);
        let handle = app.assets_mut().load::<GlyphMaterialAsset>(&path);
        if let Some(asset) = app.assets().get(&handle).cloned() {
            state.materials.push(asset);
        } else {
            tracing::warn!(path = %path.display(), "material failed to load; using default");
        }
        state.material_handles.push(handle);
    }
    state.materials_dirty = true;
}

/// Reads the tileset of the map through the asset server.
///
/// The file of it is watched, so that the map changes while the game
/// runs. The identity of the asset comes back, because that is what the
/// layers of the world name the tileset by.
fn load_tileset(app: &mut App, state: &mut State) -> Option<gf_core::ids::AssetId> {
    let path = scene::tileset_path();
    if let Err(error) = app
        .assets_mut()
        .watch(path.parent().unwrap_or(Path::new(".")))
    {
        tracing::error!(%error, "the tileset cannot be watched");
    }
    let handle = app.assets_mut().load::<TilesetAsset>(&path);
    let Some(tileset) = app.assets().get(&handle).cloned() else {
        tracing::warn!(
            path = %path.display(),
            "the tileset was not loaded; the world draws nothing"
        );
        state.tileset_handle = Some(handle);
        return None;
    };
    let id = handle.id();
    state.tilesets.insert(id, tileset);
    state.tileset_handle = Some(handle);
    tracing::info!(tiles = ?state.tilesets.get(id).map(|t| t.file.tiles.len()), "the tileset is loaded");
    Some(id)
}

/// Loads the texture sets of the painted layers, and puts them in the
/// store.
///
/// The store is the CPU side; the five array textures of the maps are
/// built by the Render stage, when the sets have changed.
fn load_texture_sets(app: &mut App, state: &mut State) {
    let path = scene::painted_path();
    if let Err(error) = app
        .assets_mut()
        .watch(path.parent().unwrap_or(Path::new(".")))
    {
        tracing::error!(%error, "the texture set cannot be watched");
    }
    let handle = app.assets_mut().load::<gf_render::TextureSetAsset>(&path);
    let Some(set) = app.assets().get(&handle).cloned() else {
        tracing::warn!(
            path = %path.display(),
            "the texture set was not loaded; the painted layer draws nothing"
        );
        return;
    };
    state.texture_sets.insert(handle.id(), set);
    state.texture_sets_dirty = true;
}

/// Loads the sprite sheet of the wanderer, and puts it in the store.
///
/// The store is the CPU side; the texture of it is built by the Render
/// stage, when the sheets have changed.
fn load_sheet(app: &mut App, state: &mut State) -> Option<gf_core::ids::AssetId> {
    let path = scene::sheet_path();
    if let Err(error) = app
        .assets_mut()
        .watch(path.parent().unwrap_or(Path::new(".")))
    {
        tracing::error!(%error, "the sprite sheet cannot be watched");
    }
    let handle = app.assets_mut().load::<SheetAsset>(&path);
    let Some(sheet) = app.assets().get(&handle).cloned() else {
        tracing::warn!(
            path = %path.display(),
            "the sprite sheet was not loaded; the wanderer is not there"
        );
        state.sheet_handle = Some(handle);
        return None;
    };
    let id = handle.id();
    state.sheets.insert(id, sheet);
    state.sheet_handle = Some(handle);
    state.sheets_dirty = true;
    tracing::info!(frames = ?state.sheets.get(id).map(|s| s.file.frames), "the sprite sheet is loaded");
    Some(id)
}

/// Puts a file of bindings into the app.
///
/// The app starts with an empty map of actions, because only a game
/// knows what its actions are. The map of the file is handed to the
/// app, and the context of the file is pushed on the stack, so that
/// the keys of the file do what the file says.
fn install_bindings(app: &mut App, bindings: &Bindings, state: &mut State) {
    app.set_input(Actions::new(bindings.action_map()));
    if let Some(context) = bindings.context(GAMEPLAY).cloned() {
        app.input_mut().push_context(context);
    }
    state.action_names = bindings.actions.iter().map(|a| a.name.clone()).collect();
}

/// Reads the events of the assets, and loads again what changed.
///
/// This is the First stage of the frame: the consumers of an asset
/// update at the start of it (docs/architecture.md 11.6), so that the
/// rest of the frame draws with what is there now.
#[allow(clippy::too_many_lines)]
fn refresh(app: &mut App, state: &Rc<RefCell<State>>) {
    app.assets_mut().poll();

    let mut look_changed = false;
    let mut bindings_changed = false;
    let mut atlas_changed = false;
    let mut tileset_changed = false;
    let mut sheet_changed = false;
    let mut materials_changed = false;
    {
        let state = state.borrow_mut();
        for event in app.assets_mut().drain_events() {
            match event {
                AssetEvent::Modified { id, .. } => {
                    // The event does not say which kind of asset
                    // changed, but the state knows the id of each
                    // handle.
                    if state.look_handle.as_ref().is_some_and(|h| h.id() == id) {
                        look_changed = true;
                    } else if state.bindings_handle.as_ref().is_some_and(|h| h.id() == id) {
                        bindings_changed = true;
                    } else if state.atlas_handle.as_ref().is_some_and(|h| h.id() == id) {
                        atlas_changed = true;
                    } else if state.tileset_handle.as_ref().is_some_and(|h| h.id() == id) {
                        tileset_changed = true;
                    } else if state.sheet_handle.as_ref().is_some_and(|h| h.id() == id) {
                        sheet_changed = true;
                    } else if state.material_handles.iter().any(|h| h.id() == id) {
                        materials_changed = true;
                    }
                }
                AssetEvent::Failed { path, message } => {
                    tracing::warn!(
                        path = %path.display(),
                        %message,
                        "the asset was not loaded again"
                    );
                }
                _ => {}
            }
        }
    }

    if look_changed {
        let mut state = state.borrow_mut();
        if let Some(handle) = state.look_handle.clone()
            && let Some(look) = app.assets().get::<Look>(&handle).copied()
        {
            tracing::info!("the colours of the picture were loaded again");
            state.look = look;
        }
    }
    if bindings_changed {
        let handle = state.borrow().bindings_handle.clone();
        if let Some(handle) = handle
            && let Some(bindings) = app.assets().get::<Bindings>(&handle).cloned()
        {
            tracing::info!("the bindings were loaded again");
            install_bindings(app, &bindings, &mut state.borrow_mut());
        }
    }
    if atlas_changed {
        let mut state = state.borrow_mut();
        if let Some(handle) = state.atlas_handle.clone()
            && let Some(atlas) = app.assets().get::<AtlasAsset>(&handle).cloned()
        {
            tracing::info!("the atlas was loaded again");
            state.atlas = Some(atlas);
            state.atlas_dirty = true;
        }
    }
    if tileset_changed {
        let mut state = state.borrow_mut();
        if let Some(handle) = state.tileset_handle.clone()
            && let Some(tileset) = app.assets().get::<TilesetAsset>(&handle).cloned()
        {
            tracing::info!("the tileset was loaded again");
            let id = handle.id();
            state.tilesets.insert(id, tileset);
        }
    }
    if sheet_changed {
        let mut state = state.borrow_mut();
        if let Some(handle) = state.sheet_handle.clone()
            && let Some(sheet) = app.assets().get::<SheetAsset>(&handle).cloned()
        {
            tracing::info!("the sprite sheet was loaded again");
            let id = handle.id();
            state.sheets.insert(id, sheet);
            state.sheets_dirty = true;
        }
    }
    if materials_changed {
        let mut state = state.borrow_mut();
        let handles = state.material_handles.clone();
        let mut updated = Vec::with_capacity(handles.len());
        for handle in handles {
            if let Some(mat) = app.assets().get::<GlyphMaterialAsset>(&handle).cloned() {
                updated.push(mat);
            }
        }
        if !updated.is_empty() {
            state.materials = updated;
            state.materials_dirty = true;
            tracing::info!("the glyph materials were loaded again");
        }
    }

    // The atlas follows the scale factor of the screen: a screen that
    // draws twice as many pixels needs the atlas of the bigger cells.
    let scale_factor = app.window_state().scale_factor;
    let cell_px = cell_px_for(scale_factor);
    if cell_px != state.borrow().cell_px {
        load_atlas(app, &mut state.borrow_mut(), cell_px);
    }
    // The world follows the scale factor too: the picture is in physical
    // pixels, so a screen that draws twice as many of them draws a unit
    // of the world with twice as many (docs/architecture.md 8.7).
    let projection = projection_at(scale_factor);
    if projection != state.borrow().projection {
        tracing::info!(?projection, "the world follows the screen");
        state.borrow_mut().projection = projection;
    }
}

/// Builds the picture of the frame.
///
/// This is the `PreRender` stage. What the picture is, the mode says:
/// the picture of cells the sandbox has always drawn, or, when the
/// window shows a target of the G-buffer, only the reading of the frame
/// at the top, with the rest of the cells transparent, so that the view
/// of the world shows through.
#[allow(clippy::too_many_lines)]
fn build_picture(app: &mut App, state: &Rc<RefCell<State>>) {
    let window = *app.window_state();
    if window.width() == 0 || window.height() == 0 {
        // There is no window yet: the picture waits for one.
        return;
    }

    // The key of the view: a press of it walks the six things the
    // window shows. The press is an edge of this frame, and it is gone
    // when the frame is over.
    let pressed = app
        .input()
        .map()
        .id_of("cycle_view")
        .is_some_and(|id| app.input().frame().pressed.contains(&id));
    if pressed {
        let mut guard = state.borrow_mut();
        guard.mode = guard.mode.next();
        tracing::info!(mode = ?guard.mode, "the view changes");
    }

    let glow_toggled;
    let crt_toggled;
    let reduce_motion_toggled;
    let wave_toggled;
    let shake_triggered;
    let palette_toggled;
    let ui_demo_toggled;
    let high_contrast_toggled;
    {
        let action_pressed = |name: &str| -> bool {
            app.input()
                .map()
                .id_of(name)
                .is_some_and(|id| app.input().frame().pressed.contains(&id))
        };
        glow_toggled = action_pressed("toggle_glow");
        crt_toggled = action_pressed("toggle_crt");
        reduce_motion_toggled = action_pressed("toggle_reduce_motion");
        wave_toggled = action_pressed("toggle_wave");
        shake_triggered = action_pressed("trigger_shake");
        palette_toggled = action_pressed("toggle_palette");
        ui_demo_toggled = action_pressed("toggle_ui_demo");
        high_contrast_toggled = action_pressed("toggle_high_contrast");
    }
    if glow_toggled {
        let mut s = app
            .world_mut()
            .get_resource_or_insert_with(GraphicsSettings::default);
        s.glow_strength = if s.glow_strength < 0.1 {
            0.6
        } else if s.glow_strength < 1.0 {
            1.2
        } else {
            0.0
        };
        tracing::info!(glow_strength = s.glow_strength, "toggled glow");
    }
    if crt_toggled {
        let mut s = app
            .world_mut()
            .get_resource_or_insert_with(GraphicsSettings::default);
        s.crt = !s.crt;
        tracing::info!(crt = s.crt, "toggled CRT");
    }
    if reduce_motion_toggled {
        let mut s = app
            .world_mut()
            .get_resource_or_insert_with(GraphicsSettings::default);
        s.reduce_motion = !s.reduce_motion;
        tracing::info!(reduce_motion = s.reduce_motion, "toggled reduce_motion");
    }
    if high_contrast_toggled {
        let mut s = app
            .world_mut()
            .get_resource_or_insert_with(GraphicsSettings::default);
        s.high_contrast_ui = !s.high_contrast_ui;
        tracing::info!(
            high_contrast_ui = s.high_contrast_ui,
            "toggled high_contrast_ui"
        );
    }
    if ui_demo_toggled {
        let mut guard = state.borrow_mut();
        guard.ui_state.active = !guard.ui_state.active;
        tracing::info!(ui_active = guard.ui_state.active, "toggled UI demo");
    }
    if wave_toggled || shake_triggered || palette_toggled {
        let mut guard = state.borrow_mut();
        if wave_toggled {
            guard.wave_toggle_pending = !guard.wave_toggle_pending;
        }
        if shake_triggered {
            guard.shake_pending = true;
        }
        if palette_toggled {
            guard.palette_toggle_pending = !guard.palette_toggle_pending;
        }
    }

    let mut guard = state.borrow_mut();
    let state = &mut *guard;
    let Some(atlas) = state.atlas.as_ref() else {
        // The atlas is not there: no picture is built (fail soft,
        // docs/architecture.md 11.7). The error was logged when the
        // atlas was asked for.
        return;
    };

    let window_px = UVec2::new(window.width(), window.height());
    let visible = grid_dimensions(GridSizing::Fill, window_px, state.cell_px);
    let origin = grid_origin(window_px, state.cell_px, visible);
    // The world can be bigger than the window: the whole of it is
    // uploaded every frame, and the window shows the top left corner
    // of it. That is how a world of sixty-five thousand cells is
    // measured (docs/architecture.md 17).
    let world = match state.world {
        Some(requested) => UVec2::new(requested.x.max(visible.x), requested.y.max(visible.y)),
        None => visible,
    };

    let reading = reading(app.world(), app.input(), state);
    let mut buffer = if state.world.is_some() {
        demo(
            atlas.table(),
            &state.look,
            world,
            visible,
            state.frame,
            &reading,
        )
    } else {
        // The glyphized world or debug view sits behind the HUD reading;
        // empty cells let what is under them show through.
        reading_only(atlas.table(), &state.look, world, &reading)
    };
    if state.ui_state.active {
        let settings = app
            .world()
            .get_resource::<GraphicsSettings>()
            .cloned()
            .unwrap_or_default();
        state
            .ui_state
            .tree
            .tick_with_settings(1.0 / 60.0, &settings);
        let events = state
            .ui_state
            .tree
            .handle_input(app.input(), &[], origin, state.cell_px);
        let dialog_id = state.ui_dialog_id;
        crate::ui_demo::handle_demo_events(&mut state.ui_state, dialog_id, &events);
        state.ui_state.layout_and_render(
            &mut buffer,
            atlas.table(),
            &settings,
            app.input().active_device(),
        );
    }
    let uniforms = LayerUniforms::new(
        state.cell_px,
        world,
        IVec2::new(origin.x.cast_signed(), origin.y.cast_signed()),
        atlas.file.atlas.cols,
        atlas.file.atlas.cell_px,
    );

    state.picture = Some(Picture {
        buffer,
        uniforms,
        world,
        visible,
    });
}

/// Runs the extract: the state of the simulation becomes the state of
/// the renderer.
///
/// This is the `Extract` stage (docs/architecture.md 8.10). The extract
/// needs the projection the game draws with, how big the picture is,
/// and how far the frame is into the tick; it hands back plain owned
/// data that the Render stage draws with. A headless run extracts too:
/// there is no picture to cull against, so nothing is left out.
fn run_extract(app: &mut App, state: &Rc<RefCell<State>>) {
    let window = *app.window_state();
    let viewport =
        (window.width() != 0 && window.height() != 0).then_some((window.width(), window.height()));
    let ctx = gf_render::ExtractCtx {
        projection: state.borrow().projection,
        viewport_px: viewport,
        alpha: app.clock().alpha(),
    };
    let rendered = gf_render::extract(app.world_mut(), &ctx);
    state.borrow_mut().render_world = Some(rendered);
}

/// The reading of the frame: the time it took, the tick and the
/// actions the player holds, written into the cells themselves.
fn reading(world: &gf_world::ecs::World, input: &Actions, state: &State) -> String {
    let cpu = state
        .gpu
        .as_ref()
        .and_then(|gpu| gpu.timer.cpu_elapsed())
        .unwrap_or_default();
    let gpu = state
        .gpu
        .as_ref()
        .and_then(|gpu| gpu.timer.durations().first().copied())
        .unwrap_or_default();
    reading_text(
        world.resource::<Stored<TickCounter>>().0.0,
        &state.action_names,
        input,
        cpu,
        gpu,
        state.fps,
        state.frame,
    )
}

/// The text of the reading, from the parts of it.
fn reading_text(
    tick: u64,
    action_names: &[String],
    input: &Actions,
    cpu: Duration,
    gpu: Duration,
    fps: Option<f64>,
    frame: u32,
) -> String {
    let fps_text = fps.map_or_else(String::new, |fps| format!(" {fps:.0} fps"));
    let held = held_text(action_names, input);
    format!(
        "cpu {:.1} ms   gpu {:.1} ms  {fps_text}  tick {tick}  frame {frame}{held}",
        cpu.as_secs_f64() * 1000.0,
        gpu.as_secs_f64() * 1000.0,
    )
}

/// The actions the player holds, as the text of the reading.
fn held_text(action_names: &[String], input: &Actions) -> String {
    let held = action_names
        .iter()
        .filter(|name| input.is_held(name))
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("+");
    if held.is_empty() {
        String::new()
    } else {
        format!("  {held}")
    }
}

/// Makes the layer of the cells of the picture, when the grid changed, and
/// uploads the cells and the uniforms of it.
///
/// Returns whether the layer was made, which is when the picture of the
/// window is taken.
fn upload_cells(gpu: &mut Gpu, cell_px: UVec2, picture: &Picture) -> bool {
    let made = gpu.layer.is_none() || gpu.grid != picture.world;
    if made && let Err(error) = make_layer(gpu, cell_px, picture) {
        tracing::error!(%error, "could not make the layer");
        return false;
    }
    let Some(layer) = gpu.layer.as_ref() else {
        return false;
    };
    layer.upload_cells(gpu.context.queue(), picture.buffer.as_bytes());
    layer.upload_uniforms(gpu.context.queue(), &picture.uniforms);
    made
}

/// Draws the picture into the window.
///
/// This is the Render stage. The GPU side is made the first time the
/// window has a handle, and the surface is made again when it is lost.
#[allow(clippy::too_many_lines)]
fn draw(app: &mut App, state: &Rc<RefCell<State>>) {
    let window = *app.window_state();
    // The state is a plain borrow of the guard, so that the fields of
    // it can be used at the same time: the GPU side of the state and
    // the data of it are separate parts, and one system uses both.
    let mut guard = state.borrow_mut();
    let state = &mut *guard;

    // What the window shows this frame, and the extract of the world,
    // which the lighting reads its lights from.
    let window_px = UVec2::new(window.width(), window.height());
    let showing_world = state.mode.view().is_some();
    let rendered = if showing_world {
        state.render_world.take().unwrap_or_default()
    } else {
        RenderWorld::default()
    };

    ensure_gpu(app, state);
    let Some(gpu) = state.gpu.as_mut() else {
        return;
    };
    gpu.timer.begin();

    // The sheets that changed on disk, or are new, are uploaded again,
    // and the instances of the picture are built with them.
    if state.sheets_dirty {
        gpu.sheets = SheetTexture::new(gpu.context.device(), gpu.context.queue(), &state.sheets);
        gpu.texture_set_tex = TextureSetTexture::new(
            gpu.context.device(),
            gpu.context.queue(),
            &state.texture_sets,
        );
        state.sheets_dirty = false;
        tracing::info!(
            sheets = state.sheets.len(),
            "the sprite sheets are uploaded"
        );
    }
    let frame = if showing_world {
        build_scene(
            &rendered,
            Some((window_px.x, window_px.y)),
            &mut state.tilesets,
            &mut state.sheets,
            Some(&gpu.sheets),
            &mut state.texture_sets,
        )
    } else {
        SceneFrame::default()
    };

    // The surface is made again when it was lost.
    if gpu.surface.is_none() {
        let handle = app.window_handle().cloned();
        let present = state.present;
        recreate_surface(gpu, handle.as_ref(), present);
        if gpu.surface.is_none() {
            return;
        }
    }

    // The surface first: a frame has to be held before anything can be
    // drawn into it.
    match acquire_frame(gpu, &window) {
        Frame::Ready => {}
        Frame::Skipped => return,
        Frame::Lost => {
            // The surface has to be built again from a fresh handle;
            // the next frame makes it.
            tracing::warn!("the surface was lost; it will be recreated");
            gpu.surface = None;
            return;
        }
    }

    // The atlas that changed on disk, or is new, is uploaded again, and
    // the layer is made again with it.
    if state.atlas_dirty
        && let Some(atlas) = state.atlas.as_ref()
    {
        gpu.atlas_texture = Some(AtlasTexture::new(
            gpu.context.device(),
            atlas.file.atlas.size_px,
            atlas.coverage(),
        ));
        gpu.descriptors = Some(GlyphDescBuffer::new(
            gpu.context.device(),
            gpu.context.queue(),
            &atlas.descriptors,
        ));
        gpu.layer = None;
        gpu.world_layers = None;
        gpu.world_fx_layer = None;
        state.atlas_dirty = false;
        state.materials_dirty = true;
        tracing::info!(?state.cell_px, "the atlas is uploaded");
    }

    if state.materials_dirty
        && let Some(atlas) = state.atlas.as_ref()
    {
        let fallback_glyph = atlas
            .table()
            .lookup_or_fallback('?')
            .map_or(0, |entry| entry.index);
        let mut reg = MaterialRegistry::new(fallback_glyph);
        for mat_asset in &state.materials {
            let (resolved, warnings) = mat_asset.resolve(atlas.table());
            for w in warnings {
                tracing::warn!(
                    material = %w.material_id,
                    field = w.field,
                    ch = %w.character,
                    "material character missing from atlas"
                );
            }
            reg.register(resolved);
        }
        gpu.material_table.upload(gpu.context.queue(), &mut reg);
        gpu.material_count = u32::try_from(reg.len()).unwrap_or(1);
        state.materials_dirty = false;
    }

    let Some(picture) = state.picture.take() else {
        return;
    };
    let layer_made = upload_cells(gpu, state.cell_px, &picture);

    // The draw.
    let outcome = if showing_world {
        let Some(format) = gpu.surface.as_ref().map(GpuSurface::format) else {
            return;
        };
        draw_world_view(gpu, &frame, &rendered, format, state.mode, window_px)
    } else if state.world.is_none() {
        let Some(format) = gpu.surface.as_ref().map(GpuSurface::format) else {
            return;
        };
        if state.wave_toggle_pending {
            gpu.wave_active = !gpu.wave_active;
            state.wave_toggle_pending = false;
            tracing::info!(wave = gpu.wave_active, "toggled cell wave");
        }
        if state.shake_pending {
            gpu.shake.add_trauma(0.8);
            state.shake_pending = false;
            tracing::info!("triggered screen shake");
        }
        if state.palette_toggle_pending {
            gpu.palette_active = !gpu.palette_active;
            state.palette_toggle_pending = false;
            tracing::info!(palette = gpu.palette_active, "toggled palette quantization");
        }
        draw_glyphized_world(
            gpu,
            &frame,
            &rendered,
            format,
            window_px,
            state.cell_px,
            &picture.uniforms,
        )
    } else {
        // `--world` benchmark mode: draw the CPU-uploaded cell buffer directly.
        let Some(surface) = gpu.surface.as_mut() else {
            return;
        };
        let Some(view) = surface.view() else {
            return;
        };
        let Some(layer) = gpu.layer.as_ref() else {
            return;
        };
        gpu.pass
            .draw_layer(
                &gpu.context,
                view,
                layer,
                surface.format(),
                Some(&gpu.timer),
            )
            .map_err(|error| format!("could not draw a frame: {error}"))
    };
    if let Err(message) = outcome {
        tracing::error!(message);
    }

    // The picture of the window is taken when the layer was made, which
    // is when the window has a shape of its own: the picture then shows
    // the window as it is now, and not as it was.
    state.made = layer_made;
}

/// Makes the GPU side the first time the window has a handle.
///
/// A failure here is a failure of the stage: the app says so and stops,
/// which is what the playground did before it was a plugin.
fn ensure_gpu(app: &mut App, state: &mut State) {
    if state.gpu.is_some() {
        return;
    }
    let Some(handle) = app.window_handle().cloned() else {
        return;
    };
    match Gpu::create(&state.gpu_config, handle, state.present) {
        Ok(gpu) => state.gpu = Some(gpu),
        Err(error) => app.fail_stage(
            FrameStage::Render,
            format!("the GPU could not start: {error}"),
        ),
    }
}

/// Draws the view of the world: the scene pass draws the extract into
/// the G-buffer, the lighting pass lights it, the view puts the target or
/// the lit world on the screen, and the reading of the frame sits over
/// it.
///
/// The G-buffer and the lit target are the size of the window, and they
/// are made again when the window changes.
fn draw_world_view(
    gpu: &mut Gpu,
    frame: &SceneFrame,
    render: &RenderWorld,
    format: wgpu::TextureFormat,
    mode: Mode,
    window_px: UVec2,
) -> Result<(), String> {
    let Some(surface) = gpu.surface.as_mut() else {
        return Ok(());
    };
    let Some(view) = surface.view() else {
        return Ok(());
    };
    let Some(layer) = gpu.layer.as_ref() else {
        return Ok(());
    };

    if gpu
        .gbuffer
        .as_ref()
        .is_none_or(|gbuffer| gbuffer.size() != window_px)
    {
        gpu.gbuffer = Some(GBuffer::new(gpu.context.device(), window_px));
    }
    let Some(gbuffer) = gpu.gbuffer.as_mut() else {
        return Ok(());
    };
    if gpu.lit.as_ref().is_none_or(|lit| lit.size() != window_px) {
        gpu.lit = Some(LitTarget::new(gpu.context.device(), window_px));
    }
    let Some(lit) = gpu.lit.as_mut() else {
        return Ok(());
    };
    let Some((source, way)) = mode.view() else {
        return Ok(());
    };

    if let Err(error) = gpu.scene.draw(
        &gpu.context,
        gbuffer,
        frame,
        &gpu.sheets,
        &gpu.texture_set_tex,
        Some(&gpu.timer),
        0,
    ) {
        return Err(format!("could not draw the scene: {error}"));
    }
    let camera = render.camera.unwrap_or_default();
    if let Err(error) = gpu.lighting.draw(
        &gpu.context,
        gbuffer,
        lit,
        &camera,
        &render.lights,
        Some(&gpu.timer),
        1,
    ) {
        return Err(format!("could not draw the lighting: {error}"));
    }
    let shown = match source {
        Source::Target(target) => gbuffer.view(target),
        Source::Lit => lit.view(),
    };
    if let Err(error) = gpu.view.draw(
        &gpu.context,
        view,
        shown,
        way,
        DEPTH_VIEW_SCALE,
        LIT_EXPOSURE,
        format,
    ) {
        return Err(format!("could not draw the view: {error}"));
    }
    if let Err(error) =
        gpu.pass
            .draw_layer_over(&gpu.context, view, layer, format, Some(&gpu.timer), 2)
    {
        return Err(format!("could not draw the reading over the view: {error}"));
    }
    Ok(())
}

/// Runs Scene -> Lighting -> Glyphize -> Present (GPU-owned world cells + HUD).
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::cast_precision_loss
)]
fn draw_glyphized_world(
    gpu: &mut Gpu,
    frame: &SceneFrame,
    render: &RenderWorld,
    format: wgpu::TextureFormat,
    window_px: UVec2,
    cell_px: UVec2,
    layer_uniforms: &LayerUniforms,
) -> Result<(), String> {
    let Some(surface) = gpu.surface.as_mut() else {
        return Ok(());
    };
    let Some(view) = surface.view() else {
        return Ok(());
    };
    let Some(hud_layer) = gpu.layer.as_ref() else {
        return Ok(());
    };
    let Some(atlas_tex) = gpu.atlas_texture.as_ref() else {
        return Ok(());
    };

    if gpu.gbuffer.as_ref().is_none_or(|g| g.size() != window_px) {
        gpu.gbuffer = Some(GBuffer::new(gpu.context.device(), window_px));
    }
    let Some(gbuffer) = gpu.gbuffer.as_mut() else {
        return Ok(());
    };
    if gpu.lit.as_ref().is_none_or(|l| l.size() != window_px) {
        gpu.lit = Some(LitTarget::new(gpu.context.device(), window_px));
    }
    let Some(lit) = gpu.lit.as_mut() else {
        return Ok(());
    };

    let cols = (window_px.x / cell_px.x.max(1)).max(1);
    let rows = (window_px.y / cell_px.y.max(1)).max(1);
    let grid = UVec2::new(cols, rows);
    let world_cells = gpu
        .world_cells
        .get_or_insert_with(|| WorldCellBuffers::new(gpu.context.device(), cols, rows));
    world_cells.resize(gpu.context.device(), cols, rows);

    if gpu.world_layers.is_none() || gpu.world_grid != grid {
        let l0 = gpu
            .pass
            .create_external_layer(atlas_tex, grid, world_cells.buffer_at(0), *layer_uniforms)
            .map_err(|e| format!("world layer 0: {e}"))?;
        let l1 = gpu
            .pass
            .create_external_layer(atlas_tex, grid, world_cells.buffer_at(1), *layer_uniforms)
            .map_err(|e| format!("world layer 1: {e}"))?;
        gpu.world_layers = Some([l0, l1]);
        gpu.world_grid = grid;
    }

    if let Err(error) = gpu.scene.draw(
        &gpu.context,
        gbuffer,
        frame,
        &gpu.sheets,
        &gpu.texture_set_tex,
        Some(&gpu.timer),
        0,
    ) {
        return Err(format!("could not draw the scene: {error}"));
    }
    let camera = render.camera.unwrap_or_default();
    if let Err(error) = gpu.lighting.draw(
        &gpu.context,
        gbuffer,
        lit,
        &camera,
        &render.lights,
        Some(&gpu.timer),
        1,
    ) {
        return Err(format!("could not draw the lighting: {error}"));
    }

    if gpu
        .world_color
        .as_ref()
        .is_none_or(|w| w.size() != window_px)
    {
        gpu.world_color = Some(WorldColorTarget::new(gpu.context.device(), window_px));
    }

    let dt_secs = 1.0_f32 / 60.0;
    gpu.elapsed_secs += dt_secs * render.settings.effective_motion_intensity();
    gpu.particles.step(dt_secs, &render.settings);
    if gpu.particles.len() < 24 && render.settings.effective_motion_intensity() > 1e-4 {
        gpu.particles.spawn_burst(
            gf_core::glam::Vec2::new(window_px.x as f32 * 0.5, window_px.y as f32 * 0.55),
            gf_core::glam::Vec2::new(cell_px.x as f32, cell_px.y as f32),
            &[1, 2, 3],
            gf_cellgrid::Rgba8::new(180, 240, 255, 220),
            0.8,
            2,
            &render.settings,
        );
    }
    let shake_offset = gpu.shake.step(dt_secs, &render.settings);

    let mut palette_colors = [gf_cellgrid::Rgba8::BLACK; 32];
    let palette_len = if gpu.palette_active {
        palette_colors[0] = gf_cellgrid::Rgba8::new(12, 16, 28, 255);
        palette_colors[1] = gf_cellgrid::Rgba8::new(40, 88, 128, 255);
        palette_colors[2] = gf_cellgrid::Rgba8::new(64, 160, 112, 255);
        palette_colors[3] = gf_cellgrid::Rgba8::new(196, 176, 120, 255);
        palette_colors[4] = gf_cellgrid::Rgba8::new(236, 240, 248, 255);
        5
    } else {
        0
    };

    let settings = GlyphizeSettings {
        sample_stride: if cell_px.x >= 12 { 3 } else { 1 },
        reset_history: world_cells.needs_reset(),
        hysteresis: render.settings.hysteresis,
        time_secs: gpu.elapsed_secs,
        palette_colors,
        palette_len,
        ..GlyphizeSettings::default()
    };
    let uniforms = GlyphizeUniforms::from_settings(
        &settings,
        cols,
        rows,
        window_px.x,
        window_px.y,
        [cell_px.x, cell_px.y],
        gpu.material_count,
    );

    let mut encoder =
        gpu.context
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("glyphize_m5"),
            });
    gpu.glyphize.record(
        gpu.context.queue(),
        &mut encoder,
        &GlyphizeRecordCtx {
            lit_view: lit.view(),
            depth_view: gbuffer.view(GBufferTarget::Depth),
            material_view: gbuffer.view(GBufferTarget::Material),
            emissive_view: gbuffer.view(GBufferTarget::Emissive),
            material_table: gpu.material_table.buffer(),
            descriptors: gpu.descriptors.as_ref().map(GlyphDescBuffer::buffer),
            world_cells,
            uniforms,
        },
        Some((&gpu.timer, 2)),
    );

    let fx_params = CellFxParams {
        wave_amp_cells: if gpu.wave_active { 1.5 } else { 0.0 },
        ..CellFxParams::default()
    };
    let fx_active = CellFxPass::is_active(&fx_params, &render.settings);
    let _ = gpu.cell_fx.record_or_passthrough(
        gpu.context.queue(),
        &mut encoder,
        &CellFxRecordCtx {
            cells_in: world_cells.current(),
            grid,
            params: &fx_params,
            settings: &render.settings,
            time_secs: gpu.elapsed_secs,
            timer: None,
            part: 2,
        },
    );
    let active_cells_buf = if fx_active {
        gpu.cell_fx
            .output_buffer()
            .unwrap_or_else(|| world_cells.current())
    } else {
        world_cells.current()
    };
    if fx_active && gpu.world_fx_layer.is_none() {
        gpu.world_fx_layer = gpu
            .pass
            .create_external_layer(atlas_tex, grid, active_cells_buf, *layer_uniforms)
            .ok();
    }

    let world_layers = gpu.world_layers.as_ref().expect("world layers created");
    let world_layer = if fx_active {
        gpu.world_fx_layer
            .as_ref()
            .unwrap_or(&world_layers[world_cells.front_index()])
    } else {
        &world_layers[world_cells.front_index()]
    };
    let mut shaken_uniforms = *layer_uniforms;
    shaken_uniforms.origin_px[0] = shaken_uniforms.origin_px[0].saturating_add(shake_offset.x);
    shaken_uniforms.origin_px[1] = shaken_uniforms.origin_px[1].saturating_add(shake_offset.y);
    world_layer.upload_uniforms(gpu.context.queue(), &shaken_uniforms);

    let world_color = gpu.world_color.as_ref().expect("world_color created");
    let world_pipe = gpu
        .pass
        .pipeline(WORLD_HDR_FORMAT)
        .map_err(|e| format!("world_color pipeline: {e}"))?;
    world_layer.draw(world_pipe, &mut encoder, world_color.view(), None);

    let free_list = gpu.particles.to_free_glyphs();
    let atlas_cols = (atlas_tex.size().x / cell_px.x.max(1)).max(1);
    if let Err(error) = gpu.free_glyphs.record(
        gpu.context.queue(),
        &mut encoder,
        world_color.view(),
        WORLD_HDR_FORMAT,
        window_px,
        shake_offset,
        atlas_tex,
        atlas_cols,
        cell_px,
        &free_list,
        None,
        2,
    ) {
        return Err(format!("could not draw free glyphs: {error}"));
    }

    let glow_view = gpu.glow.record(
        gpu.context.queue(),
        &mut encoder,
        &GlowRecordCtx {
            cells: active_cells_buf,
            grid,
            cell_px,
            origin_px: IVec2::new(shaken_uniforms.origin_px[0], shaken_uniforms.origin_px[1]),
            world_color: world_color.view(),
            emissive: gbuffer.view(GBufferTarget::Emissive),
            full_size_px: window_px,
            settings: &render.settings,
            timer: None,
            part: 2,
        },
    );

    if let Err(error) = gpu.post_final.record(
        gpu.context.queue(),
        &mut encoder,
        &PostFinalRecordCtx {
            target: view,
            format,
            resolution_px: window_px,
            world_color: world_color.view(),
            glow: glow_view,
            depth: gbuffer.view(GBufferTarget::Depth),
            settings: &render.settings,
            params: &PostFinalParams::default(),
            time_secs: gpu.elapsed_secs,
            timer: Some(&gpu.timer),
            part: 3,
        },
    ) {
        return Err(format!("could not run post_final: {error}"));
    }

    // Protected UI/HUD layer drawn last directly onto the swapchain: immune to glow, CRT, and shake.
    let ui_pipe = gpu
        .pass
        .blended_pipeline(format)
        .map_err(|e| format!("ui pipeline: {e}"))?;
    hud_layer.draw_over(ui_pipe, &mut encoder, view, None);

    gpu.context.queue().submit([encoder.finish()]);
    world_cells.swap_history();
    Ok(())
}

/// What became of the attempt to hold a frame of the window.
enum Frame {
    /// A frame is held, and it can be drawn into.
    Ready,
    /// No frame this time, and the next one is worth trying.
    Skipped,
    /// The surface was lost, and has to be built again.
    Lost,
}

/// Holds a frame of the window, so that it can be drawn into.
fn acquire_frame(gpu: &mut Gpu, window: &gf_platform::window::WindowState) -> Frame {
    let Some(surface) = gpu.surface.as_mut() else {
        return Frame::Skipped;
    };
    if window.minimized {
        // A minimised window has no drawable, so nothing is drawn until
        // it comes back.
        surface.resize(0, 0);
        tracing::info!("the window has no drawable: no frame is drawn");
        return Frame::Skipped;
    }
    surface.resize(window.width(), window.height());
    match surface.acquire() {
        Ok(AcquireOutcome::Ready | AcquireOutcome::Suboptimal) => Frame::Ready,
        Ok(AcquireOutcome::Skipped(reason)) => {
            tracing::debug!(?reason, "frame skipped");
            Frame::Skipped
        }
        Err(GpuError::SurfaceLost) => Frame::Lost,
        Err(error) => {
            tracing::error!(%error, "could not acquire a frame");
            Frame::Skipped
        }
    }
}

/// Makes the surface again, from the handle of the window.
///
/// A failure here is logged, and the next frame tries again: the
/// surface of a window that is going away is not a reason to stop.
fn recreate_surface(
    gpu: &mut Gpu,
    handle: Option<&gf_platform::window::NativeWindowHandle>,
    present: PresentPolicy,
) {
    let Some(handle) = handle else {
        return;
    };
    match GpuSurface::create(&gpu.context, handle.clone(), present) {
        Ok(surface) => {
            tracing::info!(
                format = ?surface.format(),
                present_mode = ?surface.present_mode(),
                "surface recreated"
            );
            gpu.surface = Some(surface);
        }
        Err(error) => {
            tracing::error!(%error, "could not recreate the surface");
        }
    }
}

/// Makes the layer of the picture, with the atlas that is on the GPU.
fn make_layer(gpu: &mut Gpu, cell_px: UVec2, picture: &Picture) -> Result<(), RenderError> {
    let Some(texture) = gpu.atlas_texture.as_ref() else {
        return Err(RenderError::Atlas {
            message: "the atlas is not on the GPU".to_owned(),
        });
    };
    let layer = gpu.pass.create_layer(
        texture,
        picture.world,
        picture.buffer.as_bytes(),
        picture.uniforms,
    )?;
    gpu.layer = Some(layer);
    gpu.grid = picture.world;
    tracing::info!(
        ?picture.world,
        ?picture.visible,
        ?cell_px,
        "the layer is made"
    );
    Ok(())
}

/// Presents the frame, and measures it.
///
/// This is the Present stage.
fn present(app: &mut App, state: &Rc<RefCell<State>>) {
    let _ = app;
    let mut guard = state.borrow_mut();
    let state = &mut *guard;
    let Some(gpu) = state.gpu.as_mut() else {
        return;
    };

    // The picture of the window, when it is asked for. It is taken
    // before the present, because the frame is dropped by the present.
    if state.made {
        state.made = false;
        if let (Some(surface), Some(path)) = (gpu.surface.as_ref(), state.window_picture.clone()) {
            save_window(&gpu.context, surface, &path);
        }
    }

    if let Some(surface) = gpu.surface.as_mut() {
        surface.present();
    }

    // The timestamps of the frame are resolved by a command buffer of
    // their own, after the frame has been submitted.
    gpu.timer.finish_frame(&gpu.context);
    gpu.timer.poll(&gpu.context);

    state.frame += 1;
    state.frames_since_report += 1;

    if state.frame.is_multiple_of(60) {
        let cpu = gpu.timer.cpu_elapsed();
        let durations = gpu.timer.durations();
        // How many frames a second the window managed. With vsync on,
        // this is the rate of the screen; without it, the speed of the
        // machine.
        let elapsed = state.last_report.elapsed();
        state.last_report = Instant::now();
        let fps = f64::from(state.frames_since_report) / elapsed.as_secs_f64();
        state.frames_since_report = 0;
        state.fps = Some(fps);
        // The pass draws, so the GPU has work to measure now.
        tracing::info!(
            frames = state.frame,
            cells = gpu.grid.x.saturating_mul(gpu.grid.y),
            ?cpu,
            ?durations,
            fps = (fps * 10.0).round() / 10.0,
            "frames presented"
        );
    }
}

/// Saves the picture of the window.
///
/// The frame is copied out of the swap chain, which is how a screenshot
/// of the window is made (docs/architecture.md 8.10).
fn save_window(context: &GpuContext, surface: &GpuSurface<'_>, path: &Path) {
    let Some(texture) = surface.frame_texture() else {
        return;
    };
    let size = UVec2::new(surface.size().0, surface.size().1);
    let pixels = match gf_render::offscreen::read_texture(context, texture, size) {
        Ok(pixels) => pixels,
        Err(error) => {
            tracing::error!(%error, "the window could not be read");
            return;
        }
    };
    // The swap chain is in blue, green, red and alpha.
    let mut rgba = pixels;
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    if let Err(error) = write_png(path, size, &rgba) {
        tracing::error!(%error, "the picture could not be written");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_gpu::config::GpuBackend;

    /// A plugin of the sandbox, with nothing asked for.
    fn plugin() -> SandboxPlugin {
        SandboxPlugin::new(
            GpuConfig {
                backend: GpuBackend::Auto,
                ..GpuConfig::default()
            },
            None,
            PresentPolicy::default(),
            None,
            Mode::Albedo,
        )
    }

    #[test]
    fn the_sandbox_is_a_plugin_that_installs_its_parts() {
        let mut app = App::new();
        app.add_plugin(plugin());

        assert!(app.plugins().contains(&"sandbox".to_owned()));
        // The bindings of the file are the actions of the app now.
        assert_eq!(app.input().map().id_of("up"), Some(1));
        // The counter of the ticks is a resource of the world.
        assert_eq!(
            app.world().resource::<Stored<TickCounter>>().0,
            TickCounter(0)
        );
    }

    #[test]
    fn a_headless_run_ticks_the_simulation() {
        let mut app = App::new();
        app.add_plugin(plugin());

        app.run_headless(5).expect("the app runs");
        assert_eq!(
            app.world().resource::<Stored<TickCounter>>().0,
            TickCounter(5)
        );
    }

    #[test]
    fn the_shipped_bindings_have_the_context_of_the_gameplay() {
        let text = std::fs::read_to_string(bindings_path()).expect("the bindings are read");
        let bindings: Bindings = ron::from_str(&text).expect("the bindings are read");

        assert!(bindings.context(GAMEPLAY).is_some());
        assert!(bindings.actions.len() >= 4);
        assert!(bindings.contexts.iter().all(|c| !c.bindings.is_empty()));
        // The key of the view is one of the actions, because the window
        // walks the things it shows with it.
        assert!(bindings.actions.iter().any(|a| a.name == "cycle_view"));
    }

    #[test]
    fn the_shipped_tileset_has_the_tiles_the_scene_names() {
        use gf_render::TilesetFile;

        let text = std::fs::read_to_string(scene::tileset_path()).expect("the tileset is read");
        let file: TilesetFile = ron::from_str(&text).expect("the tileset is read");

        assert_eq!(file.version, 1);
        // The tiles are numbered from one, and the map of the scene uses
        // one to five.
        assert!(file.tiles.len() >= 5);
        let wall = file.tiles[5];
        assert_eq!(wall.material, 5, "the wall is a material of its own");
        assert_eq!(wall.height, 256, "the wall is a unit up");
    }

    #[test]
    fn the_demo_scene_is_a_camera_two_layers_and_two_lights() {
        use gf_world::camera::Camera25;
        use gf_world::components::{Light25, LightKind, TileLayer, Transform25};

        let mut app = App::new();
        app.add_plugin(plugin());

        let cameras = app
            .world_mut()
            .query::<&Camera25>()
            .iter(app.world())
            .count();
        assert_eq!(cameras, 1, "the scene has one camera");

        let lights = app
            .world_mut()
            .query::<(&Light25, &Transform25)>()
            .iter(app.world())
            .map(|(light, transform)| (light.kind, light.intensity, transform.position))
            .collect::<Vec<_>>();
        assert_eq!(lights.len(), 2, "the sky and the lamp");
        assert!(
            lights
                .iter()
                .any(|(kind, _, _)| *kind == LightKind::Ambient),
            "the light of the world"
        );
        let lamp = lights
            .iter()
            .find(|(kind, _, _)| *kind == LightKind::Point)
            .expect("the lamp is there");
        assert_eq!(lamp.2, scene::lamp_at(0), "the lamp starts at the walk");

        let layers = app
            .world_mut()
            .query::<&TileLayer>()
            .iter(app.world())
            .map(|layer| (layer.columns, layer.tiles.len(), layer.height))
            .collect::<Vec<_>>();
        assert_eq!(layers.len(), 2, "the ground and the platform");
        assert_eq!(
            layers[0],
            (
                scene::MAP.x,
                usize::try_from(u64::from(scene::MAP.x) * u64::from(scene::MAP.y)).unwrap_or(0),
                0
            ),
            "the ground is the whole map"
        );
        assert_eq!(
            layers[1].0,
            scene::PLATFORM.x,
            "the platform is its own size"
        );
    }

    #[test]
    fn the_wanderer_is_a_sprite_and_walks() {
        use gf_world::components::Sprite;

        let mut app = App::new();
        app.add_plugin(plugin());

        let sprite = |app: &mut App| {
            app.world_mut()
                .query::<&Sprite>()
                .iter(app.world())
                .map(|sprite| (sprite.sheet, sprite.frame))
                .next()
                .expect("the wanderer is there")
        };
        let (sheet, frame) = sprite(&mut app);
        assert!(!sheet.is_nil(), "the wanderer names a sheet");
        assert_eq!(frame, 0, "the walk starts at the first frame");

        // Twenty ticks are one step of the walk, and the sheet has two
        // frames: the wanderer has the other one after the first step.
        app.run_headless(21).expect("the app runs");
        let (walked_sheet, walked_frame) = sprite(&mut app);
        assert_eq!(walked_sheet, sheet, "the sheet does not change");
        assert_eq!(walked_frame, 1, "the wanderer walks");
    }

    #[test]
    fn the_shipped_sheet_has_the_frames_the_wanderer_walks() {
        // The sheet that ships is the one the scene names, and its frames
        // are the ones the walk goes through.
        let path = scene::sheet_path();
        let text = std::fs::read_to_string(&path).expect("the sheet is there");
        assert!(text.contains("frames: 2"), "the walk has two frames");
        let png = path.with_file_name("wanderer.png");
        assert!(png.is_file(), "the image of the sheet is there");
    }

    #[test]
    fn the_lamp_walks_one_step_a_tick() {
        use gf_world::components::{Light25, LightKind, Transform25};

        let mut app = App::new();
        app.add_plugin(plugin());
        // The first tick is the tick of zero, so two ticks leave the lamp
        // one step into the walk.
        app.run_headless(2).expect("the app runs");

        let lamp = app
            .world_mut()
            .query::<(&Light25, &Transform25)>()
            .iter(app.world())
            .find(|(light, _)| light.kind == LightKind::Point)
            .expect("the lamp is there")
            .1
            .position;
        assert_eq!(lamp, scene::lamp_at(1), "one tick is one step of the walk");
    }

    #[test]
    fn a_headless_run_extracts_the_world_without_a_picture() {
        let mut app = App::new();
        app.add_plugin(plugin());

        // The extract runs without a window, and nothing is culled: the
        // extract stage has sat empty since milestone 2, and this is
        // what fills it.
        app.run_headless(1).expect("the app runs");
    }

    #[test]
    fn the_reading_carries_the_tick_and_the_held_actions() {
        let mut map = gf_input::ActionMap::new();
        map.add(gf_input::Action::button("up"));
        map.add(gf_input::Action::button("down"));
        let input = Actions::new(map);

        let held = held_text(&["up".to_owned(), "down".to_owned()], &input);
        assert_eq!(held, "", "no key was pressed, so nothing is held");

        let text = reading_text(
            7,
            &[],
            &input,
            Duration::from_millis(2),
            Duration::ZERO,
            None,
            12,
        );
        assert_eq!(text, "cpu 2.0 ms   gpu 0.0 ms    tick 7  frame 12");
    }

    #[test]
    fn the_cells_of_a_screen_that_draws_twice_as_many_pixels_are_twice_as_big() {
        // The cells follow the scale factor of the screen, so that a cell
        // is the same size on the glass whatever the screen is.
        assert_eq!(cell_px_for(1.0), UVec2::new(6, 12));
        assert_eq!(cell_px_for(2.0), UVec2::new(12, 24));
        assert_eq!(cell_px_for(1.5), UVec2::new(12, 24));
        assert_eq!(cell_px_for(3.0), UVec2::new(12, 24));
    }

    #[test]
    fn the_world_is_drawn_in_the_physical_pixels_of_the_screen() {
        // The picture is in physical pixels, so a screen that draws twice
        // as many of them draws a unit of the world with twice as many:
        // the same world on the glass (docs/architecture.md 8.7).
        assert_eq!(projection_at(1.0).pixels_per_unit, 6.0);
        assert_eq!(projection_at(2.0).pixels_per_unit, 12.0);
        assert_eq!(projection_at(1.5).pixels_per_unit, 9.0);

        // The rest of the projection is the one the game picked.
        let at_two = projection_at(2.0);
        assert_eq!(at_two.k_depth, PROJECTION.k_depth);
        assert_eq!(at_two.k_height, PROJECTION.k_height);
        assert_eq!(at_two.depth_a, PROJECTION.depth_a);
        assert_eq!(at_two.depth_b, PROJECTION.depth_b);
    }

    #[test]
    fn demo_materials_load_and_resolve_cleanly() {
        let mut server = gf_assets::AssetServer::new().strict();
        server.add_loader(Box::new(AtlasLoader));
        server.add_loader(Box::new(GlyphMaterialLoader));

        let atlas_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/fonts/bake/6x12/glyphs_regular.ron");
        let atlas_handle = server.load::<AtlasAsset>(&atlas_path);
        let _ = server.drain_events();
        let table = server
            .get::<AtlasAsset>(&atlas_handle)
            .expect("default atlas loads")
            .table()
            .clone();

        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/materials");
        let names = [
            "default.glyphmat.ron",
            "grass.glyphmat.ron",
            "stone.glyphmat.ron",
            "water.glyphmat.ron",
            "earth.glyphmat.ron",
            "wall.glyphmat.ron",
            "wanderer.glyphmat.ron",
        ];
        for name in names {
            let path = dir.join(name);
            let handle = server.load::<GlyphMaterialAsset>(&path);
            let events = server.drain_events();
            let asset = server
                .get::<GlyphMaterialAsset>(&handle)
                .unwrap_or_else(|| panic!("{name} failed to load: {events:?}"));
            let (_resolved, warnings) = asset.resolve(&table);
            assert!(
                warnings.is_empty(),
                "{name} had missing glyphs in default atlas: {warnings:?}"
            );
        }
    }
}
