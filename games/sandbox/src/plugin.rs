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
use gf_cellgrid::layer::{GridSizing, grid_dimensions, grid_origin};
use gf_core::glam::{IVec2, UVec2};
use gf_gpu::config::GpuConfig;
use gf_gpu::{AcquireOutcome, FrameTimer, GpuContext, GpuError, GpuSurface, PresentPolicy};
use gf_input::{Actions, Bindings, BindingsLoader};
use gf_render::{AtlasTexture, Layer, LayerUniforms, PresentPass, RenderError};
use gf_world::ecs::{ResMut, Stored};

use crate::demo::demo;
use crate::look::{Look, LookLoader};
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

/// The root of the repository, where the paths of the assets are
/// relative to.
///
/// The paths above are relative to the root, and the tool is run by
/// cargo, which knows where the sources are: so the paths work from
/// wherever the tool is run, and a test reads the same files the run
/// does.
fn repository_root() -> PathBuf {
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
}

impl SandboxPlugin {
    /// A plugin with what the command line asked for.
    #[must_use]
    pub fn new(
        gpu_config: GpuConfig,
        world: Option<UVec2>,
        present: PresentPolicy,
        window_picture: Option<PathBuf>,
    ) -> Self {
        Self {
            gpu_config,
            world,
            present,
            window_picture,
        }
    }
}

impl Plugin for SandboxPlugin {
    fn name(&self) -> &'static str {
        "sandbox"
    }

    fn build(&self, app: &mut App) {
        // The loaders of the three kinds of file the sandbox has. They
        // are all RON, and the loaders do not confuse each other: the
        // loader of a file that is not its own refuses it, and the next
        // one is tried.
        app.assets_mut().add_loader(Box::new(AtlasLoader));
        app.assets_mut().add_loader(Box::new(LookLoader));
        app.assets_mut().add_loader(Box::new(BindingsLoader));

        let state = Rc::new(RefCell::new(State::new(self)));

        // The atlas of the base cells, the colours and the bindings:
        // the data of the picture. The GPU side waits for the window.
        load_atlas(app, &mut state.borrow_mut(), WORLD_CELL);
        load_look(app, &mut state.borrow_mut());
        load_bindings(app, &mut state.borrow_mut());

        // The simulation: a counter of the ticks, which the reading of
        // the frame shows, so that the window proves the simulation
        // runs.
        app.insert_resource(Stored(TickCounter::default()));
        app.add_sim_system(gf_app::SimStage::Update, tick_count);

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

/// Everything the plugin owns.
struct State {
    /// The atlas of the glyphs, on the CPU.
    atlas: Option<AtlasAsset>,
    /// The handle of the atlas.
    atlas_handle: Option<Handle<AtlasAsset>>,
    /// Whether the atlas changed on disk, or is new: the GPU side has
    /// to be made again.
    atlas_dirty: bool,
    /// The colours of the picture.
    look: Look,
    /// The handle of the colours.
    look_handle: Option<Handle<Look>>,
    /// The handle of the bindings.
    bindings_handle: Option<Handle<Bindings>>,
    /// The names of the actions of the bindings, for the reading.
    action_names: Vec<String>,
    /// The GPU side, made when the window first has a handle.
    gpu: Option<Gpu>,
    /// The picture the `PreRender` stage built, for the Render stage.
    picture: Option<Picture>,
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
    cell_px: UVec2,
    /// How many frames have been presented.
    frame: u32,
    /// When the last report was made.
    last_report: Instant,
    /// How many frames were presented since the last report.
    frames_since_report: u32,
    /// How many frames a second the last report measured.
    fps: Option<f64>,
}

impl State {
    /// A state with what the plugin was asked for.
    fn new(plugin: &SandboxPlugin) -> Self {
        Self {
            atlas: None,
            atlas_handle: None,
            atlas_dirty: false,
            look: Look::default(),
            look_handle: None,
            bindings_handle: None,
            action_names: Vec::new(),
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
    /// The atlas of the glyphs, on the GPU.
    atlas_texture: Option<AtlasTexture>,
    /// The cells of the layer, on the GPU.
    layer: Option<Layer>,
    /// How many cells the layer has.
    grid: UVec2,
}

impl Gpu {
    /// Creates the context, the surface and the pass.
    ///
    /// The atlas texture and the layer wait for the atlas data, which
    /// the Render stage makes when it has both.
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
        // One measured part: the pass that draws the cells.
        let timer = FrameTimer::new(&context, 1);
        tracing::info!(gpu_timestamps = timer.is_gpu(), "the frame is measured");
        let pass = PresentPass::new(&context)?;
        Ok(Self {
            context,
            surface: Some(surface),
            timer,
            pass,
            atlas_texture: None,
            layer: None,
            grid: UVec2::ZERO,
        })
    }
}

/// The picture of one frame, built by the `PreRender` stage.
struct Picture {
    /// The cells of the picture.
    buffer: CellBuffer,
    /// The uniforms the layer is drawn with.
    uniforms: LayerUniforms,
    /// The whole of the world, which can be bigger than the window.
    world: UVec2,
    /// The part of the world the window shows.
    visible: UVec2,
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
fn refresh(app: &mut App, state: &Rc<RefCell<State>>) {
    app.assets_mut().poll();

    let mut look_changed = false;
    let mut bindings_changed = false;
    let mut atlas_changed = false;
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

    // The atlas follows the scale factor of the screen: a screen that
    // draws twice as many pixels needs the atlas of the bigger cells.
    let cell_px = cell_px_for(app.window_state().scale_factor);
    if cell_px != state.borrow().cell_px {
        load_atlas(app, &mut state.borrow_mut(), cell_px);
    }
}

/// Builds the picture of the frame.
///
/// This is the `PreRender` stage: the picture is the cells of the demo,
/// the uniforms the layer is drawn with, and the reading of the frame
/// at the top. The world is the whole buffer of cells; the visible
/// part is the top left corner of it, which is what the window shows.
fn build_picture(app: &mut App, state: &Rc<RefCell<State>>) {
    let window = *app.window_state();
    if window.width() == 0 || window.height() == 0 {
        // There is no window yet: the picture waits for one.
        return;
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
    let buffer = demo(
        atlas.table(),
        &state.look,
        world,
        visible,
        state.frame,
        &reading,
    );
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

/// Draws the picture into the window.
///
/// This is the Render stage. The GPU side is made the first time the
/// window has a handle, and the surface is made again when it is lost.
fn draw(app: &mut App, state: &Rc<RefCell<State>>) {
    let window = *app.window_state();
    // The state is a plain borrow of the guard, so that the fields of
    // it can be used at the same time: the GPU side of the state and
    // the data of it are separate parts, and one system uses both.
    let mut guard = state.borrow_mut();
    let state = &mut *guard;

    // The GPU side is made the first time the window has a handle. A
    // failure here is a failure of the stage: the app says so and
    // stops, which is what the playground did before it was a plugin.
    if state.gpu.is_none() {
        let Some(handle) = app.window_handle().cloned() else {
            return;
        };
        match Gpu::create(&state.gpu_config, handle, state.present) {
            Ok(gpu) => state.gpu = Some(gpu),
            Err(error) => {
                app.fail_stage(
                    FrameStage::Render,
                    format!("the GPU could not start: {error}"),
                );
                return;
            }
        }
    }
    let Some(gpu) = state.gpu.as_mut() else {
        return;
    };

    gpu.timer.begin();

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
        gpu.layer = None;
        state.atlas_dirty = false;
        tracing::info!(?state.cell_px, "the atlas is uploaded");
    }

    let Some(picture) = state.picture.take() else {
        return;
    };

    // The cells live in a buffer of their own, so the layer is made
    // again when the grid changes.
    let layer_made = gpu.layer.is_none() || gpu.grid != picture.world;
    if layer_made && let Err(error) = make_layer(gpu, state.cell_px, &picture) {
        tracing::error!(%error, "could not make the layer");
        return;
    }
    let Some(layer) = gpu.layer.as_ref() else {
        return;
    };
    layer.upload_cells(gpu.context.queue(), picture.buffer.as_bytes());
    layer.upload_uniforms(gpu.context.queue(), &picture.uniforms);

    // The draw.
    let Some(surface) = gpu.surface.as_mut() else {
        return;
    };
    let Some(view) = surface.view() else {
        return;
    };
    let format = surface.format();
    if let Err(error) = gpu
        .pass
        .draw_layer(&gpu.context, view, layer, format, Some(&gpu.timer))
    {
        tracing::error!(%error, "could not draw a frame");
        return;
    }

    // The picture of the window is taken when the layer was made, which
    // is when the window has a shape of its own: the picture then shows
    // the window as it is now, and not as it was.
    state.made = layer_made;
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
}
