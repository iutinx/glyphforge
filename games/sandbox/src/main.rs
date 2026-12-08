//! Development playground. Every engine feature gets exercised here before
//! it is used by a real game.
//!
//! Milestone 1: opens a window through the platform layer, reports what the
//! platform tells it, and presents a frame through the GPU layer, so window
//! creation, resizing, DPI changes, input and the surface lifecycle can be
//! checked by hand.
//!
//! It also draws the demo picture with the baked atlas on the CPU, so the
//! path from the font to the pixels can be looked at.

mod atlas;
mod demo;

use std::path::PathBuf;
use std::process::ExitCode;

use gf_cellgrid::raster::rasterize;
use gf_cellgrid::snapshot::to_text;
use gf_core::logging;
use gf_gpu::config::{GpuBackend, GpuConfig};
use gf_gpu::{AcquireOutcome, FrameTimer, GpuContext, GpuError, GpuSurface, PresentPolicy};
use gf_platform::config::{BackendPreference, PlatformConfig, USAGE};
use gf_platform::error::PlatformError;
use gf_platform::events::WindowEvent;
use gf_platform::fs::{PlatformFs, UserDirKind};
use gf_platform::platform::{Flow, Platform};
use gf_platform::window::{NativeWindowHandle, PlatformWindow};

use crate::atlas::BakedAtlas;

/// Where the baked atlas is, relative to the root of the repository.
const ATLAS_DIRECTORY: &str = "assets/fonts/bake/6x12";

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
}

impl Renderer {
    /// Creates the context and the first surface.
    fn create(config: &GpuConfig, handle: NativeWindowHandle) -> Result<Self, GpuError> {
        let context = GpuContext::new(config)?;
        let surface = GpuSurface::create(&context, handle, PresentPolicy::default())?;
        tracing::info!(
            format = ?surface.format(),
            present_mode = ?surface.present_mode(),
            "surface ready"
        );
        // One measured part: the pass that fills the frame.
        let timer = FrameTimer::new(&context, 1);
        tracing::info!(gpu_timestamps = timer.is_gpu(), "the frame is measured");
        Ok(Self {
            context,
            surface: Some(surface),
            timer,
            frame: 0,
        })
    }

    /// Recreates the surface after it was lost.
    fn recreate(&mut self, handle: NativeWindowHandle) -> Result<(), GpuError> {
        let surface = GpuSurface::create(&self.context, handle, PresentPolicy::default())?;
        tracing::info!(
            format = ?surface.format(),
            present_mode = ?surface.present_mode(),
            "surface recreated"
        );
        self.surface = Some(surface);
        Ok(())
    }

    /// Draws and presents one frame.
    ///
    /// # Errors
    ///
    /// Returns an error when the surface was lost and has to be recreated.
    fn draw(&mut self, size: (u32, u32), minimized: bool) -> Result<(), GpuError> {
        self.timer.begin();
        let Some(surface) = self.surface.as_mut() else {
            return Ok(());
        };

        if minimized {
            // A minimised window has no drawable, so nothing is drawn until
            // it comes back.
            surface.resize(0, 0);
            tracing::info!("the window has no drawable: no frame is drawn");
            return Ok(());
        }
        surface.resize(size.0, size.1);

        match surface.acquire() {
            Ok(AcquireOutcome::Ready | AcquireOutcome::Suboptimal) => {}
            Ok(AcquireOutcome::Skipped(reason)) => {
                tracing::debug!(?reason, "frame skipped");
                return Ok(());
            }
            Err(error) => return Err(error),
        }

        // The colour walks through the spectrum over a second, so the window
        // shows that frames are really being presented.
        let step = u8::try_from(self.frame % 120).unwrap_or(0);
        let fade = f32::from(step) / 120.0;
        surface.clear(
            [0.05 + 0.30 * fade, 0.08, 0.30 - 0.20 * fade, 1.0],
            self.timer.writes(0),
        );
        surface.present();
        self.frame += 1;

        // The timestamps of this frame are resolved by a command buffer of
        // their own, after this frame has been submitted.
        self.timer.finish_frame(&self.context);
        self.timer.poll(&self.context);

        if self.frame.is_multiple_of(60) {
            let cpu = self.timer.cpu_elapsed();
            let gpu = self.timer.durations();
            // The frame only clears the window, so the GPU has no drawing
            // work to measure and the times are zero. The GPU timestamps
            // measure a pass that draws; that is what the present pass will
            // be (milestone 1.5).
            tracing::info!(frames = self.frame, ?cpu, ?gpu, "frames presented");
        }
        Ok(())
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
    draw_demo(&options);

    let config = match PlatformConfig::from_args(options.rest) {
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
        debug: true,
        ..GpuConfig::default()
    };

    let platform = match Platform::new(config) {
        Ok(platform) => platform,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };

    let mut renderer: Option<Renderer> = None;

    let result = platform.run(|event, context| {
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
            match Renderer::create(&gpu_config, handle) {
                Ok(created) => renderer = Some(created),
                Err(error) => {
                    tracing::error!(%error, "could not start the GPU");
                    return Flow::Exit;
                }
            }
        }

        if let Some(renderer) = renderer.as_mut() {
            let result = renderer.draw(state.size, state.minimized);
            match result {
                Ok(()) => {}
                Err(GpuError::SurfaceLost) => {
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
    });

    if let Err(error) = result {
        eprintln!("error: {error}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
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
    /// The arguments the platform gets.
    rest: Vec<String>,
}

impl SandboxOptions {
    /// Reads the arguments, keeping the ones the platform does not know.
    fn parse(args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut png = None;
        let mut rest = Vec::new();
        let mut args = args.peekable();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--png" => {
                    let value = args.next().ok_or("--png needs a file")?;
                    png = Some(PathBuf::from(value));
                }
                other => rest.push(other.to_owned()),
            }
        }
        Ok(Self { png, rest })
    }
}

/// Draws the demo picture with the baked atlas, and prints it.
///
/// The picture is drawn on the CPU, with the reference rasteriser of the
/// cell grid, so it can be looked at without a GPU (docs/architecture.md
/// 15.2).
fn draw_demo(options: &SandboxOptions) {
    let directory = PathBuf::from(ATLAS_DIRECTORY);
    let atlas = match BakedAtlas::load(&directory, "regular") {
        Ok(atlas) => atlas,
        Err(error) => {
            tracing::warn!(
                %error,
                "the baked atlas is not there; the font baker has to run first"
            );
            return;
        }
    };

    tracing::info!(
        glyphs = atlas.file.atlas.glyph_count,
        fallback = atlas.file.fallback_glyphs,
        descriptors = atlas.descriptors.len(),
        "the baked atlas is loaded"
    );

    let buffer = demo::demo(atlas.table());
    println!("{}", to_text(&buffer, atlas.table()));

    let Some(path) = &options.png else {
        return;
    };
    let image = rasterize(&buffer, &atlas);
    if let Err(error) = atlas::write_png(path, &image) {
        tracing::error!(%error, "could not write the picture");
    }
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
