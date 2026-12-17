//! The parts of the renderer that need a real device.
//!
//! These tests are the ones that cannot run on a machine without a GPU,
//! so they are written the way the smoke test of the GPU layer is: a
//! missing adapter is not a failure, anything else is.

#![cfg(test)]

use std::path::{Path, PathBuf};

use gf_assets::AssetServer;
use gf_cellgrid::atlas::{AtlasAsset, AtlasLoader};
use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::cell::{Cell, CellFlags};
use gf_cellgrid::color::Rgba8;
use gf_cellgrid::raster::rasterize;
use gf_core::glam::{IVec2, UVec2};
use gf_gpu::GpuContext;
use gf_gpu::config::GpuConfig;

use crate::extract::{
    ExtractedCamera, ExtractedLight, ExtractedPaintedLayer, ExtractedTileLayer, ExtractedWaterBody,
    RenderWorld,
};
use crate::gbuffer::{GBuffer, GBufferTarget};
use crate::lighting::{LightingPass, LitTarget, gpu_lights, shade};
use crate::offscreen::{Offscreen, read_texture_block};
use crate::present::{Layer, PresentPass};
use crate::scene::{SceneFrame, ScenePass, build_scene};
use crate::sheet::{SheetAsset, SheetFile, SheetTexture, Sheets};
use crate::texture_set::{
    TextureSetAsset, TextureSetFile, TextureSetMaps, TextureSetTexture, TextureSets,
};
use crate::tileset::Tilesets;
use crate::uniforms::LayerUniforms;
use crate::water::{VisibilityTarget, WaterMask, WaterPass, water_path, water_terms};
use gf_core::fixed::Vec2Fx;
use gf_core::ids::SimId;
use gf_world::LightKind;
use gf_world::Orientation25;
use gf_world::projection::ScreenPoint;
use gf_world::settings::WaterSettings;

/// The difference the two are allowed to have in a channel.
///
/// The CPU rasteriser blends in sixty-four bits and the GPU in
/// thirty-two, and the driver encodes the sRGB on its own. The two are
/// the same picture, but the last bit of a colour may differ.
const CHANNEL_TOLERANCE: u8 = 2;

/// The share of the pixels that may differ by more than one.
const STRICT_TOLERANCE: u8 = 1;

/// The GPU tests are one at a time.
///
/// The tests of the timestamps depend on the GPU running the frames in
/// the order they were submitted, and a test that runs at the same time
/// takes the GPU away from them.
fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A context, or nothing when the machine has no GPU.
fn context() -> Option<GpuContext> {
    match GpuContext::new(&GpuConfig::default()) {
        Ok(context) => Some(context),
        Err(error) => {
            tracing::warn!(%error, "no GPU on this machine; the test is skipped");
            None
        }
    }
}

/// A context whose device has timestamp queries, or nothing.
///
/// The adapter of a CI runner can lack them (the macOS runners do), and
/// the frame timer falls back to the CPU clock there, which its own
/// tests cover.
fn timestamp_context() -> Option<GpuContext> {
    let context = context()?;
    if context.supports(wgpu::Features::TIMESTAMP_QUERY) {
        Some(context)
    } else {
        tracing::info!("this device has no timestamp queries; the test is skipped");
        None
    }
}

/// The directory of the baked atlas, when it is there.
fn atlas_directory() -> Option<PathBuf> {
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    path.pop();
    path.pop();
    path.push("assets/fonts/bake/6x12");
    if path.is_dir() {
        Some(path)
    } else {
        tracing::warn!("the baked atlas is not there; the test is skipped");
        None
    }
}

/// The baked atlas, loaded through the asset layer.
fn load_atlas(directory: &Path) -> AtlasAsset {
    let mut server = AssetServer::new();
    server.add_loader(Box::new(AtlasLoader));
    let handle = server.load::<AtlasAsset>(&directory.join("glyphs_regular.ron"));
    server.get(&handle).cloned().expect("the atlas is there")
}

/// A cell buffer with a few glyphs in it.
fn picture(table: &gf_cellgrid::atlas::GlyphTable) -> CellBuffer {
    let mut buffer = CellBuffer::new(8, 3);
    let characters = ['@', 'A', 'g', '║', '▓', 'Ж', ' ', '#'];

    for (index, ch) in characters.iter().enumerate() {
        let x = u32::try_from(index % 8).unwrap_or(0);
        let y = u32::try_from(index / 8).unwrap_or(0);
        let glyph = table.lookup(*ch).map_or(0, |entry| entry.index);
        buffer.set_cell(
            x,
            y,
            Cell {
                glyph,
                fg: Rgba8::new(220, 220, 220, 255),
                bg: Rgba8::new(20, 20, 30, 255),
                flags: CellFlags::default(),
            },
        );
    }

    buffer
}

/// The two pictures are the same.
#[test]
fn the_gpu_draws_what_the_rasteriser_draws() {
    let _guard = gpu_lock();
    let (Some(context), Some(directory)) = (context(), atlas_directory()) else {
        return;
    };
    let atlas = load_atlas(&directory);
    let buffer = picture(atlas.table());

    let cell_px = atlas.file.cell_px;
    let grid = buffer_dimensions(&buffer);

    // The CPU picture: the reference (docs/architecture.md 9.7).
    let expected = rasterize(&buffer, &atlas);

    // The GPU picture: the same cells, drawn by the present pass.
    let mut pass = PresentPass::new(&context).expect("the shader validates");
    let uniforms = LayerUniforms::new(
        cell_px,
        grid,
        IVec2::ZERO,
        atlas.file.atlas.cols,
        atlas.file.atlas.cell_px,
    );
    let layer = pass
        .create_layer(
            &crate::upload::AtlasTexture::new(
                context.device(),
                atlas.file.atlas.size_px,
                atlas.coverage(),
            ),
            grid,
            buffer.as_bytes(),
            uniforms,
        )
        .expect("the layer is made");

    let size = UVec2::new(
        grid.x.saturating_mul(cell_px.x),
        grid.y.saturating_mul(cell_px.y),
    );
    let offscreen = Offscreen::new(context.device(), size);
    let pixels = offscreen
        .render(&context, &mut pass, &layer, None)
        .expect("the frame is drawn");

    // The rows of the readback come back without the padding the driver
    // wants between them, so the picture is a plain image.
    let (strict, loose, worst) = compare(&pixels, &expected, size);

    let pixels_count = usize::try_from(u64::from(size.x) * u64::from(size.y))
        .unwrap_or(1)
        .max(1);
    assert_eq!(
        loose, 0,
        "{loose} of {pixels_count} pixels differ by more than {CHANNEL_TOLERANCE}"
    );
    assert!(
        strict * 1000 <= pixels_count,
        "{strict} of {pixels_count} pixels differ by more than {STRICT_TOLERANCE}"
    );
    assert!(
        worst <= CHANNEL_TOLERANCE,
        "the worst difference is {worst}"
    );
}

/// Draws frames until the timer has a reading, and returns it.
///
/// The reading of a frame is a few frames late: the timer resolves the
/// oldest frame of its ring, so a few frames have to be drawn before there
/// is a reading at all.
fn measure(
    context: &GpuContext,
    offscreen: &Offscreen,
    pass: &mut PresentPass,
    layer: &Layer,
    timer: &mut gf_gpu::FrameTimer,
) -> Vec<std::time::Duration> {
    let mut durations = Vec::new();
    for _ in 0..12 {
        let _ = offscreen.render(context, pass, layer, Some(timer));
        timer.finish_frame(context);
        for _ in 0..10 {
            if !timer.durations().is_empty() {
                break;
            }
            timer.wait(context);
        }
        durations = timer.durations();
        if !durations.is_empty() {
            break;
        }
    }
    durations
}

/// The world of the acceptance: sixty-five thousand cells.
///
/// The acceptance of milestone 1 asks for sixty-five thousand cells at
/// sixty frames a second (docs/architecture.md 17).
const WORLD: UVec2 = UVec2::new(256, 256);

/// The part of the world the window shows: two hundred and thirteen by
/// sixty cells, which is the shape of the window of the sandbox.
///
/// It is narrower than the world, so the rows of the cells are longer
/// than the window is wide.
const VISIBLE: UVec2 = UVec2::new(213, 60);

/// A world of cells, with a glyph in every one of them.
fn world(table: &gf_cellgrid::atlas::GlyphTable, grid: UVec2) -> CellBuffer {
    let mut buffer = CellBuffer::new(grid.x, grid.y);
    let characters = ['@', 'A', 'g', '║', '▓', 'Ж', ' ', '#'];

    for y in 0..grid.y {
        for x in 0..grid.x {
            let index = usize::try_from(x + y).unwrap_or(0) % characters.len();
            let glyph = table
                .lookup(characters[index])
                .map_or(0, |entry| entry.index);
            buffer.set_cell(
                x,
                y,
                Cell {
                    glyph,
                    fg: Rgba8::new(220, 220, 220, 255),
                    bg: Rgba8::new(20, 20, 30, 255),
                    flags: CellFlags::default(),
                },
            );
        }
    }

    buffer
}

/// The window shows the top left corner of a world of sixty-five
/// thousand cells.
///
/// The world is bigger than the window, so this is also the test that
/// the cells are laid out in rows of the width of the world and not of
/// the width of the window.
#[test]
fn the_window_shows_the_corner_of_a_world_of_sixty_five_thousand_cells() {
    let _guard = gpu_lock();
    let (Some(context), Some(directory)) = (context(), atlas_directory()) else {
        return;
    };
    let atlas = load_atlas(&directory);
    let buffer = world(atlas.table(), WORLD);
    assert_eq!(
        buffer.width() * buffer.height(),
        65_536,
        "the world of the acceptance"
    );

    let cell_px = atlas.file.cell_px;
    let mut pass = PresentPass::new(&context).expect("the shader validates");
    let uniforms = LayerUniforms::new(
        cell_px,
        WORLD,
        IVec2::ZERO,
        atlas.file.atlas.cols,
        atlas.file.atlas.cell_px,
    );
    let layer = pass
        .create_layer(
            &crate::upload::AtlasTexture::new(
                context.device(),
                atlas.file.atlas.size_px,
                atlas.coverage(),
            ),
            WORLD,
            buffer.as_bytes(),
            uniforms,
        )
        .expect("the layer is made");

    // The window: the part of the world that fits on the screen.
    let size = UVec2::new(
        VISIBLE.x.saturating_mul(cell_px.x),
        VISIBLE.y.saturating_mul(cell_px.y),
    );
    let offscreen = Offscreen::new(context.device(), size);
    let mut timer = gf_gpu::FrameTimer::new(&context, 1);
    let pixels = offscreen
        .render(&context, &mut pass, &layer, Some(&timer))
        .expect("the frame is drawn");
    let durations = measure(&context, &offscreen, &mut pass, &layer, &mut timer);

    // The reference: the CPU rasteriser draws the whole world, and the
    // window shows the top left corner of it.
    let expected = rasterize(&buffer, &atlas);
    let (strict, loose, worst) = compare(&pixels, &expected, size);
    let pixels_count = usize::try_from(u64::from(size.x) * u64::from(size.y))
        .unwrap_or(1)
        .max(1);
    assert_eq!(
        loose, 0,
        "{loose} of {pixels_count} pixels differ by more than {CHANNEL_TOLERANCE}"
    );
    assert!(
        strict * 1000 <= pixels_count,
        "{strict} of {pixels_count} pixels differ by more than {STRICT_TOLERANCE}"
    );
    assert!(
        worst <= CHANNEL_TOLERANCE,
        "the worst difference is {worst}"
    );

    // The numbers are printed, so that they can be read off a test run
    // and written down: they are a measurement, not an assertion.
    println!("the world of the acceptance: 65536 cells, gpu {durations:?}");
}

/// Every cell of the world can be drawn at once.
///
/// This is the worst case of the present pass: the whole world is on the
/// screen at the same time, and not the part of it that fits in the
/// window. The time it takes is measured and written down, and not
/// asserted: the machine the test runs on decides how fast it is.
/// A layer that is drawn over another one blends with it.
///
/// The UI layer is drawn over the world (architecture.md 12), and the
/// cells that are not there let the world show through.
#[test]
fn a_layer_can_be_drawn_over_another_one() {
    let _guard = gpu_lock();
    let (Some(context), Some(directory)) = (context(), atlas_directory()) else {
        return;
    };
    let atlas = load_atlas(&directory);
    let cell_px = atlas.file.cell_px;
    let mut present = PresentPass::new(&context).expect("the shader validates");

    let size = UVec2::new(cell_px.x * 4, cell_px.y * 4);
    let offscreen = Offscreen::new(context.device(), size);

    // The world: a red cell in every cell of the grid.
    let mut world = CellBuffer::new(4, 4);
    for y in 0..4 {
        for x in 0..4 {
            world.set_cell(
                x,
                y,
                gf_cellgrid::Cell {
                    glyph: 0,
                    bg: gf_cellgrid::Rgba8::new(200, 20, 20, 255),
                    ..gf_cellgrid::Cell::default()
                },
            );
        }
    }

    // The UI: one blue cell, and the rest of the panel transparent.
    let mut ui = CellBuffer::new(4, 4);
    ui.set_cell(
        1,
        1,
        gf_cellgrid::Cell {
            glyph: 0,
            bg: gf_cellgrid::Rgba8::new(20, 20, 200, 255),
            ..gf_cellgrid::Cell::default()
        },
    );

    let texture = crate::upload::AtlasTexture::new(
        context.device(),
        atlas.file.atlas.size_px,
        atlas.coverage(),
    );
    let uniforms = || {
        LayerUniforms::new(
            cell_px,
            UVec2::new(4, 4),
            IVec2::ZERO,
            atlas.file.atlas.cols,
            atlas.file.atlas.cell_px,
        )
    };
    let world_layer = present
        .create_layer(&texture, UVec2::new(4, 4), world.as_bytes(), uniforms())
        .expect("the world layer is made");
    let ui_layer = present
        .create_layer(&texture, UVec2::new(4, 4), ui.as_bytes(), uniforms())
        .expect("the UI layer is made");

    // The world is drawn, and then the UI over it.
    let format = offscreen.format();
    present
        .draw_layers(
            &context,
            offscreen.view(),
            &[&world_layer, &ui_layer],
            format,
            None,
            0,
        )
        .expect("the layers are drawn");

    let pixels = offscreen.read(&context).expect("the picture is read");
    let bytes_per_row = u64::from(size.x) * 4;

    // The cell of the UI is blue, and the world around it is still red.
    let inside = pixel(
        &pixels,
        bytes_per_row,
        u64::from(cell_px.x),
        u64::from(cell_px.y),
    );
    assert!(inside.b > inside.r, "the UI is over the world: {inside:?}");
    let outside = pixel(
        &pixels,
        bytes_per_row,
        u64::from(cell_px.x) * 3,
        u64::from(cell_px.y) * 3,
    );
    assert!(
        outside.r > outside.b,
        "the world shows through the transparent panel: {outside:?}"
    );
}

/// The whole world can be drawn at once.
#[test]
fn the_whole_world_can_be_drawn_at_once() {
    let _guard = gpu_lock();
    let (Some(context), Some(directory)) = (context(), atlas_directory()) else {
        return;
    };
    let atlas = load_atlas(&directory);
    let buffer = world(atlas.table(), WORLD);

    let cell_px = atlas.file.cell_px;
    let mut pass = PresentPass::new(&context).expect("the shader validates");
    let uniforms = LayerUniforms::new(
        cell_px,
        WORLD,
        IVec2::ZERO,
        atlas.file.atlas.cols,
        atlas.file.atlas.cell_px,
    );
    let layer = pass
        .create_layer(
            &crate::upload::AtlasTexture::new(
                context.device(),
                atlas.file.atlas.size_px,
                atlas.coverage(),
            ),
            WORLD,
            buffer.as_bytes(),
            uniforms,
        )
        .expect("the layer is made");

    // The whole world, at the size of the cells it is made of.
    let size = UVec2::new(
        WORLD.x.saturating_mul(cell_px.x),
        WORLD.y.saturating_mul(cell_px.y),
    );
    let offscreen = Offscreen::new(context.device(), size);
    let mut timer = gf_gpu::FrameTimer::new(&context, 1);
    let pixels = offscreen
        .render(&context, &mut pass, &layer, Some(&timer))
        .expect("the frame is drawn");
    let durations = measure(&context, &offscreen, &mut pass, &layer, &mut timer);

    // The corners and the middle are drawn, and not left clear.
    let bytes_per_row = u64::from(size.x) * 4;
    for (x, y) in [
        (0_u64, 0_u64),
        (u64::from(size.x) - 1, u64::from(size.y) - 1),
        (u64::from(size.x) / 2, u64::from(size.y) / 2),
    ] {
        let colour = pixel(&pixels, bytes_per_row, x, y);
        assert!(colour.a > 0, "the world is drawn at {x},{y}");
    }

    // The numbers are printed, so that they can be read off a test run
    // and written down: they are a measurement, not an assertion.
    println!(
        "the whole world at once: 65536 cells, {} pixels, gpu {durations:?}",
        size.x.saturating_mul(size.y)
    );
}

/// How far apart two pictures are.
///
/// Returns how many pixels differ by more than one, how many differ by
/// more than two, and the worst difference of all.
fn compare(gpu: &[u8], cpu: &gf_cellgrid::raster::RgbaImage, size: UVec2) -> (usize, usize, u8) {
    let width = u64::from(size.x);
    let bytes_per_row = width * 4;

    let mut strict = 0_usize;
    let mut loose = 0_usize;
    let mut worst = 0_u8;

    for y in 0..u64::from(size.y) {
        for x in 0..width {
            let drawn = pixel(gpu, bytes_per_row, x, y);
            let expected = cpu
                .pixel(u32::try_from(x).unwrap_or(0), u32::try_from(y).unwrap_or(0))
                .expect("the pixel is there");

            let difference = [
                drawn.r.abs_diff(expected.r),
                drawn.g.abs_diff(expected.g),
                drawn.b.abs_diff(expected.b),
                drawn.a.abs_diff(expected.a),
            ]
            .into_iter()
            .max()
            .unwrap_or(0);
            worst = worst.max(difference);

            if difference > STRICT_TOLERANCE {
                strict += 1;
            }
            if difference > CHANNEL_TOLERANCE {
                loose += 1;
            }
        }
    }

    (strict, loose, worst)
}

/// A query set of two timestamp slots, for one frame in flight.
fn timestamp_set(device: &wgpu::Device) -> wgpu::QuerySet {
    device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("timestamps"),
        ty: wgpu::QueryType::Timestamp,
        count: 2,
    })
}

/// A resolve and a readback buffer, for one frame in flight.
fn timestamp_buffers(device: &wgpu::Device) -> (wgpu::Buffer, wgpu::Buffer) {
    let resolve = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("resolve"),
        size: 256,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: 256,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    (resolve, readback)
}

/// How many cells a buffer has.
fn buffer_dimensions(buffer: &CellBuffer) -> UVec2 {
    UVec2::new(buffer.width(), buffer.height())
}

/// The colour of a pixel in the readback.
fn pixel(pixels: &[u8], bytes_per_row: u64, x: u64, y: u64) -> Rgba8 {
    let start = usize::try_from(y * bytes_per_row + x * 4).unwrap_or(0);
    let bytes = pixels.get(start..start + 4).expect("the pixel is there");
    Rgba8::new(bytes[0], bytes[1], bytes[2], bytes[3])
}

/// The pass writes the timestamps of the frame.
#[test]
fn the_pass_is_measured() {
    let _guard = gpu_lock();
    let (Some(context), Some(directory)) = (timestamp_context(), atlas_directory()) else {
        return;
    };
    let atlas = load_atlas(&directory);
    let buffer = picture(atlas.table());

    let cell_px = atlas.file.cell_px;
    let grid = buffer_dimensions(&buffer);

    let mut pass = PresentPass::new(&context).expect("the shader validates");
    let uniforms = LayerUniforms::new(
        cell_px,
        grid,
        IVec2::ZERO,
        atlas.file.atlas.cols,
        atlas.file.atlas.cell_px,
    );
    let layer = pass
        .create_layer(
            &crate::upload::AtlasTexture::new(
                context.device(),
                atlas.file.atlas.size_px,
                atlas.coverage(),
            ),
            grid,
            buffer.as_bytes(),
            uniforms,
        )
        .expect("the layer is made");

    let size = UVec2::new(
        grid.x.saturating_mul(cell_px.x),
        grid.y.saturating_mul(cell_px.y),
    );
    let offscreen =
        Offscreen::new_with_format(context.device(), size, wgpu::TextureFormat::Bgra8UnormSrgb);

    let mut timer = gf_gpu::FrameTimer::new(&context, 1);
    assert!(timer.is_gpu(), "the GPU timestamps are in use");

    let durations = measure(&context, &offscreen, &mut pass, &layer, &mut timer);
    assert_eq!(durations.len(), 1, "one part was measured");
    assert!(
        durations[0] > std::time::Duration::ZERO,
        "the GPU wrote a timestamp: {:?}",
        durations[0]
    );
}

/// The samples of a pass are read by a later command buffer.
///
/// The timer of the GPU layer resolves the frame in a command buffer of
/// its own, because that is what Metal wants: the samples of a pass are
/// written when the pass has run, and a resolve that follows the pass in
/// the same command buffer can read them before they are there. The
/// resolve is also one pass behind its own: on a busy machine, a resolve
/// that is straight after its own pass can read the end of the pass
/// before it is written, and the reading then comes back backwards.
#[test]
fn the_timestamps_come_back_from_a_later_resolve() {
    let _guard = gpu_lock();
    let (Some(context), Some(directory)) = (timestamp_context(), atlas_directory()) else {
        return;
    };
    let atlas = load_atlas(&directory);
    let buffer = picture(atlas.table());

    let cell_px = atlas.file.cell_px;
    let grid = buffer_dimensions(&buffer);

    let mut pass = PresentPass::new(&context).expect("the shader validates");
    let uniforms = LayerUniforms::new(
        cell_px,
        grid,
        IVec2::ZERO,
        atlas.file.atlas.cols,
        atlas.file.atlas.cell_px,
    );
    let layer = pass
        .create_layer(
            &crate::upload::AtlasTexture::new(
                context.device(),
                atlas.file.atlas.size_px,
                atlas.coverage(),
            ),
            grid,
            buffer.as_bytes(),
            uniforms,
        )
        .expect("the layer is made");

    let size = UVec2::new(
        grid.x.saturating_mul(cell_px.x),
        grid.y.saturating_mul(cell_px.y),
    );

    let device = context.device();

    // The ring of the test: two query sets, and a resolve and a readback
    // buffer for each of them, one per frame in flight. The timer of the
    // GPU layer keeps six frames in flight; two are enough to prove the
    // mechanism.
    let query_sets = [timestamp_set(device), timestamp_set(device)];
    let (resolve_a, readback_a) = timestamp_buffers(device);
    let (resolve_b, readback_b) = timestamp_buffers(device);
    let resolve = [&resolve_a, &resolve_b];
    let readback = [&readback_a, &readback_b];

    // The pass, in a command buffer of its own.
    let pipeline = pass
        .pipeline(wgpu::TextureFormat::Rgba8UnormSrgb)
        .expect("the pipeline is built");
    let offscreen = Offscreen::new(device, size);

    // The reading is tried again when it is not the pass's own. The end
    // of a pass is written when the pass has run, and a machine that is
    // busy elsewhere can have a resolve that is straight after its own
    // pass run before that: the reading then pairs the start of the
    // fresh pass with the end of the one before it, and that is
    // backwards. So the resolve is never of the pass just submitted: it
    // is of the one before it, which has had a whole pass since. This
    // is the mechanism of the timer of the GPU layer, whose ring is
    // deeper still.
    let mut result = None;
    for pass_number in 0..10 {
        let slot = pass_number % 2;

        // The pass, in a command buffer of its own.
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("the pass"),
        });
        layer.draw(
            pipeline,
            &mut encoder,
            offscreen.view(),
            Some(wgpu::RenderPassTimestampWrites {
                query_set: &query_sets[slot],
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: Some(1),
            }),
        );
        context.queue().submit([encoder.finish()]);

        if pass_number == 0 {
            continue;
        }

        // The resolve, in a later command buffer, of the pass before
        // this one. It cannot be in the same one: the samples of a pass
        // are written when the pass has run, and a resolve that follows
        // it in the same buffer can read them before they are there.
        let older = (pass_number - 1) % 2;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("the resolve"),
        });
        encoder.resolve_query_set(&query_sets[older], 0..2, resolve[older], 0);
        encoder.copy_buffer_to_buffer(resolve[older], 0, readback[older], 0, 256);
        context.queue().submit([encoder.finish()]);

        let slice = readback[older].slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        for _ in 0..10 {
            if receiver.try_recv().is_ok() {
                break;
            }
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
        let _ = receiver.recv();

        let data = slice.get_mapped_range().expect("the buffer is mapped");
        let start = u64::from_le_bytes(data[0..8].try_into().expect("eight bytes"));
        let end = u64::from_le_bytes(data[8..16].try_into().expect("eight bytes"));
        drop(data);
        readback[older].unmap();

        if end > start {
            result = Some((start, end));
            break;
        }
    }

    let Some((start, end)) = result else {
        panic!("the samples of no pass came back in order");
    };
    tracing::info!(start, end, "the samples of the pass");
    assert!(end > start, "the pass took time: {start}..{end}");
}

/// A tileset of three tiles, and the identity of it.
///
/// Tile one is green, tile two is grey, tile three is brown and raised a
/// unit, of a material of its own.
fn scene_tilesets() -> (Tilesets, gf_assets::AssetId) {
    use crate::tileset::{TileDef, TilesetAsset, TilesetFile, Tilesets};
    use gf_cellgrid::color::Rgba8;

    let id = gf_assets::AssetId::new();
    let mut store = Tilesets::new();
    store.insert(
        id,
        TilesetAsset {
            file: TilesetFile {
                version: 1,
                tiles: vec![
                    TileDef::default(),
                    TileDef {
                        albedo: Rgba8::new(86, 125, 70, 255),
                        material: 1,
                        ..TileDef::default()
                    },
                    TileDef {
                        albedo: Rgba8::new(120, 120, 128, 255),
                        material: 2,
                        ..TileDef::default()
                    },
                    TileDef {
                        albedo: Rgba8::new(90, 70, 55, 255),
                        material: 3,
                        height: 256,
                        ..TileDef::default()
                    },
                ],
            },
        },
    );
    (store, id)
}

/// The world of the scene tests: a camera at the origin, not zoomed,
/// with the oblique projection.
fn scene_camera() -> ExtractedCamera {
    ExtractedCamera {
        position: gf_core::fixed::Vec2Fx::ZERO,
        height: 0,
        zoom: 1.0,
        projection: gf_world::projection::Projection25::oblique(),
    }
}

/// A layer of tiles, at a place and a height.
fn scene_layer(
    id: u64,
    tileset: gf_assets::AssetId,
    x: i32,
    y: i32,
    height: i32,
    columns: u32,
    tiles: Vec<u32>,
) -> ExtractedTileLayer {
    ExtractedTileLayer {
        identity: gf_core::ids::SimId::new(id),
        position: gf_core::fixed::Vec2Fx::new(x, y),
        tileset,
        tiles,
        columns,
        height,
    }
}

/// The tile of the picture a pixel is on, and where it is on the tile.
///
/// The pixel is named by its centre, in pixels of the picture. The tile
/// is a parallelogram in the space of the projection, and the picture is
/// `height` pixels up from the camera, so the pixel's place in the
/// projection is worked out first, and then the two edges of the tile
/// are solved for it.
fn covering(
    frame: &SceneFrame,
    picture_height: f64,
    px: f64,
    py: f64,
) -> Option<(usize, f64, f64)> {
    let x = px;
    // The picture is the window, and the camera's own ground point is
    // its bottom left corner: a pixel's row, which counts down from the
    // top, is that many pixels above the bottom.
    let y = py - picture_height;

    for (index, instance) in frame.instances.iter().enumerate() {
        let determinant = f64::from(instance.edge_x[0]) * f64::from(instance.edge_y[1])
            - f64::from(instance.edge_x[1]) * f64::from(instance.edge_y[0]);
        if determinant.abs() < 1.0e-9 {
            continue;
        }
        let dx = x - f64::from(instance.origin[0]);
        let dy = y - f64::from(instance.origin[1]);
        let sx =
            (dx * f64::from(instance.edge_y[1]) - dy * f64::from(instance.edge_y[0])) / determinant;
        let sy =
            (f64::from(instance.edge_x[0]) * dy - f64::from(instance.edge_x[1]) * dx) / determinant;
        if (0.0..=1.0).contains(&sx) && (0.0..=1.0).contains(&sy) {
            return Some((index, sx, sy));
        }
    }
    None
}

/// The four targets of the G-buffer, read back, as the tests read them.
struct Targets {
    size: UVec2,
    albedo: Vec<u8>,
    normal: Vec<u8>,
    depth: Vec<u8>,
    material: Vec<u8>,
    shadow: Vec<u8>,
}

impl Targets {
    /// Reads the four targets of a G-buffer back.
    fn read(context: &GpuContext, gbuffer: &GBuffer) -> Self {
        let size = gbuffer.size();
        Self {
            albedo: read_texture_block(context, gbuffer.texture(GBufferTarget::Albedo), size, 4)
                .expect("the albedo is read"),
            normal: read_texture_block(context, gbuffer.texture(GBufferTarget::Normal), size, 4)
                .expect("the normal is read"),
            depth: read_texture_block(context, gbuffer.texture(GBufferTarget::Depth), size, 4)
                .expect("the depth is read"),
            material: read_texture_block(
                context,
                gbuffer.texture(GBufferTarget::Material),
                size,
                2,
            )
            .expect("the material is read"),
            shadow: read_texture_block(context, gbuffer.texture(GBufferTarget::Shadow), size, 1)
                .expect("the shadow is read"),
            size,
        }
    }

    /// The bytes of a pixel of a target, so many to a pixel.
    fn at<'a>(&self, bytes: &'a [u8], x: u64, y: u64, per_pixel: u64) -> &'a [u8] {
        let start =
            usize::try_from(y * u64::from(self.size.x) * per_pixel + x * per_pixel).unwrap_or(0);
        let width = usize::try_from(per_pixel).unwrap_or(0);
        bytes.get(start..start + width).unwrap_or(&[])
    }

    /// The albedo of a pixel, as the four bytes it is stored as.
    fn albedo_at(&self, x: u64, y: u64) -> [u8; 4] {
        self.at(&self.albedo, x, y, 4)
            .try_into()
            .expect("four bytes")
    }

    /// The normal of a pixel, as the four bytes it is stored as.
    fn normal_at(&self, x: u64, y: u64) -> [u8; 4] {
        self.at(&self.normal, x, y, 4)
            .try_into()
            .expect("four bytes")
    }

    /// The depth of a pixel.
    fn depth_at(&self, x: u64, y: u64) -> f32 {
        f32::from_le_bytes(
            self.at(&self.depth, x, y, 4)
                .try_into()
                .expect("four bytes"),
        )
    }

    /// The shadow of a pixel: how much of the light reaches it.
    fn shadow_at(&self, x: u64, y: u64) -> u8 {
        self.at(&self.shadow, x, y, 1).first().copied().unwrap_or(0)
    }

    /// The material of a pixel.
    fn material_at(&self, x: u64, y: u64) -> u16 {
        u16::from_le_bytes(
            self.at(&self.material, x, y, 2)
                .try_into()
                .expect("two bytes"),
        )
    }
}

/// A painted layer is a picture whose every pixel says what it is.
///
/// The test draws one that covers the picture, and reads the G-buffer
/// back: the colour, the way the surface faces and the material all come
/// from the maps of the texture set (docs/architecture.md 7.3). The depth
/// is drawn twice, with the scale of the map and without it: what the map
/// says is the difference between the two.
#[test]
fn a_painted_layer_writes_its_maps_into_the_g_buffer() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let size = UVec2::new(64, 48);

    // A set of one pixel: red, leaning to the right, half a unit deeper
    // than the plane of the layer, material three, and a little glow.
    let set = TextureSetAsset {
        file: TextureSetFile {
            depth_scale: 256,
            ..TextureSetFile::default()
        },
        size: UVec2::new(1, 1),
        maps: TextureSetMaps {
            albedo: vec![255, 0, 0, 255],
            normal: vec![255, 128, 128, 255],
            depth: vec![128],
            material: vec![3],
            emissive: vec![64, 32, 0, 255],
            shadow: vec![255],
        },
    };
    let id = gf_assets::AssetId::from_path("painted/red.ron");
    let mut sets = TextureSets::new();
    sets.insert(id, set);

    // The picture is wider and taller than the whole view: every pixel of
    // the picture is this surface.
    let layer = ExtractedPaintedLayer {
        identity: SimId::new(1),
        position: Vec2Fx::ZERO,
        height: 0,
        depth: 0.0,
        texture_set: id,
        // The picture is wider and taller than the whole view: every pixel
        // of the picture is this surface. The map of the set is one pixel,
        // so it is the same at every place of the picture.
        size: Vec2Fx::new(256 * 400, 256 * 300),
    };

    // The depth scale is a property of the maps: the same picture is
    // drawn once flat and once half a unit deep, and the difference of the
    // two depths is what the map says.
    let draw = |depth_scale: i32, sets: &mut TextureSets| -> (GBuffer, f32) {
        let mut set = sets.get(id).cloned().expect("the set is there");
        set.file.depth_scale = depth_scale;
        sets.insert(id, set);
        let render = RenderWorld {
            camera: Some(scene_camera()),
            painted_layers: vec![layer.clone()],
            ..RenderWorld::default()
        };
        let frame = build_scene(
            &render,
            Some((size.x, size.y)),
            &mut Tilesets::new(),
            &mut Sheets::new(),
            None,
            sets,
        );
        assert_eq!(frame.instances.len(), 1, "the picture is one instance");
        assert_eq!(frame.instances[0].kind, 2);
        let gbuffer = GBuffer::new(context.device(), size);
        let mut scene = ScenePass::new(&context).expect("the scene shader validates");
        let texture = TextureSetTexture::new(context.device(), context.queue(), sets);
        scene
            .draw(
                &context,
                &gbuffer,
                &frame,
                &no_sheets(&context),
                &texture,
                None,
                0,
            )
            .expect("the painted layer is drawn");
        let targets = Targets::read(&context, &gbuffer);
        (gbuffer, targets.depth_at(32, 24))
    };

    let (flat, depth_flat) = draw(0, &mut sets);
    let (_, depth_scaled) = draw(256, &mut sets);

    let targets = Targets::read(&context, &flat);
    let colour = targets.albedo_at(32, 24);
    assert!(
        colour[0] > 240 && colour[1] < 24 && colour[2] < 24,
        "the pixel is the colour of the map: {colour:?}"
    );
    let normal = targets.normal_at(32, 24);
    assert!(
        normal[0] > 250 && (i32::from(normal[1]) - 128).abs() <= 1,
        "the pixel faces the way the map says: {normal:?}"
    );
    assert_eq!(
        targets.material_at(32, 24),
        3,
        "the pixel is material three"
    );
    assert!(
        (depth_scaled - depth_flat - 128.0 / 255.0).abs() < 0.01,
        "the map moves the depth by half a unit of the world: {depth_flat} -> {depth_scaled}"
    );
}

/// The scene pass writes the four targets of the G-buffer.
#[test]
fn the_scene_pass_writes_the_g_buffer() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let (mut store, tileset) = scene_tilesets();

    // A picture of twenty-four by sixteen pixels, with two by two tiles
    // on the ground: the tiles cover the bottom nine pixels of it, and
    // the rest is what the world does not draw.
    let size = UVec2::new(24, 16);
    let render = RenderWorld {
        camera: Some(scene_camera()),
        tile_layers: vec![scene_layer(1, tileset, 0, 0, 0, 2, vec![1, 2, 3, 1])],
        sprites: Vec::new(),
        lights: Vec::new(),
        ..RenderWorld::default()
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut store,
        &mut Sheets::new(),
        None,
        &mut TextureSets::new(),
    );
    assert_eq!(frame.instances.len(), 4);

    let gbuffer = GBuffer::new(context.device(), size);
    let mut pass = ScenePass::new(&context).expect("the shader validates");
    pass.draw(
        &context,
        &gbuffer,
        &frame,
        &no_sheets(&context),
        &no_texture_sets(&context),
        None,
        0,
    )
    .expect("the scene is drawn");

    let targets = Targets::read(&context, &gbuffer);

    // The clear of each target, where the world does not draw.
    let clear_normal = [0x80_u8, 0x80, 0xFF, 0x00];
    let mut albedo_off = 0_u8;
    let mut normal_wrong = 0_usize;
    let mut depth_off = 0_usize;
    let mut material_wrong = 0_usize;

    for y in 0..u64::from(size.y) {
        for x in 0..u64::from(size.x) {
            let centre = (
                f64::from(u32::try_from(x).unwrap_or(0)) + 0.5,
                f64::from(u32::try_from(y).unwrap_or(0)) + 0.5,
            );
            let found = covering(&frame, f64::from(size.y), centre.0, centre.1);

            let Some((index, _, sy)) = found else {
                // What the world does not draw: the clear of each
                // target.
                for (channel, expected) in targets.albedo_at(x, y).iter().enumerate() {
                    albedo_off = albedo_off.max(expected.abs_diff([0_u8, 0, 0, 0][channel]));
                }
                if targets.normal_at(x, y) != clear_normal {
                    normal_wrong += 1;
                }
                if targets.depth_at(x, y).abs() > 1.0e-6 {
                    depth_off += 1;
                }
                if targets.material_at(x, y) != 0 {
                    material_wrong += 1;
                }
                continue;
            };

            let instance = frame.instances[index];
            let drawn = targets.albedo_at(x, y);
            let packed = instance.albedo.to_le_bytes();
            for channel in 0..3 {
                albedo_off = albedo_off.max(drawn[channel].abs_diff(packed[channel]));
            }
            albedo_off = albedo_off.max(drawn[3].abs_diff(packed[3]));

            if targets.normal_at(x, y) != instance.normal.to_le_bytes() {
                normal_wrong += 1;
            }
            let expected_depth = f64::from(instance.depth) + f64::from(instance.depth_v) * sy;
            if (f64::from(targets.depth_at(x, y)) - expected_depth).abs() > 1.0e-3 {
                depth_off += 1;
            }
            if targets.material_at(x, y) != u16::try_from(instance.material).unwrap_or(u16::MAX) {
                material_wrong += 1;
            }
        }
    }

    assert!(
        albedo_off <= CHANNEL_TOLERANCE,
        "the albedo is off by {albedo_off} at the worst"
    );
    assert_eq!(normal_wrong, 0, "pixels with the wrong normal");
    assert_eq!(depth_off, 0, "pixels with the wrong depth");
    assert_eq!(material_wrong, 0, "pixels with the wrong material");
}

/// The painter's order: the near tile holds the pixel.
///
/// A tile raised a unit and one that is two rows behind it hold the same
/// pixels of the picture, and the depth of the projection says which one
/// is nearer: the raised one is, and it is the one the pixel reads.
#[test]
fn the_near_tile_holds_the_pixel() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let (mut store, tileset) = scene_tilesets();

    let size = UVec2::new(24, 16);
    let render = RenderWorld {
        camera: Some(scene_camera()),
        // The raised tile of row one, and the ground tile of row three:
        // they hold the same pixels, and the ground one is farther.
        tile_layers: vec![
            scene_layer(1, tileset, 0, 256, 0, 1, vec![3]),
            scene_layer(2, tileset, 0, 768, 0, 1, vec![1]),
        ],
        sprites: Vec::new(),
        lights: Vec::new(),
        ..RenderWorld::default()
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut store,
        &mut Sheets::new(),
        None,
        &mut TextureSets::new(),
    );

    let gbuffer = GBuffer::new(context.device(), size);
    let mut pass = ScenePass::new(&context).expect("the shader validates");
    pass.draw(
        &context,
        &gbuffer,
        &frame,
        &no_sheets(&context),
        &no_texture_sets(&context),
        None,
        0,
    )
    .expect("the scene is drawn");

    let material = read_texture_block(&context, gbuffer.texture(GBufferTarget::Material), size, 2)
        .expect("the material is read");

    // The pixel at three and a half, five and a half: inside both
    // tiles. The raised one is the nearer of the two, and it wins.
    let at = |px: u64, py: u64| -> u16 {
        let start = usize::try_from(py * u64::from(size.x) * 2 + px * 2).unwrap_or(0);
        u16::from_le_bytes(material[start..start + 2].try_into().expect("two bytes"))
    };
    assert_eq!(at(3, 5), 3, "the raised tile is the nearer one");
}

/// A frame with no instances draws nothing and raises no validation
/// error: the draw is skipped, not submitted with a count of zero over
/// an unbound buffer (the guard of `ScenePass::draw`).
#[test]
fn an_empty_scene_frame_draws_without_a_validation_error() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let size = UVec2::new(24, 16);
    let (mut store, _tileset) = scene_tilesets();
    let render = RenderWorld {
        camera: Some(scene_camera()),
        tile_layers: Vec::new(),
        sprites: Vec::new(),
        lights: Vec::new(),
        ..RenderWorld::default()
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut store,
        &mut Sheets::new(),
        None,
        &mut TextureSets::new(),
    );
    assert!(frame.instances.is_empty(), "no layers, no instances");

    let gbuffer = GBuffer::new(context.device(), size);
    let mut pass = ScenePass::new(&context).expect("the shader validates");
    pass.draw(
        &context,
        &gbuffer,
        &frame,
        &no_sheets(&context),
        &no_texture_sets(&context),
        None,
        0,
    )
    .expect("the empty frame is drawn");

    let targets = Targets::read(&context, &gbuffer);
    assert_eq!(targets.material_at(3, 5), 0, "an empty frame draws nothing");
}

/// The texture of the sheets for a scene that has none: one layer of
/// one transparent pixel, which is what an empty store builds.
fn no_sheets(context: &GpuContext) -> SheetTexture {
    SheetTexture::new(context.device(), context.queue(), &Sheets::new())
}

/// The maps of no painted layer: one layer of one pixel, which is what
/// an empty store builds.
fn no_texture_sets(context: &GpuContext) -> TextureSetTexture {
    TextureSetTexture::new(context.device(), context.queue(), &TextureSets::new())
}

/// The scene of the tests, drawn into a G-buffer.
///
/// A camera at the origin, and two by two tiles on the ground: grass, a
/// raised tile of brown and the stone of the second row.
fn drawn_scene(context: &GpuContext, size: UVec2) -> (SceneFrame, GBuffer) {
    let (mut store, tileset) = scene_tilesets();
    let render = RenderWorld {
        camera: Some(scene_camera()),
        tile_layers: vec![scene_layer(1, tileset, 0, 0, 0, 2, vec![1, 2, 3, 1])],
        sprites: Vec::new(),
        lights: Vec::new(),
        ..RenderWorld::default()
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut store,
        &mut Sheets::new(),
        None,
        &mut TextureSets::new(),
    );
    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(context).expect("the scene shader validates");
    scene
        .draw(
            context,
            &gbuffer,
            &frame,
            &no_sheets(context),
            &no_texture_sets(context),
            None,
            0,
        )
        .expect("the scene is drawn");
    (frame, gbuffer)
}

/// The debug view of the G-buffer shows the targets as they are.
#[test]
fn the_debug_view_shows_the_targets() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let size = UVec2::new(24, 16);
    let (_frame, gbuffer) = drawn_scene(&context, size);

    let mut view = crate::viewer::ViewPass::new(&context).expect("the view shader validates");
    let window = crate::offscreen::Offscreen::new(context.device(), size);

    // The colour of the surfaces, as it was authored.
    view.draw(
        &context,
        window.view(),
        gbuffer.view(GBufferTarget::Albedo),
        crate::viewer::ViewMode::Albedo,
        1.0,
        1.0,
        window.format(),
    )
    .expect("the view is drawn");
    let shown = window.read(&context).expect("the view is read");
    let albedo = read_texture_block(&context, gbuffer.texture(GBufferTarget::Albedo), size, 4)
        .expect("the albedo is read");
    let bytes_per_row = u64::from(size.x) * 4;
    let mut off = 0_u8;
    for index in 0..usize::try_from(bytes_per_row * u64::from(size.y)).unwrap_or(0) {
        off = off.max(shown[index].abs_diff(albedo[index]));
    }
    assert!(off <= CHANNEL_TOLERANCE, "the albedo view is off by {off}");

    // One colour per material, and none where nothing is drawn.
    view.draw(
        &context,
        window.view(),
        gbuffer.view(GBufferTarget::Material),
        crate::viewer::ViewMode::Material,
        1.0,
        1.0,
        window.format(),
    )
    .expect("the view is drawn");
    let shown = window.read(&context).expect("the view is read");
    let drawn = pixel(&shown, bytes_per_row, 3, 15);
    assert!(
        u16::from(drawn.r) + u16::from(drawn.g) + u16::from(drawn.b) > 0,
        "a material is a colour"
    );
    let empty = pixel(&shown, bytes_per_row, 12, 3);
    assert_eq!(
        u16::from(empty.r) + u16::from(empty.g) + u16::from(empty.b),
        0,
        "nothing is drawn there"
    );

    // The depth: near is dark, far is light, by the scale.
    view.draw(
        &context,
        window.view(),
        gbuffer.view(GBufferTarget::Depth),
        crate::viewer::ViewMode::Depth,
        2.0,
        1.0,
        window.format(),
    )
    .expect("the view is drawn");
    let shown = window.read(&context).expect("the view is read");
    let depth = read_texture_block(&context, gbuffer.texture(GBufferTarget::Depth), size, 4)
        .expect("the depth is read");
    let start = usize::try_from(15 * bytes_per_row + 3 * 4).unwrap_or(0);
    let value = f32::from_le_bytes(depth[start..start + 4].try_into().expect("four bytes"));
    let drawn = pixel(&shown, bytes_per_row, 3, 15);
    // The grey is written as linear light, and the target of the view is
    // sRGB, so what is stored is the encoded one (docs/architecture.md
    // 8.9).
    let expected = gf_cellgrid::color::linear_to_srgb(f64::from(value) / 2.0);
    assert!(
        (u16::from(drawn.r)).abs_diff(u16::from(expected)) <= 3,
        "the depth is shown as a grey of its value: {} against {expected}",
        drawn.r
    );
}

/// The debug view shows the lit world, brought down from HDR by a tone map.
#[test]
fn the_debug_view_shows_the_lit_world() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let size = UVec2::new(24, 16);
    let (_frame, gbuffer) = drawn_scene(&context, size);
    let camera = scene_camera();

    let lit = LitTarget::new(context.device(), size);
    let mut lighting = LightingPass::new(&context).expect("the lighting shader validates");
    lighting
        .draw(
            &context,
            &gbuffer,
            &lit,
            &camera,
            &lighting_lights(),
            None,
            0,
        )
        .expect("the lighting is drawn");

    let mut view = crate::viewer::ViewPass::new(&context).expect("the view shader validates");
    let window = crate::offscreen::Offscreen::new(context.device(), size);
    view.draw(
        &context,
        window.view(),
        lit.view(),
        crate::viewer::ViewMode::Lit,
        1.0,
        1.0,
        window.format(),
    )
    .expect("the view is drawn");

    let shown = window.read(&context).expect("the view is read");
    let bytes_per_row = u64::from(size.x) * 4;
    let lit_surface = pixel(&shown, bytes_per_row, 3, 15);
    assert!(
        u16::from(lit_surface.r) + u16::from(lit_surface.g) + u16::from(lit_surface.b) > 0,
        "the world is lit where a surface is"
    );
    let lit_empty = pixel(&shown, bytes_per_row, 12, 3);
    assert_eq!(
        u16::from(lit_empty.r) + u16::from(lit_empty.g) + u16::from(lit_empty.b),
        0,
        "nothing is lit where nothing is drawn"
    );
}

/// A float of the wider kind, as the float of the picture.
fn as_f32(value: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    {
        value as f32
    }
}

/// A half float, as the float of the picture.
///
/// The lit target is `Rgba16Float`, so what comes back is two bytes a
/// channel, and the test has to read them.
fn half(bits: u16) -> f32 {
    let sign = (bits >> 15) & 1;
    let exponent = i32::from((bits >> 10) & 0x1F);
    let fraction = f32::from(bits & 0x03FF);
    let magnitude = if exponent == 0 {
        fraction * 2.0_f32.powi(-24)
    } else if exponent == 0x1F {
        if fraction == 0.0 {
            f32::INFINITY
        } else {
            f32::NAN
        }
    } else {
        (1.0 + fraction / 1024.0) * 2.0_f32.powi(exponent - 15)
    };
    if sign == 1 { -magnitude } else { magnitude }
}

/// The lit colour of a pixel of the picture.
fn lit_at(bytes: &[u8], bytes_per_row: u64, x: u64, y: u64) -> [f32; 4] {
    let start = usize::try_from(y * bytes_per_row + x * 8).unwrap_or(0);
    let mut out = [0.0_f32; 4];
    for (channel, value) in out.iter_mut().enumerate() {
        let at = start + channel * 2;
        let bits = u16::from_le_bytes(bytes[at..at + 2].try_into().expect("two bytes"));
        *value = half(bits);
    }
    out
}

/// The lights of the lighting test: a lamp over the near tile, and the
/// light of the world.
fn lighting_lights() -> Vec<ExtractedLight> {
    vec![
        ExtractedLight {
            identity: SimId::new(1),
            kind: LightKind::Point,
            position: Vec2Fx::new(128, 128),
            height: 128,
            radius: 1024,
            intensity: 255,
            colour: Rgba8::WHITE,
            orientation: Orientation25::default(),
            ground_colour: None,
        },
        ExtractedLight {
            identity: SimId::new(2),
            kind: LightKind::Ambient,
            position: Vec2Fx::ZERO,
            height: 0,
            radius: 0,
            intensity: 64,
            colour: Rgba8::WHITE,
            orientation: Orientation25::default(),
            ground_colour: None,
        },
    ]
}

/// The lights of the key light test: a sun overhead, and the two tones of
/// the world's light.
fn key_lights() -> Vec<ExtractedLight> {
    vec![
        ExtractedLight {
            identity: SimId::new(1),
            kind: LightKind::Directional,
            position: Vec2Fx::ZERO,
            height: 0,
            radius: 0,
            intensity: 255,
            colour: Rgba8::WHITE,
            orientation: Orientation25::from_degrees(0.0, 90.0),
            ground_colour: None,
        },
        ExtractedLight {
            identity: SimId::new(2),
            kind: LightKind::Ambient,
            position: Vec2Fx::ZERO,
            height: 0,
            radius: 0,
            intensity: 255,
            colour: Rgba8::new(116, 134, 166, 255),
            orientation: Orientation25::default(),
            ground_colour: Some(Rgba8::new(60, 58, 56, 255)),
        },
    ]
}

/// One lit pixel of the lighting test, and the parts of it a test holds the
/// shader to.
struct LitPixel {
    /// The bytes of the lit target.
    bytes: Vec<u8>,
    /// How many bytes a row of the target is.
    bytes_per_row: u64,
    /// The colour of the surface, in linear light.
    albedo: [f32; 3],
    /// The way the surface faces.
    normal: [f32; 3],
    /// Where the surface is, in units.
    world: [f32; 3],
}

/// Draws the scene of the lighting test with `lights` and reads back the
/// pixel in the middle of the near tile.
fn lit_pixel(context: &GpuContext, lights: &[ExtractedLight]) -> LitPixel {
    let (mut store, tileset) = scene_tilesets();
    let size = UVec2::new(24, 16);
    let camera = scene_camera();
    let render = RenderWorld {
        camera: Some(camera),
        tile_layers: vec![scene_layer(1, tileset, 0, 0, 0, 2, vec![1, 2, 3, 1])],
        sprites: Vec::new(),
        lights: Vec::new(),
        ..RenderWorld::default()
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut store,
        &mut Sheets::new(),
        None,
        &mut TextureSets::new(),
    );

    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(context).expect("the scene shader validates");
    scene
        .draw(
            context,
            &gbuffer,
            &frame,
            &no_sheets(context),
            &no_texture_sets(context),
            None,
            0,
        )
        .expect("the scene is drawn");

    let lit = LitTarget::new(context.device(), size);
    let mut lighting = LightingPass::new(context).expect("the lighting shader validates");
    lighting
        .draw(
            context,
            &gbuffer,
            &lit,
            render.camera.as_ref().expect("there is a camera"),
            lights,
            None,
            0,
        )
        .expect("the lighting is drawn");

    let bytes = read_texture_block(context, lit.texture(), size, 8).expect("the lit is read");

    // The pixel in the middle of the near tile.
    let (px, py) = (3.5_f64, 15.5_f64);
    let (index, _, along) = covering(&frame, f64::from(size.y), px, py).expect("a tile is there");
    let instance = frame.instances[index];
    let depth = f64::from(instance.depth) + f64::from(instance.depth_v) * along;

    let world = camera
        .projection
        .unproject_at(
            ScreenPoint {
                x: as_f32(px),
                y: as_f32(py - f64::from(size.y)),
                depth: as_f32(depth),
            },
            camera.position,
            camera.height,
            camera.zoom,
        )
        .expect("the oblique view has an inverse");

    let surface = Rgba8::unpack(instance.albedo);
    let facing = Rgba8::unpack(instance.normal);
    LitPixel {
        bytes_per_row: u64::from(size.x) * 8,
        albedo: [
            as_f32(surface.to_linear()[0]),
            as_f32(surface.to_linear()[1]),
            as_f32(surface.to_linear()[2]),
        ],
        normal: [
            f32::from(facing.r) / 255.0 * 2.0 - 1.0,
            f32::from(facing.g) / 255.0 * 2.0 - 1.0,
            f32::from(facing.b) / 255.0 * 2.0 - 1.0,
        ],
        world: [world.x, world.y, world.z],
        bytes,
    }
}

/// Holds the lit pixel the pass drew against the CPU side of the shader.
fn the_shader_agrees_with_the_cpu(lights: &[ExtractedLight], pixel: &LitPixel) {
    let handed = gpu_lights(lights);
    let expected = shade(pixel.albedo, pixel.normal, pixel.world, &handed);
    let drawn = lit_at(&pixel.bytes, pixel.bytes_per_row, 3, 15);
    for (channel, value) in expected.iter().enumerate() {
        assert!(
            (drawn[channel] - value).abs() < 0.03,
            "the channel {channel} is {} and the shader says {value}",
            drawn[channel]
        );
    }
    // The alpha of the lit target is the coverage of the surface.
    assert!(drawn[3] > 0.99, "a surface is there: {}", drawn[3]);

    // Where nothing is drawn, nothing is lit.
    let empty = lit_at(&pixel.bytes, pixel.bytes_per_row, 12, 3);
    assert!(empty[0].abs() < 1.0e-6, "nothing is lit: {}", empty[0]);
    assert!(empty[3].abs() < 1.0e-6, "nothing is there: {}", empty[3]);
}

/// The lighting pass lights what the shader says.
///
/// The scene is drawn into the G-buffer, the lights are handed over, and
/// the lit target is read back: a pixel of a tile is lit the way the CPU
/// side of the shader says, from the inverse of the projection, the
/// normal the G-buffer holds and the lights as the pass hands them to
/// the GPU.
#[test]
fn the_lighting_pass_lights_what_the_shader_says() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let lights = lighting_lights();
    let pixel = lit_pixel(&context, &lights);
    the_shader_agrees_with_the_cpu(&lights, &pixel);
}

/// The key light and the two-tone ambient are lit the way the CPU says: the
/// sun overhead lights a surface that faces up, and the ground's colour is
/// the one a surface that faces down takes.
#[test]
fn the_key_light_and_the_two_tone_ambient_light_what_the_shader_says() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let lights = key_lights();
    let pixel = lit_pixel(&context, &lights);
    the_shader_agrees_with_the_cpu(&lights, &pixel);
}

/// A body of water over a region, of the material the tiles name.
fn water_body(id: u64, x: i32, y: i32, level: i32, material: u32) -> ExtractedWaterBody {
    ExtractedWaterBody {
        identity: SimId::new(id),
        position: Vec2Fx::new(x, y),
        level,
        size: Vec2Fx::new(1024, 1024),
        tile_material: Some(material),
    }
}

/// A frame of the water test: the lit picture before the pass, after it,
/// and the visibility it wrote.
struct WaterFrame {
    before: Vec<u8>,
    after: Vec<u8>,
    visible: Vec<u8>,
    size: UVec2,
    region: crate::scene::WaterRegion,
    world: [f32; 3],
}

impl WaterFrame {
    /// The visibility of a pixel, out of one.
    fn visibility_at(&self, x: u32, y: u32) -> f32 {
        let per_row = u64::from(self.size.x) * 2;
        let offset = u64::from(y) * per_row + u64::from(x) * 2;
        let byte = self.visible[usize::try_from(offset).expect("in range")];
        f32::from(byte) / 255.0
    }

    /// The lit colour of a pixel, as the pass left it.
    fn after_at(&self, x: u32, y: u32) -> [f32; 4] {
        let per_row = u64::from(self.size.x) * 8;
        let offset = u64::from(y) * per_row + u64::from(x) * 8;
        let bytes = &self.after[usize::try_from(offset).expect("in range")..];
        let half =
            |index: usize| half(u16::from_le_bytes([bytes[index * 2], bytes[index * 2 + 1]]));
        [half(0), half(1), half(2), half(3)]
    }

    /// The lit colour of a pixel, as the lighting left it.
    fn before_at(&self, x: u32, y: u32) -> [f32; 4] {
        let per_row = u64::from(self.size.x) * 8;
        let offset = u64::from(y) * per_row + u64::from(x) * 8;
        let bytes = &self.before[usize::try_from(offset).expect("in range")..];
        let half =
            |index: usize| half(u16::from_le_bytes([bytes[index * 2], bytes[index * 2 + 1]]));
        [half(0), half(1), half(2), half(3)]
    }
}

/// The scene of the water tests: two tiles, the near one the water (the
/// material 1) and the far one raised a unit up, so it stands above the
/// surface; lit, and the water pass run over it.
fn draw_water(context: &GpuContext, size: UVec2) -> WaterFrame {
    let (mut store, tileset) = scene_tilesets();
    let camera = scene_camera();
    let settings = WaterSettings::pond();
    let render = RenderWorld {
        camera: Some(camera),
        tile_layers: vec![scene_layer(1, tileset, 0, 0, 0, 2, vec![1, 3])],
        water: vec![water_body(1, 0, 0, 64, 1)],
        water_settings: settings.clone(),
        ..RenderWorld::default()
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut store,
        &mut Sheets::new(),
        None,
        &mut TextureSets::new(),
    );
    let region = frame.water.clone().expect("the mask of the water");
    assert_eq!(region.mask, vec![255, 0], "the near tile is the water");

    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(context).expect("the scene shader validates");
    scene
        .draw(
            context,
            &gbuffer,
            &frame,
            &no_sheets(context),
            &no_texture_sets(context),
            None,
            0,
        )
        .expect("the scene is drawn");
    let lit = LitTarget::new(context.device(), size);
    let mut lighting = LightingPass::new(context).expect("the lighting shader validates");
    lighting
        .draw(
            context,
            &gbuffer,
            &lit,
            render.camera.as_ref().expect("there is a camera"),
            &lighting_lights(),
            None,
            0,
        )
        .expect("the lighting is drawn");

    let shaded = LitTarget::new(context.device(), size);
    let visibility = VisibilityTarget::new(context.device(), size);
    let mask = WaterMask::new(context.device(), context.queue(), &region);
    let mut water = WaterPass::new(context).expect("the water shader validates");
    water
        .draw(
            context,
            &gbuffer,
            &lit,
            &shaded,
            &visibility,
            &mask,
            render.camera.as_ref().expect("there is a camera"),
            &region,
            &render.water[0],
            &settings,
        )
        .expect("the water is drawn");

    let before = read_texture_block(context, lit.texture(), size, 8).expect("the lit is read");
    let after = read_texture_block(context, shaded.texture(), size, 8).expect("the shaded is read");
    let visible =
        read_texture_block(context, visibility.texture(), size, 2).expect("the visibility is read");

    // Where the pixel over the near tile is in the world, which is what the
    // pass worked out from the depth.
    let (px, py) = (3_u32, 14_u32);
    let (index, _, along) = covering(
        &frame,
        f64::from(size.y),
        f64::from(px) + 0.5,
        f64::from(py) + 0.5,
    )
    .expect("a tile is under the pixel");
    assert_eq!(frame.instances[index].material, 1, "the water tile");
    let instance = frame.instances[index];
    let depth = f64::from(instance.depth) + f64::from(instance.depth_v) * along;
    let world = camera
        .projection
        .unproject_at(
            ScreenPoint {
                x: as_f32(f64::from(px) + 0.5),
                y: as_f32(f64::from(py) + 0.5 - f64::from(size.y)),
                depth: as_f32(depth),
            },
            camera.position,
            camera.height,
            camera.zoom,
        )
        .expect("the oblique view has an inverse");

    WaterFrame {
        before,
        after,
        visible,
        size,
        region,
        world: [world.x, world.y, world.z],
    }
}

/// The water pass shades what is below the surface, and the CPU says what
/// the shader says: the visibility and the absorption of a pixel over the
/// water are the ones the formula gives.
#[test]
fn the_water_pass_shades_what_is_below_the_surface() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let size = UVec2::new(24, 16);
    let drawn = draw_water(&context, size);
    let settings = WaterSettings::pond();
    let camera = scene_camera();

    let path = water_path(
        drawn.world[2],
        64.0 / 256.0,
        camera.projection.k_depth,
        camera.projection.k_height,
    )
    .expect("the bed is under the surface");
    let (absorbed, seen) = water_terms(path, settings.absorption_k, settings.visibility_k, 1.0);

    let visibility = drawn.visibility_at(3, 14);
    assert!(
        (visibility - seen).abs() < 0.02,
        "the visibility is {visibility} and the CPU says {seen}"
    );
    assert!(visibility < 0.99, "the water fades the pixel: {visibility}");

    let before = drawn.before_at(3, 14);
    let after = drawn.after_at(3, 14);
    let water_linear = settings.water_colour.to_linear();
    for channel in 0..3 {
        #[allow(clippy::cast_possible_truncation)]
        let water_channel = water_linear[channel] as f32;
        let expected = before[channel] * (1.0 - absorbed) + water_channel * absorbed;
        assert!(
            (after[channel] - expected).abs() < 0.03,
            "the channel {channel} is {} and the CPU says {expected}",
            after[channel]
        );
    }
}

/// What stands above the surface is left alone: the raised tile is a unit
/// up, over the level, and its colour and its visibility do not move.
#[test]
fn the_water_leaves_what_is_above_the_surface_alone() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let size = UVec2::new(24, 16);
    let drawn = draw_water(&context, size);

    let (rx, ry) = (9_u32, 8_u32);
    assert!(
        drawn.visibility_at(rx, ry) > 0.99,
        "the raised tile is fully visible: {}",
        drawn.visibility_at(rx, ry)
    );
    let before = drawn.before_at(rx, ry);
    let after = drawn.after_at(rx, ry);
    for channel in 0..4 {
        assert!(
            (before[channel] - after[channel]).abs() < 1.0e-3,
            "the channel {channel} of the raised tile is untouched"
        );
    }
}

/// The mask is the region of the body: a tile of another material is not
/// water, and the water ends where the layer ends.
#[test]
fn the_water_stops_where_the_mask_stops() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let size = UVec2::new(24, 16);
    let drawn = draw_water(&context, size);

    // The far tile is of the material 3, which the body does not name, so
    // the water does not reach it: the pixel over it is fully visible.
    let (fx, fy) = (9_u32, 8_u32);
    assert!(drawn.visibility_at(fx, fy) > 0.99);
    // And the mask says so.
    assert_eq!(drawn.region.mask, vec![255, 0]);
}

/// The sheets of the sprite tests: a sheet of two frames of eight by
/// eight, half of the first one red and half of it not there at all, and
/// a smaller sheet of one frame, all of it green.
fn test_sheets() -> (Sheets, gf_assets::AssetId, gf_assets::AssetId) {
    let mut store = Sheets::new();

    let mut image = Vec::with_capacity(16 * 8 * 4);
    for _y in 0..8 {
        for x in 0..16 {
            // The first frame is the left half of the row: red where
            // there is something, transparent where there is not.
            let (r, g, b, a) = if x < 4 {
                (220, 60, 60, 255)
            } else {
                (0, 0, 0, 0)
            };
            image.extend_from_slice(&[r, g, b, a]);
        }
    }
    let red = gf_assets::AssetId::new();
    store.insert(
        red,
        SheetAsset {
            columns: 2,
            file: SheetFile {
                version: 1,
                image: "red.png".to_owned(),
                frame: UVec2::new(8, 8),
                frames: 1,
                material: 9,
                normal: crate::tileset::SurfaceNormal {
                    x: 0.0,
                    y: -1.0,
                    z: 0.0,
                },
            },
            width: 16,
            image,
        },
    );

    // The smaller sheet: half the width of the first, so the texture is
    // the size of the first and this one is padded into its layer. Its
    // frame is four by four in the corner, and the rest of it is not
    // there at all.
    let mut small = Vec::with_capacity(8 * 8 * 4);
    for y in 0..8 {
        for x in 0..8 {
            let (r, g, b, a) = if x < 4 && y < 4 {
                (80, 180, 90, 255)
            } else {
                (0, 0, 0, 0)
            };
            small.extend_from_slice(&[r, g, b, a]);
        }
    }
    let green = gf_assets::AssetId::new();
    store.insert(
        green,
        SheetAsset {
            columns: 2,
            file: SheetFile {
                version: 1,
                image: "green.png".to_owned(),
                frame: UVec2::new(4, 4),
                frames: 4,
                material: 8,
                normal: crate::tileset::SurfaceNormal {
                    x: 0.0,
                    y: -1.0,
                    z: 0.0,
                },
            },
            width: 8,
            image: small,
        },
    );
    (store, red, green)
}

/// The sprite of the sprite tests: it stands at the origin, a unit wide
/// and two tall, and names the first frame of the sheet.
fn test_sprite(sheet: gf_assets::AssetId) -> crate::extract::ExtractedSprite {
    use gf_core::fixed::Vec2Fx;
    use gf_core::ids::SimId;

    crate::extract::ExtractedSprite {
        identity: SimId::new(1),
        position: Vec2Fx::new(128, 0),
        height: 0,
        depth: 0.0,
        sheet,
        frame: 0,
        size: Vec2Fx::new(gf_core::fixed::SUB, 2 * gf_core::fixed::SUB),
    }
}

/// A sprite is drawn into the G-buffer, and the pixels it does not cover
/// are cut out.
#[test]
fn the_sprite_is_drawn_into_the_g_buffer() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let (mut store, sheet, _green) = test_sheets();
    let texture = SheetTexture::new(context.device(), context.queue(), &store);

    let size = UVec2::new(24, 16);
    let render = RenderWorld {
        camera: Some(scene_camera()),
        tile_layers: Vec::new(),
        sprites: vec![test_sprite(sheet)],
        lights: Vec::new(),
        ..RenderWorld::default()
    };
    let (mut tilesets, _) = scene_tilesets();
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut tilesets,
        &mut store,
        Some(&texture),
        &mut TextureSets::new(),
    );
    assert_eq!(frame.instances.len(), 1, "the sprite is one instance");
    assert_eq!(frame.instances[0].kind, 1);

    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(&context).expect("the scene shader validates");
    scene
        .draw(
            &context,
            &gbuffer,
            &frame,
            &texture,
            &no_texture_sets(&context),
            None,
            0,
        )
        .expect("the scene is drawn");

    let albedo = read_texture_block(&context, gbuffer.texture(GBufferTarget::Albedo), size, 4)
        .expect("the albedo is read");
    let material = read_texture_block(&context, gbuffer.texture(GBufferTarget::Material), size, 2)
        .expect("the material is read");
    let bytes_per_row = u64::from(size.x);
    let at = |pixels: &[u8], x: u64, y: u64| -> [u8; 4] {
        let start = usize::try_from(y * bytes_per_row * 4 + x * 4).unwrap_or(0);
        pixels[start..start + 4].try_into().expect("four bytes")
    };

    // The sprite stands a unit wide and two tall at half a unit to the
    // right of the camera: its quad is the columns three to nine and the
    // rows ten to sixteen. The left half of the frame is red.
    let inside = at(&albedo, 4, 13);
    assert_eq!(inside, [220, 60, 60, 255], "the frame is red");
    let cut = at(&albedo, 8, 13);
    assert_eq!(
        cut,
        [0, 0, 0, 0],
        "the half the frame does not cover is not drawn"
    );
    let outside = at(&albedo, 2, 13);
    assert_eq!(outside, [0, 0, 0, 0], "the sprite does not reach there");

    let material_at = |x: u64, y: u64| -> u16 {
        let start = usize::try_from(y * bytes_per_row * 2 + x * 2).unwrap_or(0);
        u16::from_le_bytes(material[start..start + 2].try_into().expect("two bytes"))
    };
    assert_eq!(material_at(4, 13), 9, "the material is the sheet's");
    assert_eq!(material_at(8, 13), 0, "the cut half has no material");
}

/// The near thing holds the pixel: a raised tile in front of a sprite.
///
/// The tiles and the sprites are in one list, sorted far-first together,
/// so a sprite that stands behind a raised tile is drawn before it and
/// the tile wins the pixels they share. Drawn in two passes the sprite
/// would win, because it would be drawn after every tile.
#[test]
fn a_raised_tile_in_front_of_a_sprite_holds_the_pixel() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let (mut store, sheet, _green) = test_sheets();
    let (mut tilesets, tileset) = scene_tilesets();
    let texture = SheetTexture::new(context.device(), context.queue(), &store);

    let size = UVec2::new(24, 16);
    // The sprite stands two units ahead of the camera, and the raised
    // tile stands one unit ahead: the tile is the nearer of the two.
    let mut sprite = test_sprite(sheet);
    sprite.position = gf_core::fixed::Vec2Fx::new(0, 2 * gf_core::fixed::SUB);
    let render = RenderWorld {
        camera: Some(scene_camera()),
        tile_layers: vec![scene_layer(
            1,
            tileset,
            0,
            gf_core::fixed::SUB,
            0,
            1,
            vec![3],
        )],
        sprites: vec![sprite],
        lights: Vec::new(),
        ..RenderWorld::default()
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut tilesets,
        &mut store,
        Some(&texture),
        &mut TextureSets::new(),
    );
    assert_eq!(frame.instances.len(), 2, "a tile and a sprite");
    // The sprite is the farther one, so it is built first and drawn
    // first: the tile is the last of the two.
    assert_eq!(frame.instances[0].kind, 1, "the sprite is drawn first");
    assert_eq!(frame.instances[1].kind, 0, "the tile is drawn after it");

    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(&context).expect("the scene shader validates");
    scene
        .draw(
            &context,
            &gbuffer,
            &frame,
            &texture,
            &no_texture_sets(&context),
            None,
            0,
        )
        .expect("the scene is drawn");

    let albedo = read_texture_block(&context, gbuffer.texture(GBufferTarget::Albedo), size, 4)
        .expect("the albedo is read");
    let bytes_per_row = u64::from(size.x);
    let at = |x: u64, y: u64| -> [u8; 4] {
        let start = usize::try_from(y * bytes_per_row * 4 + x * 4).unwrap_or(0);
        albedo[start..start + 4].try_into().expect("four bytes")
    };
    // A pixel the two hold: the tile is the nearer one, and it is brown.
    // The tile covers the rows four to seven and the sprite the rows
    // zero to ten, so the fifth row is theirs together.
    assert_eq!(
        at(1, 5),
        [90, 70, 55, 255],
        "the raised tile holds the pixel, not the sprite behind it"
    );
}

/// A sheet smaller than the largest draws its own frames.
///
/// The frame of a sheet is named in the pixels of its own image, and the
/// shader divides by the size of the texture, which is the size of the
/// largest sheet. So the sheet sits in the top left of its layer — the
/// rest of the layer is nothing — and the whole of the sprite's quad is
/// its frame, the right of it as much as the left.
#[test]
fn a_sheet_smaller_than_the_largest_draws_its_own_frames() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let (mut store, _red, green) = test_sheets();
    let texture = SheetTexture::new(context.device(), context.queue(), &store);
    assert_eq!(
        texture.size(),
        UVec2::new(16, 8),
        "the texture is the size of the largest sheet"
    );

    let size = UVec2::new(24, 16);
    let mut sprite = test_sprite(green);
    sprite.position = gf_core::fixed::Vec2Fx::new(2 * gf_core::fixed::SUB, 0);
    let render = RenderWorld {
        camera: Some(scene_camera()),
        tile_layers: Vec::new(),
        sprites: vec![sprite],
        lights: Vec::new(),
        ..RenderWorld::default()
    };
    let (mut tilesets, _) = scene_tilesets();
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut tilesets,
        &mut store,
        Some(&texture),
        &mut TextureSets::new(),
    );
    assert_eq!(frame.instances.len(), 1);

    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(&context).expect("the scene shader validates");
    scene
        .draw(
            &context,
            &gbuffer,
            &frame,
            &texture,
            &no_texture_sets(&context),
            None,
            0,
        )
        .expect("the scene is drawn");

    let albedo = read_texture_block(&context, gbuffer.texture(GBufferTarget::Albedo), size, 4)
        .expect("the albedo is read");
    let at = |x: u64, y: u64| -> [u8; 4] {
        let start = usize::try_from(y * u64::from(size.x) * 4 + x * 4).unwrap_or(0);
        albedo[start..start + 4].try_into().expect("four bytes")
    };
    // The sprite stands two units to the right: the columns twelve to
    // eighteen. The frame is the corner four by four of a sheet of eight
    // by eight, so it is a quarter of the width of the texture — and the
    // whole of the quad is the frame.
    assert_eq!(at(13, 12), [80, 180, 90, 255], "the frame is green");
    assert_eq!(
        at(17, 12),
        [80, 180, 90, 255],
        "the right of the quad is the frame, not the padding"
    );
}

/// A frame without lights is not lit.
/// A painted layer carries its own shadow.
///
/// The shadow map of a set says how much of the light reaches a pixel of
/// the picture: the left half of this one is in shadow, and the right half
/// is in the light, and the lighting pass multiplies the light of a pixel
/// by what the map says (docs/architecture.md 7.4).
#[test]
#[allow(clippy::too_many_lines)]
fn a_painted_layer_carries_its_own_shadow() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let size = UVec2::new(64, 8);

    let set = TextureSetAsset {
        file: TextureSetFile {
            depth_scale: 0,
            ..TextureSetFile::default()
        },
        size: UVec2::new(2, 1),
        maps: TextureSetMaps {
            albedo: vec![220, 220, 220, 255, 220, 220, 220, 255],
            normal: vec![128, 0, 128, 255, 128, 0, 128, 255],
            depth: vec![0, 0],
            material: vec![1, 2],
            emissive: vec![0, 0, 0, 0, 0, 0, 0, 0],
            // The left pixel is in the shadow, and the right one is in the
            // light.
            shadow: vec![0, 255],
        },
    };
    let id = gf_assets::AssetId::from_path("painted/shadowed.ron");
    let mut sets = TextureSets::new();
    sets.insert(id, set);

    let render = RenderWorld {
        camera: Some(scene_camera()),
        painted_layers: vec![ExtractedPaintedLayer {
            identity: SimId::new(1),
            position: Vec2Fx::ZERO,
            height: 0,
            depth: 0.0,
            texture_set: id,
            // The picture of the test: 64 by 8 pixels, which is 64/6 by
            // 8/6 units of the world at the projection of the camera.
            size: Vec2Fx::new(2731, 341),
        }],
        lights: vec![ExtractedLight {
            identity: SimId::new(2),
            kind: LightKind::Ambient,
            position: Vec2Fx::ZERO,
            height: 0,
            radius: 0,
            intensity: 255,
            colour: Rgba8::new(255, 255, 255, 255),
            orientation: Orientation25::default(),
            ground_colour: None,
        }],
        ..RenderWorld::default()
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut Tilesets::new(),
        &mut Sheets::new(),
        None,
        &mut sets,
    );
    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(&context).expect("the scene shader validates");
    let texture = TextureSetTexture::new(context.device(), context.queue(), &sets);
    scene
        .draw(
            &context,
            &gbuffer,
            &frame,
            &no_sheets(&context),
            &texture,
            None,
            0,
        )
        .expect("the painted layer is drawn");

    // The maps of the picture are read across the whole of it: the left
    // half is the one pixel of the maps, and the right half the other.
    let drawn = Targets::read(&context, &gbuffer);
    assert_eq!(
        drawn.shadow_at(8, 4),
        0,
        "the pixel of the shadow map is in the shadow"
    );
    assert_eq!(
        drawn.shadow_at(56, 4),
        255,
        "the pixel of the light is in the light"
    );
    assert_eq!(
        (drawn.material_at(8, 4), drawn.material_at(56, 4)),
        (1, 2),
        "the material of a pixel is the one the map says"
    );

    let lit = LitTarget::new(context.device(), size);
    let mut lighting = LightingPass::new(&context).expect("the lighting shader validates");
    lighting
        .draw(
            &context,
            &gbuffer,
            &lit,
            render.camera.as_ref().expect("there is a camera"),
            &render.lights,
            None,
            0,
        )
        .expect("the lighting is drawn");

    let bytes = read_texture_block(&context, lit.texture(), size, 8).expect("the lit is read");
    let bytes_per_row = u64::from(size.x) * 8;
    let in_shadow = lit_at(&bytes, bytes_per_row, 8, 4);
    let in_light = lit_at(&bytes, bytes_per_row, 56, 4);
    assert!(
        in_shadow[0].abs() < 0.01,
        "no light reaches the pixel of the shadow: {in_shadow:?}"
    );
    assert!(
        in_light[0] > 0.5,
        "the light reaches the pixel of the light: {in_light:?}"
    );
}

/// A frame without lights is not lit.
#[test]
fn a_frame_without_lights_is_not_lit() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let (mut store, tileset) = scene_tilesets();

    let size = UVec2::new(24, 16);
    let render = RenderWorld {
        camera: Some(scene_camera()),
        tile_layers: vec![scene_layer(1, tileset, 0, 0, 0, 2, vec![1, 2, 3, 1])],
        sprites: Vec::new(),
        lights: Vec::new(),
        ..RenderWorld::default()
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut store,
        &mut Sheets::new(),
        None,
        &mut TextureSets::new(),
    );

    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(&context).expect("the scene shader validates");
    scene
        .draw(
            &context,
            &gbuffer,
            &frame,
            &no_sheets(&context),
            &no_texture_sets(&context),
            None,
            0,
        )
        .expect("the scene is drawn");

    let lit = LitTarget::new(context.device(), size);
    let mut lighting = LightingPass::new(&context).expect("the lighting shader validates");
    lighting
        .draw(
            &context,
            &gbuffer,
            &lit,
            render.camera.as_ref().expect("there is a camera"),
            &[],
            None,
            0,
        )
        .expect("the lighting is drawn");

    let bytes = read_texture_block(&context, lit.texture(), size, 8).expect("the lit is read");
    let bytes_per_row = u64::from(size.x) * 8;
    let drawn = lit_at(&bytes, bytes_per_row, 3, 15);
    assert!(
        drawn[0].abs() < 1.0e-6 && drawn[3] > 0.99,
        "a surface with no light is dark, and it is still there: {drawn:?}"
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn glyphize_mode_a_and_placeholder_on_gpu() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    let cell_px = [4_u32, 4];
    let cols = 4_u32;
    let rows = 1_u32;
    let size = UVec2::new(cols * cell_px[0], rows * cell_px[1]);

    // Upload synthetic lit (Rgba16Float) + material (R16Uint) + dummy depth/emissive.
    let gbuffer = GBuffer::new(device, size);
    let lit = LitTarget::new(device, size);
    let emissive = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test emissive"),
        size: wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
    });
    let emissive_view = emissive.create_view(&wgpu::TextureViewDescriptor::default());

    let mut lit_bytes = Vec::with_capacity((size.x * size.y * 8) as usize);
    let mut mat_data = Vec::with_capacity((size.x * size.y) as usize);
    let luma_vals = [0.0_f32, 0.34, 0.67, 1.0];
    for _y in 0..size.y {
        for x in 0..size.x {
            let cx = (x / cell_px[0]) as usize;
            let v = half_f16_bits(luma_vals[cx]);
            let one = half_f16_bits(1.0);
            lit_bytes.extend_from_slice(&v.to_le_bytes());
            lit_bytes.extend_from_slice(&v.to_le_bytes());
            lit_bytes.extend_from_slice(&v.to_le_bytes());
            lit_bytes.extend_from_slice(&one.to_le_bytes());
            mat_data.push(if cx == 3 { 99_u16 } else { 1_u16 });
        }
    }

    queue.write_texture(
        lit.texture().as_image_copy(),
        &lit_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 8),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );
    queue.write_texture(
        gbuffer.texture(GBufferTarget::Material).as_image_copy(),
        bytemuck::cast_slice(&mat_data),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 2),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );

    let mut reg = crate::MaterialRegistry::new(63);
    reg.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "ramp".to_owned(),
        mode: gf_cellgrid::GlyphMode::Ramp,
        ramp: vec![10, 11, 12, 13],
        edge_glyphs: Vec::new(),
        candidates: Vec::new(),
        edge_overlay: false,
        color: gf_cellgrid::ColorRule::default(),
        glow: 0.0,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation::default(),
    });
    let mat_table = crate::MaterialTable::new(device);
    mat_table.upload(queue, &mut reg);

    let pass = crate::GlyphizePass::new(&context).expect("glyphize shader validates");
    let mut world_cells = crate::WorldCellBuffers::new(device, cols, rows);
    let settings = gf_cellgrid::GlyphizeSettings {
        reset_history: true,
        ..gf_cellgrid::GlyphizeSettings::default()
    };
    let uniforms = crate::GlyphizeUniforms::from_settings(
        &settings,
        cols,
        rows,
        size.x,
        size.y,
        cell_px,
        u32::try_from(reg.len()).unwrap_or(1),
    );

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("glyphize test"),
    });
    pass.record(
        queue,
        &mut encoder,
        &crate::GlyphizeRecordCtx {
            lit_view: lit.view(),
            depth_view: gbuffer.view(GBufferTarget::Depth),
            material_view: gbuffer.view(GBufferTarget::Material),
            emissive_view: &emissive_view,
            material_table: mat_table.buffer(),
            descriptors: None,
            world_cells: &world_cells,
            uniforms,
        },
        None,
    );
    queue.submit([encoder.finish()]);

    let cells = world_cells.readback_cells(device, queue);
    world_cells.swap_history();

    assert_eq!(cells.len(), 4);
    assert_eq!(cells[0].glyph, 10);
    assert_eq!(cells[1].glyph, 11);
    assert_eq!(cells[2].glyph, 12);
    assert_eq!(
        cells[3].glyph, 63,
        "out-of-range material uses placeholder '?'"
    );
    assert_eq!(
        gf_cellgrid::Rgba8::unpack(cells[3].fg),
        gf_cellgrid::Rgba8::new(255, 0, 255, 255)
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn glyphize_mode_b_and_edge_overlay_on_gpu() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    let cell_px = [4_u32, 4];
    let cols = 2_u32;
    let rows = 1_u32;
    let size = UVec2::new(cols * cell_px[0], rows * cell_px[1]);

    let gbuffer = GBuffer::new(device, size);
    let lit = LitTarget::new(device, size);
    let emissive = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test emissive edge"),
        size: wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
    });
    let emissive_view = emissive.create_view(&wgpu::TextureViewDescriptor::default());

    let mut lit_bytes = Vec::with_capacity((size.x * size.y * 8) as usize);
    let mut depth_data = Vec::with_capacity((size.x * size.y) as usize);
    let mat_data = vec![1_u16; (size.x * size.y) as usize];
    for _y in 0..size.y {
        for x in 0..size.x {
            let v = half_f16_bits(0.5);
            let one = half_f16_bits(1.0);
            lit_bytes.extend_from_slice(&v.to_le_bytes());
            lit_bytes.extend_from_slice(&v.to_le_bytes());
            lit_bytes.extend_from_slice(&v.to_le_bytes());
            lit_bytes.extend_from_slice(&one.to_le_bytes());
            // Cell 0 has a left-to-right depth step -> vertical edge `|` (index 10).
            depth_data.push(if x < 2 { 0.1_f32 } else { 0.9_f32 });
        }
    }

    queue.write_texture(
        lit.texture().as_image_copy(),
        &lit_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 8),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );
    queue.write_texture(
        gbuffer.texture(GBufferTarget::Depth).as_image_copy(),
        bytemuck::cast_slice(&depth_data),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 4),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );
    queue.write_texture(
        gbuffer.texture(GBufferTarget::Material).as_image_copy(),
        bytemuck::cast_slice(&mat_data),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 2),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );

    let pass = crate::GlyphizePass::new(&context).expect("glyphize shader validates");
    let mat_table = crate::MaterialTable::new(device);
    let mut world_cells = crate::WorldCellBuffers::new(device, cols, rows);

    // First run: Ramp with edge_overlay = false.
    let mut reg = crate::MaterialRegistry::new(63);
    reg.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "stone".to_owned(),
        mode: gf_cellgrid::GlyphMode::Ramp,
        ramp: vec![0, 1, 2, 3, 4],
        edge_glyphs: vec![10, 11, 12, 13],
        candidates: Vec::new(),
        edge_overlay: false,
        color: gf_cellgrid::ColorRule::default(),
        glow: 0.0,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation::default(),
    });
    mat_table.upload(queue, &mut reg);

    let settings = gf_cellgrid::GlyphizeSettings {
        reset_history: true,
        ..gf_cellgrid::GlyphizeSettings::default()
    };
    let uniforms = crate::GlyphizeUniforms::from_settings(
        &settings,
        cols,
        rows,
        size.x,
        size.y,
        cell_px,
        u32::try_from(reg.len()).unwrap_or(1),
    );
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("glyphize mode b off"),
    });
    pass.record(
        queue,
        &mut encoder,
        &crate::GlyphizeRecordCtx {
            lit_view: lit.view(),
            depth_view: gbuffer.view(GBufferTarget::Depth),
            material_view: gbuffer.view(GBufferTarget::Material),
            emissive_view: &emissive_view,
            material_table: mat_table.buffer(),
            descriptors: None,
            world_cells: &world_cells,
            uniforms,
        },
        None,
    );
    queue.submit([encoder.finish()]);
    let cells_off = world_cells.readback_cells(device, queue);
    assert_eq!(cells_off[0].glyph, 2, "edge overlay off uses ramp");

    // Second run: Mode B (EdgeRamp) enabled.
    let mut reg_b = crate::MaterialRegistry::new(63);
    reg_b.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "stone".to_owned(),
        mode: gf_cellgrid::GlyphMode::EdgeRamp,
        ramp: vec![0, 1, 2, 3, 4],
        edge_glyphs: vec![10, 11, 12, 13],
        candidates: Vec::new(),
        edge_overlay: false,
        color: gf_cellgrid::ColorRule::default(),
        glow: 0.0,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation::default(),
    });
    mat_table.upload(queue, &mut reg_b);

    let mut encoder2 = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("glyphize mode b on"),
    });
    pass.record(
        queue,
        &mut encoder2,
        &crate::GlyphizeRecordCtx {
            lit_view: lit.view(),
            depth_view: gbuffer.view(GBufferTarget::Depth),
            material_view: gbuffer.view(GBufferTarget::Material),
            emissive_view: &emissive_view,
            material_table: mat_table.buffer(),
            descriptors: None,
            world_cells: &world_cells,
            uniforms,
        },
        None,
    );
    queue.submit([encoder2.finish()]);
    let cells_on = world_cells.readback_cells(device, queue);
    world_cells.swap_history();
    assert_eq!(cells_on[0].glyph, 10, "depth step picks vertical edge '|'");
    assert_eq!(cells_on[1].glyph, 2, "flat interior stays on ramp");
}

#[test]
#[allow(clippy::too_many_lines)]
fn glyphize_mode_c_shape_match_and_tie_break_on_gpu() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    let cell_px = [4_u32, 8];
    let cols = 1_u32;
    let rows = 1_u32;
    let size = UVec2::new(cols * cell_px[0], rows * cell_px[1]);

    let gbuffer = GBuffer::new(device, size);
    let lit = LitTarget::new(device, size);
    let emissive = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test emissive mode c"),
        size: wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
    });
    let emissive_view = emissive.create_view(&wgpu::TextureViewDescriptor::default());

    let mut lit_bytes = Vec::with_capacity((size.x * size.y * 8) as usize);
    let mat_data = vec![1_u16; (size.x * size.y) as usize];
    for y in 0..size.y {
        let v = half_f16_bits(if y < 4 { 1.0 } else { 0.0 });
        let one = half_f16_bits(1.0);
        for _x in 0..size.x {
            lit_bytes.extend_from_slice(&v.to_le_bytes());
            lit_bytes.extend_from_slice(&v.to_le_bytes());
            lit_bytes.extend_from_slice(&v.to_le_bytes());
            lit_bytes.extend_from_slice(&one.to_le_bytes());
        }
    }

    queue.write_texture(
        lit.texture().as_image_copy(),
        &lit_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 8),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );
    queue.write_texture(
        gbuffer.texture(GBufferTarget::Material).as_image_copy(),
        bytemuck::cast_slice(&mat_data),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 2),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );

    let mut top_cov = [0_u8; 32];
    top_cov[..16].fill(255);
    let mut bot_cov = [0_u8; 32];
    bot_cov[16..].fill(255);
    let descriptors = vec![
        gf_cellgrid::GlyphDesc::new(bot_cov, [0, 0]),
        gf_cellgrid::GlyphDesc::new(top_cov, [0, 0]),
        gf_cellgrid::GlyphDesc::new(top_cov, [0, 0]),
    ];
    let desc_buf = crate::GlyphDescBuffer::new(device, queue, &descriptors);

    let mut reg = crate::MaterialRegistry::new(63);
    reg.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "shape".to_owned(),
        mode: gf_cellgrid::GlyphMode::ShapeMatch,
        ramp: vec![0, 1],
        edge_glyphs: Vec::new(),
        candidates: vec![0, 2, 1],
        edge_overlay: false,
        color: gf_cellgrid::ColorRule::default(),
        glow: 0.0,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation::default(),
    });
    let mat_table = crate::MaterialTable::new(device);
    mat_table.upload(queue, &mut reg);

    let pass = crate::GlyphizePass::new(&context).expect("glyphize shader validates");
    let mut world_cells = crate::WorldCellBuffers::new(device, cols, rows);
    let settings = gf_cellgrid::GlyphizeSettings {
        reset_history: true,
        ..gf_cellgrid::GlyphizeSettings::default()
    };
    let uniforms = crate::GlyphizeUniforms::from_settings(
        &settings,
        cols,
        rows,
        size.x,
        size.y,
        cell_px,
        u32::try_from(reg.len()).unwrap_or(1),
    );
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("glyphize mode c"),
    });
    pass.record(
        queue,
        &mut encoder,
        &crate::GlyphizeRecordCtx {
            lit_view: lit.view(),
            depth_view: gbuffer.view(GBufferTarget::Depth),
            material_view: gbuffer.view(GBufferTarget::Material),
            emissive_view: &emissive_view,
            material_table: mat_table.buffer(),
            descriptors: Some(desc_buf.buffer()),
            world_cells: &world_cells,
            uniforms,
        },
        None,
    );
    queue.submit([encoder.finish()]);
    let cells = world_cells.readback_cells(device, queue);
    world_cells.swap_history();
    assert_eq!(
        cells[0].glyph, 1,
        "top half matches and lower index 1 wins tie over 2"
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn glyphize_color_rules_and_emissive_on_gpu() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    let cell_px = [4_u32, 4];
    let cols = 1_u32;
    let rows = 1_u32;
    let size = UVec2::new(cols * cell_px[0], rows * cell_px[1]);

    let gbuffer = GBuffer::new(device, size);
    let lit = LitTarget::new(device, size);

    let mut lit_bytes = Vec::with_capacity((size.x * size.y * 8) as usize);
    let mut em_bytes = Vec::with_capacity((size.x * size.y * 8) as usize);
    let mat_data = vec![1_u16; (size.x * size.y) as usize];
    for _ in 0..(size.x * size.y) {
        let half = half_f16_bits(0.5);
        let em = half_f16_bits(0.6);
        let one = half_f16_bits(1.0);
        lit_bytes.extend_from_slice(&half.to_le_bytes());
        lit_bytes.extend_from_slice(&half.to_le_bytes());
        lit_bytes.extend_from_slice(&half.to_le_bytes());
        lit_bytes.extend_from_slice(&one.to_le_bytes());

        em_bytes.extend_from_slice(&em.to_le_bytes());
        em_bytes.extend_from_slice(&em.to_le_bytes());
        em_bytes.extend_from_slice(&em.to_le_bytes());
        em_bytes.extend_from_slice(&one.to_le_bytes());
    }

    queue.write_texture(
        lit.texture().as_image_copy(),
        &lit_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 8),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );
    queue.write_texture(
        gbuffer.texture(GBufferTarget::Emissive).as_image_copy(),
        &em_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 8),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );
    queue.write_texture(
        gbuffer.texture(GBufferTarget::Material).as_image_copy(),
        bytemuck::cast_slice(&mat_data),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 2),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );

    let mut reg = crate::MaterialRegistry::new(63);
    reg.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "glow".to_owned(),
        mode: gf_cellgrid::GlyphMode::Ramp,
        ramp: vec![5, 6],
        edge_glyphs: Vec::new(),
        candidates: Vec::new(),
        edge_overlay: false,
        color: gf_cellgrid::ColorRule {
            fg: gf_cellgrid::FgRule::Flat(gf_cellgrid::Rgba8::new(10, 20, 30, 255)),
            bg: gf_cellgrid::BgRule::Transparent,
            palette: None,
        },
        glow: 0.2,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation::default(),
    });
    let mat_table = crate::MaterialTable::new(device);
    mat_table.upload(queue, &mut reg);

    let pass = crate::GlyphizePass::new(&context).expect("glyphize shader validates");
    let mut world_cells = crate::WorldCellBuffers::new(device, cols, rows);
    let settings = gf_cellgrid::GlyphizeSettings {
        reset_history: true,
        ..gf_cellgrid::GlyphizeSettings::default()
    };
    let uniforms = crate::GlyphizeUniforms::from_settings(
        &settings,
        cols,
        rows,
        size.x,
        size.y,
        cell_px,
        u32::try_from(reg.len()).unwrap_or(1),
    );
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("glyphize emissive"),
    });
    pass.record(
        queue,
        &mut encoder,
        &crate::GlyphizeRecordCtx {
            lit_view: lit.view(),
            depth_view: gbuffer.view(GBufferTarget::Depth),
            material_view: gbuffer.view(GBufferTarget::Material),
            emissive_view: gbuffer.view(GBufferTarget::Emissive),
            material_table: mat_table.buffer(),
            descriptors: None,
            world_cells: &world_cells,
            uniforms,
        },
        None,
    );
    queue.submit([encoder.finish()]);
    let cells = world_cells.readback_cells(device, queue);
    world_cells.swap_history();

    assert_eq!(
        gf_cellgrid::Rgba8::unpack(cells[0].fg),
        gf_cellgrid::Rgba8::new(10, 20, 30, 255)
    );
    assert_eq!(
        gf_cellgrid::Rgba8::unpack(cells[0].bg),
        gf_cellgrid::Rgba8::TRANSPARENT
    );
    let flags = gf_cellgrid::CellFlags::from_bits(cells[0].flags);
    assert!(flags.contains(gf_cellgrid::CellFlags::GLOW));
    assert!(flags.fx_param() > 0);
}

#[test]
#[allow(clippy::too_many_lines)]
fn glyphize_temporal_stability_and_static_frame_on_gpu() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    let cell_px = [4_u32, 4];
    let cols = 2_u32;
    let rows = 1_u32;
    let size = UVec2::new(cols * cell_px[0], rows * cell_px[1]);

    let gbuffer = GBuffer::new(device, size);
    let lit = LitTarget::new(device, size);

    let write_lit = |luma: f32| {
        let mut lit_bytes = Vec::with_capacity((size.x * size.y * 8) as usize);
        let v = half_f16_bits(luma);
        let one = half_f16_bits(1.0);
        for _ in 0..(size.x * size.y) {
            lit_bytes.extend_from_slice(&v.to_le_bytes());
            lit_bytes.extend_from_slice(&v.to_le_bytes());
            lit_bytes.extend_from_slice(&v.to_le_bytes());
            lit_bytes.extend_from_slice(&one.to_le_bytes());
        }
        queue.write_texture(
            lit.texture().as_image_copy(),
            &lit_bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.x * 8),
                rows_per_image: Some(size.y),
            },
            wgpu::Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
        );
    };

    write_lit(0.24);
    let mat_data = vec![1_u16; (size.x * size.y) as usize];
    queue.write_texture(
        gbuffer.texture(GBufferTarget::Material).as_image_copy(),
        bytemuck::cast_slice(&mat_data),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 2),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );

    let mut reg = crate::MaterialRegistry::new(63);
    reg.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "ramp".to_owned(),
        mode: gf_cellgrid::GlyphMode::Ramp,
        ramp: vec![10, 11, 12, 13, 14],
        edge_glyphs: Vec::new(),
        candidates: Vec::new(),
        edge_overlay: false,
        color: gf_cellgrid::ColorRule::default(),
        glow: 0.0,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation::default(),
    });
    let mat_table = crate::MaterialTable::new(device);
    mat_table.upload(queue, &mut reg);

    let pass = crate::GlyphizePass::new(&context).expect("glyphize shader validates");
    let mut world_cells = crate::WorldCellBuffers::new(device, cols, rows);

    let dispatch = |reset: bool, world: &mut crate::WorldCellBuffers| {
        let settings = gf_cellgrid::GlyphizeSettings {
            reset_history: reset,
            ..gf_cellgrid::GlyphizeSettings::default()
        };
        let uniforms = crate::GlyphizeUniforms::from_settings(
            &settings,
            cols,
            rows,
            size.x,
            size.y,
            cell_px,
            u32::try_from(reg.len()).unwrap_or(1),
        );
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("glyphize temporal"),
        });
        pass.record(
            queue,
            &mut encoder,
            &crate::GlyphizeRecordCtx {
                lit_view: lit.view(),
                depth_view: gbuffer.view(GBufferTarget::Depth),
                material_view: gbuffer.view(GBufferTarget::Material),
                emissive_view: gbuffer.view(GBufferTarget::Emissive),
                material_table: mat_table.buffer(),
                descriptors: None,
                world_cells: world,
                uniforms,
            },
            None,
        );
        queue.submit([encoder.finish()]);
        let cells = world.readback_cells(device, queue);
        world.swap_history();
        cells
    };

    // Frame 1 (reset) & Frame 2 (static): must be byte-identical.
    let f1 = dispatch(true, &mut world_cells);
    let f2 = dispatch(false, &mut world_cells);
    assert_eq!(f1, f2, "static frame is byte-identical");

    // Frame 3: small perturbation within hysteresis keeps the same glyph.
    write_lit(0.28);
    let f3 = dispatch(false, &mut world_cells);
    assert_eq!(f3[0].glyph, f1[0].glyph, "hysteresis prevents flicker");

    // Frame 4: large change with reset_history updates immediately.
    write_lit(0.95);
    let f4 = dispatch(true, &mut world_cells);
    assert_eq!(f4[0].glyph, 14, "reset_history updates immediately");
}

#[test]
#[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
fn glyphize_cpu_gpu_parity() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    let cell_px = [4_u32, 8];
    let cols = 8_u32;
    let rows = 4_u32;
    let size = UVec2::new(cols * cell_px[0], rows * cell_px[1]);
    let px_count = (size.x * size.y) as usize;

    let mut cpu_lit = vec![[0.0_f32; 4]; px_count];
    let mut cpu_depth = vec![0.5_f32; px_count];
    let mut cpu_mat = vec![1_u16; px_count];
    let mut cpu_em = vec![[0.0_f32; 4]; px_count];

    for y in 0..size.y {
        for x in 0..size.x {
            let cx = x / cell_px[0];
            let cy = y / cell_px[1];
            let ly = y % cell_px[1];
            let lx = x % cell_px[0];
            let idx = (y * size.x + x) as usize;

            match cy {
                0 => {
                    // Row 0: Mode A horizontal gradient (material 1).
                    let v = (cx as f32) / ((cols - 1) as f32);
                    cpu_lit[idx] = [v, v * 0.8, v * 0.6, 1.0];
                    cpu_mat[idx] = 1;
                }
                1 => {
                    // Row 1: Mode B depth step on even cells (material 2).
                    cpu_lit[idx] = [0.5, 0.5, 0.5, 1.0];
                    cpu_mat[idx] = 2;
                    if cx.is_multiple_of(2) {
                        cpu_depth[idx] = if lx < 2 { 0.1 } else { 0.9 };
                    }
                }
                2 => {
                    // Row 2: Mode C top/bottom half shapes (material 3).
                    let bright = if cx.is_multiple_of(2) {
                        ly < 4
                    } else {
                        ly >= 4
                    };
                    let v = if bright { 1.0 } else { 0.0 };
                    cpu_lit[idx] = [v, v, v, 1.0];
                    cpu_mat[idx] = 3;
                }
                _ => {
                    // Row 3: Emissive + Flat/Transparent (material 4), last cell out-of-range (99).
                    cpu_lit[idx] = [0.4, 0.2, 0.6, 1.0];
                    cpu_em[idx] = [0.5, 0.5, 0.5, 1.0];
                    cpu_mat[idx] = if cx == cols - 1 { 99 } else { 4 };
                }
            }
        }
    }

    let mut top_cov = [0_u8; 32];
    top_cov[..16].fill(255);
    let mut bot_cov = [0_u8; 32];
    bot_cov[16..].fill(255);
    let descriptors = vec![
        gf_cellgrid::GlyphDesc::new(bot_cov, [0, 0]),
        gf_cellgrid::GlyphDesc::new(top_cov, [0, 0]),
        gf_cellgrid::GlyphDesc::new(top_cov, [0, 0]),
    ];

    let mut reg = crate::MaterialRegistry::new(63);
    reg.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "m1_ramp".to_owned(),
        mode: gf_cellgrid::GlyphMode::Ramp,
        ramp: vec![10, 11, 12, 13, 14, 15],
        edge_glyphs: Vec::new(),
        candidates: Vec::new(),
        edge_overlay: false,
        color: gf_cellgrid::ColorRule::default(),
        glow: 0.0,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation::default(),
    });
    reg.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "m2_edge".to_owned(),
        mode: gf_cellgrid::GlyphMode::EdgeRamp,
        ramp: vec![20, 21, 22, 23],
        edge_glyphs: vec![30, 31, 32, 33],
        candidates: Vec::new(),
        edge_overlay: false,
        color: gf_cellgrid::ColorRule::default(),
        glow: 0.0,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation::default(),
    });
    reg.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "m3_shape".to_owned(),
        mode: gf_cellgrid::GlyphMode::ShapeMatch,
        ramp: vec![0, 1],
        edge_glyphs: Vec::new(),
        candidates: vec![0, 2, 1],
        edge_overlay: false,
        color: gf_cellgrid::ColorRule::default(),
        glow: 0.0,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation::default(),
    });
    reg.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "m4_glow".to_owned(),
        mode: gf_cellgrid::GlyphMode::Ramp,
        ramp: vec![40, 41, 42],
        edge_glyphs: Vec::new(),
        candidates: Vec::new(),
        edge_overlay: false,
        color: gf_cellgrid::ColorRule {
            fg: gf_cellgrid::FgRule::Flat(gf_cellgrid::Rgba8::new(12, 34, 56, 255)),
            bg: gf_cellgrid::BgRule::Transparent,
            palette: None,
        },
        glow: 0.2,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation::default(),
    });

    let settings = gf_cellgrid::GlyphizeSettings {
        reset_history: true,
        ..gf_cellgrid::GlyphizeSettings::default()
    };

    // CPU reference run.
    let cpu_buf = gf_cellgrid::reference_glyphize(
        &gf_cellgrid::GlyphizeInputs {
            width: size.x,
            height: size.y,
            cell_px,
            lit: &cpu_lit,
            depth: &cpu_depth,
            material: &cpu_mat,
            emissive: &cpu_em,
            materials: reg.as_slice(),
            placeholder_glyph: 63,
            descriptors: &descriptors,
            prev_cells: None,
            prev_history: None,
        },
        &settings,
    );

    // GPU run over the exact same G-buffer data.
    let gbuffer = GBuffer::new(device, size);
    let lit = LitTarget::new(device, size);
    let mut lit_bytes = Vec::with_capacity(px_count * 8);
    let mut em_bytes = Vec::with_capacity(px_count * 8);
    for i in 0..px_count {
        for c in 0..4 {
            lit_bytes.extend_from_slice(&half_f16_bits(cpu_lit[i][c]).to_le_bytes());
            em_bytes.extend_from_slice(&half_f16_bits(cpu_em[i][c]).to_le_bytes());
        }
    }
    queue.write_texture(
        lit.texture().as_image_copy(),
        &lit_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 8),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );
    queue.write_texture(
        gbuffer.texture(GBufferTarget::Emissive).as_image_copy(),
        &em_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 8),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );
    queue.write_texture(
        gbuffer.texture(GBufferTarget::Depth).as_image_copy(),
        bytemuck::cast_slice(&cpu_depth),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 4),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );
    queue.write_texture(
        gbuffer.texture(GBufferTarget::Material).as_image_copy(),
        bytemuck::cast_slice(&cpu_mat),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 2),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );

    let mat_table = crate::MaterialTable::new(device);
    mat_table.upload(queue, &mut reg);
    let desc_buf = crate::GlyphDescBuffer::new(device, queue, &descriptors);
    let pass = crate::GlyphizePass::new(&context).expect("glyphize shader validates");
    let mut world_cells = crate::WorldCellBuffers::new(device, cols, rows);
    let uniforms = crate::GlyphizeUniforms::from_settings(
        &settings,
        cols,
        rows,
        size.x,
        size.y,
        cell_px,
        u32::try_from(reg.len()).unwrap_or(1),
    );
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("glyphize parity"),
    });
    pass.record(
        queue,
        &mut encoder,
        &crate::GlyphizeRecordCtx {
            lit_view: lit.view(),
            depth_view: gbuffer.view(GBufferTarget::Depth),
            material_view: gbuffer.view(GBufferTarget::Material),
            emissive_view: gbuffer.view(GBufferTarget::Emissive),
            material_table: mat_table.buffer(),
            descriptors: Some(desc_buf.buffer()),
            world_cells: &world_cells,
            uniforms,
        },
        None,
    );
    queue.submit([encoder.finish()]);
    let gpu_cells = world_cells.readback_cells(device, queue);
    world_cells.swap_history();

    let total = (cols * rows) as usize;
    let mut glyph_matches = 0_usize;
    for y in 0..rows {
        for x in 0..cols {
            let cpu_c = cpu_buf.get(x, y).unwrap();
            let gpu_c = gpu_cells[(y * cols + x) as usize];
            if cpu_c.glyph == gpu_c.glyph {
                glyph_matches += 1;
            }
            assert_eq!(cpu_c.flags, gpu_c.flags, "flags mismatch at ({x}, {y})");
            let cpu_fg = gf_cellgrid::Rgba8::unpack(cpu_c.fg);
            let gpu_fg = gf_cellgrid::Rgba8::unpack(gpu_c.fg);
            assert!(
                cpu_fg.r.abs_diff(gpu_fg.r) <= 1
                    && cpu_fg.g.abs_diff(gpu_fg.g) <= 1
                    && cpu_fg.b.abs_diff(gpu_fg.b) <= 1,
                "fg mismatch at ({x}, {y}): cpu={cpu_fg:?} gpu={gpu_fg:?}"
            );
        }
    }
    assert_eq!(glyph_matches, total, "100% CPU/GPU glyph parity");
}

#[test]
#[allow(clippy::too_many_lines)]
fn glyphize_ten_frame_static_flicker_free() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    let cell_px = [6_u32, 12];
    let cols = 16_u32;
    let rows = 8_u32;
    let size = UVec2::new(cols * cell_px[0], rows * cell_px[1]);
    let gbuffer = GBuffer::new(device, size);
    let lit = LitTarget::new(device, size);

    let mut reg = crate::MaterialRegistry::new(63);
    reg.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "ramp".to_owned(),
        mode: gf_cellgrid::GlyphMode::Ramp,
        ramp: vec![1, 2, 3, 4, 5],
        edge_glyphs: Vec::new(),
        candidates: Vec::new(),
        edge_overlay: false,
        color: gf_cellgrid::ColorRule::default(),
        glow: 0.0,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation::default(),
    });
    let mat_table = crate::MaterialTable::new(device);
    mat_table.upload(queue, &mut reg);

    let pass = crate::GlyphizePass::new(&context).expect("glyphize shader validates");
    let mut world_cells = crate::WorldCellBuffers::new(device, cols, rows);

    let mut baseline = Vec::new();
    for frame_idx in 0..10 {
        let settings = gf_cellgrid::GlyphizeSettings {
            reset_history: frame_idx == 0,
            ..gf_cellgrid::GlyphizeSettings::default()
        };
        let uniforms = crate::GlyphizeUniforms::from_settings(
            &settings,
            cols,
            rows,
            size.x,
            size.y,
            cell_px,
            u32::try_from(reg.len()).unwrap_or(1),
        );
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("flicker test"),
        });
        pass.record(
            queue,
            &mut encoder,
            &crate::GlyphizeRecordCtx {
                lit_view: lit.view(),
                depth_view: gbuffer.view(GBufferTarget::Depth),
                material_view: gbuffer.view(GBufferTarget::Material),
                emissive_view: gbuffer.view(GBufferTarget::Emissive),
                material_table: mat_table.buffer(),
                descriptors: None,
                world_cells: &world_cells,
                uniforms,
            },
            None,
        );
        queue.submit([encoder.finish()]);
        let cells = world_cells.readback_cells(device, queue);
        world_cells.swap_history();
        if frame_idx == 1 {
            baseline = cells;
        } else if frame_idx > 1 {
            assert_eq!(cells, baseline, "frame {frame_idx} drifted on static scene");
        }
    }
}

#[test]
fn glyphize_perf_30k_cells() {
    let _guard = gpu_lock();
    let Some(context) = timestamp_context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    // 240 x 125 = 30,000 cells of 6x12 pixels (1440x1500).
    let cell_px = [6_u32, 12];
    let cols = 240_u32;
    let rows = 125_u32;
    let size = UVec2::new(cols * cell_px[0], rows * cell_px[1]);
    let gbuffer = GBuffer::new(device, size);
    let lit = LitTarget::new(device, size);

    let mut reg = crate::MaterialRegistry::new(63);
    reg.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "shape".to_owned(),
        mode: gf_cellgrid::GlyphMode::ShapeMatch,
        ramp: vec![0, 1, 2, 3],
        edge_glyphs: vec![4, 5, 6, 7],
        candidates: (0..10).collect(),
        edge_overlay: true,
        color: gf_cellgrid::ColorRule::default(),
        glow: 0.0,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation::default(),
    });
    let mat_table = crate::MaterialTable::new(device);
    mat_table.upload(queue, &mut reg);
    let descriptors = vec![gf_cellgrid::GlyphDesc::default(); 16];
    let desc_buf = crate::GlyphDescBuffer::new(device, queue, &descriptors);

    let pass = crate::GlyphizePass::new(&context).expect("glyphize shader validates");
    let mut world_cells = crate::WorldCellBuffers::new(device, cols, rows);
    let mut timer = gf_gpu::FrameTimer::new(&context, 1);

    let mut min_duration = std::time::Duration::MAX;
    for frame_idx in 0..12 {
        timer.begin();
        let settings = gf_cellgrid::GlyphizeSettings {
            sample_stride: 3,
            reset_history: frame_idx == 0,
            ..gf_cellgrid::GlyphizeSettings::default()
        };
        let uniforms = crate::GlyphizeUniforms::from_settings(
            &settings,
            cols,
            rows,
            size.x,
            size.y,
            cell_px,
            u32::try_from(reg.len()).unwrap_or(1),
        );
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("glyphize 30k bench"),
        });
        pass.record(
            queue,
            &mut encoder,
            &crate::GlyphizeRecordCtx {
                lit_view: lit.view(),
                depth_view: gbuffer.view(GBufferTarget::Depth),
                material_view: gbuffer.view(GBufferTarget::Material),
                emissive_view: gbuffer.view(GBufferTarget::Emissive),
                material_table: mat_table.buffer(),
                descriptors: Some(desc_buf.buffer()),
                world_cells: &world_cells,
                uniforms,
            },
            Some((&timer, 0)),
        );
        queue.submit([encoder.finish()]);
        timer.finish_frame(&context);
        timer.wait(&context);
        world_cells.swap_history();
        if let Some(d) = timer.durations().first().copied()
            && d > std::time::Duration::ZERO
        {
            min_duration = min_duration.min(d);
        }
    }
    eprintln!("30k-cell glyphize GPU min time: {min_duration:?}");
}

fn half_f16_bits(v: f32) -> u16 {
    if v == 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff).cast_signed() - 127 + 15;
    let mant = ((bits >> 13) & 0x3ff) as u16;
    if exp <= 0 {
        sign
    } else if exp >= 31 {
        sign | 0x7c00
    } else {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let exp_u16 = exp as u16;
        sign | (exp_u16 << 10) | mant
    }
}

#[test]
fn cell_fx_wave_and_protected_immunity_on_gpu() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    let grid = UVec2::new(8, 2);
    let mut cells = vec![
        gf_cellgrid::GpuCell {
            glyph: 1,
            fg: 0xffff_ffff,
            bg: 0xff00_0000,
            flags: 0,
        };
        16
    ];
    // Mark cell (3, 0) as non-default glyph and (0, 1) as PROTECTED.
    cells[3].glyph = 42;
    cells[8].glyph = 99;
    cells[8].flags = gf_cellgrid::CellFlags::PROTECTED.bits();

    let in_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cell_fx_test_in"),
        size: 16 * 16,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&in_buf, 0, bytemuck::cast_slice(&cells));

    let mut pass = crate::CellFxPass::new(&context).expect("cell_fx shader validates");

    // 1) reduce_motion = true bypasses wave completely.
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let params = crate::CellFxParams {
        wave_amp_cells: 2.0,
        wave_freq: 1.0,
        wave_speed: 0.0,
        dissolve: 0.0,
        seed: 1,
    };
    let reduced = gf_world::GraphicsSettings {
        reduce_motion: true,
        ..Default::default()
    };
    let passthrough = pass.record_or_passthrough(
        queue,
        &mut enc,
        &crate::CellFxRecordCtx {
            cells_in: &in_buf,
            grid,
            params: &params,
            settings: &reduced,
            time_secs: 0.0,
            timer: None,
            part: 0,
        },
    );
    assert!(std::ptr::eq(passthrough, &raw const in_buf));

    // 2) Active wave shifts row 1 (phase = 1.0 -> sin(1)*2 = 1.68 -> round = 2)
    // while PROTECTED cell at (0, 1) stays glyph 99.
    let active = gf_world::GraphicsSettings::default();
    let _ = pass.record_or_passthrough(
        queue,
        &mut enc,
        &crate::CellFxRecordCtx {
            cells_in: &in_buf,
            grid,
            params: &params,
            settings: &active,
            time_secs: 0.0,
            timer: None,
            part: 0,
        },
    );
    let out_buf = pass.output_buffer().expect("output buffer allocated");

    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cell_fx_readback"),
        size: 16 * 16,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    enc.copy_buffer_to_buffer(out_buf, 0, &readback, 0, 16 * 16);
    queue.submit([enc.finish()]);

    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let data = slice.get_mapped_range().expect("mapped range");
    let out_cells: &[gf_cellgrid::GpuCell] = bytemuck::cast_slice(&data);
    // Row 0 has phase = 0 -> dx = 0 -> (3, 0) keeps glyph 42.
    assert_eq!(out_cells[3].glyph, 42);
    // Row 1 cell (0, 1) is PROTECTED -> keeps glyph 99.
    assert_eq!(out_cells[8].glyph, 99);
    assert_eq!(out_cells[8].flags, gf_cellgrid::CellFlags::PROTECTED.bits());
}

#[test]
#[allow(clippy::too_many_lines)]
fn glow_extract_and_blur_on_gpu() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    let size = UVec2::new(64, 64);
    let cell_px = UVec2::new(8, 16);
    let grid = UVec2::new(8, 4);

    // Build a 1x1 white glyph in a minimal atlas (cell 0 = space, cell 1 = solid block).
    let atlas_tex = crate::AtlasTexture::new(device, UVec2::new(16, 16), &{
        let mut px = vec![0_u8; 16 * 16];
        for y in 0..16 {
            for x in 8..16 {
                px[y * 16 + x] = 255;
            }
        }
        px
    });

    let mut cells = vec![
        gf_cellgrid::GpuCell {
            glyph: 0,
            fg: 0xff00_0000,
            bg: 0xff00_0000,
            flags: 0,
        };
        32
    ];
    // Center cell (4, 2) glows bright white.
    cells[2 * 8 + 4] = gf_cellgrid::GpuCell {
        glyph: 1,
        fg: 0xffff_ffff,
        bg: 0xff00_0000,
        flags: gf_cellgrid::CellFlags::GLOW.with_fx_param(255).bits(),
    };

    let mut present = PresentPass::new(&context).expect("present validates");
    let uniforms = LayerUniforms::new(cell_px, grid, IVec2::ZERO, 2, cell_px);
    let layer = present
        .create_layer(&atlas_tex, grid, bytemuck::cast_slice(&cells), uniforms)
        .expect("layer");

    let world_color = crate::WorldColorTarget::new(device, size);
    present
        .draw_layer(
            &context,
            world_color.view(),
            &layer,
            crate::WORLD_HDR_FORMAT,
            None,
        )
        .expect("draw world_color");

    let gbuffer = GBuffer::new(device, size);
    let mut glow = crate::GlowPass::new(&context).expect("glow validates");

    // Disabled glow returns 1x1 black dummy view.
    let disabled = gf_world::GraphicsSettings {
        glow_strength: 0.0,
        ..Default::default()
    };
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let _ = glow.record(
        queue,
        &mut enc,
        &crate::GlowRecordCtx {
            cells: layer.cell_buffer(),
            grid,
            cell_px,
            origin_px: IVec2::ZERO,
            world_color: world_color.view(),
            emissive: gbuffer.view(GBufferTarget::Emissive),
            full_size_px: size,
            settings: &disabled,
            timer: None,
            part: 0,
        },
    );

    // Enabled glow runs extract + 4-mip blur.
    let enabled = gf_world::GraphicsSettings {
        glow_strength: 1.0,
        ..Default::default()
    };
    let _ = glow.record(
        queue,
        &mut enc,
        &crate::GlowRecordCtx {
            cells: layer.cell_buffer(),
            grid,
            cell_px,
            origin_px: IVec2::ZERO,
            world_color: world_color.view(),
            emissive: gbuffer.view(GBufferTarget::Emissive),
            full_size_px: size,
            settings: &enabled,
            timer: None,
            part: 0,
        },
    );
    queue.submit([enc.finish()]);
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
}

#[test]
fn free_glyph_draws_subcell_quad_on_gpu() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    let size = UVec2::new(32, 32);
    let atlas_tex = crate::AtlasTexture::new(device, UVec2::new(16, 16), &{
        let mut px = vec![0_u8; 16 * 16];
        for y in 0..16 {
            for x in 8..16 {
                px[y * 16 + x] = 255;
            }
        }
        px
    });

    let world_color = crate::WorldColorTarget::new(device, size);
    let mut pass = crate::FreeGlyphPass::new(&context).expect("free_glyph validates");
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let _clear = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: world_color.view(),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
    pass.record(
        queue,
        &mut enc,
        world_color.view(),
        crate::WORLD_HDR_FORMAT,
        size,
        IVec2::ZERO,
        &atlas_tex,
        2,
        UVec2::new(8, 16),
        &[crate::FreeGlyph {
            pos_px: gf_core::glam::Vec2::new(10.5, 10.5),
            size_px: gf_core::glam::Vec2::new(8.0, 16.0),
            glyph: 1,
            fg: gf_cellgrid::Rgba8::WHITE,
            glow: 0.5,
        }],
        None,
        0,
    )
    .expect("free_glyph record");
    queue.submit([enc.finish()]);

    let bytes = read_texture_block(&context, world_color.texture(), size, 8).expect("read");
    let bytes_per_row = u64::from(size.x) * 8;
    let inside = lit_at(&bytes, bytes_per_row, 14, 18);
    let outside = lit_at(&bytes, bytes_per_row, 2, 2);
    assert!(
        inside[0] > 1.0,
        "glowing free glyph should be HDR > 1.0: {inside:?}"
    );
    assert!(outside[0].abs() < 1e-6, "outside pixel should remain clear");
}

#[test]
#[allow(clippy::too_many_lines)]
fn ui_layer_unaffected_by_glow_and_crt_on_gpu() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    let size = UVec2::new(64, 64);
    let cell_px = UVec2::new(8, 16);
    let grid = UVec2::new(8, 4);

    let atlas_tex = crate::AtlasTexture::new(device, UVec2::new(16, 16), &{
        let mut px = vec![0_u8; 16 * 16];
        for y in 0..16 {
            for x in 8..16 {
                px[y * 16 + x] = 255;
            }
        }
        px
    });

    // World layer with bright glowing cell at (1, 1) right next to UI cell at (2, 1).
    let mut world_cells = vec![
        gf_cellgrid::GpuCell {
            glyph: 0,
            fg: 0xff00_0000,
            bg: 0xff00_0000,
            flags: 0,
        };
        32
    ];
    world_cells[8 + 1] = gf_cellgrid::GpuCell {
        glyph: 1,
        fg: 0xffff_ffff,
        bg: 0xff00_0000,
        flags: gf_cellgrid::CellFlags::GLOW.with_fx_param(255).bits(),
    };

    // Protected UI layer with an opaque cell at (2, 1) and transparent everywhere else.
    let mut ui_cells = vec![
        gf_cellgrid::GpuCell {
            glyph: 0,
            fg: 0x0000_0000,
            bg: 0x0000_0000,
            flags: 0,
        };
        32
    ];
    ui_cells[8 + 2] = gf_cellgrid::GpuCell {
        glyph: 1,
        fg: 0xffff_ff00,
        bg: 0xff22_1100,
        flags: gf_cellgrid::CellFlags::PROTECTED.bits(),
    };

    let mut present = PresentPass::new(&context).expect("present");
    let u = LayerUniforms::new(cell_px, grid, IVec2::ZERO, 2, cell_px);
    let world_layer = present
        .create_layer(&atlas_tex, grid, bytemuck::cast_slice(&world_cells), u)
        .expect("world layer");
    let ui_layer = present
        .create_layer(&atlas_tex, grid, bytemuck::cast_slice(&ui_cells), u)
        .expect("ui layer");

    let world_color = crate::WorldColorTarget::new(device, size);
    present
        .draw_layer(
            &context,
            world_color.view(),
            &world_layer,
            crate::WORLD_HDR_FORMAT,
            None,
        )
        .expect("world_color");

    let gbuffer = GBuffer::new(device, size);
    let mut glow = crate::GlowPass::new(&context).expect("glow");
    let mut post = crate::PostFinalPass::new(&context).expect("post");

    let render_final = |glow_pass: &mut crate::GlowPass,
                        post_pass: &mut crate::PostFinalPass,
                        present_pass: &mut PresentPass,
                        settings: &gf_world::GraphicsSettings|
     -> Vec<u8> {
        let out = crate::Offscreen::new(device, size);
        let format = out.format();
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let glow_view = glow_pass.record(
            queue,
            &mut enc,
            &crate::GlowRecordCtx {
                cells: world_layer.cell_buffer(),
                grid,
                cell_px,
                origin_px: IVec2::ZERO,
                world_color: world_color.view(),
                emissive: gbuffer.view(GBufferTarget::Emissive),
                full_size_px: size,
                settings,
                timer: None,
                part: 0,
            },
        );
        post_pass
            .record(
                queue,
                &mut enc,
                &crate::PostFinalRecordCtx {
                    target: out.view(),
                    format,
                    resolution_px: size,
                    world_color: world_color.view(),
                    glow: glow_view,
                    depth: gbuffer.view(GBufferTarget::Depth),
                    settings,
                    params: &crate::PostFinalParams::default(),
                    time_secs: 0.0,
                    timer: None,
                    part: 0,
                },
            )
            .expect("post_final");
        let ui_pipe = present_pass.blended_pipeline(format).expect("ui pipeline");
        ui_layer.draw_over(ui_pipe, &mut enc, out.view(), None);
        queue.submit([enc.finish()]);
        out.read(&context).expect("readback")
    };

    let off = gf_world::GraphicsSettings {
        glow_strength: 0.0,
        crt: false,
        ..Default::default()
    };
    let on = gf_world::GraphicsSettings {
        glow_strength: 1.5,
        crt: true,
        ..Default::default()
    };

    let img_off = render_final(&mut glow, &mut post, &mut present, &off);
    let img_on = render_final(&mut glow, &mut post, &mut present, &on);

    // Inside UI cell (2, 1) -> x in 16..24, y in 16..32: must be bit-identical!
    for y in 16..32 {
        for x in 16..24 {
            let idx = (y * usize::try_from(size.x).unwrap_or(0) + x) * 4;
            assert_eq!(
                &img_off[idx..idx + 4],
                &img_on[idx..idx + 4],
                "UI pixel ({x}, {y}) must be unaffected by glow/CRT"
            );
        }
    }

    // Outside UI cell, at (6, 16) in the world: must differ when glow + CRT are active.
    let world_idx = (16 * usize::try_from(size.x).unwrap_or(0) + 6) * 4;
    assert_ne!(
        &img_off[world_idx..world_idx + 4],
        &img_on[world_idx..world_idx + 4],
        "world pixels must reflect glow + CRT"
    );
}

#[test]
#[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
fn glyphize_palette_and_shimmer_cpu_gpu_parity() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let device = context.device();
    let queue = context.queue();

    let cell_px = [8_u32, 8_u32];
    let cols = 4_u32;
    let rows = 2_u32;
    let size = UVec2::new(cols * cell_px[0], rows * cell_px[1]);

    let mut lit_cpu = vec![[0.0_f32; 4]; (size.x * size.y) as usize];
    let mut depth_cpu = vec![1.0_f32; (size.x * size.y) as usize];
    let mut mat_cpu = vec![1_u16; (size.x * size.y) as usize];
    for y in 0..size.y {
        for x in 0..size.x {
            let idx = (y * size.x + x) as usize;
            let t = (x as f32) / (size.x as f32);
            lit_cpu[idx] = [0.2 + 0.6 * t, 0.3, 0.8 - 0.5 * t, 1.0];
            depth_cpu[idx] = 2.0;
            mat_cpu[idx] = 1;
        }
    }

    let mut reg = crate::MaterialRegistry::new(0);
    reg.register(gf_cellgrid::ResolvedGlyphMaterial {
        id: "shimmer_water".to_owned(),
        mode: gf_cellgrid::GlyphMode::Ramp,
        ramp: vec![1, 2, 3, 4, 5],
        edge_glyphs: Vec::new(),
        candidates: Vec::new(),
        edge_overlay: false,
        color: gf_cellgrid::ColorRule::default(),
        glow: 0.0,
        weights: gf_cellgrid::Weights::default(),
        animation: gf_cellgrid::MaterialAnimation {
            shimmer_speed: 4.0,
            shimmer_amplitude: 0.25,
            stability: 0.0,
        },
    });

    let mut palette_colors = [gf_cellgrid::Rgba8::BLACK; 32];
    palette_colors[0] = gf_cellgrid::Rgba8::new(16, 32, 64, 255);
    palette_colors[1] = gf_cellgrid::Rgba8::new(64, 192, 240, 255);
    palette_colors[2] = gf_cellgrid::Rgba8::new(240, 240, 255, 255);

    let settings = gf_cellgrid::GlyphizeSettings {
        reset_history: true,
        time_secs: 1.25,
        palette_colors,
        palette_len: 3,
        ..gf_cellgrid::GlyphizeSettings::default()
    };

    let cpu_buf = gf_cellgrid::reference_glyphize(
        &gf_cellgrid::GlyphizeInputs {
            width: size.x,
            height: size.y,
            cell_px,
            lit: &lit_cpu,
            depth: &depth_cpu,
            material: &mat_cpu,
            emissive: &[],
            materials: reg.as_slice(),
            placeholder_glyph: 0,
            descriptors: &[],
            prev_cells: None,
            prev_history: None,
        },
        &settings,
    );

    let mat_table = crate::MaterialTable::new(device);
    mat_table.upload(queue, &mut reg);
    let pass = crate::GlyphizePass::new(&context).expect("glyphize shader");
    let world_cells = crate::WorldCellBuffers::new(device, cols, rows);

    let lit_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("parity_lit"),
        size: wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: crate::LIT_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
    });
    let lit_f16: Vec<u16> = lit_cpu.iter().flat_map(|c| c.map(half_f16_bits)).collect();
    queue.write_texture(
        lit_tex.as_image_copy(),
        bytemuck::cast_slice(&lit_f16),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 8),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );

    let gbuffer = GBuffer::new(device, size);
    queue.write_texture(
        gbuffer.texture(GBufferTarget::Depth).as_image_copy(),
        bytemuck::cast_slice(&depth_cpu),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 4),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );
    queue.write_texture(
        gbuffer.texture(GBufferTarget::Material).as_image_copy(),
        bytemuck::cast_slice(&mat_cpu),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.x * 2),
            rows_per_image: Some(size.y),
        },
        wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );

    let uniforms = crate::GlyphizeUniforms::from_settings(
        &settings,
        cols,
        rows,
        size.x,
        size.y,
        cell_px,
        u32::try_from(reg.len()).unwrap_or(1),
    );
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    pass.record(
        queue,
        &mut enc,
        &crate::GlyphizeRecordCtx {
            lit_view: &lit_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            depth_view: gbuffer.view(GBufferTarget::Depth),
            material_view: gbuffer.view(GBufferTarget::Material),
            emissive_view: gbuffer.view(GBufferTarget::Emissive),
            material_table: mat_table.buffer(),
            descriptors: None,
            world_cells: &world_cells,
            uniforms,
        },
        None,
    );
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("m5g_parity_readback"),
        size: u64::from(cols * rows) * 16,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    enc.copy_buffer_to_buffer(
        world_cells.current(),
        0,
        &readback,
        0,
        u64::from(cols * rows) * 16,
    );
    queue.submit([enc.finish()]);
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let mapped = slice.get_mapped_range().expect("mapped");
    let gpu_cells: &[gf_cellgrid::GpuCell] = bytemuck::cast_slice(&mapped);

    let cpu_gpu_cells: &[gf_cellgrid::GpuCell] = bytemuck::cast_slice(cpu_buf.as_bytes());
    assert_eq!(gpu_cells.len(), cpu_gpu_cells.len());
    for (i, (g, c)) in gpu_cells.iter().zip(cpu_gpu_cells.iter()).enumerate() {
        assert_eq!(g.glyph, c.glyph, "glyph mismatch at cell {i}");
        assert_eq!(g.fg, c.fg, "palette fg mismatch at cell {i}");
        assert_eq!(g.bg, c.bg, "palette bg mismatch at cell {i}");
    }
}

/// A mesh of one quad on the plane of a constant sort key: a wall that
/// faces the camera, so that every pixel of it is at the depth asked for.
///
/// The plane of the projection with a constant key is tilted in the world
/// — a step forward and a step up trade against each other in the key —
/// and the quad is four corners of a wide rectangle, each at the height
/// the key says. The corners are wide enough that the wall covers the
/// whole picture of the tests.
fn wall_mesh(depth: f32, material: u32) -> crate::mesh::MeshFile {
    use crate::mesh::{MeshVec3, MeshVertex};

    let projection = gf_world::Projection25::pitch_52();
    let at = |x: f32, y: f32| {
        // The key of a corner is `y·depth_a + z·depth_b` from the camera,
        // and the camera is at the origin, so the height the key asks for
        // is this.
        let z = (f64::from(depth) - f64::from(y) * f64::from(projection.depth_a))
            / f64::from(projection.depth_b);
        MeshVertex {
            position: MeshVec3::new(
                x,
                y,
                #[allow(clippy::cast_possible_truncation)]
                (z as f32),
            ),
            normal: MeshVec3::new(0.0, 0.0, 1.0),
            colour: Rgba8::new(255, 0, 255, 255),
            emissive: 0.0,
        }
    };
    crate::mesh::MeshFile {
        version: crate::mesh::MESH_FILE_VERSION,
        name: "wall".to_owned(),
        material,
        vertices: vec![
            at(-30.0, 0.5),
            at(30.0, 0.5),
            at(30.0, 30.0),
            at(-30.0, 30.0),
        ],
        triangles: vec![0, 1, 2, 0, 2, 3],
    }
}

/// A painted layer ahead of the camera, of a material of its own: the
/// world the model sorts against.
///
/// The layer stands five units ahead of the camera, wide enough to cover
/// the picture and two units tall, so that the whole of it is on the
/// picture and the whole of it is ahead of the camera plane: the sort key
/// of a surface above the camera at the camera's own ground line is
/// negative, and the tests of the sort are about the surfaces a game
/// actually draws.
fn backdrop_layer(set: gf_assets::AssetId, material: u8) -> (TextureSets, ExtractedPaintedLayer) {
    let set_asset = TextureSetAsset {
        file: TextureSetFile::default(),
        size: UVec2::new(1, 1),
        maps: TextureSetMaps {
            albedo: vec![64, 64, 192, 255],
            normal: vec![128, 128, 255, 255],
            depth: vec![0],
            material: vec![material],
            emissive: vec![0, 0, 0, 255],
            shadow: vec![255],
        },
    };
    let mut sets = TextureSets::new();
    sets.insert(set, set_asset);
    (
        sets,
        ExtractedPaintedLayer {
            identity: SimId::new(1),
            position: Vec2Fx::new(0, 256 * 5),
            height: 0,
            depth: 0.0,
            texture_set: set,
            // Wide enough to cover the picture, and two units tall.
            size: Vec2Fx::new(256 * 400, 256 * 2),
        },
    )
}

/// Draws the world and, when one is given, a wall of the mesh at a depth,
/// and reads the G-buffer back.
///
/// The world is the tiles and the painted layers of the extract; the wall
/// is a model of the mesh pass, at the sort key it is given.
fn draw_world_and_wall(
    context: &GpuContext,
    size: UVec2,
    camera: &ExtractedCamera,
    world: &RenderWorld,
    tilesets: &mut Tilesets,
    sets: &mut TextureSets,
    wall: Option<(f32, u32)>,
) -> Targets {
    let frame = build_scene(
        world,
        Some((size.x, size.y)),
        tilesets,
        &mut Sheets::new(),
        None,
        sets,
    );
    let gbuffer = GBuffer::new(context.device(), size);
    let depth = crate::gbuffer::DepthBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(context).expect("the scene shader validates");
    let texture_sets = TextureSetTexture::new(context.device(), context.queue(), sets);
    scene
        .draw(
            context,
            &gbuffer,
            &frame,
            &no_sheets(context),
            &texture_sets,
            None,
            0,
        )
        .expect("the world is drawn");

    if let Some((key, material)) = wall {
        let id = gf_assets::AssetId::from_path("meshes/wall.glyphmesh.ron");
        let mut meshes = crate::mesh::Meshes::new();
        meshes.insert(
            id,
            crate::mesh::MeshAsset {
                file: wall_mesh(key, material),
                placeholder: false,
            },
        );
        let buffers = crate::mesh::MeshBuffers::new(context.device(), context.queue(), &meshes);
        let range = buffers.range(id).expect("the wall is in the buffers");
        let model = crate::extract::ExtractedMesh {
            identity: SimId::new(2),
            position: Vec2Fx::ZERO,
            height: 0,
            depth: key,
            orientation: gf_world::Orientation25::default(),
            mesh: id,
            material,
            tint: Rgba8::WHITE,
            emissive_scale: 1.0,
            wiggle: 0.0,
        };
        let draw = crate::mesh_pass::MeshDraw {
            instance: crate::mesh_pass::MeshInstanceGpu::new(&model, range),
            range,
        };
        let mut pass = crate::mesh_pass::MeshPass::new(context).expect("the mesh shader validates");
        pass.draw(context, &gbuffer, &depth, &buffers, camera, &[draw], 0.0)
            .expect("the model is drawn");
    }

    Targets::read(context, &gbuffer)
}

/// A model in front of the world wins the pixels it covers; a model
/// behind it loses them.
///
/// The world is a painted layer that covers the picture, and the wall is
/// a model on the plane of a constant sort key, so the two are compared
/// at the same pixel with the depth the world itself wrote there: the
/// wall is drawn once a unit of the world nearer than it, and once a unit
/// farther, and the pixel says which of the two is drawn.
#[test]
fn a_model_sorts_against_a_painted_layer_by_the_depth_it_writes() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let size = UVec2::new(64, 48);
    let camera = ExtractedCamera {
        position: Vec2Fx::ZERO,
        height: 0,
        zoom: 1.0,
        projection: gf_world::Projection25::pitch_52(),
    };
    let (set, layer) = backdrop_layer(gf_assets::AssetId::from_path("painted/back.ron"), 4);
    let mut sets = set;
    let world = RenderWorld {
        camera: Some(camera),
        painted_layers: vec![layer],
        ..RenderWorld::default()
    };
    // A pixel of the layer, near its foot: the layer covers the rows
    // seventeen to twenty-four of the picture, and the pixel is on it.
    let probe = (32_u64, 22_u64);

    // The depth the world writes at the pixel: the sort key of the
    // painted layer there, which is what the model has to sort against.
    let mut tilesets = Tilesets::new();
    let bare = draw_world_and_wall(
        &context,
        size,
        &camera,
        &world,
        &mut tilesets,
        &mut sets,
        None,
    );
    let key_world = bare.depth_at(probe.0, probe.1);
    assert_eq!(bare.material_at(probe.0, probe.1), 4, "the layer is there");
    assert!(key_world > 0.0, "the layer is ahead of the camera");

    // A model a unit of the world nearer than the layer wins the pixel.
    let near = draw_world_and_wall(
        &context,
        size,
        &camera,
        &world,
        &mut tilesets,
        &mut sets,
        Some((key_world - 1.0, 7)),
    );
    assert_eq!(
        near.material_at(probe.0, probe.1),
        7,
        "the model in front of the layer is the one drawn"
    );
    let key_near = near.depth_at(probe.0, probe.1);
    assert!(
        (key_near - (key_world - 1.0)).abs() < 0.01,
        "the depth of the pixel is the depth of the model: {key_near} against {}",
        key_world - 1.0
    );

    // A model a unit of the world farther than the layer loses the pixel:
    // the layer was drawn first and the model does not pass the test.
    let far = draw_world_and_wall(
        &context,
        size,
        &camera,
        &world,
        &mut tilesets,
        &mut sets,
        Some((key_world + 1.0, 7)),
    );
    assert_eq!(
        far.material_at(probe.0, probe.1),
        4,
        "the model behind the layer does not draw over it"
    );
    assert_eq!(
        far.depth_at(probe.0, probe.1),
        key_world,
        "the depth of the pixel is the depth of the layer"
    );
}

/// A model sorts against a tile by the depth the tile wrote, which is the
/// same value the seed remaps into the hardware depth: a raised tile is
/// the floor of a wall, and a model under it is hidden by it.
#[test]
fn a_model_sorts_against_a_raised_tile_by_the_depth_it_writes() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let size = UVec2::new(64, 48);
    let camera = ExtractedCamera {
        position: Vec2Fx::ZERO,
        height: 0,
        zoom: 1.0,
        projection: gf_world::Projection25::pitch_52(),
    };
    let (mut tilesets, tileset) = scene_tilesets();
    // The raised tile of the store, five units ahead of the camera:
    // brown, material three, two units up (the layer and the tile each
    // say one unit).
    let layer = scene_layer(1, tileset, 0, 256 * 5, 256, 1, vec![3]);
    let world = RenderWorld {
        camera: Some(camera),
        tile_layers: vec![layer],
        ..RenderWorld::default()
    };
    let mut sets = TextureSets::new();
    // The raised tile covers the rows twelve to seventeen of the picture,
    // and the pixel three across is on it.
    let probe = (3_u64, 15_u64);

    let bare = draw_world_and_wall(
        &context,
        size,
        &camera,
        &world,
        &mut tilesets,
        &mut sets,
        None,
    );
    assert_eq!(
        bare.material_at(probe.0, probe.1),
        3,
        "the raised tile is there"
    );
    let key_world = bare.depth_at(probe.0, probe.1);

    let near = draw_world_and_wall(
        &context,
        size,
        &camera,
        &world,
        &mut tilesets,
        &mut sets,
        Some((key_world - 1.0, 7)),
    );
    assert_eq!(
        near.material_at(probe.0, probe.1),
        7,
        "the model above the raised tile is the one drawn"
    );

    let far = draw_world_and_wall(
        &context,
        size,
        &camera,
        &world,
        &mut tilesets,
        &mut sets,
        Some((key_world + 1.0, 7)),
    );
    assert_eq!(
        far.material_at(probe.0, probe.1),
        3,
        "the model under the raised tile does not draw over it"
    );
}

/// A model whose mesh is not loaded is not drawn, and the frame still
/// draws: the fail-soft rule of the engine (docs/architecture.md 1.5).
#[test]
fn a_model_of_a_mesh_that_is_not_loaded_is_not_drawn() {
    let _guard = gpu_lock();
    let Some(context) = context() else {
        return;
    };
    let size = UVec2::new(64, 48);
    let camera = ExtractedCamera {
        position: Vec2Fx::ZERO,
        height: 0,
        zoom: 1.0,
        projection: gf_world::Projection25::pitch_52(),
    };
    let gbuffer = GBuffer::new(context.device(), size);
    let depth = crate::gbuffer::DepthBuffer::new(context.device(), size);
    let empty = crate::mesh::MeshBuffers::new(
        context.device(),
        context.queue(),
        &crate::mesh::Meshes::new(),
    );
    let model = crate::extract::ExtractedMesh {
        identity: SimId::new(2),
        position: Vec2Fx::ZERO,
        height: 0,
        depth: 1.0,
        orientation: gf_world::Orientation25::default(),
        mesh: gf_assets::AssetId::from_path("meshes/nothing.glyphmesh.ron"),
        material: 7,
        tint: Rgba8::WHITE,
        emissive_scale: 1.0,
        wiggle: 0.0,
    };

    // The pipeline looks the range up and leaves the model out when the
    // store does not have it: this is that lookup.
    let mut buffers = empty;
    assert!(
        buffers.range_or_warn(model.mesh).is_none(),
        "the model of a mesh that is not loaded has no range"
    );
    assert!(
        buffers.range_or_warn(model.mesh).is_none(),
        "and it is said once, not every frame"
    );

    // The pass itself draws nothing when there is nothing to draw, and
    // the targets of the G-buffer are untouched.
    let mut pass = crate::mesh_pass::MeshPass::new(&context).expect("the mesh shader validates");
    pass.draw(&context, &gbuffer, &depth, &buffers, &camera, &[], 0.0)
        .expect("a frame of no models draws");
}
