//! Spike S1: does glyphize look good?
//!
//! The spike draws a small 2.5D scene into a G-buffer, turns the G-buffer
//! into cells with the glyphize pass, and draws the cells with the present
//! pass of the engine. The picture it writes is what the look of the
//! glyphize is judged on (docs/architecture.md 18).
//!
//! Only mode A is here — the ramp. The edge-aware ramp and the shape
//! matching come in the slices after this one.
//!
//! ```sh
//! cargo run --manifest-path spikes/glyphize_s1/Cargo.toml -- --png s1.png
//! ```

mod glyphize;
mod material;
mod scene;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context as _;
use gf_core::glam::{IVec2, UVec2};
use gf_core::logging;
use gf_gpu::GpuContext;
use gf_gpu::config::GpuConfig;
use gf_render::{Atlas, AtlasTexture, LayerUniforms, PresentPass};
use wgpu::{
    CommandEncoderDescriptor, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    TextureViewDescriptor,
};

use crate::glyphize::{GlyphizeInput, GlyphizePass};
use crate::scene::ScenePass;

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

    let context = GpuContext::new(&GpuConfig::default())?;
    let device = context.device();

    // The atlas of the cells: the glyphs the ramp is made of.
    let cell_px = options.cell_px;
    let atlas = Atlas::load(&atlas_directory(cell_px), "regular")?;
    let atlas_texture = AtlasTexture::new(device, atlas.file.atlas.size_px, atlas.coverage());
    tracing::info!(
        glyphs = atlas.file.atlas.glyph_count,
        ?cell_px,
        "the atlas is loaded"
    );

    // The picture and the cells.
    let size = options.size;
    let grid = UVec2::new(size.x / cell_px.x, size.y / cell_px.y);
    let uniforms = LayerUniforms::new(
        cell_px,
        grid,
        IVec2::ZERO,
        atlas.file.atlas.cols,
        atlas.file.atlas.cell_px,
    );
    let mut present = PresentPass::new(&context)?;
    let empty = vec![0_u8; grid.x as usize * grid.y as usize * 16];
    let layer = present.create_layer(&atlas_texture, grid, &empty, uniforms)?;

    // The materials of the world, and the ramps of them.
    let table = material::table();
    let mut packed = material::pack(&table, atlas.table());
    if let Some(mode) = options.mode {
        // The mode of every material is forced, for the pictures that
        // put the modes side by side.
        material::force(&mut packed.materials, mode);
    }
    for entry in &table {
        tracing::info!(
            material = entry.name,
            ramp = entry.ramp,
            candidates = entry.candidates,
            mode = ?entry.mode,
            "a material of the world"
        );
    }
    tracing::info!(
        glyphs = atlas.file.atlas.glyph_count,
        descriptors = atlas.descriptors.len(),
        "the shape of the glyphs is loaded"
    );

    // The scene, and the pass that turns it into cells.
    let scene = ScenePass::new(&context, size);
    let glyphize = GlyphizePass::new(
        &context,
        &GlyphizeInput {
            grid,
            cell_px,
            supersample: options.supersample,
            ramps: &packed.ramps,
            table: &packed.materials,
            descriptors: &atlas.descriptors,
            default_mode: options.fallback,
            edge_over: options.edges,
            cells: layer.cell_buffer(),
            lit: scene.albedo_view(),
            material_view: scene.material_view(),
            depth_view: scene.depth_view(),
        },
    );

    // The picture the cells are drawn into.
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
    let target_view = target.create_view(&TextureViewDescriptor::default());

    // The frame: the scene, the glyphize, and the present.
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("frame"),
    });
    scene.set_camera(context.queue(), options.camera, options.time);
    scene.draw(&mut encoder);
    glyphize.dispatch(&mut encoder);
    let pipeline = present.pipeline(TextureFormat::Rgba8UnormSrgb)?;
    layer.draw(pipeline, &mut encoder, &target_view, None);
    context.queue().submit([encoder.finish()]);

    // The picture, read back out of the GPU.
    let pixels = gf_render::offscreen::read_texture(&context, &target, size)?;
    write_png(&options.png, size, &pixels)?;
    tracing::info!(
        ?size,
        ?grid,
        cells = grid.x.saturating_mul(grid.y),
        "the picture is written"
    );

    Ok(())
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

/// The directory the atlas of a cell size is in.
fn atlas_directory(cell_px: UVec2) -> PathBuf {
    Path::new(ATLAS_ROOT).join(format!("{}x{}", cell_px.x, cell_px.y))
}

/// What the spike was asked for.
struct Options {
    /// Where to write the picture.
    png: PathBuf,
    /// The size of the picture, in pixels.
    size: UVec2,
    /// The size of one cell, in pixels.
    cell_px: UVec2,
    /// How many G-buffer pixels there are to a cell pixel.
    supersample: u32,
    /// Where the camera looks, in design units.
    camera: [f32; 2],
    /// The time of the scene, in seconds.
    time: f32,
    /// The mode of every material, when it is forced.
    mode: Option<material::Mode>,
    /// The mode of the materials that have no opinion of their own.
    fallback: material::Mode,
    /// Whether the edges are laid over the glyph of the cell.
    edges: bool,
}

impl Options {
    /// Reads the arguments.
    fn parse(args: impl Iterator<Item = String>) -> anyhow::Result<Self> {
        let mut options = Self {
            png: PathBuf::from("s1.png"),
            size: UVec2::new(2560, 1440),
            cell_px: UVec2::new(12, 24),
            supersample: 1,
            // The camera looks at the middle of the design picture.
            camera: [1280.0, 720.0],
            time: 0.0,
            mode: None,
            fallback: material::Mode::Ramp,
            edges: false,
        };

        let mut args = args.peekable();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--png" => {
                    let value = args.next().context("--png needs a file")?;
                    options.png = PathBuf::from(value);
                }
                "--size" => {
                    let value = args.next().context("--size needs a size")?;
                    options.size = parse_size(&value)?;
                }
                "--cell" => {
                    let value = args.next().context("--cell needs a size")?;
                    options.cell_px = parse_size(&value)?;
                }
                "--supersample" => {
                    let value = args.next().context("--supersample needs a number")?;
                    options.supersample = value.parse()?;
                }
                "--camera" => {
                    let value = args.next().context("--camera needs a position")?;
                    options.camera = parse_position(&value)?;
                }
                "--time" => {
                    let value = args.next().context("--time needs a number")?;
                    options.time = value.parse()?;
                }
                "--mode" => {
                    let value = args.next().context("--mode needs a mode")?;
                    options.mode = Some(parse_mode(&value)?);
                }
                "--fallback" => {
                    let value = args.next().context("--fallback needs a mode")?;
                    options.fallback = parse_mode(&value)?;
                }
                "--edges" => {
                    options.edges = true;
                }
                other => anyhow::bail!("unknown option `{other}`"),
            }
        }

        Ok(options)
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

/// Reads a mode, such as "a".
fn parse_mode(text: &str) -> anyhow::Result<material::Mode> {
    material::Mode::parse(text)
        .ok_or_else(|| anyhow::anyhow!("the mode is one of a, b, c, ramp, edge, shape"))
}
