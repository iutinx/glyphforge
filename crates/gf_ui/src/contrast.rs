//! WCAG 2.1 readability contrast checker (`docs/architecture.md` §10.7, §13.5).
//!
//! Composites each non-empty UI cell's background over a worst-case world color
//! (e.g. bright emissive white) and verifies the foreground-to-background
//! luminance contrast ratio meets the Spike S3 threshold (`>= 4.5`).

use gf_cellgrid::{Cell, CellBuffer, CellFlags, Rgba8};

/// Default minimum WCAG contrast ratio for normal UI text (Spike S3).
pub const MIN_WCAG_CONTRAST: f64 = 4.5;

/// Summary of a UI readability check over a [`CellBuffer`].
#[derive(Clone, Debug, PartialEq)]
pub struct ReadabilityReport {
    /// Number of non-blank UI cells evaluated.
    pub checked_cells: usize,
    /// Lowest contrast ratio observed across all checked cells.
    pub min_contrast: f64,
    /// Median contrast ratio across all checked cells.
    pub median_contrast: f64,
    /// Required minimum contrast threshold.
    pub threshold: f64,
    /// Coordinates and contrast ratios of cells below `threshold`.
    pub failing_cells: Vec<(u32, u32, f64)>,
}

impl ReadabilityReport {
    /// Returns `true` when all checked cells meet `threshold`.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.failing_cells.is_empty()
    }
}

/// Computes WCAG 2.1 relative luminance from an [`Rgba8`] color in linear light.
#[must_use]
pub fn relative_luminance(color: Rgba8) -> f64 {
    let [r, g, b] = color.to_linear();
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Computes the WCAG 2.1 contrast ratio (`1.0..=21.0`) between two opaque colors.
#[must_use]
pub fn contrast_ratio(a: Rgba8, b: Rgba8) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Alpha-composites `fg` over `bg` matching the swapchain's `SrcAlpha` / `OneMinusSrcAlpha` blend.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn composite_over(fg: Rgba8, bg: Rgba8) -> Rgba8 {
    let alpha = f64::from(fg.a) / 255.0;
    let inv = 1.0 - alpha;
    let r = (f64::from(fg.r) * alpha + f64::from(bg.r) * inv)
        .round()
        .clamp(0.0, 255.0) as u8;
    let g = (f64::from(fg.g) * alpha + f64::from(bg.g) * inv)
        .round()
        .clamp(0.0, 255.0) as u8;
    let b = (f64::from(fg.b) * alpha + f64::from(bg.b) * inv)
        .round()
        .clamp(0.0, 255.0) as u8;
    Rgba8::new(r, g, b, 255)
}

/// Evaluates UI text readability in `ui_buffer` over `worst_case_world_bg`.
#[must_use]
pub fn check_ui_readability(
    ui_buffer: &CellBuffer,
    worst_case_world_bg: Rgba8,
    min_ratio: f64,
) -> ReadabilityReport {
    let mut ratios = Vec::new();
    let mut failing_cells = Vec::new();

    for y in 0..ui_buffer.height() {
        for x in 0..ui_buffer.width() {
            let Some(raw) = ui_buffer.get(x, y) else {
                continue;
            };
            if raw.glyph == 0 {
                continue;
            }
            let cell = Cell::from_gpu(raw);
            if cell.flags.contains(CellFlags::WIDE_CONT) {
                continue;
            }
            let (fg, bg) = if cell.flags.contains(CellFlags::INVERT) {
                (cell.bg, cell.fg)
            } else {
                (cell.fg, cell.bg)
            };
            let backdrop = composite_over(bg, worst_case_world_bg);
            let ink = composite_over(fg, backdrop);
            let ratio = contrast_ratio(ink, backdrop);
            ratios.push(ratio);
            if ratio < min_ratio {
                failing_cells.push((x, y, ratio));
            }
        }
    }

    ratios.sort_by(f64::total_cmp);
    let min_contrast = ratios.first().copied().unwrap_or(21.0);
    let median_contrast = if ratios.is_empty() {
        21.0
    } else {
        ratios[ratios.len() / 2]
    };

    ReadabilityReport {
        checked_cells: ratios.len(),
        min_contrast,
        median_contrast,
        threshold: min_ratio,
        failing_cells,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_cellgrid::GpuCell;

    #[test]
    fn scrim_passes_wcag_over_bright_world_while_clear_fails() {
        let mut clear_buf = CellBuffer::new(4, 1);
        clear_buf.set(
            0,
            0,
            GpuCell {
                glyph: 1,
                fg: Rgba8::WHITE.pack(),
                bg: Rgba8::TRANSPARENT.pack(),
                flags: CellFlags::PROTECTED.bits(),
            },
        );
        let clear_report = check_ui_readability(&clear_buf, Rgba8::WHITE, MIN_WCAG_CONTRAST);
        assert!(!clear_report.passed());
        assert!((clear_report.min_contrast - 1.0).abs() < 0.01);

        let mut scrim_buf = CellBuffer::new(4, 1);
        scrim_buf.set(
            0,
            0,
            GpuCell {
                glyph: 1,
                fg: Rgba8::new(201, 209, 217, 255).pack(),
                bg: Rgba8::new(5, 7, 13, 204).pack(),
                flags: CellFlags::PROTECTED.bits(),
            },
        );
        let scrim_report = check_ui_readability(&scrim_buf, Rgba8::WHITE, MIN_WCAG_CONTRAST);
        assert!(
            scrim_report.passed(),
            "expected >= 4.5 contrast, got {}",
            scrim_report.min_contrast
        );
    }
}
