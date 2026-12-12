//! The cell buffer: a grid of cells.

use crate::cell::{Cell, GpuCell};

/// A grid of cells.
///
/// The buffer is what the render layer uploads to the GPU and what the
/// rasteriser draws, so it is stored in the layout the GPU expects: one
/// [`GpuCell`] after another, row by row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CellBuffer {
    width: u32,
    height: u32,
    cells: Vec<GpuCell>,
}

impl CellBuffer {
    /// A buffer of the given size, filled with empty cells.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let cells = vec![GpuCell::default(); cell_count(width, height)];
        Self {
            width,
            height,
            cells,
        }
    }

    /// The width, in cells.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// The height, in cells.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// How many cells the buffer holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// Whether the buffer holds no cells at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// The cell at a position, if there is one.
    #[must_use]
    pub fn get(&self, x: u32, y: u32) -> Option<GpuCell> {
        self.index(x, y).map(|index| self.cells[index])
    }

    /// The cell at a position, for writing, if there is one.
    #[must_use]
    pub fn get_mut(&mut self, x: u32, y: u32) -> Option<&mut GpuCell> {
        let index = self.index(x, y)?;
        self.cells.get_mut(index)
    }

    /// Puts a cell at a position.
    ///
    /// Returns whether the cell was written: a position outside the buffer
    /// is not an error, it simply has no cell.
    pub fn set(&mut self, x: u32, y: u32, cell: GpuCell) -> bool {
        match self.index(x, y) {
            Some(index) => {
                self.cells[index] = cell;
                true
            }
            None => false,
        }
    }

    /// Puts a cell at a position.
    ///
    /// Returns whether the cell was written.
    pub fn set_cell(&mut self, x: u32, y: u32, cell: Cell) -> bool {
        self.set(x, y, cell.to_gpu())
    }

    /// A row of cells.
    #[must_use]
    pub fn row(&self, y: u32) -> Option<&[GpuCell]> {
        let start = usize::try_from(y).ok()? * self.width as usize;
        self.cells.get(start..start + self.width as usize)
    }

    /// Fills the whole buffer with one cell.
    pub fn fill(&mut self, cell: GpuCell) {
        self.cells.fill(cell);
    }

    /// Empties the buffer, leaving every cell blank.
    pub fn clear(&mut self) {
        self.cells.fill(GpuCell::default());
    }

    /// Changes the size of the buffer.
    ///
    /// The cells that fit in the new size are kept, the ones that no longer
    /// fit are dropped, and the new space is blank.
    pub fn resize(&mut self, width: u32, height: u32) {
        let mut cells = vec![GpuCell::default(); cell_count(width, height)];
        let common_width = self.width.min(width);
        let common_height = self.height.min(height);
        for y in 0..common_height {
            let from = usize::try_from(y).unwrap_or(0) * self.width as usize;
            let to = usize::try_from(y).unwrap_or(0) * width as usize;
            let count = common_width as usize;
            cells[to..to + count].copy_from_slice(&self.cells[from..from + count]);
        }
        self.width = width;
        self.height = height;
        self.cells = cells;
    }

    /// The cells as they go to the GPU.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.cells)
    }

    /// The index of a cell, if the position is inside the buffer.
    fn index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some(y as usize * self.width as usize + x as usize)
    }
}

/// How many cells a buffer of that size holds.
fn cell_count(width: u32, height: u32) -> usize {
    (width as usize)
        .checked_mul(height as usize)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::CellFlags;
    use crate::color::Rgba8;

    /// A cell that is easy to tell apart from the others.
    fn cell(glyph: u32) -> GpuCell {
        Cell {
            glyph,
            fg: Rgba8::new(1, 2, 3, 4),
            bg: Rgba8::new(5, 6, 7, 8),
            flags: CellFlags::BOLD,
        }
        .to_gpu()
    }

    #[test]
    fn a_new_buffer_is_blank() {
        let buffer = CellBuffer::new(4, 3);
        assert_eq!(buffer.width(), 4);
        assert_eq!(buffer.height(), 3);
        assert_eq!(buffer.len(), 12);
        assert_eq!(buffer.get(0, 0), Some(GpuCell::default()));
    }

    #[test]
    fn cells_are_read_and_written() {
        let mut buffer = CellBuffer::new(4, 3);
        assert!(buffer.set(2, 1, cell(7)));
        assert_eq!(buffer.get(2, 1), Some(cell(7)));
        assert_eq!(buffer.get(0, 0), Some(GpuCell::default()));
    }

    #[test]
    fn a_position_outside_the_buffer_has_no_cell() {
        let mut buffer = CellBuffer::new(4, 3);
        assert_eq!(buffer.get(4, 0), None);
        assert_eq!(buffer.get(0, 3), None);
        assert!(!buffer.set(4, 0, cell(1)), "the write does not happen");
        assert_eq!(
            buffer.get(0, 0),
            Some(GpuCell::default()),
            "and changes nothing"
        );
    }

    #[test]
    fn a_row_is_a_row() {
        let mut buffer = CellBuffer::new(3, 2);
        buffer.set(0, 1, cell(1));
        buffer.set(1, 1, cell(2));
        buffer.set(2, 1, cell(3));
        let row = buffer.row(1).expect("the row is there");
        assert_eq!(row.len(), 3);
        assert_eq!(row[1], cell(2));
        assert!(buffer.row(2).is_none());
    }

    #[test]
    fn filling_and_clearing_reach_every_cell() {
        let mut buffer = CellBuffer::new(3, 2);
        buffer.fill(cell(9));
        assert_eq!(buffer.get(2, 1), Some(cell(9)));
        buffer.clear();
        assert_eq!(buffer.get(2, 1), Some(GpuCell::default()));
    }

    #[test]
    fn resizing_keeps_what_fits() {
        let mut buffer = CellBuffer::new(4, 4);
        for x in 0..4 {
            buffer.set(x, x, cell(x + 1));
        }

        buffer.resize(2, 2);
        assert_eq!(buffer.len(), 4);
        assert_eq!(buffer.get(0, 0), Some(cell(1)));
        assert_eq!(buffer.get(1, 1), Some(cell(2)));
    }

    #[test]
    fn resizing_up_leaves_the_new_space_blank() {
        let mut buffer = CellBuffer::new(2, 2);
        buffer.set(0, 0, cell(5));

        buffer.resize(3, 3);
        assert_eq!(buffer.len(), 9);
        assert_eq!(buffer.get(0, 0), Some(cell(5)));
        assert_eq!(buffer.get(2, 2), Some(GpuCell::default()));
    }

    #[test]
    fn the_bytes_are_the_cells_in_order() {
        let mut buffer = CellBuffer::new(2, 1);
        buffer.set(1, 0, cell(1));
        let bytes = buffer.as_bytes();
        assert_eq!(bytes.len(), 32, "two cells of sixteen bytes");
        assert_eq!(
            &bytes[16..20],
            &1u32.to_le_bytes(),
            "the second cell is second"
        );
    }

    proptest::proptest! {
        /// Resizing keeps the cells that still fit, and only those.
        #[test]
        fn resizing_keeps_the_cells_that_fit(
            width in 1u32..8,
            height in 1u32..8,
            new_width in 1u32..8,
            new_height in 1u32..8,
        ) {
            let mut buffer = CellBuffer::new(width, height);
            for y in 0..height {
                for x in 0..width {
                    buffer.set(x, y, cell(y * width + x));
                }
            }

            buffer.resize(new_width, new_height);

            proptest::prop_assert_eq!(buffer.len(), (new_width * new_height) as usize);
            for y in 0..height.min(new_height) {
                for x in 0..width.min(new_width) {
                    proptest::prop_assert_eq!(
                        buffer.get(x, y),
                        Some(cell(y * width + x)),
                        "the cell is where it was"
                    );
                }
            }
        }
    }
}
