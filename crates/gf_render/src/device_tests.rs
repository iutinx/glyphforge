//! The parts of the renderer that need a real device.
//!
//! These tests are the ones that cannot run on a machine without a GPU,
//! so they are written the way the smoke test of the GPU layer is: a
//! missing adapter is not a failure, anything else is.

#![cfg(test)]

use std::path::PathBuf;

use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::cell::{Cell, CellFlags};
use gf_cellgrid::color::Rgba8;
use gf_cellgrid::raster::rasterize;
use gf_core::glam::{IVec2, UVec2};
use gf_gpu::GpuContext;
use gf_gpu::config::GpuConfig;

use crate::atlas::Atlas;
use crate::offscreen::Offscreen;
use crate::present::PresentPass;
use crate::uniforms::LayerUniforms;

/// The difference the two are allowed to have in a channel.
///
/// The CPU rasteriser blends in sixty-four bits and the GPU in
/// thirty-two, and the driver encodes the sRGB on its own. The two are
/// the same picture, but the last bit of a colour may differ.
const CHANNEL_TOLERANCE: u8 = 2;

/// The share of the pixels that may differ by more than one.
const STRICT_TOLERANCE: u8 = 1;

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
    let (Some(context), Some(directory)) = (context(), atlas_directory()) else {
        return;
    };
    let atlas = Atlas::load(&directory, "regular").expect("the atlas is there");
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
    let width = u64::from(size.x);
    let bytes_per_row = width * 4;

    let mut strict = 0_usize;
    let mut loose = 0_usize;
    let mut worst = 0_u8;

    for y in 0..u64::from(size.y) {
        for x in 0..width {
            let gpu = pixel(&pixels, bytes_per_row, x, y);
            let cpu = expected
                .pixel(u32::try_from(x).unwrap_or(0), u32::try_from(y).unwrap_or(0))
                .expect("the pixel is there");

            let difference = [
                gpu.r.abs_diff(cpu.r),
                gpu.g.abs_diff(cpu.g),
                gpu.b.abs_diff(cpu.b),
                gpu.a.abs_diff(cpu.a),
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

    let pixels_count = usize::try_from(width * u64::from(size.y))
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
    let (Some(context), Some(directory)) = (context(), atlas_directory()) else {
        return;
    };
    let atlas = Atlas::load(&directory, "regular").expect("the atlas is there");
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

    let timer = gf_gpu::FrameTimer::new(&context, 1);
    assert!(timer.is_gpu(), "the GPU timestamps are in use");

    offscreen
        .render(&context, &mut pass, &layer, Some(&timer))
        .expect("the frame is drawn");
    timer.finish_frame(&context);
    timer.poll(&context);

    for _ in 0..10 {
        if !timer.durations().is_empty() {
            break;
        }
        let _ = context.device().poll(wgpu::PollType::wait_indefinitely());
    }

    let durations = timer.durations();
    assert_eq!(durations.len(), 1, "one part was measured");
    assert!(
        durations[0] > std::time::Duration::ZERO,
        "the GPU wrote a timestamp: {:?}",
        durations[0]
    );
}

/// Where the timestamps of a pass are resolved decides whether they come
/// back.
///
/// The timer of the GPU layer resolves the frame in a command buffer of
/// its own, because that is what Metal wants. This test resolves in the
/// same command buffer as the pass, and compares.
#[test]
fn the_timestamps_come_back_from_either_resolve() {
    let (Some(context), Some(directory)) = (context(), atlas_directory()) else {
        return;
    };
    let atlas = Atlas::load(&directory, "regular").expect("the atlas is there");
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
    let query_set = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("timestamps"),
        ty: wgpu::QueryType::Timestamp,
        count: 2,
    });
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

    // The pass and the resolve, in one command buffer.
    let pipeline = pass
        .pipeline(wgpu::TextureFormat::Rgba8UnormSrgb)
        .expect("the pipeline is built");
    let offscreen = Offscreen::new(device, size);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("same buffer"),
    });
    layer.draw(
        pipeline,
        &mut encoder,
        offscreen.view(),
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &query_set,
            beginning_of_pass_write_index: Some(0),
            end_of_pass_write_index: Some(1),
        }),
    );
    encoder.resolve_query_set(&query_set, 0..2, &resolve, 0);
    encoder.copy_buffer_to_buffer(&resolve, 0, &readback, 0, 256);
    context.queue().submit([encoder.finish()]);

    let slice = readback.slice(..);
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
    readback.unmap();

    tracing::info!(start, end, "the samples of the pass");
    assert!(end > start, "the pass took time: {start}..{end}");
}
