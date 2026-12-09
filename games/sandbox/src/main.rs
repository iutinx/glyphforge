//! Development playground. Every engine feature gets exercised here before
//! it is used by a real game.
//!
//! Milestone 1: opens a window through the platform layer, reports what the
//! platform tells it, and presents a frame through the GPU layer, so window
//! creation, resizing, DPI changes, input and the surface lifecycle can be
//! checked by hand.
//!
//! The frame is drawn by the present pass of the renderer: the cells of the
//! demo picture go to the GPU, the atlas of the baked glyphs is sampled by
//! the shader, and the reading of the frame is written into the cells
//! themselves.

mod demo;
mod look;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use gf_assets::{AssetEvent, AssetServer, Handle};
use gf_cellgrid::atlas::{AtlasAsset, AtlasLoader};
use gf_cellgrid::layer::{GridSizing, grid_dimensions, grid_origin};
use gf_cellgrid::snapshot::to_text;
use gf_core::glam::{IVec2, UVec2};
use gf_core::logging;
use gf_gpu::config::{GpuBackend, GpuConfig};
use gf_gpu::{AcquireOutcome, FrameTimer, GpuContext, GpuError, GpuSurface, PresentPolicy};
use gf_platform::config::{BackendPreference, PlatformConfig, USAGE};
use gf_platform::error::PlatformError;
use gf_platform::events::WindowEvent;
use gf_platform::fs::{PlatformFs, UserDirKind};
use gf_platform::platform::{Flow, Platform};
use gf_platform::window::{NativeWindowHandle, PlatformWindow, WindowState};
use gf_render::{AtlasTexture, Layer, PresentPass, RenderError};

use crate::demo::demo;
use crate::look::{Look, LookLoader};

/// Where the baked atlases are, relative to the root of the repository.
const ATLAS_ROOT: &str = "assets/fonts/bake";

/// The file of the colours of the picture, relative to the root of the
/// repository.
///
/// Edit this file while the sandbox runs and the picture changes: that
/// is the hot reload of the milestone 2 (docs/architecture.md 11.6).
const LOOK_FILE: &str = "games/sandbox/assets/look.ron";

/// The size of the world cells, in logical pixels.
///
/// The cells are six by twelve logical pixels, so a screen that draws
/// twice as many pixels has cells that are twice as big, and the atlas
/// that goes with them.
const WORLD_CELL: UVec2 = UVec2::new(6, 12);

/// The GPU side of the sandbox: a context, and the window's surface.
///
/// The surface is kept separately from the context because a lost surface has
/// to be recreated while the context lives on.
struct Renderer {
    context: GpuContext,
    surface: Option<GpuSurface<'static>>,
    /// How the frame is measured.
    timer: FrameTimer,
    /// How many frames have been presented.
    frame: u32,
    /// The pass that draws the cells.
    pass: PresentPass,
    /// The server of the assets, which finds the files and watches them.
    server: AssetServer,
    /// The handle of the atlas of the glyphs.
    atlas_handle: Handle<AtlasAsset>,
    /// The atlas of the glyphs, on the CPU.
    atlas: AtlasAsset,
    /// The colours of the picture.
    look: Look,
    /// The handle of the colours of the picture.
    look_handle: Handle<Look>,
    /// The atlas of the glyphs, on the GPU.
    atlas_texture: AtlasTexture,
    /// The cells of the layer, on the GPU.
    layer: Option<Layer>,
    /// How many cells the layer has.
    grid: UVec2,
    /// The size of the world, when it is bigger than the window.
    world: Option<UVec2>,
    /// How the frames are presented.
    present: PresentPolicy,
    /// The size of one cell, in pixels.
    cell_px: UVec2,
    /// Where to write the picture of the window, when asked for.
    window_picture: Option<PathBuf>,
    /// When the last report was made.
    last_report: Instant,
    /// How many frames were presented since the last report.
    frames_since_report: u32,
    /// How many frames a second the last report measured.
    fps: Option<f64>,
}

/// What went wrong while a frame was drawn.
#[derive(Debug, thiserror::Error)]
enum FrameError {
    /// The surface was lost, and has to be created again.
    #[error("the surface was lost")]
    SurfaceLost,
    /// The renderer failed.
    #[error(transparent)]
    Render(#[from] RenderError),
    /// The GPU layer failed.
    #[error(transparent)]
    Gpu(GpuError),
}

impl From<GpuError> for FrameError {
    fn from(error: GpuError) -> Self {
        match error {
            GpuError::SurfaceLost => Self::SurfaceLost,
            other => Self::Gpu(other),
        }
    }
}

impl Renderer {
    /// Creates the context, the surface and the pass.
    fn create(
        config: &GpuConfig,
        handle: NativeWindowHandle,
        state: WindowState,
        world: Option<UVec2>,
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

        let cell_px = cell_px_for(state.scale_factor);

        // The atlas is found by the asset layer, which watches the files
        // of it, so that a change to the bake is noticed while the game
        // runs.
        let mut server = AssetServer::new();
        server.add_loader(Box::new(AtlasLoader));
        server.add_loader(Box::new(LookLoader));
        server.watch(&atlas_directory(cell_px))?;
        server.watch(Path::new(LOOK_FILE).parent().unwrap_or(Path::new(".")))?;
        let atlas_handle = server.load::<AtlasAsset>(&atlas_path(cell_px));
        let atlas = server.get(&atlas_handle).cloned().ok_or_else(|| {
            anyhow::anyhow!(
                "the atlas of {} was not loaded",
                atlas_path(cell_px).display()
            )
        })?;
        let look_handle = server.load::<Look>(Path::new(LOOK_FILE));
        let look = server.get(&look_handle).copied().unwrap_or_default();
        let atlas_texture =
            AtlasTexture::new(context.device(), atlas.file.atlas.size_px, atlas.coverage());
        tracing::info!(
            glyphs = atlas.file.atlas.glyph_count,
            cell = ?cell_px,
            "the atlas is loaded"
        );

        Ok(Self {
            context,
            surface: Some(surface),
            timer,
            frame: 0,
            pass,
            server,
            atlas_handle,
            atlas,
            look,
            look_handle,
            atlas_texture,
            layer: None,
            grid: UVec2::ZERO,
            world,
            present,
            cell_px,
            window_picture: None,
            last_report: Instant::now(),
            frames_since_report: 0,
            fps: None,
        })
    }

    /// Recreates the surface after it was lost.
    fn recreate(&mut self, handle: NativeWindowHandle) -> Result<(), GpuError> {
        let surface = GpuSurface::create(&self.context, handle, self.present)?;
        tracing::info!(
            format = ?surface.format(),
            present_mode = ?surface.present_mode(),
            "surface recreated"
        );
        self.surface = Some(surface);
        Ok(())
    }

    /// Draws and presents one frame.
    fn draw(&mut self, state: WindowState) -> Result<(), FrameError> {
        self.timer.begin();

        // The surface first: a frame has to be held before anything can
        // be drawn into it.
        {
            let Some(surface) = self.surface.as_mut() else {
                return Ok(());
            };

            if state.minimized {
                // A minimised window has no drawable, so nothing is drawn until
                // it comes back.
                surface.resize(0, 0);
                tracing::info!("the window has no drawable: no frame is drawn");
                return Ok(());
            }
            surface.resize(state.width(), state.height());

            match surface.acquire() {
                Ok(AcquireOutcome::Ready | AcquireOutcome::Suboptimal) => {}
                Ok(AcquireOutcome::Skipped(reason)) => {
                    tracing::debug!(?reason, "frame skipped");
                    return Ok(());
                }
                Err(error) => return Err(error.into()),
            }
        }

        // The assets that changed on disk are loaded again.
        self.server.poll();
        self.refresh_look();
        self.refresh_atlas()?;

        // The cells of the world layer are six by twelve logical pixels,
        // so a screen that draws twice as many pixels has cells twice as
        // big, and the atlas that goes with them.
        let cell_px = cell_px_for(state.scale_factor);
        if cell_px != self.cell_px {
            self.load_atlas(cell_px)?;
        }

        let window = UVec2::new(state.width(), state.height());
        // The cells that fit in the window.
        let visible = grid_dimensions(GridSizing::Fill, window, cell_px);
        let origin = grid_origin(window, cell_px, visible);

        // The world can be bigger than the window: the whole of it is
        // uploaded every frame, and the window shows the top left corner
        // of it. That is how a world of sixty-five thousand cells is
        // measured (docs/architecture.md 17).
        let world = match self.world {
            Some(requested) => UVec2::new(requested.x.max(visible.x), requested.y.max(visible.y)),
            None => visible,
        };

        let uniforms = gf_render::LayerUniforms::new(
            cell_px,
            world,
            IVec2::new(origin.x.cast_signed(), origin.y.cast_signed()),
            self.atlas.file.atlas.cols,
            self.atlas.file.atlas.cell_px,
        );

        // The reading of the frame: the time the last frame took, written
        // into the cells themselves.
        let reading = self.reading();
        let picture = demo(
            self.atlas.table(),
            &self.look,
            world,
            visible,
            self.frame,
            &reading,
        );

        // The cells live in a buffer of their own, so the layer is made
        // again when the grid changes.
        let mut made = false;
        if self.layer.is_none() || self.grid != world {
            let layer =
                self.pass
                    .create_layer(&self.atlas_texture, world, picture.as_bytes(), uniforms)?;
            self.layer = Some(layer);
            self.grid = world;
            made = true;
            tracing::info!(?world, ?visible, ?cell_px, "the layer is made");
        }

        let layer = self.layer.as_ref().expect("the layer is there");
        layer.upload_cells(self.context.queue(), picture.as_bytes());
        layer.upload_uniforms(self.context.queue(), &uniforms);

        // The draw, and the present.
        {
            let Some(surface) = self.surface.as_mut() else {
                return Ok(());
            };
            let Some(view) = surface.view() else {
                return Ok(());
            };
            let format = surface.format();
            self.pass
                .draw_layer(&self.context, view, layer, format, Some(&self.timer))?;

            // The picture of the window, when it is asked for. It is
            // taken before the present, because the frame is dropped
            // by the present.
            //
            // It is written when the layer is made, which is when the
            // window has a shape of its own: the picture then shows the
            // window as it is now, and not as it was.
            if made && let Some(path) = self.window_picture.clone() {
                save_window(&self.context, surface, &path);
            }

            surface.present();
        }

        self.frame += 1;
        self.frames_since_report += 1;

        // The timestamps of the frame are resolved by a command buffer of
        // their own, after the frame has been submitted.
        self.timer.finish_frame(&self.context);
        self.timer.poll(&self.context);

        if self.frame.is_multiple_of(60) {
            let cpu = self.timer.cpu_elapsed();
            let gpu = self.timer.durations();
            // How many frames a second the window managed. With vsync on,
            // this is the rate of the screen; without it, the speed of the
            // machine.
            let elapsed = self.last_report.elapsed();
            self.last_report = Instant::now();
            let fps = f64::from(self.frames_since_report) / elapsed.as_secs_f64();
            self.frames_since_report = 0;
            self.fps = Some(fps);
            // The pass draws, so the GPU has work to measure now.
            tracing::info!(
                frames = self.frame,
                cells = world.x.saturating_mul(world.y),
                ?cpu,
                ?gpu,
                fps = (fps * 10.0).round() / 10.0,
                "frames presented"
            );
        }
        Ok(())
    }

    /// Reads the atlas of a cell size again.
    ///
    /// The atlas follows the scale factor of the screen: a screen that
    /// draws twice as many pixels needs the atlas of the bigger cells.
    fn load_atlas(&mut self, cell_px: UVec2) -> Result<(), RenderError> {
        let path = atlas_path(cell_px);
        self.server
            .watch(&atlas_directory(cell_px))
            .map_err(|error| RenderError::Atlas {
                message: format!("the atlas cannot be watched: {error}"),
            })?;
        let handle = self.server.load::<AtlasAsset>(&path);
        let Some(atlas) = self.server.get(&handle).cloned() else {
            return Err(RenderError::Atlas {
                message: format!("the atlas of {} was not loaded", path.display()),
            });
        };
        let atlas_texture = AtlasTexture::new(
            self.context.device(),
            atlas.file.atlas.size_px,
            atlas.coverage(),
        );
        tracing::info!(
            glyphs = atlas.file.atlas.glyph_count,
            ?cell_px,
            "the atlas is loaded"
        );
        self.atlas_handle = handle;
        self.atlas = atlas;
        self.atlas_texture = atlas_texture;
        self.cell_px = cell_px;
        // The layer is made again, with the cells of the new atlas.
        self.layer = None;
        Ok(())
    }

    /// Loads the colours of the picture again, when the file of them
    /// changed.
    ///
    /// This is the hot reload of the milestone: the file is watched, and
    /// the picture changes while the game runs.
    fn refresh_look(&mut self) {
        let events = self.server.drain_events();
        let mut changed = false;
        for event in events {
            match event {
                AssetEvent::Modified { .. } => changed = true,
                AssetEvent::Failed { path, message } => {
                    tracing::warn!(path = %path.display(), %message, "the asset was not loaded again");
                }
                _ => {}
            }
        }
        if !changed {
            return;
        }
        if let Some(look) = self.server.get::<Look>(&self.look_handle).copied() {
            tracing::info!("the colours of the picture were loaded again");
            self.look = look;
        }
    }

    /// Loads the atlas again, when the file of it changed.
    ///
    /// The asset layer watches the files of the atlas, so a bake that
    /// changes while the game runs is picked up here.
    fn refresh_atlas(&mut self) -> Result<(), RenderError> {
        let mut modified = false;
        for event in self.server.drain_events() {
            match event {
                AssetEvent::Modified { .. } => modified = true,
                AssetEvent::Failed { path, message } => {
                    // The server has already logged it; the atlas that is
                    // there stays.
                    tracing::warn!(path = %path.display(), %message, "the asset was not loaded again");
                }
                _ => {}
            }
        }
        if !modified {
            return Ok(());
        }

        let Some(atlas) = self.server.get(&self.atlas_handle).cloned() else {
            return Err(RenderError::Atlas {
                message: "the atlas is gone".to_owned(),
            });
        };
        let texture = AtlasTexture::new(
            self.context.device(),
            atlas.file.atlas.size_px,
            atlas.coverage(),
        );
        tracing::info!("the atlas was loaded again");
        self.atlas = atlas;
        self.atlas_texture = texture;
        // The layer is made again, with the cells of the new atlas.
        self.layer = None;
        Ok(())
    }

    /// The reading of the frame: the time the last frame took.
    fn reading(&self) -> String {
        let cpu = self.timer.cpu_elapsed().unwrap_or_default();
        let gpu = self.timer.durations().first().copied().unwrap_or_default();
        let fps = self
            .fps
            .map_or_else(String::new, |fps| format!(" {fps:.0} fps"));
        format!(
            "cpu {:.1} ms   gpu {:.1} ms  {fps}  frame {}",
            cpu.as_secs_f64() * 1000.0,
            gpu.as_secs_f64() * 1000.0,
            self.frame
        )
    }
}

fn main() -> ExitCode {
    logging::init("info");

    let options = match SandboxOptions::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };

    // The engine's first glyphs: the baked atlas, drawn on the CPU.
    print_demo();

    // The same picture, as the GPU draws it.
    if let Some(path) = &options.png
        && let Err(error) = write_picture(path, options.world)
    {
        tracing::error!(%error, "could not write the picture");
    }

    let config = match PlatformConfig::from_args(options.rest.clone()) {
        Ok(config) => config,
        Err(PlatformError::HelpRequested) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };

    // The platform records the GPU preferences; the GPU layer acts on them.
    let gpu_config = GpuConfig {
        backend: backend(config.backend),
        adapter_filter: config.adapter.clone(),
        // The playground is a development tool, so the driver's own checks
        // are worth having on.
        debug: false,
        ..GpuConfig::default()
    };

    let platform = match Platform::new(config) {
        Ok(platform) => platform,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };

    match run_window(platform, &gpu_config, &options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Runs the window until it is closed.
fn run_window(
    platform: Platform,
    gpu_config: &GpuConfig,
    options: &SandboxOptions,
) -> Result<(), PlatformError> {
    let mut renderer: Option<Renderer> = None;

    // Without vsync the window presents as fast as it can, which is how
    // the speed of the machine is measured: with vsync on, the rate of
    // the screen is what the frame rate reads.
    let present = if options.no_vsync {
        PresentPolicy::Immediate
    } else {
        PresentPolicy::default()
    };

    platform.run(|event, context| {
        match event {
            WindowEvent::Resized { width, height } => {
                tracing::info!(width, height, "window resized");
            }
            WindowEvent::ScaleFactorChanged { scale_factor } => {
                tracing::info!(scale_factor, "display scale factor changed");
            }
            WindowEvent::Focused { focused } => {
                tracing::info!(focused, "focus changed");
            }
            WindowEvent::Minimized => tracing::info!("window minimised"),
            WindowEvent::Restored => tracing::info!("window restored"),
            WindowEvent::Occluded => tracing::info!("window occluded"),
            WindowEvent::CloseRequested => {
                tracing::info!("close requested");
                return Flow::Exit;
            }
            WindowEvent::RedrawRequested | WindowEvent::CursorMoved { .. } => {}
        }

        for input in context.take_input_events() {
            tracing::debug!(?input, "input");
        }

        let state = *context.state();
        let handle = context.window().and_then(PlatformWindow::handle);

        // The window only exists once the platform has resumed, so the GPU
        // side is built on the first event that carries a handle.
        if renderer.is_none()
            && let Some(handle) = handle.clone()
        {
            match Renderer::create(gpu_config, handle, state, options.world, present) {
                Ok(mut created) => {
                    created.window_picture.clone_from(&options.window);
                    renderer = Some(created);
                }
                Err(error) => {
                    tracing::error!(%error, "could not start the GPU");
                    return Flow::Exit;
                }
            }
        }

        if let Some(renderer) = renderer.as_mut() {
            let result = renderer.draw(state);
            match result {
                Ok(()) => {}
                Err(FrameError::SurfaceLost) => {
                    // The surface has to be built again from a fresh handle.
                    tracing::warn!("the surface was lost; it will be recreated");
                    renderer.surface = None;
                }
                Err(error) => tracing::error!(%error, "could not draw a frame"),
            }
        }

        // A surface that was lost is rebuilt before the next frame.
        if let (Some(renderer), Some(handle)) = (renderer.as_mut(), handle)
            && renderer.surface.is_none()
            && let Err(error) = renderer.recreate(handle)
        {
            tracing::error!(%error, "could not recreate the surface");
        }

        // Ask for the next frame. A minimised window is left alone: there is
        // nothing to draw, and asking would spin the CPU for no reason.
        if !state.minimized {
            context.request_redraw();
        }

        Flow::Wait
    })
}

/// Prints the demo picture, as text.
///
/// This is the picture the window draws, written out as characters.
fn print_demo() {
    let Some(atlas) = load_atlas(WORLD_CELL) else {
        return;
    };
    let grid = UVec2::new(40, 9);
    let picture = demo(atlas.table(), &Look::default(), grid, grid, 0, "");
    println!("{}", to_text(&picture, atlas.table()));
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

/// Writes an image of pixels as a PNG.
fn write_png(path: &Path, size: UVec2, pixels: &[u8]) -> anyhow::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(file, size.x, size.y);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels)?;
    Ok(())
}

/// Writes the picture of the demo, as the GPU draws it.
///
/// The frame is rendered away from the window and read back, which is
/// the way the engine makes its screenshots (docs/architecture.md 8.10).
///
/// With a world, the whole of it is drawn at once, which is the worst
/// case of the present pass.
fn write_picture(path: &Path, world: Option<UVec2>) -> anyhow::Result<()> {
    let context = GpuContext::new(&GpuConfig::default())?;
    let mut pass = PresentPass::new(&context)?;
    let atlas = load_atlas(WORLD_CELL).ok_or_else(|| {
        anyhow::anyhow!(
            "the atlas of {} was not loaded",
            atlas_path(WORLD_CELL).display()
        )
    })?;
    let texture = AtlasTexture::new(context.device(), atlas.file.atlas.size_px, atlas.coverage());

    let grid = world.unwrap_or(UVec2::new(40, 9));
    let picture = demo(atlas.table(), &Look::default(), grid, grid, 0, "");
    let uniforms = gf_render::LayerUniforms::new(
        WORLD_CELL,
        grid,
        IVec2::ZERO,
        atlas.file.atlas.cols,
        atlas.file.atlas.cell_px,
    );
    let layer = pass.create_layer(&texture, grid, picture.as_bytes(), uniforms)?;

    let size = UVec2::new(
        grid.x.saturating_mul(WORLD_CELL.x),
        grid.y.saturating_mul(WORLD_CELL.y),
    );
    let offscreen = gf_render::Offscreen::new(context.device(), size);

    // The frame is measured, so that the time the pass takes is written
    // down with the picture. The reading of a frame is a few frames late,
    // so a few frames are drawn before there is a reading at all.
    let mut timer = FrameTimer::new(&context, 1);
    for _ in 0..8 {
        offscreen.draw(&context, &mut pass, &layer, Some(&timer))?;
        timer.finish_frame(&context);
        // The frames are paced, so that the measurement is of a frame
        // that had the GPU to itself.
        timer.wait(&context);
    }
    for _ in 0..10 {
        if !timer.durations().is_empty() {
            break;
        }
        timer.wait(&context);
    }
    let pixels = offscreen.render(&context, &mut pass, &layer, None)?;
    tracing::info!(
        cells = grid.x.saturating_mul(grid.y),
        pixels = size.x.saturating_mul(size.y),
        gpu = ?timer.durations(),
        "the picture is drawn"
    );

    write_png(path, size, &pixels)
}

/// The directory the atlas of a cell size is in.
fn atlas_directory(cell_px: UVec2) -> PathBuf {
    Path::new(ATLAS_ROOT).join(format!("{}x{}", cell_px.x, cell_px.y))
}

/// The file the atlas of a cell size is in.
fn atlas_path(cell_px: UVec2) -> PathBuf {
    atlas_directory(cell_px).join("glyphs_regular.ron")
}

/// Loads the atlas of a cell size, through the asset layer.
///
/// The server is thrown away afterwards: the atlas of the window is held
/// by the renderer, which watches the files of it.
fn load_atlas(cell_px: UVec2) -> Option<AtlasAsset> {
    let mut server = AssetServer::new();
    server.add_loader(Box::new(AtlasLoader));
    let handle = server.load::<AtlasAsset>(&atlas_path(cell_px));
    server.get(&handle).cloned()
}

/// The size of the world cells, for a scale factor.
fn cell_px_for(scale_factor: f64) -> UVec2 {
    if scale_factor >= 1.5 {
        WORLD_CELL * 2
    } else {
        WORLD_CELL
    }
}

/// Translates the platform's backend preference into the GPU layer's.
fn backend(preference: BackendPreference) -> GpuBackend {
    match preference {
        BackendPreference::Auto => GpuBackend::Auto,
        BackendPreference::Metal => GpuBackend::Metal,
        BackendPreference::Dx12 => GpuBackend::Dx12,
        BackendPreference::Vulkan => GpuBackend::Vulkan,
    }
}

/// The options of the sandbox itself, on top of the platform's.
struct SandboxOptions {
    /// Where to write the picture of the demo.
    png: Option<PathBuf>,
    /// Where to write the picture of the window.
    window: Option<PathBuf>,
    /// The size of the world, when it is bigger than the window.
    world: Option<UVec2>,
    /// Whether the frames are presented without waiting for the screen.
    no_vsync: bool,
    /// The arguments the platform gets.
    rest: Vec<String>,
}

impl SandboxOptions {
    /// Reads the arguments, keeping the ones the platform does not know.
    fn parse(args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut png = None;
        let mut window = None;
        let mut world = None;
        let mut no_vsync = false;
        let mut rest = Vec::new();
        let mut args = args.peekable();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--png" => {
                    let value = args.next().ok_or("--png needs a file")?;
                    png = Some(PathBuf::from(value));
                }
                "--png-window" => {
                    let value = args.next().ok_or("--png-window needs a file")?;
                    window = Some(PathBuf::from(value));
                }
                "--world" => {
                    let value = args.next().ok_or("--world needs a size, such as 256x256")?;
                    world = Some(parse_size(&value)?);
                }
                "--no-vsync" => no_vsync = true,
                other => rest.push(other.to_owned()),
            }
        }
        Ok(Self {
            png,
            window,
            world,
            no_vsync,
            rest,
        })
    }
}

/// Reads a size, such as "256x256".
fn parse_size(text: &str) -> Result<UVec2, String> {
    let (width, height) = text
        .split_once(['x', ','])
        .ok_or_else(|| format!("{text} is not a size, such as 256x256"))?;
    let width = width
        .parse::<u32>()
        .map_err(|_| format!("{text} is not a size, such as 256x256"))?;
    let height = height
        .parse::<u32>()
        .map_err(|_| format!("{text} is not a size, such as 256x256"))?;
    if width == 0 || height == 0 {
        return Err(format!("{text} is not a size, such as 256x256"));
    }
    Ok(UVec2::new(width, height))
}

/// Where the engine would keep its user data. Printed on request so the
/// platform's directory resolution can be checked by hand.
#[allow(dead_code)]
fn describe_user_dirs() {
    let platform_fs = gf_platform::fs::NativeFs::new("Glyphforge");
    for kind in [
        UserDirKind::Saves,
        UserDirKind::Config,
        UserDirKind::Logs,
        UserDirKind::Cache,
    ] {
        if let Some(path) = platform_fs.user_dir(kind) {
            println!("{kind:?}: {}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_read() {
        assert_eq!(parse_size("256x256"), Ok(UVec2::new(256, 256)));
        assert_eq!(parse_size("64,48"), Ok(UVec2::new(64, 48)));
    }

    #[test]
    fn a_size_that_is_not_a_size_is_rejected() {
        assert!(parse_size("wide").is_err());
        assert!(parse_size("0x10").is_err());
        assert!(parse_size("10x0").is_err());
        assert!(parse_size("10").is_err());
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
    fn the_options_of_the_sandbox_are_read() {
        let options = SandboxOptions::parse(
            ["--world", "256x256", "--no-vsync", "--exit-after", "3"]
                .into_iter()
                .map(ToString::to_string),
        )
        .expect("valid arguments");

        assert_eq!(options.world, Some(UVec2::new(256, 256)));
        assert!(options.no_vsync);
        assert_eq!(
            options.rest,
            vec!["--exit-after".to_string(), "3".to_string()]
        );
    }
}
