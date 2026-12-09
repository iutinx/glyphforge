//! Spike S1: does glyphize look good?
//!
//! The spike draws a small 2.5D scene into a G-buffer, lights it, turns
//! the G-buffer into cells with the glyphize pass, and draws the cells
//! with the present pass of the engine. The picture it writes is what
//! the look of the glyphize is judged on (docs/architecture.md 18).
//!
//! ```sh
//! cargo run --manifest-path spikes/glyphize_s1/Cargo.toml -- --png s1.png
//! cargo run --manifest-path spikes/glyphize_s1/Cargo.toml -- --window
//! ```

mod glyphize;
mod knobs;
mod material;
mod measure;
mod readability;
mod scene;
mod shade;
mod shimmer;
mod snap;
mod ui;
mod window;
mod world;

use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context as _;
use gf_core::glam::UVec2;
use gf_core::logging;
use wgpu::{
    CommandEncoderDescriptor, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    TextureViewDescriptor,
};

use gf_cellgrid::color::Rgba8;

use crate::knobs::Knobs;
use crate::material::Mode;
use crate::snap::Snap;
use crate::world::World;

/// Where the baked atlases are, relative to the root of the repository.
const ATLAS_ROOT: &str = "assets/fonts/bake";

fn main() -> ExitCode {
    logging::init("info");

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Draws the scene, glyphizes it, and writes the picture.
fn run() -> anyhow::Result<()> {
    let options = Options::parse(std::env::args().skip(1))?;

    match options.what {
        What::Window => window::run(&options),
        What::Readability => readability(&options),
        What::Timing => timing(&options),
        What::Shimmer => shimmer(&options),
        What::Picture => picture(&options),
    }
}

/// Measures the readability of the UI over the world.
///
/// The world is drawn on its own, and then with the UI over it, and the
/// contrast between the ink of the text and the world behind it is the
/// number of §18: the text has to stay readable over a busy world.
fn readability(options: &Options) -> anyhow::Result<()> {
    let backplate = options.ui.unwrap_or(true);
    // The alpha of the backplate: how much of the world shows through
    // it. A hundred and ninety-two is opaque, a hundred and twenty is a
    // scrim, and nothing at all is no backplate.
    let alpha = options.scrim.unwrap_or(255);

    // The world on its own.
    let mut world = World::new(options)?;
    let (target, view) = picture_target(world.context.device(), options.size);
    let mut encoder = world
        .context
        .device()
        .create_command_encoder(&CommandEncoderDescriptor {
            label: Some("frame"),
        });
    world.render(&mut encoder, None);
    world.context.queue().submit([encoder.finish()]);
    world.draw_layers(&view, TextureFormat::Rgba8UnormSrgb, None)?;
    let alone = gf_render::offscreen::read_texture(&world.context, &target, options.size)?;

    // The world with the UI over it.
    let options = Options {
        ui: Some(backplate),
        scrim: Some(alpha),
        ..options.clone()
    };
    let mut world = World::new(&options)?;
    let (target, view) = picture_target(world.context.device(), options.size);
    let mut encoder = world
        .context
        .device()
        .create_command_encoder(&CommandEncoderDescriptor {
            label: Some("frame"),
        });
    world.render(&mut encoder, None);
    world.context.queue().submit([encoder.finish()]);
    world.draw_layers(&view, TextureFormat::Rgba8UnormSrgb, None)?;
    let with_ui = gf_render::offscreen::read_texture(&world.context, &target, options.size)?;

    let atlas = gf_render::Atlas::load(&atlas_directory(options.ui_cell_px), "regular")?;
    let grid = ui::GRID;
    let pictures = readability::Pictures {
        world: &alone,
        with_ui: &with_ui,
        size: options.size,
    };
    let panel = readability::Panel {
        cell_px: options.ui_cell_px,
        grid,
        origin: ui::ORIGIN,
    };
    let checker = readability::Checker::new(
        pictures,
        &atlas,
        panel,
        if backplate {
            Some(Rgba8::new(ui::PLATE.r, ui::PLATE.g, ui::PLATE.b, alpha))
        } else {
            None
        },
    );
    let (worst, middle, counted) = checker.measure();
    tracing::info!(
        backplate,
        worst = worst,
        middle = middle,
        pixels = counted,
        ui_cell = ?options.ui_cell_px,
        world_cell = ?options.cell_px,
        "the readability of the text over the world"
    );

    // The picture of the world with the UI over it, for the eye.
    write_png(&options.png, options.size, &with_ui)?;
    Ok(())
}

/// Draws the frames and measures the parts of them.
///
/// This is the measure of spike S2: the glyphize against its budget,
/// and the frame against its own.
fn timing(options: &Options) -> anyhow::Result<()> {
    let mut world = World::new(options)?;
    let (_target, view) = picture_target(world.context.device(), options.size);
    // The device and the queue are taken out of the world, so that the
    // world can be borrowed while the frame is drawn.
    let device = world.context.device().clone();
    let queue = world.context.queue().clone();

    let mut timer = gf_gpu::FrameTimer::new(
        &world.context,
        u32::try_from(measure::Part::ALL.len()).unwrap_or(4),
    );
    let mut measure = measure::Measure::new();

    // The first frames build the pipelines, and they are slow because of
    // it. The timer resolves the oldest frame of its ring, so the first
    // frames it hands back are those ones: they are drawn before the
    // measure starts.
    for _ in 0..options.timing {
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("warm up"),
        });
        world.render(&mut encoder, Some(&timer));
        queue.submit([encoder.finish()]);
        world.draw_layers(&view, TextureFormat::Rgba8UnormSrgb, Some(&timer))?;
        timer.finish_frame(&world.context);
        timer.poll(&world.context);
    }

    for _ in 0..options.timing {
        timer.begin();
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("frame"),
        });
        world.render(&mut encoder, Some(&timer));
        queue.submit([encoder.finish()]);
        world.draw_layers(&view, TextureFormat::Rgba8UnormSrgb, Some(&timer))?;
        timer.finish_frame(&world.context);
        timer.poll(&world.context);
        let durations = timer.durations();
        if !durations.is_empty() {
            measure.add(&durations);
        }
    }
    timer.wait(&world.context);
    let durations = timer.durations();
    if !durations.is_empty() {
        measure.add(&durations);
    }

    for part in measure::Part::ALL {
        let (fastest, slowest) = measure.spread(part);
        tracing::info!(
            part = part.name(),
            ms = measure.median(part).as_secs_f64() * 1000.0,
            fastest_ms = fastest.as_secs_f64() * 1000.0,
            slowest_ms = slowest.as_secs_f64() * 1000.0,
            "the part of the frame"
        );
    }
    tracing::info!(
        total_ms = measure.median_total().as_secs_f64() * 1000.0,
        frames = measure.frames(),
        cells = world.cells().size() / 16,
        "the frame in all"
    );
    Ok(())
}

/// Pans the world and measures the shimmer.
///
/// The shimmer is the twinkle of the glyphs when the camera moves: the
/// world slides under the cells, and the glyph of a cell changes with
/// it. The number of the cells that change between two frames is the
/// measure of it.
fn shimmer(options: &Options) -> anyhow::Result<()> {
    let mut world = World::new(options)?;
    let (target, view) = picture_target(world.context.device(), options.size);
    let mut measure = shimmer::Shimmer::default();
    let mut previous: Option<Vec<u8>> = None;

    for frame in 0..options.timing {
        world.camera[0] += options.pan;

        let mut encoder =
            world
                .context
                .device()
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("frame"),
                });
        world.render(&mut encoder, None);
        world.context.queue().submit([encoder.finish()]);
        world.draw_layers(&view, TextureFormat::Rgba8UnormSrgb, None)?;

        if let Some(prefix) = &options.dump {
            let path = format!("{}{frame:03}.png", prefix.display());
            let pixels = gf_render::offscreen::read_texture(&world.context, &target, options.size)?;
            write_png(std::path::Path::new(&path), options.size, &pixels)?;
        }

        let cells = shimmer::read_cells(&world.context, world.cells(), world.cells().size())?;
        if let Some(before) = &previous {
            let changed = shimmer::changed(before, &cells);
            measure.add(changed);
            tracing::info!(frame, changed, "the cells that changed");
        }
        previous = Some(cells);
    }

    tracing::info!(
        snap = options.snap.name(),
        pan = options.pan,
        frames = measure.frames,
        mean = measure.mean(),
        worst = measure.worst,
        cells = world.cells().size() / 16,
        "the shimmer of the picture"
    );
    Ok(())
}

/// Draws the world, glyphizes it, and writes the picture.
fn picture(options: &Options) -> anyhow::Result<()> {
    let mut world = World::new(options)?;
    let device = world.context.device();

    // The picture the cells are drawn into.
    let size = options.size;
    let (target, target_view) = picture_target(device, size);

    // The frame: the scene, the light of it, the glyphize, and the
    // present.
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("frame"),
    });
    world.render(&mut encoder, None);
    world.context.queue().submit([encoder.finish()]);
    world.draw_layers(&target_view, TextureFormat::Rgba8UnormSrgb, None)?;

    // The picture, read back out of the GPU.
    let pixels = gf_render::offscreen::read_texture(&world.context, &target, size)?;
    write_png(&options.png, size, &pixels)?;
    tracing::info!(
        ?size,
        cells = size.x / options.cell_px.x * (size.y / options.cell_px.y),
        knobs = options.knobs.describe(),
        "the picture is written"
    );

    // The world before the glyphize, and what its normals cost.
    if options.lit.is_some() {
        write_lit_picture(&world, options)?;
    }

    Ok(())
}

/// Writes the world before the glyphize, and measures its banding.
///
/// The banding of a normal is in the light of the world and nowhere
/// else, so the probe looks at the world itself.
fn write_lit_picture(world: &World, options: &Options) -> anyhow::Result<()> {
    let device = world.context.device();
    let size = UVec2::new(
        options.size.x.saturating_mul(options.supersample),
        options.size.y.saturating_mul(options.supersample),
    );
    let (target, view) = picture_target(device, size);

    let mut encoder =
        device.create_command_encoder(&CommandEncoderDescriptor { label: Some("lit") });
    world.draw_lit(&mut encoder, &view);
    world.context.queue().submit([encoder.finish()]);

    let pixels = gf_render::offscreen::read_texture(&world.context, &target, size)?;
    let path = options.lit.as_ref().context("no picture of the world")?;
    write_png(path, size, &pixels)?;
    let (runs, levels) = banding(&pixels, size, options.supersample);
    tracing::info!(
        runs,
        levels,
        skipped = levels.saturating_sub(runs),
        "the shading of the stone, along a row"
    );
    Ok(())
}

/// The steps of the shading of the stone along a row.
///
/// The stone is round, so its shading is a smooth curve. A normal of
/// eight bits turns that curve into steps, and every step skips a level
/// or two: the world shows bands. The runs are the steps there are, and
/// the levels are the steps there could have been.
fn banding(pixels: &[u8], size: UVec2, supersample: u32) -> (usize, usize) {
    let row = 1080 * supersample;
    let first = 1350 * supersample;
    let last = 1700 * supersample;
    let mut runs = 0;
    let mut previous = None;
    let mut levels: Vec<u8> = Vec::new();

    for x in first..last {
        let index = usize::try_from(row * size.x + x).unwrap_or(0) * 4;
        let value = pixels.get(index).copied().unwrap_or(0);
        if previous != Some(value) {
            runs += 1;
            previous = Some(value);
        }
        if !levels.contains(&value) {
            levels.push(value);
        }
    }

    (runs, levels.len())
}

/// Makes the picture the cells are drawn into.
fn picture_target(device: &wgpu::Device, size: UVec2) -> (wgpu::Texture, wgpu::TextureView) {
    let target = device.create_texture(&TextureDescriptor {
        label: Some("picture"),
        size: wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8UnormSrgb,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
    });
    let view = target.create_view(&TextureViewDescriptor::default());
    (target, view)
}

/// Writes an image of pixels as a PNG.
///
/// # Errors
///
/// Returns an error when the file cannot be made, or when the picture
/// cannot be encoded.
pub fn write_png(path: &Path, size: UVec2, pixels: &[u8]) -> anyhow::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(file, size.x, size.y);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels)?;
    Ok(())
}

/// The directory the atlas of a cell size is in.
#[must_use]
pub fn atlas_directory(cell_px: UVec2) -> PathBuf {
    Path::new(ATLAS_ROOT).join(format!("{}x{}", cell_px.x, cell_px.y))
}

/// What the spike was asked to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Write a picture.
    Picture,
    /// Open a window.
    Window,
    /// Measure the readability of the UI over the world.
    Readability,
    /// Measure the parts of the frame.
    Timing,
    /// Measure the shimmer of the picture.
    Shimmer,
}

/// What the spike was asked for.
#[derive(Clone)]
pub struct Options {
    /// Where to write the picture.
    pub png: PathBuf,
    /// Where to write the world before the glyphize.
    pub lit: Option<PathBuf>,
    /// How long the window stays open, in seconds.
    pub seconds: Option<u64>,
    /// The size of the picture, in pixels.
    pub size: UVec2,
    /// The size of one cell, in pixels.
    pub cell_px: UVec2,
    /// How many G-buffer pixels there are to a cell pixel.
    pub supersample: u32,
    /// Where the camera looks, in design units.
    pub camera: [f32; 2],
    /// The time of the scene, in seconds.
    pub time: f32,
    /// The mode of every material, when it is forced.
    pub mode: Option<Mode>,
    /// The mode of the materials that have no opinion of their own.
    pub fallback: Mode,
    /// Whether the edges are laid over the glyph of the cell.
    pub edges: bool,
    /// Whether the normal of the G-buffer is packed octahedrally.
    pub octahedral: bool,
    /// How many bits the normal of the G-buffer is written with.
    pub normal_bits: u32,
    /// The knobs of the glyphize.
    pub knobs: Knobs,
    /// How the camera is snapped to the cells.
    pub snap: Snap,
    /// What the spike was asked to do.
    pub what: What,
    /// How far the camera goes a frame, in design units.
    pub pan: f32,
    /// Where the frames of the measurement are written.
    pub dump: Option<PathBuf>,
    /// How many frames the measure is over.
    pub timing: u32,
    /// Whether the UI has a backplate behind it, when there is a UI.
    pub ui: Option<bool>,
    /// The size of a cell of the UI, in pixels.
    pub ui_cell_px: UVec2,
    /// How much of the world shows through the backplate of the UI.
    pub scrim: Option<u8>,
}

impl Options {
    /// Reads the arguments.
    fn parse(args: impl Iterator<Item = String>) -> anyhow::Result<Self> {
        let mut options = Self::default();
        let mut args = args.peekable();
        while let Some(arg) = args.next() {
            options.set(&arg, &mut args)?;
        }
        Ok(options)
    }

    /// The settings the spike starts with.
    fn default() -> Self {
        Self {
            png: PathBuf::from("s1.png"),
            lit: None,
            seconds: None,
            size: UVec2::new(2560, 1440),
            cell_px: UVec2::new(12, 24),
            supersample: 1,
            // The camera looks at the middle of the design picture.
            camera: [1280.0, 720.0],
            time: 0.0,
            mode: None,
            fallback: Mode::Ramp,
            edges: false,
            octahedral: false,
            normal_bits: 8,
            knobs: Knobs::default(),
            snap: Snap::None,
            what: What::Picture,
            pan: 12.0,
            dump: None,
            timing: 0,
            ui: None,
            ui_cell_px: UVec2::new(10, 20),
            scrim: None,
        }
    }

    /// Reads one flag and what follows it.
    fn set(
        &mut self,
        arg: &str,
        args: &mut Peekable<impl Iterator<Item = String>>,
    ) -> anyhow::Result<()> {
        match arg {
            "--png" => {
                let value = args.next().context("--png needs a file")?;
                self.png = PathBuf::from(value);
            }
            "--lit" => {
                let value = args.next().context("--lit needs a file")?;
                self.lit = Some(PathBuf::from(value));
            }
            "--window" => {
                self.what = What::Window;
            }
            "--seconds" => {
                let value = args.next().context("--seconds needs a number")?;
                self.seconds = Some(value.parse()?);
            }
            "--size" => {
                let value = args.next().context("--size needs a size")?;
                self.size = parse_size(&value)?;
            }
            "--cell" => {
                let value = args.next().context("--cell needs a size")?;
                self.cell_px = parse_size(&value)?;
            }
            "--supersample" => {
                let value = args.next().context("--supersample needs a number")?;
                self.supersample = value.parse()?;
            }
            "--camera" => {
                let value = args.next().context("--camera needs a position")?;
                self.camera = parse_position(&value)?;
            }
            "--time" => {
                let value = args.next().context("--time needs a number")?;
                self.time = value.parse()?;
            }
            "--mode" => {
                let value = args.next().context("--mode needs a mode")?;
                self.mode = Some(parse_mode(&value)?);
            }
            "--fallback" => {
                let value = args.next().context("--fallback needs a mode")?;
                self.fallback = parse_mode(&value)?;
            }
            "--edges" => {
                self.edges = true;
            }
            "--normal" => {
                let value = args.next().context("--normal needs a format")?;
                let (octahedral, bits) = parse_normal(&value)?;
                self.octahedral = octahedral;
                self.normal_bits = bits;
            }
            "--snap" => {
                let value = args.next().context("--snap needs a snap")?;
                self.snap = Snap::parse(&value)
                    .ok_or_else(|| anyhow::anyhow!("the snap is one of none, cell, quarter"))?;
            }
            "--readability" => {
                self.what = What::Readability;
            }
            "--ui" | "--scrim" | "--ui-cell" => {
                let value = args.next().context("the flag needs a value")?;
                self.set_ui(arg, &value)?;
            }
            "--timing" => {
                let value = args.next().context("--timing needs a number")?;
                self.what = What::Timing;
                self.timing = value.parse()?;
            }
            "--dump" => {
                let value = args.next().context("--dump needs a prefix")?;
                self.dump = Some(PathBuf::from(value));
            }
            "--frames" => {
                let value = args.next().context("--frames needs a number")?;
                self.what = What::Shimmer;
                self.timing = value.parse()?;
            }
            "--pan" => {
                let value = args.next().context("--pan needs a number")?;
                self.pan = value.parse()?;
            }
            "--gamma" | "--edge-threshold" | "--weight-shape" | "--weight-edge"
            | "--hysteresis" => {
                let value = args.next().context("the knob needs a number")?;
                self.set_knob(arg, &value)?;
            }
            "--stride" => {
                let value = args.next().context("--stride needs a number")?;
                self.knobs.block_stride = value.parse().unwrap_or(1).max(1);
            }
            other => anyhow::bail!("unknown option `{other}`"),
        }
        Ok(())
    }

    /// Turns one of the settings of the UI.
    fn set_ui(&mut self, name: &str, value: &str) -> anyhow::Result<()> {
        match name {
            "--ui" => self.ui = Some(parse_ui(value)?),
            "--scrim" => self.scrim = Some(value.parse()?),
            "--ui-cell" => self.ui_cell_px = parse_size(value)?,
            _ => anyhow::bail!("unknown setting `{name}`"),
        }
        Ok(())
    }

    /// Turns one of the knobs.
    fn set_knob(&mut self, name: &str, value: &str) -> anyhow::Result<()> {
        let number: f32 = value.parse()?;
        match name {
            "--gamma" => self.knobs.gamma = number,
            "--edge-threshold" => self.knobs.edge_threshold = number,
            "--hysteresis" => self.knobs.hysteresis = number,
            "--weight-shape" => self.set_weight(1, number),
            "--weight-edge" => self.set_weight(2, number),
            _ => anyhow::bail!("unknown knob `{name}`"),
        }
        Ok(())
    }

    /// Turns one of the weights of the match.
    fn set_weight(&mut self, index: usize, value: f32) {
        let mut weights = self.knobs.weights_or();
        weights[index] = value;
        self.knobs.match_weights = Some(weights);
    }
}

/// Reads a size, such as "2560x1440".
fn parse_size(text: &str) -> anyhow::Result<UVec2> {
    let (width, height) = text
        .split_once(['x', ','])
        .context("a size is two numbers, such as 2560x1440")?;
    Ok(UVec2::new(
        width.parse().context("the width is a number")?,
        height.parse().context("the height is a number")?,
    ))
}

/// Reads a position, such as "100,200".
fn parse_position(text: &str) -> anyhow::Result<[f32; 2]> {
    let (x, y) = text
        .split_once([',', ' '])
        .context("a position is two numbers, such as 100,200")?;
    Ok([
        x.parse().context("the first number is a number")?,
        y.parse().context("the second number is a number")?,
    ])
}

/// Reads the format of the normal of the G-buffer.
///
/// The four bits are the positive control of the probe: a normal of so
/// few bits has to show its banding.
fn parse_normal(text: &str) -> anyhow::Result<(bool, u32)> {
    match text {
        "8" | "rgba8" => Ok((false, 8)),
        "16" | "rg16" | "octahedral" => Ok((true, 8)),
        "4" => Ok((false, 4)),
        _ => anyhow::bail!("the normal format is one of 4, 8, 16"),
    }
}

/// Reads the UI of the command line: a panel with a backplate, or one
/// without.
fn parse_ui(text: &str) -> anyhow::Result<bool> {
    match text {
        "plate" | "backplate" => Ok(true),
        "bare" | "none" => Ok(false),
        _ => anyhow::bail!("the UI is one of plate, bare"),
    }
}

/// Reads a mode, such as "a".
fn parse_mode(text: &str) -> anyhow::Result<Mode> {
    Mode::parse(text)
        .ok_or_else(|| anyhow::anyhow!("the mode is one of a, b, c, ramp, edge, shape"))
}
