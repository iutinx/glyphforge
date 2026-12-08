//! The shimmer of the picture, measured.
//!
//! The shimmer is the twinkle of the glyphs when the camera moves: the
//! world slides under the cells, and the glyph of a cell changes with
//! it. The number of the cells that change between two frames is the
//! measure of it.

use gf_gpu::GpuContext;
use wgpu::{Buffer, BufferDescriptor, BufferUsages, CommandEncoderDescriptor, MapMode};

/// How many bytes a cell is.
const CELL_SIZE: usize = 16;

/// Reads the cells of a buffer back from the GPU.
///
/// # Errors
///
/// Returns an error when the cells cannot be copied out or mapped.
pub fn read_cells(context: &GpuContext, buffer: &Buffer, size: u64) -> anyhow::Result<Vec<u8>> {
    let device = context.device();
    let staging = device.create_buffer(&BufferDescriptor {
        label: Some("cells readback"),
        size,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("cells readback"),
    });
    encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, size);
    context.queue().submit([encoder.finish()]);

    let slice = staging.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| anyhow::anyhow!("the cells could not be read back: {error}"))?;
    receiver
        .recv()
        .map_err(|error| anyhow::anyhow!("the cells could not be read back: {error}"))?
        .map_err(|error| anyhow::anyhow!("the cells could not be read back: {error}"))?;

    let range = slice
        .get_mapped_range()
        .map_err(|error| anyhow::anyhow!("the cells could not be read back: {error}"))?;
    let data = range.to_vec();
    drop(range);
    staging.unmap();
    Ok(data)
}

/// How many cells have a different glyph than they had.
#[must_use]
pub fn changed(previous: &[u8], current: &[u8]) -> usize {
    previous
        .as_chunks::<CELL_SIZE>()
        .0
        .iter()
        .zip(current.as_chunks::<CELL_SIZE>().0.iter())
        .filter(|(before, after)| before[..4] != after[..4])
        .count()
}

/// The sum of the cells that changed, and how many frames there were.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shimmer {
    /// The cells that changed, over all the frames.
    pub total: usize,
    /// The frames that were measured.
    pub frames: usize,
    /// The most cells that changed in one frame.
    pub worst: usize,
}

impl Shimmer {
    /// Adds a frame to the measure.
    pub fn add(&mut self, changed: usize) {
        self.total = self.total.saturating_add(changed);
        self.frames = self.frames.saturating_add(1);
        self.worst = self.worst.max(changed);
    }

    /// The cells that changed a frame, on average.
    #[must_use]
    pub fn mean(&self) -> f32 {
        if self.frames == 0 {
            return 0.0;
        }
        let total = u16::try_from(self.total).unwrap_or(u16::MAX);
        let frames = u16::try_from(self.frames).unwrap_or(1);
        f32::from(total) / f32::from(frames)
    }
}
