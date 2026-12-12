//! Glyph descriptors: the shape features of a glyph.
//!
//! The shape-matching mode of the glyphize compares the shape of a cell
//! with the shape of the candidate glyphs (docs/architecture.md 9.3). The
//! descriptor is what it compares: the coverage of the glyph, downsampled
//! to a small grid, the mean of that coverage, and the direction of its
//! strokes.
//!
//! The descriptors are baked offline by `gf_fontbake` and uploaded as they
//! are, so the type is plain bytes.

use bytemuck::{Pod, Zeroable};

/// The width of the coverage grid, in samples.
pub const COVERAGE_WIDTH: usize = 4;

/// The height of the coverage grid, in samples.
pub const COVERAGE_HEIGHT: usize = 8;

/// How many samples the coverage grid holds.
pub const COVERAGE_SAMPLES: usize = COVERAGE_WIDTH * COVERAGE_HEIGHT;

/// The size of a descriptor, in bytes.
///
/// The padding is there so that a row of descriptors starts on a sixteen
/// byte boundary, which is what the GPU wants.
pub const DESCRIPTOR_SIZE: usize = 48;

/// The shape features of a glyph.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct GlyphDesc {
    /// The coverage of the glyph, downsampled to a small grid.
    pub coverage: [u8; COVERAGE_SAMPLES],
    /// The mean of the coverage.
    pub mean: u8,
    /// The direction of the strokes, as x and y.
    pub orientation: [i8; 2],
    /// Padding, so that the descriptors line up on the GPU.
    _padding: [u8; DESCRIPTOR_SIZE - COVERAGE_SAMPLES - 3],
}

impl GlyphDesc {
    /// A descriptor from a coverage grid and a stroke direction.
    ///
    /// The mean of the coverage is worked out here, so that it cannot
    /// disagree with the grid it describes.
    #[must_use]
    pub fn new(coverage: [u8; COVERAGE_SAMPLES], orientation: [i8; 2]) -> Self {
        let total: usize = coverage.iter().map(|value| usize::from(*value)).sum();
        let mean = u8::try_from(total / COVERAGE_SAMPLES).unwrap_or_default();
        Self {
            coverage,
            mean,
            orientation,
            _padding: [0; DESCRIPTOR_SIZE - COVERAGE_SAMPLES - 3],
        }
    }

    /// The coverage at a point of the grid.
    #[must_use]
    pub fn coverage_at(&self, x: usize, y: usize) -> Option<u8> {
        if x >= COVERAGE_WIDTH || y >= COVERAGE_HEIGHT {
            return None;
        }
        self.coverage.get(y * COVERAGE_WIDTH + x).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_descriptor_is_a_whole_number_of_bytes() {
        assert_eq!(size_of::<GlyphDesc>(), DESCRIPTOR_SIZE);
        assert_eq!(
            DESCRIPTOR_SIZE % 16,
            0,
            "the descriptors line up on the GPU"
        );
    }

    #[test]
    fn the_mean_follows_the_coverage() {
        let mut coverage = [0_u8; COVERAGE_SAMPLES];
        coverage[0] = 255;
        let desc = GlyphDesc::new(coverage, [0, 0]);
        assert_eq!(usize::from(desc.mean), 255 / COVERAGE_SAMPLES);
    }

    #[test]
    fn the_coverage_is_read_by_position() {
        let mut coverage = [0_u8; COVERAGE_SAMPLES];
        coverage[COVERAGE_WIDTH + 2] = 200;
        let desc = GlyphDesc::new(coverage, [0, 0]);
        assert_eq!(desc.coverage_at(2, 1), Some(200));
        assert_eq!(desc.coverage_at(3, 1), Some(0));
        assert_eq!(desc.coverage_at(4, 0), None, "outside the grid");
        assert_eq!(desc.coverage_at(0, 8), None);
    }

    #[test]
    fn a_descriptor_is_a_plain_block_of_bytes() {
        let desc = GlyphDesc::new([1; COVERAGE_SAMPLES], [1, -1]);
        let bytes = bytemuck::bytes_of(&desc);
        assert_eq!(bytes.len(), DESCRIPTOR_SIZE);
    }
}
