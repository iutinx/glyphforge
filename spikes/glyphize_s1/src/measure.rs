//! The measure of the performance of the glyphize.
//!
//! Architecture.md §18 asks for a millisecond and a half for the
//! glyphize at sixty-five thousand cells, and eight milliseconds for
//! the frame in all. The spike measures the parts of the frame on the
//! GPU, the way the sandbox of milestone 1 measures them.
//!
//! The reading of a frame is a few frames late: the GPU is about three
//! frames behind the application, and the timer resolves the oldest
//! frame of its ring. So the measure is over many frames, and the
//! numbers are the middle of them.

use std::time::Duration;

/// The parts of a frame that are measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The scene, drawn into the G-buffer.
    Scene,
    /// The shade pass, which lights the G-buffer.
    Shade,
    /// The glyphize, which turns the G-buffer into cells.
    Glyphize,
    /// The present pass, which draws the cells.
    Present,
}

impl Part {
    /// The parts, in the order of the frame.
    pub const ALL: [Part; 4] = [Part::Scene, Part::Shade, Part::Glyphize, Part::Present];

    /// The name of it, for the log.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Scene => "scene",
            Self::Shade => "shade",
            Self::Glyphize => "glyphize",
            Self::Present => "present",
        }
    }
}

/// The measure of a run of frames.
#[derive(Clone, Debug, Default)]
pub struct Measure {
    /// The readings of every part, in the order of the frames.
    readings: Vec<Vec<Duration>>,
}

impl Measure {
    /// Starts a measure.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the readings of a frame.
    pub fn add(&mut self, durations: &[Duration]) {
        if durations.len() >= Part::ALL.len() {
            self.readings.push(durations[..Part::ALL.len()].to_vec());
        }
    }

    /// The middle of the readings of a part.
    ///
    /// The middle and not the mean: one slow frame should not move the
    /// number.
    #[must_use]
    pub fn median(&self, part: Part) -> Duration {
        let index = match part {
            Part::Scene => 0,
            Part::Shade => 1,
            Part::Glyphize => 2,
            Part::Present => 3,
        };
        let mut values: Vec<Duration> = self
            .readings
            .iter()
            .filter_map(|frame| frame.get(index).copied())
            .collect();
        if values.is_empty() {
            return Duration::ZERO;
        }
        values.sort_unstable();
        values[values.len() / 2]
    }

    /// The middle of the readings of the whole frame.
    #[must_use]
    pub fn median_total(&self) -> Duration {
        let mut totals: Vec<Duration> = self
            .readings
            .iter()
            .map(|frame| frame.iter().sum())
            .collect();
        if totals.is_empty() {
            return Duration::ZERO;
        }
        totals.sort_unstable();
        totals[totals.len() / 2]
    }

    /// How many frames were measured.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.readings.len()
    }

    /// The fastest and the slowest reading of a part.
    #[must_use]
    pub fn spread(&self, part: Part) -> (Duration, Duration) {
        let index = match part {
            Part::Scene => 0,
            Part::Shade => 1,
            Part::Glyphize => 2,
            Part::Present => 3,
        };
        let mut values: Vec<Duration> = self
            .readings
            .iter()
            .filter_map(|frame| frame.get(index).copied())
            .collect();
        if values.is_empty() {
            return (Duration::ZERO, Duration::ZERO);
        }
        values.sort_unstable();
        (values[0], values[values.len() - 1])
    }
}
