//! Frame timing: how long a frame took, and how long its parts took.
//!
//! The GPU timestamps are the real thing: they say how long the GPU spent
//! on each part of the frame, which is what the profiler shows
//! (docs/architecture.md 8.9). Not every adapter can do that — the feature
//! is asked for only when the adapter has it — so the CPU clock measures
//! the frame as a whole where the GPU cannot.
//!
//! # The order of a frame
//!
//! The timestamps of a frame cannot be read in the frame itself. On Metal
//! the samples of a pass are only resolvable by a **later** command buffer,
//! so the timer resolves the frame that has just been submitted in a command
//! buffer of its own:
//!
//! 1. the application records its passes, each with [`FrameTimer::writes`];
//! 2. the application submits them;
//! 3. the application calls [`FrameTimer::finish_frame`], which resolves the
//!    timestamps and starts the readback;
//! 4. the values arrive while the next frame is being drawn.
//!
//! The readback is a frame late on purpose. A frame never waits for the GPU
//! to finish just to be measured.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wgpu::{
    Buffer, BufferDescriptor, BufferUsages, MapMode, PollType, QuerySet, QuerySetDescriptor,
    QueryType, RenderPassTimestampWrites,
};

use crate::context::GpuContext;

/// How many timestamps a part of a frame takes: one to start, one to end.
const TIMESTAMPS_PER_PART: u32 = 2;

/// The size of one timestamp, in bytes.
const TIMESTAMP_BYTES: u64 = 8;

/// Measures the parts of a frame.
///
/// The GPU timestamps are used when the adapter supports them. The CPU clock
/// is always available, so the frame time can be reported either way.
pub struct FrameTimer {
    gpu: Option<GpuTimer>,
    cpu_start: Option<Instant>,
}

impl FrameTimer {
    /// Creates a timer for a frame with `parts` measured parts.
    ///
    /// The parts are numbered from zero, and each one gets a start and an
    /// end timestamp.
    #[must_use]
    pub fn new(context: &GpuContext, parts: u32) -> Self {
        let gpu = GpuTimer::new(context, parts);
        Self {
            gpu,
            cpu_start: None,
        }
    }

    /// Whether the GPU timestamps are in use.
    #[must_use]
    pub const fn is_gpu(&self) -> bool {
        self.gpu.is_some()
    }

    /// Starts the CPU clock.
    ///
    /// The GPU timestamps do not need this: they measure the GPU's own time.
    pub fn begin(&mut self) {
        self.cpu_start = Some(Instant::now());
    }

    /// How long the CPU has been busy with this frame.
    #[must_use]
    pub fn cpu_elapsed(&self) -> Option<Duration> {
        self.cpu_start.map(|start| start.elapsed())
    }

    /// The timestamp writes for a part, to be put in that pass's descriptor.
    ///
    /// `None` when the GPU timestamps are not in use, or when the part is
    /// out of range.
    #[must_use]
    pub fn writes(&self, part: u32) -> Option<RenderPassTimestampWrites<'_>> {
        let gpu = self.gpu.as_ref()?;
        if part >= gpu.parts {
            return None;
        }
        Some(RenderPassTimestampWrites {
            query_set: &gpu.query_set,
            beginning_of_pass_write_index: Some(part * TIMESTAMPS_PER_PART),
            end_of_pass_write_index: Some(part * TIMESTAMPS_PER_PART + 1),
        })
    }

    /// Ends the frame: resolves the timestamps and starts the readback.
    ///
    /// This has to be called after the frame has been submitted, because the
    /// timestamps of a frame can only be resolved by a later command buffer.
    /// The timer submits that command buffer itself.
    pub fn finish_frame(&self, context: &GpuContext) {
        let Some(gpu) = self.gpu.as_ref() else {
            return;
        };
        gpu.finish_frame(context);
    }

    /// How long each part of the last frame took on the GPU.
    ///
    /// The values are one frame late: they are the ones the GPU finished
    /// measuring while this frame was being drawn. Empty until the first
    /// readback has arrived.
    #[must_use]
    pub fn durations(&self) -> Vec<Duration> {
        let Some(gpu) = self.gpu.as_ref() else {
            return Vec::new();
        };
        gpu.durations()
    }

    /// Lets the GPU finish, so that a finished readback can be picked up.
    ///
    /// This has to be called once a frame: it is what lets the callback of
    /// a finished readback run.
    pub fn poll(&self, context: &GpuContext) {
        if let Err(error) = context.device().poll(PollType::Poll) {
            tracing::warn!(%error, "the device could not be polled");
        }
    }

    /// Waits for the GPU to finish.
    ///
    /// This blocks until the device is idle, so it belongs to the places
    /// that wait for a result anyway: the screenshot path, and the tests.
    /// A frame of the window never waits for the GPU.
    pub fn wait(&self, context: &GpuContext) {
        if let Err(error) = context.device().poll(PollType::wait_indefinitely()) {
            tracing::warn!(%error, "the device could not be waited for");
        }
    }
}

/// The GPU side of the timer.
struct GpuTimer {
    query_set: QuerySet,
    resolve: Buffer,
    readback: Buffer,
    /// The number of measured parts.
    parts: u32,
    /// Nanoseconds per timestamp tick.
    period: f32,
    /// The bytes that came back from the GPU, and whether a read is in
    /// flight.
    state: Arc<Mutex<ReadState>>,
}

/// What came back from the GPU.
#[derive(Default)]
struct ReadState {
    bytes: Option<Vec<u8>>,
    /// Whether a readback is in flight. A buffer cannot be mapped twice.
    reading: bool,
}

impl GpuTimer {
    /// Creates the query set and the buffers, if the adapter can do it.
    fn new(context: &GpuContext, parts: u32) -> Option<Self> {
        if !context.supports(wgpu::Features::TIMESTAMP_QUERY) {
            tracing::info!("the device has no timestamp queries; the CPU clock is used instead");
            return None;
        }

        let parts = parts.max(1);
        let device = context.device();
        let queue = context.queue();

        let query_set = device.create_query_set(&QuerySetDescriptor {
            label: Some("frame timestamps"),
            ty: QueryType::Timestamp,
            count: parts * TIMESTAMPS_PER_PART,
        });

        // The resolve buffer has to be aligned, and the readback buffer
        // holds the same bytes.
        let bytes = u64::from(parts * TIMESTAMPS_PER_PART) * TIMESTAMP_BYTES;
        let size = bytes.div_ceil(wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT)
            * wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT;

        let resolve = device.create_buffer(&BufferDescriptor {
            label: Some("timestamp resolve"),
            size,
            usage: BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&BufferDescriptor {
            label: Some("timestamp readback"),
            size,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        Some(Self {
            query_set,
            resolve,
            readback,
            parts,
            period: queue.get_timestamp_period(),
            state: Arc::new(Mutex::new(ReadState::default())),
        })
    }

    /// Resolves the timestamps of the frame that was just submitted.
    fn finish_frame(&self, context: &GpuContext) {
        // A buffer that is still being read cannot be written to. The frame
        // is skipped rather than waited for: the profiler shows the values
        // of the frame before, which is better than a stalled frame.
        {
            let Ok(state) = self.state.lock() else {
                return;
            };
            if state.reading {
                tracing::debug!("the timestamps of the last frame are not back yet");
                return;
            }
        }

        let mut encoder =
            context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("timestamp resolve"),
                });
        let count = self.parts * TIMESTAMPS_PER_PART;
        encoder.resolve_query_set(&self.query_set, 0..count, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, self.readback.size());
        context.queue().submit([encoder.finish()]);

        self.start_read();
    }

    /// Starts reading the buffer the timestamps were copied into.
    fn start_read(&self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.reading {
            return;
        }
        state.reading = true;
        drop(state);

        let state = Arc::clone(&self.state);
        let buffer = self.readback.clone();
        let handle = buffer.clone();
        handle.map_async(MapMode::Read, 0..handle.size(), move |result| {
            if let Err(error) = result {
                tracing::warn!(%error, "the timestamps could not be read back");
                if let Ok(mut state) = state.lock() {
                    state.reading = false;
                }
                return;
            }
            let data = match buffer.get_mapped_range(0..buffer.size()) {
                Ok(data) => data,
                Err(error) => {
                    tracing::warn!(%error, "the timestamps could not be read");
                    if let Ok(mut state) = state.lock() {
                        state.reading = false;
                    }
                    return;
                }
            };
            let bytes = data.to_vec();
            drop(data);
            buffer.unmap();
            if let Ok(mut state) = state.lock() {
                state.bytes = Some(bytes);
                state.reading = false;
            }
        });
    }

    /// The durations of the parts of the last frame.
    fn durations(&self) -> Vec<Duration> {
        let Ok(state) = self.state.lock() else {
            return Vec::new();
        };
        let Some(bytes) = state.bytes.as_ref() else {
            return Vec::new();
        };

        let mut durations = Vec::with_capacity(self.parts as usize);
        for part in 0..self.parts as usize {
            let start = read_tick(bytes, part * 2);
            let end = read_tick(bytes, part * 2 + 1);
            match (start, end) {
                // A timestamp that has not been written yet reads as zero,
                // and the difference would be nonsense.
                (Some(start), Some(end)) if end >= start => {
                    let ticks = end - start;
                    // The tick count is the length of a frame in nanoseconds
                    // at most, so the float it becomes loses nothing that
                    // matters. Fixed-point arithmetic would only add noise.
                    #[allow(clippy::cast_precision_loss)]
                    let seconds = ticks as f64 * f64::from(self.period) / 1_000_000_000.0;
                    durations.push(Duration::from_secs_f64(seconds));
                }
                _ => durations.push(Duration::ZERO),
            }
        }
        durations
    }
}

/// Reads one timestamp out of the bytes that came back.
fn read_tick(bytes: &[u8], index: usize) -> Option<u64> {
    let start = index * size_of::<u64>();
    let end = start.checked_add(size_of::<u64>())?;
    let slice = bytes.get(start..end)?;
    Some(u64::from_le_bytes(slice.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timestamp_is_read_from_the_bytes() {
        let mut bytes = vec![0u8; 32];
        bytes[0..8].copy_from_slice(&10u64.to_le_bytes());
        bytes[16..24].copy_from_slice(&40u64.to_le_bytes());
        assert_eq!(read_tick(&bytes, 0), Some(10));
        assert_eq!(read_tick(&bytes, 2), Some(40));
        assert_eq!(
            read_tick(&bytes, 1),
            Some(0),
            "a timestamp that was never written"
        );
        assert_eq!(read_tick(&bytes, 4), None, "past the end of the buffer");
    }

    #[test]
    fn a_short_buffer_reads_as_nothing() {
        assert_eq!(read_tick(&[0u8; 4], 0), None);
    }
}
