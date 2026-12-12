//! The shape features of a baked glyph.
//!
//! The shape-matching mode of the glyphize compares the shape of a cell
//! with the shape of the candidate glyphs (docs/architecture.md 9.3). The
//! descriptor is what it compares: the coverage of the glyph, downsampled
//! to a small grid, the mean of that coverage, and the direction the
//! coverage grows in.
//!
//! The downsampling is done with exact weights. A cell of six pixels
//! wide has a sample of one and a half pixels, and a cell of ten has one
//! of two and a half; the weights are halves, which a float holds
//! exactly, so the result is the same on every machine.

use gf_cellgrid::GlyphDesc;
use gf_cellgrid::desc::{COVERAGE_HEIGHT, COVERAGE_SAMPLES, COVERAGE_WIDTH};
use gf_core::glam::UVec2;

/// The descriptor of a glyph, from the coverage of its cell.
///
/// The orientation is the direction the coverage grows in: a positive x
/// means the glyph is denser on its right, and a positive y means it is
/// denser at the bottom. It is the simplest of the features, and the
/// spike that tunes the shape matching can make it finer.
#[must_use]
pub fn describe(coverage: &[u8], cell_px: UVec2) -> GlyphDesc {
    let grid = downsample(coverage, cell_px);
    GlyphDesc::new(grid, orientation(&grid))
}

/// The coverage of a cell, downsampled to the grid of the descriptor.
#[must_use]
pub fn downsample(coverage: &[u8], cell_px: UVec2) -> [u8; COVERAGE_SAMPLES] {
    let mut grid = [0_u8; COVERAGE_SAMPLES];
    let width = f64::from(u16::try_from(cell_px.x).unwrap_or(u16::MAX));
    let height = f64::from(u16::try_from(cell_px.y).unwrap_or(u16::MAX));
    if width <= 0.0 || height <= 0.0 {
        return grid;
    }

    for sample_y in 0..COVERAGE_HEIGHT {
        let y0 = height * sample(sample_y) / sample(COVERAGE_HEIGHT);
        let y1 = height * sample(sample_y + 1) / sample(COVERAGE_HEIGHT);
        for sample_x in 0..COVERAGE_WIDTH {
            let x0 = width * sample(sample_x) / sample(COVERAGE_WIDTH);
            let x1 = width * sample(sample_x + 1) / sample(COVERAGE_WIDTH);

            let total = weighted_mean(coverage, cell_px, x0, x1, y0, y1);
            let value = total.round();
            // The mean of bytes is in 0..=255 by now.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let byte = value as u8;
            grid[sample_y * COVERAGE_WIDTH + sample_x] = byte;
        }
    }

    grid
}

/// A number of samples as a float.
fn sample(value: usize) -> f64 {
    f64::from(u16::try_from(value).unwrap_or(u16::MAX))
}

/// The mean coverage of a rectangle of the cell, weighed by how much of
/// every pixel it holds.
fn weighted_mean(coverage: &[u8], cell_px: UVec2, x0: f64, x1: f64, y0: f64, y1: f64) -> f64 {
    let width = x1 - x0;
    let height = y1 - y0;
    if width <= 0.0 || height <= 0.0 {
        return 0.0;
    }

    let mut total = 0.0;
    for row in row_range(y0, y1) {
        for column in column_range(x0, x1) {
            let index = usize::try_from(row * cell_px.x + column).unwrap_or(0);
            let column = f64::from(column);
            let row = f64::from(row);
            let overlap_x = (x1).min(column + 1.0) - (x0).max(column);
            let overlap_y = (y1).min(row + 1.0) - (y0).max(row);
            if overlap_x <= 0.0 || overlap_y <= 0.0 {
                continue;
            }
            let weight = overlap_x * overlap_y / (width * height);
            let value = f64::from(coverage.get(index).copied().unwrap_or(0));
            total += weight * value;
        }
    }
    total
}

/// The rows the rectangle touches.
fn row_range(y0: f64, y1: f64) -> std::ops::RangeInclusive<u32> {
    let first = floor_index(y0);
    let last = floor_index(y1).saturating_sub(1);
    first..=last
}

/// The columns the rectangle touches.
fn column_range(x0: f64, x1: f64) -> std::ops::RangeInclusive<u32> {
    let first = floor_index(x0);
    let last = floor_index(x1).saturating_sub(1);
    first..=last
}

/// The index of the pixel a coordinate falls in.
fn floor_index(value: f64) -> u32 {
    let value = value.floor().max(0.0);
    // The value is a pixel index by now.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let index = value as u32;
    index
}

/// The direction the coverage of the grid grows in.
fn orientation(grid: &[u8; COVERAGE_SAMPLES]) -> [i8; 2] {
    let mut left = 0.0;
    let mut right = 0.0;
    let mut top = 0.0;
    let mut bottom = 0.0;

    for y in 0..COVERAGE_HEIGHT {
        for x in 0..COVERAGE_WIDTH {
            let value = f64::from(grid[y * COVERAGE_WIDTH + x]);
            if x < COVERAGE_WIDTH / 2 {
                left += value;
            } else {
                right += value;
            }
            if y < COVERAGE_HEIGHT / 2 {
                top += value;
            } else {
                bottom += value;
            }
        }
    }

    [to_i8((right - left) / 2.0), to_i8((bottom - top) / 2.0)]
}

/// A number between -128 and 127.
fn to_i8(value: f64) -> i8 {
    let value = value.round().clamp(-128.0, 127.0);
    // The value is in the range of the type by now.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = value as i8;
    byte
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The coverage of a cell that is covered on its left half.
    fn left_half(cell: UVec2) -> Vec<u8> {
        let mut coverage = vec![0_u8; (cell.x * cell.y) as usize];
        for y in 0..cell.y {
            for x in 0..cell.x / 2 {
                coverage[(y * cell.x + x) as usize] = 255;
            }
        }
        coverage
    }

    #[test]
    fn a_covered_cell_has_a_full_grid() {
        let cell = UVec2::new(12, 24);
        let coverage = vec![255_u8; (cell.x * cell.y) as usize];
        let grid = downsample(&coverage, cell);
        assert!(grid.iter().all(|value| *value == 255));
    }

    #[test]
    fn an_empty_cell_has_an_empty_grid() {
        let cell = UVec2::new(12, 24);
        let coverage = vec![0_u8; (cell.x * cell.y) as usize];
        let grid = downsample(&coverage, cell);
        assert!(grid.iter().all(|value| *value == 0));
    }

    #[test]
    fn the_grid_of_a_half_covered_cell_is_half() {
        // A cell covered on its left half: the left samples are full and
        // the right ones are empty.
        let cell = UVec2::new(12, 24);
        let grid = downsample(&left_half(cell), cell);
        for y in 0..COVERAGE_HEIGHT {
            for x in 0..COVERAGE_WIDTH {
                let value = grid[y * COVERAGE_WIDTH + x];
                if x < COVERAGE_WIDTH / 2 {
                    assert_eq!(value, 255, "the left sample is full");
                } else {
                    assert_eq!(value, 0, "the right sample is empty");
                }
            }
        }
    }

    #[test]
    fn a_sample_that_holds_part_of_a_pixel_is_part_covered() {
        // A cell of six pixels has samples of one and a half pixels, so
        // the first pixel is only part of the first sample.
        let cell = UVec2::new(6, 12);
        let mut coverage = vec![0_u8; (cell.x * cell.y) as usize];
        // The first pixel of the first row only.
        coverage[0] = 255;
        let grid = downsample(&coverage, cell);
        let value = grid[0];
        // The sample is one and a half pixels wide and one and a half
        // tall, so it holds one and a quarter pixels, and the pixel is
        // 255 * 1 / 2.25 of it.
        assert_eq!(value, 113, "the pixel is 4/9 of the sample");
    }

    #[test]
    fn the_mean_of_the_grid_is_the_mean_of_the_descriptor() {
        let cell = UVec2::new(12, 24);
        let grid = downsample(&left_half(cell), cell);
        let descriptor = GlyphDesc::new(grid, [0, 0]);
        let total: usize = grid.iter().map(|value| usize::from(*value)).sum();
        assert_eq!(usize::from(descriptor.mean), total / COVERAGE_SAMPLES);
    }

    #[test]
    fn a_glyph_denser_on_the_right_points_right() {
        let cell = UVec2::new(12, 24);
        let mut coverage = vec![0_u8; (cell.x * cell.y) as usize];
        for y in 0..cell.y {
            for x in cell.x / 2..cell.x {
                coverage[(y * cell.x + x) as usize] = 255;
            }
        }
        let descriptor = describe(&coverage, cell);
        assert!(descriptor.orientation[0] > 0, "denser on the right");
        assert_eq!(descriptor.orientation[1], 0, "the same top and bottom");
    }

    #[test]
    fn a_glyph_denser_at_the_bottom_points_down() {
        let cell = UVec2::new(12, 24);
        let mut coverage = vec![0_u8; (cell.x * cell.y) as usize];
        for y in cell.y / 2..cell.y {
            for x in 0..cell.x {
                coverage[(y * cell.x + x) as usize] = 255;
            }
        }
        let descriptor = describe(&coverage, cell);
        assert_eq!(descriptor.orientation[0], 0, "the same left and right");
        assert!(descriptor.orientation[1] > 0, "denser at the bottom");
    }
}
