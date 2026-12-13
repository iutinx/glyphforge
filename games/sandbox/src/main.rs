//! Development playground. Every engine feature gets exercised here before
//! it is used by a real game.
//!
//! The playground is a plugin of the app now: the stages of the frame do
//! the work, and the loop is the app's (see plugin.rs). This file is the
//! front of it: the command line, the demo picture as text, and the
//! picture of the demo as an image, drawn away from the window.

mod demo;
#[cfg(feature = "editor")]
mod editor_host;
mod look;
mod plugin;
mod scene;
mod ui_demo;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use gf_app::App;
use gf_cellgrid::atlas::{AtlasAsset, AtlasLoader};
use gf_cellgrid::snapshot::to_text;
use gf_core::glam::{IVec2, UVec2};
#[cfg(not(feature = "editor"))]
use gf_core::logging;
use gf_gpu::config::{GpuBackend, GpuConfig};
use gf_gpu::{FrameTimer, GpuContext, PresentPolicy};
use gf_platform::config::{BackendPreference, PlatformConfig, USAGE};
use gf_platform::error::PlatformError;
use gf_render::{AtlasTexture, Offscreen, PresentPass};

use crate::demo::demo;
use crate::look::Look;
use crate::plugin::{Mode, SandboxPlugin, WORLD_CELL, atlas_path};

fn main() -> ExitCode {
    #[cfg(feature = "editor")]
    let log_buffer = gf_core::logging::LogBuffer::new();
    #[cfg(feature = "editor")]
    let _ = gf_core::logging::init_with_buffer("info", log_buffer.clone());
    #[cfg(not(feature = "editor"))]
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

    // Without vsync the window presents as fast as it can, which is how
    // the speed of the machine is measured: with vsync on, the rate of
    // the screen is what the frame rate reads.
    let present = if options.no_vsync {
        PresentPolicy::Immediate
    } else {
        PresentPolicy::default()
    };

    let mut app = App::new();
    let plugin = SandboxPlugin::new(
        gpu_config.clone(),
        options.world,
        present,
        options.window,
        options.view,
    );

    #[cfg(feature = "editor")]
    {
        let _ = config;
        let host = plugin.build_editor(&mut app);
        let editor = gf_editor::EditorApp::new(
            "Glyphforge Editor — Sandbox",
            app,
            Box::new(host),
            gpu_config,
            log_buffer,
        );
        match editor.run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::FAILURE
            }
        }
    }

    #[cfg(not(feature = "editor"))]
    {
        app.add_plugin(plugin);
        match app.run(config) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::FAILURE
            }
        }
    }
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
    let offscreen = Offscreen::new(context.device(), size);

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

/// Writes an image of pixels as a PNG.
pub(crate) fn write_png(path: &Path, size: UVec2, pixels: &[u8]) -> anyhow::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(file, size.x, size.y);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels)?;
    Ok(())
}

/// Loads the atlas of a cell size, through the asset layer, once.
///
/// The server is thrown away afterwards: the atlas of the window is
/// held by the plugin, which watches the files of it.
fn load_atlas(cell_px: UVec2) -> Option<AtlasAsset> {
    let mut server = gf_assets::AssetServer::new();
    server.add_loader(Box::new(AtlasLoader));
    let handle = server.load::<AtlasAsset>(&atlas_path(cell_px));
    server.get(&handle).cloned()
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
    /// What the window starts by showing.
    view: Mode,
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
        let mut view = None;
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
                "--view" => {
                    let value = args.next().ok_or(
                        "--view needs a name: picture, albedo, normal, depth, material or lit",
                    )?;
                    view = Some(Mode::named(&value).ok_or_else(|| {
                        format!(
                            "{value} is not a view: picture, albedo, normal, depth, material or lit"
                        )
                    })?);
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
            // The window starts by showing the world: the picture of
            // cells is a press of the key of the view away.
            view: view.unwrap_or(Mode::Albedo),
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
    use gf_platform::fs::{PlatformFs, UserDirKind};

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
    fn the_options_of_the_sandbox_are_read() {
        let options = SandboxOptions::parse(
            ["--world", "256x256", "--no-vsync", "--exit-after", "3"]
                .into_iter()
                .map(ToString::to_string),
        )
        .expect("valid arguments");

        assert_eq!(options.world, Some(UVec2::new(256, 256)));
        assert!(options.no_vsync);
        assert_eq!(options.view, Mode::Albedo, "the window starts on the world");
        assert_eq!(
            options.rest,
            vec!["--exit-after".to_string(), "3".to_string()]
        );
    }

    #[test]
    fn the_view_the_command_line_asks_for_is_where_the_window_starts() {
        let options = SandboxOptions::parse(
            ["--view", "depth", "--exit-after", "3"]
                .into_iter()
                .map(ToString::to_string),
        )
        .expect("valid arguments");

        assert_eq!(options.view, Mode::Depth);

        let options =
            SandboxOptions::parse(["--view", "shiny"].into_iter().map(ToString::to_string));
        assert!(options.is_err(), "a view that is not one of the six");

        // The seven walk round in a ring.
        let mut mode = Mode::Picture;
        let walked = std::iter::from_fn(|| {
            let current = mode;
            mode = mode.next();
            Some(current)
        })
        .take(8)
        .collect::<Vec<_>>();
        assert_eq!(
            walked,
            vec![
                Mode::Picture,
                Mode::Albedo,
                Mode::Normal,
                Mode::Depth,
                Mode::Material,
                Mode::Emissive,
                Mode::Lit,
                Mode::Picture,
            ]
        );
    }
}
