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
//! The timestamps of a frame cannot be read in the frame itself. The
//! samples of a pass are written by the GPU when the pass has finished,
//! and they are read back later, so the reading of a frame is always the
//! reading of an earlier frame:
//!
//! 1. the application records its passes, each with [`FrameTimer::writes`];
//! 2. the application submits them;
//! 3. the application calls [`FrameTimer::finish_frame`], which resolves
//!    the timestamps and starts the readback;
//! 4. the values arrive while the next frame is being drawn.
//!
//! The readback is late on purpose. A frame never waits for the GPU to
//! finish just to be measured.
//!
//! # A query set for every frame in flight
//!
//! The samples of a pass live in a buffer that belongs to the query set,
//! and on Metal that buffer is shared by every frame that uses the same
//! query set. Each frame in flight therefore has a query set of its own,
//! with its own buffers, so that the frames cannot tread on each other's
//! samples.
//!
//! # The resolve is late, and it has to be
//!
//! A window presents three frames ahead, so the GPU is about three frames
//! behind the application: the pass of a frame has not run yet when the
//! frame is over. A resolve that reads the samples of a frame straight
//! away therefore reads the samples of an *earlier* frame — the samples
//! of the pass have not been written yet.
//!
//! So the timer keeps a ring of frames in flight and resolves the
//! **oldest** one: its pass has certainly run, and its samples are
//! certainly there. The reading that comes back is a few frames old, which
//! is what a profiler shows anyway.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wgpu::{
    Buffer, BufferDescriptor, BufferUsages, ComputePassTimestampWrites, MapMode, PollType,
    QuerySet, QuerySetDescriptor, QueryType, RenderPassTimestampWrites,
};

use crate::context::GpuContext;

/// How many timestamps a part of a frame takes: one to start, one to end.
const TIMESTAMPS_PER_PART: u32 = 2;

/// The size of one timestamp, in bytes.
const TIMESTAMP_BYTES: u64 = 8;

/// How many frames the timer keeps in flight.
///
/// Six is enough for the three frames a window presents ahead: the oldest
/// frame of the ring has certainly been through the GPU by the time it is
/// resolved.
const FRAMES_IN_FLIGHT: usize = 6;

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
    /// `None` when the GPU timestamps are not in use, or when the part
    /// is out of range.
    #[must_use]
    pub fn writes(&self, part: u32) -> Option<RenderPassTimestampWrites<'_>> {
        let gpu = self.gpu.as_ref()?;
        if part >= gpu.parts {
            return None;
        }
        let slot = gpu.slots.get(gpu.current)?;
        Some(RenderPassTimestampWrites {
            query_set: &slot.query_set,
            beginning_of_pass_write_index: Some(part * TIMESTAMPS_PER_PART),
            end_of_pass_write_index: Some(part * TIMESTAMPS_PER_PART + 1),
        })
    }

    /// The timestamp writes for a part of a compute pass.
    ///
    /// The compute pass of the glyphize is measured the same way as a
    /// render pass, and it is a different type in wgpu: the two do not
    /// borrow the same query set.
    ///
    /// `None` when the GPU timestamps are not in use, or when the part
    /// is out of range.
    #[must_use]
    pub fn compute_writes(&self, part: u32) -> Option<ComputePassTimestampWrites<'_>> {
        let gpu = self.gpu.as_ref()?;
        if part >= gpu.parts {
            return None;
        }
        let slot = gpu.slots.get(gpu.current)?;
        Some(ComputePassTimestampWrites {
            query_set: &slot.query_set,
            beginning_of_pass_write_index: Some(part * TIMESTAMPS_PER_PART),
            end_of_pass_write_index: Some(part * TIMESTAMPS_PER_PART + 1),
        })
    }

    /// Ends the frame: resolves the timestamps and starts the readback.
    ///
    /// This has to be called after the frame has been submitted, because
    /// the timestamps of a frame are resolved by a later command buffer.
    /// The timer submits that command buffer itself.
    ///
    /// The frame that is resolved is the oldest one of the ring, because
    /// the GPU is a few frames behind the application and the samples of
    /// a frame that has just been submitted have not been written yet.
    pub fn finish_frame(&mut self, context: &GpuContext) {
        let Some(gpu) = self.gpu.as_mut() else {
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
    /// The query sets of the frames in flight.
    slots: Vec<Slot>,
    /// The slot the frame being drawn writes its timestamps into.
    current: usize,
    /// How many frames have been measured.
    sequence: u64,
    /// The number of measured parts.
    parts: u32,
    /// Nanoseconds per timestamp tick.
    period: f32,
}

/// One frame in flight: its query set and its buffers.
#[derive(Clone)]
struct Slot {
    query_set: QuerySet,
    resolve: Buffer,
    readback: Buffer,
    /// What came back from the GPU.
    state: Arc<Mutex<ReadState>>,
}

/// What came back from the GPU.
#[derive(Default)]
struct ReadState {
    /// The bytes of the last measurement of this slot.
    bytes: Option<Vec<u8>>,
    /// The frame the bytes belong to.
    sequence: u64,
    /// Whether a read is in flight. A buffer cannot be mapped twice.
    reading: bool,
}

impl GpuTimer {
    /// Creates the query sets and the buffers, if the adapter can do it.
    fn new(context: &GpuContext, parts: u32) -> Option<Self> {
        if !context.supports(wgpu::Features::TIMESTAMP_QUERY) {
            tracing::info!("the device has no timestamp queries; the CPU clock is used instead");
            return None;
        }

        let parts = parts.max(1);
        let device = context.device();
        let queue = context.queue();

        // The resolve buffer has to be aligned, and the readback buffer
        // holds the same bytes.
        let bytes = u64::from(parts * TIMESTAMPS_PER_PART) * TIMESTAMP_BYTES;
        let size = bytes.div_ceil(wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT)
            * wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT;

        let slots = (0..FRAMES_IN_FLIGHT)
            .map(|_| {
                let query_set = device.create_query_set(&QuerySetDescriptor {
                    label: Some("frame timestamps"),
                    ty: QueryType::Timestamp,
                    count: parts * TIMESTAMPS_PER_PART,
                });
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

                Slot {
                    query_set,
                    resolve,
                    readback,
                    state: Arc::new(Mutex::new(ReadState::default())),
                }
            })
            .collect();

        Some(Self {
            slots,
            current: 0,
            sequence: 0,
            parts,
            period: queue.get_timestamp_period(),
        })
    }

    /// Resolves the oldest frame of the ring, and hands the next frame the
    /// next query set.
    ///
    /// The oldest frame is the one whose pass has certainly run: the GPU
    /// is a few frames behind the application, and the samples of a frame
    /// that has just been submitted have not been written yet.
    fn finish_frame(&mut self, context: &GpuContext) {
        self.sequence += 1;

        // The oldest frame of the ring is the one the next frame will use.
        let index = (self.current + 1) % self.slots.len().max(1);
        if let Some(slot) = self.slots.get(index).cloned() {
            let sequence = self.sequence.saturating_sub(self.slots.len() as u64 - 1);
            slot.resolve(context, sequence);
        }

        // The next frame gets a query set of its own.
        self.current = (self.current + 1) % self.slots.len().max(1);
    }

    /// The durations of the parts of the last frame that was measured.
    fn durations(&self) -> Vec<Duration> {
        // The frames of the ring come back out of order, so the newest
        // measurement is the one that is shown. A frame whose samples
        // have not been written yet reads as zero, and the frame before
        // it is shown instead.
        let mut measurements: Vec<(u64, Vec<u8>)> = Vec::with_capacity(self.slots.len());
        for slot in &self.slots {
            let Ok(state) = slot.state.lock() else {
                continue;
            };
            let Some(bytes) = state.bytes.as_ref() else {
                continue;
            };
            measurements.push((state.sequence, bytes.clone()));
        }
        measurements.sort_by_key(|(sequence, _)| std::cmp::Reverse(*sequence));

        for (_, bytes) in measurements {
            let durations = self.decode(&bytes);
            if durations.iter().any(|duration| !duration.is_zero()) {
                return durations;
            }
        }

        Vec::new()
    }

    /// The durations that the bytes of a measurement hold.
    fn decode(&self, bytes: &[u8]) -> Vec<Duration> {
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

impl Slot {
    /// Resolves the samples of the frame and reads them back.
    ///
    /// The resolve is in a command buffer of its own, submitted after the
    /// frame: the samples of a pass are written when the pass has run, and
    /// that is never in the frame itself.
    fn resolve(&self, context: &GpuContext, sequence: u64) {
        // A buffer that is still mapped cannot be written to. The mapping
        // is cancelled: the reading of the frame before is lost, and the
        // buffer is free for this frame.
        let mapped = self.state.lock().is_ok_and(|mut state| {
            let reading = state.reading;
            state.reading = false;
            reading
        });
        if mapped {
            self.readback.unmap();
        }

        let count = self.query_set.count();
        let mut encoder =
            context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("timestamp resolve"),
                });
        encoder.resolve_query_set(&self.query_set, 0..count, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, self.readback.size());
        context.queue().submit([encoder.finish()]);

        self.start_read(sequence);
    }

    /// Starts the readback of the buffer the timestamps were copied into.
    fn start_read(&self, sequence: u64) {
        {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            if state.reading {
                return;
            }
            state.reading = true;
            state.sequence = sequence;
        }

        let state = Arc::clone(&self.state);
        let buffer = self.readback.clone();
        let handle = buffer.clone();
        handle.map_async(MapMode::Read, 0..handle.size(), move |result| {
            let Ok(mut state) = state.lock() else {
                return;
            };
            if let Err(error) = result {
                if state.sequence == sequence {
                    tracing::warn!(%error, "the timestamps could not be read back");
                } else {
                    // The slot has been given to a later frame, and the
                    // mapping was cancelled on purpose.
                    tracing::debug!(%error, "the reading of the frame was cancelled");
                }
                state.reading = false;
                return;
            }
            let data = match buffer.get_mapped_range(0..buffer.size()) {
                Ok(data) => data,
                Err(error) => {
                    tracing::warn!(%error, "the timestamps could not be read");
                    state.reading = false;
                    return;
                }
            };
            let bytes = data.to_vec();
            drop(data);
            buffer.unmap();
            // The slot may have been given to a later frame while the
            // readback was on its way; the older bytes are of no use.
            if state.sequence == sequence {
                state.bytes = Some(bytes);
            }
            state.reading = false;
        });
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
