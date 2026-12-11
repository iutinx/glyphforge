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

use crate::extract::{ExtractedCamera, ExtractedLight, ExtractedTileLayer, RenderWorld};
use crate::gbuffer::{GBuffer, GBufferTarget};
use crate::lighting::{LightingPass, LitTarget, gpu_lights, shade};
use crate::offscreen::{Offscreen, read_texture_block};
use crate::present::{Layer, PresentPass};
use crate::scene::{SceneFrame, ScenePass, build_scene};
use crate::sheet::{SheetAsset, SheetFile, SheetTexture, Sheets};
use crate::tileset::Tilesets;
use crate::uniforms::LayerUniforms;
use gf_core::fixed::Vec2Fx;
use gf_core::ids::SimId;
use gf_world::LightKind;
use gf_world::projection::ScreenPoint;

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

    /// The material of a pixel.
    fn material_at(&self, x: u64, y: u64) -> u16 {
        u16::from_le_bytes(
            self.at(&self.material, x, y, 2)
                .try_into()
                .expect("two bytes"),
        )
    }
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
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut store,
        &mut Sheets::new(),
        None,
    );
    assert_eq!(frame.instances.len(), 4);

    let gbuffer = GBuffer::new(context.device(), size);
    let mut pass = ScenePass::new(&context).expect("the shader validates");
    pass.draw(&context, &gbuffer, &frame, &no_sheets(&context), None, 0)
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
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut store,
        &mut Sheets::new(),
        None,
    );

    let gbuffer = GBuffer::new(context.device(), size);
    let mut pass = ScenePass::new(&context).expect("the shader validates");
    pass.draw(&context, &gbuffer, &frame, &no_sheets(&context), None, 0)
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

/// The texture of the sheets for a scene that has none: one layer of
/// one transparent pixel, which is what an empty store builds.
fn no_sheets(context: &GpuContext) -> SheetTexture {
    SheetTexture::new(context.device(), context.queue(), &Sheets::new())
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
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut store,
        &mut Sheets::new(),
        None,
    );
    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(context).expect("the scene shader validates");
    scene
        .draw(context, &gbuffer, &frame, &no_sheets(context), None, 0)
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
        },
        ExtractedLight {
            identity: SimId::new(2),
            kind: LightKind::Ambient,
            position: Vec2Fx::ZERO,
            height: 0,
            radius: 0,
            intensity: 64,
            colour: Rgba8::WHITE,
        },
    ]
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
    let (mut store, tileset) = scene_tilesets();

    let size = UVec2::new(24, 16);
    let camera = scene_camera();
    let lights = lighting_lights();
    let render = RenderWorld {
        camera: Some(camera),
        tile_layers: vec![scene_layer(1, tileset, 0, 0, 0, 2, vec![1, 2, 3, 1])],
        sprites: Vec::new(),
        lights: Vec::new(),
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut store,
        &mut Sheets::new(),
        None,
    );

    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(&context).expect("the scene shader validates");
    scene
        .draw(&context, &gbuffer, &frame, &no_sheets(&context), None, 0)
        .expect("the scene is drawn");

    let lit = LitTarget::new(context.device(), size);
    let mut lighting = LightingPass::new(&context).expect("the lighting shader validates");
    lighting
        .draw(
            &context,
            &gbuffer,
            &lit,
            render.camera.as_ref().expect("there is a camera"),
            &lights,
            None,
            0,
        )
        .expect("the lighting is drawn");

    let bytes = read_texture_block(&context, lit.texture(), size, 8).expect("the lit is read");
    let bytes_per_row = u64::from(size.x) * 8;

    // The pixel in the middle of the near tile: a tile is there, and the
    // lamp is over it.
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
    let albedo = surface.to_linear();
    let facing = Rgba8::unpack(instance.normal);
    let normal = [
        f32::from(facing.r) / 255.0 * 2.0 - 1.0,
        f32::from(facing.g) / 255.0 * 2.0 - 1.0,
        f32::from(facing.b) / 255.0 * 2.0 - 1.0,
    ];

    let handed = gpu_lights(&lights);
    let ambient = [handed.ambient[0], handed.ambient[1], handed.ambient[2]];
    let expected = shade(
        [as_f32(albedo[0]), as_f32(albedo[1]), as_f32(albedo[2])],
        normal,
        [world.x, world.y, world.z],
        ambient,
        &handed.lights,
    );

    let drawn = lit_at(&bytes, bytes_per_row, 3, 15);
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
    let empty = lit_at(&bytes, bytes_per_row, 12, 3);
    assert!(empty[0].abs() < 1.0e-6, "nothing is lit: {}", empty[0]);
    assert!(empty[3].abs() < 1.0e-6, "nothing is there: {}", empty[3]);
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
    };
    let (mut tilesets, _) = scene_tilesets();
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut tilesets,
        &mut store,
        Some(&texture),
    );
    assert_eq!(frame.instances.len(), 1, "the sprite is one instance");
    assert_eq!(frame.instances[0].kind, 1);

    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(&context).expect("the scene shader validates");
    scene
        .draw(&context, &gbuffer, &frame, &texture, None, 0)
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
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut tilesets,
        &mut store,
        Some(&texture),
    );
    assert_eq!(frame.instances.len(), 2, "a tile and a sprite");
    // The sprite is the farther one, so it is built first and drawn
    // first: the tile is the last of the two.
    assert_eq!(frame.instances[0].kind, 1, "the sprite is drawn first");
    assert_eq!(frame.instances[1].kind, 0, "the tile is drawn after it");

    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(&context).expect("the scene shader validates");
    scene
        .draw(&context, &gbuffer, &frame, &texture, None, 0)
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
    };
    let (mut tilesets, _) = scene_tilesets();
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut tilesets,
        &mut store,
        Some(&texture),
    );
    assert_eq!(frame.instances.len(), 1);

    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(&context).expect("the scene shader validates");
    scene
        .draw(&context, &gbuffer, &frame, &texture, None, 0)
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
    };
    let frame = build_scene(
        &render,
        Some((size.x, size.y)),
        &mut store,
        &mut Sheets::new(),
        None,
    );

    let gbuffer = GBuffer::new(context.device(), size);
    let mut scene = ScenePass::new(&context).expect("the scene shader validates");
    scene
        .draw(&context, &gbuffer, &frame, &no_sheets(&context), None, 0)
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
