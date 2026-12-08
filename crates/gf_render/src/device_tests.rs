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
        let glyph = table.lookup(*ch).map(|entry| entry.index).unwrap_or(0);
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
    let offscreen = Offscreen::new(context.device(), size, wgpu::TextureFormat::Rgba8UnormSrgb);
    let pixels = offscreen
        .render(&context, &mut pass, &layer)
        .expect("the frame is drawn");

    // The rows of the readback are padded to the alignment the driver
    // wants, so the picture is taken out of them row by row.
    let width = u64::from(size.x);
    let bytes_per_row = width * 4;
    let padded = bytes_per_row.div_ceil(256) * 256;

    let mut strict = 0_usize;
    let mut loose = 0_usize;
    let mut worst = 0_u8;

    for y in 0..u64::from(size.y) {
        for x in 0..width {
            let gpu = pixel(&pixels, padded, x, y);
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

    let pixels_count = (width * u64::from(size.y)).max(1) as usize;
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
fn pixel(pixels: &[u8], padded: u64, x: u64, y: u64) -> Rgba8 {
    let start = (y * padded + x * 4) as usize;
    let bytes = pixels.get(start..start + 4).expect("the pixel is there");
    Rgba8::new(bytes[0], bytes[1], bytes[2], bytes[3])
}
