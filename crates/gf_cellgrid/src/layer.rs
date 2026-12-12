//! Layers: how a grid of cells is laid over the window.
//!
//! A layer says how big its cells are, how many of them there are, and
//! what happens to them (docs/architecture.md 8.6). The grid arithmetic
//! lives here too: the number of cells is the window size divided by the
//! cell size, and the leftover pixels become a border (8.7).

use gf_core::glam::UVec2;

use crate::glyph_set::GlyphSetId;

/// How a layer fills the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridSizing {
    /// As many cells as fit in the window.
    #[default]
    Fill,
    /// A fixed number of cells, whatever the window is.
    Fixed {
        /// The number of columns.
        cols: u32,
        /// The number of rows.
        rows: u32,
    },
    /// As many cells as fit, but at least this many columns.
    ///
    /// A narrow window would otherwise leave the text unreadable.
    FitWithMinCols(u32),
}

/// How a layer is composited.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayerBlend {
    /// The layer covers what is below it.
    #[default]
    Opaque,
    /// The layer is blended in.
    Alpha,
    /// The layer adds to what is below it.
    Additive,
}

/// Which effects apply to a layer.
///
/// The cell effects and the post effects are the ones the architecture
/// lists (docs/architecture.md 8.8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LayerFxMask(u32);

impl std::ops::BitOr for LayerFxMask {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl std::ops::BitOrAssign for LayerFxMask {
    fn bitor_assign(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

impl LayerFxMask {
    /// The glow of bright cells.
    pub const GLOW: Self = Self(1 << 0);
    /// The cell space distortion.
    pub const DISTORTION: Self = Self(1 << 1);
    /// The post effects, such as the CRT filter.
    pub const POST: Self = Self(1 << 2);

    /// The bits of the mask.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// The mask of a bit pattern.
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// Whether all the effects of `other` apply.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// A layer of cells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellLayerDesc {
    /// The name of the layer, such as "world" or "ui".
    pub name: &'static str,
    /// The size of one cell, in physical pixels.
    pub cell_px: UVec2,
    /// How many cells the layer has.
    pub grid: GridSizing,
    /// The glyph set the layer draws from.
    pub glyph_set: GlyphSetId,
    /// How the layer is composited.
    pub blend: LayerBlend,
    /// Which effects apply to the layer.
    pub effects: LayerFxMask,
    /// Whether the layer is exempt from the effects.
    ///
    /// The user interface layer is: its text must stay crisp
    /// (docs/architecture.md 8.1, 8.6).
    pub protected: bool,
    /// Whether the layer snaps to whole cells.
    pub snap_origin: bool,
}

/// How many cells a layer has in a window of that size.
///
/// The cells are the window size divided by the cell size, rounded down; the
/// pixels that are left over become a border (docs/architecture.md 8.7).
#[must_use]
pub fn grid_dimensions(sizing: GridSizing, window_px: UVec2, cell_px: UVec2) -> UVec2 {
    let columns = window_px.x / cell_px.x.max(1);
    let rows = window_px.y / cell_px.y.max(1);

    match sizing {
        GridSizing::Fill => UVec2::new(columns, rows),
        GridSizing::Fixed { cols, rows } => UVec2::new(cols, rows),
        GridSizing::FitWithMinCols(minimum) => UVec2::new(columns.max(minimum), rows),
    }
}

/// Where the grid starts in the window.
///
/// The pixels that do not fit into whole cells are split evenly between the
/// two sides, so the grid is centred (docs/architecture.md 8.7).
#[must_use]
pub fn grid_origin(window_px: UVec2, cell_px: UVec2, grid: UVec2) -> UVec2 {
    let used = UVec2::new(
        grid.x.saturating_mul(cell_px.x),
        grid.y.saturating_mul(cell_px.y),
    );
    let leftover = window_px.saturating_sub(used);
    UVec2::new(leftover.x / 2, leftover.y / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filled_grid_takes_the_whole_window() {
        // A 1920x1080 window with 6x12 cells.
        let grid = grid_dimensions(GridSizing::Fill, UVec2::new(1920, 1080), UVec2::new(6, 12));
        assert_eq!(grid, UVec2::new(320, 90));
    }

    #[test]
    fn the_smaller_cells_give_more_of_them() {
        let dense = grid_dimensions(GridSizing::Fill, UVec2::new(1920, 1080), UVec2::new(4, 8));
        assert_eq!(dense, UVec2::new(480, 135));
        assert_eq!(dense.x * dense.y, 64_800, "about 65k cells");
    }

    #[test]
    fn a_fixed_grid_ignores_the_window() {
        let grid = grid_dimensions(
            GridSizing::Fixed { cols: 10, rows: 5 },
            UVec2::new(1920, 1080),
            UVec2::new(6, 12),
        );
        assert_eq!(grid, UVec2::new(10, 5));
    }

    #[test]
    fn a_minimum_is_kept() {
        let grid = grid_dimensions(
            GridSizing::FitWithMinCols(40),
            UVec2::new(100, 600),
            UVec2::new(6, 12),
        );
        assert_eq!(grid.x, 40, "the narrow window would have had fewer");
        assert_eq!(grid.y, 50);
    }

    #[test]
    fn the_leftover_pixels_are_centred() {
        // 1921 pixels with 6 pixel cells: 320 cells and one leftover pixel.
        let grid = grid_dimensions(GridSizing::Fill, UVec2::new(1921, 1080), UVec2::new(6, 12));
        assert_eq!(grid.x, 320);
        let origin = grid_origin(UVec2::new(1921, 1080), UVec2::new(6, 12), grid);
        assert_eq!(origin.x, 0, "the odd pixel goes to the left");
        assert_eq!(origin.y, 0);
    }

    #[test]
    fn a_cell_size_of_zero_does_not_divide_by_zero() {
        let grid = grid_dimensions(GridSizing::Fill, UVec2::new(100, 100), UVec2::new(0, 0));
        assert_eq!(grid, UVec2::new(100, 100));
    }

    #[test]
    fn the_effects_mask_holds_its_bits() {
        let mask = LayerFxMask::GLOW | LayerFxMask::DISTORTION;
        assert!(mask.contains(LayerFxMask::GLOW));
        assert!(!mask.contains(LayerFxMask::POST));
    }
}
