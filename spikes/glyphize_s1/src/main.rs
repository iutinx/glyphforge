//! Spike S1: does glyphize look good?
//!
//! The spike draws a small 2.5D scene into a G-buffer, lights it, turns
//! the G-buffer into cells with the glyphize pass, and draws the cells
//! with the present pass of the engine. The picture it writes is what
//! the look of the glyphize is judged on (docs/architecture.md 18).
//!
//! ```sh
//! cargo run --manifest-path spikes/glyphize_s1/Cargo.toml -- --png s1.png
//! ```

mod glyphize;
mod material;
mod scene;
mod shade;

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
use crate::shade::ShadePass;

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

    // The atlas of the cells: the glyphs the ramps are made of.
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

    // The scene, the pass that lights it, and the pass that turns it
    // into cells.
    //
    // The G-buffer is rendered at the size of the picture times the
    // supersample, so that every cell covers more than one texel.
    let scene_size = UVec2::new(
        size.x.saturating_mul(options.supersample),
        size.y.saturating_mul(options.supersample),
    );
    let scene = ScenePass::new(&context, scene_size, options.octahedral);
    let shade = ShadePass::new(
        &context,
        scene_size,
        scene.albedo_view(),
        scene.normal_view(),
        scene.emissive_view(),
        options.octahedral,
    );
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
            lit: shade.lit_view(),
            material_view: scene.material_view(),
            depth_view: scene.depth_view(),
        },
    );

    // The picture the cells are drawn into.
    let (target, target_view) = picture_target(device, size);

    // The frame: the scene, the light of it, the glyphize, and the
    // present.
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("frame"),
    });
    scene.set_camera(
        context.queue(),
        options.camera,
        options.time,
        options.normal_bits,
    );
    scene.draw(&mut encoder);
    shade.draw(&mut encoder);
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

    // The world before the glyphize, and what its normals cost.
    if options.lit.is_some() {
        write_lit_picture(&context, &options, &shade)?;
    }

    Ok(())
}

/// Writes the world before the glyphize, and measures its banding.
///
/// The banding of a normal is in the light of the world and nowhere
/// else, so the probe looks at the world itself.
fn write_lit_picture(
    context: &GpuContext,
    options: &Options,
    shade: &ShadePass,
) -> anyhow::Result<()> {
    let device = context.device();
    let size = UVec2::new(
        options.size.x.saturating_mul(options.supersample),
        options.size.y.saturating_mul(options.supersample),
    );
    let (target, view) = picture_target(device, size);

    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("lit"),
    });
    shade.draw_picture(&mut encoder, &view);
    context.queue().submit([encoder.finish()]);

    let pixels = gf_render::offscreen::read_texture(context, &target, size)?;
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
    /// Where to write the world before the glyphize.
    lit: Option<PathBuf>,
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
    /// Whether the normal of the G-buffer is packed octahedrally.
    octahedral: bool,
    /// How many bits the normal of the G-buffer is written with.
    normal_bits: u32,
}

impl Options {
    /// Reads the arguments.
    fn parse(args: impl Iterator<Item = String>) -> anyhow::Result<Self> {
        let mut options = Self {
            png: PathBuf::from("s1.png"),
            lit: None,
            size: UVec2::new(2560, 1440),
            cell_px: UVec2::new(12, 24),
            supersample: 1,
            // The camera looks at the middle of the design picture.
            camera: [1280.0, 720.0],
            time: 0.0,
            mode: None,
            fallback: material::Mode::Ramp,
            edges: false,
            octahedral: false,
            normal_bits: 8,
        };

        let mut args = args.peekable();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--png" => {
                    let value = args.next().context("--png needs a file")?;
                    options.png = PathBuf::from(value);
                }
                "--lit" => {
                    let value = args.next().context("--lit needs a file")?;
                    options.lit = Some(PathBuf::from(value));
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
                "--normal" => {
                    let value = args.next().context("--normal needs a format")?;
                    match value.as_str() {
                        "8" | "rgba8" => {
                            options.octahedral = false;
                            options.normal_bits = 8;
                        }
                        "16" | "rg16" | "octahedral" => {
                            options.octahedral = true;
                            options.normal_bits = 8;
                        }
                        "4" => {
                            // The positive control of the probe: a normal
                            // of four bits has to show its banding.
                            options.octahedral = false;
                            options.normal_bits = 4;
                        }
                        _ => anyhow::bail!("the normal format is one of 4, 8, 16"),
                    }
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
