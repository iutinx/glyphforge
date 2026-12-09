//! The readability checker of the UI.
//!
//! The question of §18: does the text of the UI stay readable over a
//! busy world? The checker answers it with a number: the contrast
//! between the ink of the text and whatever is behind it, the worst
//! case and the middle over the whole panel.
//!
//! Two pictures are needed: the world on its own, and the world with the
//! UI over it. The text's ink is found in the second one (where the
//! glyph is drawn), and what is behind it is found in the first one
//! (where the world is, without the UI over it).

use gf_cellgrid::GlyphCoverage;
use gf_cellgrid::color::Rgba8;
use gf_core::glam::{IVec2, UVec2};
use gf_render::Atlas;

use crate::ui;

/// The two pictures the checker looks at.
#[derive(Clone, Copy)]
pub struct Pictures<'a> {
    /// The world on its own.
    pub world: &'a [u8],
    /// The world with the UI over it.
    pub with_ui: &'a [u8],
    /// The size of the picture, in pixels.
    pub size: UVec2,
}

/// The panel of the UI that is measured.
#[derive(Clone, Copy)]
pub struct Panel {
    /// The size of a cell of the UI, in pixels.
    pub cell_px: UVec2,
    /// The size of the panel, in cells.
    pub grid: UVec2,
    /// Where the panel sits, in pixels.
    pub origin: IVec2,
}

/// The checker of one panel of UI over one picture.
pub struct Checker<'a> {
    /// The world on its own.
    world: &'a [u8],
    /// The world with the UI over it.
    with_ui: &'a [u8],
    /// The size of the picture, in pixels.
    size: UVec2,
    /// The atlas of the UI.
    atlas: &'a Atlas,
    /// The size of a cell of the UI, in pixels.
    cell_px: UVec2,
    /// The size of the panel, in cells.
    grid: UVec2,
    /// Where the panel sits, in pixels.
    origin: IVec2,
    /// The colour of the backplate, when there is one.
    plate: Option<Rgba8>,
}

impl<'a> Checker<'a> {
    /// Makes a checker.
    #[must_use]
    pub fn new(
        pictures: Pictures<'a>,
        atlas: &'a Atlas,
        panel: Panel,
        plate: Option<Rgba8>,
    ) -> Self {
        Self {
            world: pictures.world,
            with_ui: pictures.with_ui,
            size: pictures.size,
            atlas,
            cell_px: panel.cell_px,
            grid: panel.grid,
            origin: panel.origin,
            plate,
        }
    }

    /// The worst contrast of the text over the world, and the middle.
    ///
    /// The pixels of the text are the ones the glyph covers, and the
    /// colour behind them is the world of the first picture. With a
    /// backplate the world does not show through, and the colour behind
    /// the ink is the plate.
    #[must_use]
    pub fn measure(&self) -> (f32, f32, usize) {
        let mut worst = f32::INFINITY;
        let mut ratios: Vec<f32> = Vec::new();

        for cell_y in 0..self.grid.y {
            for cell_x in 0..self.grid.x {
                let Some(character) = ui::character_at(cell_x, cell_y) else {
                    continue;
                };
                let Some(entry) = self.atlas.table().lookup_or_fallback(character) else {
                    continue;
                };

                for offset_y in 0..self.cell_px.y {
                    for offset_x in 0..self.cell_px.x {
                        let coverage = self
                            .atlas
                            .coverage_at(entry.index, offset_x, offset_y)
                            .unwrap_or(0);
                        // The ink of the glyph, and not its soft edge: the
                        // edge is a mixture of the two colours, and it is
                        // where the contrast is smallest.
                        if coverage < 250 {
                            continue;
                        }
                        let x = self.origin.x.saturating_add(
                            i32::try_from(cell_x * self.cell_px.x + offset_x).unwrap_or(0),
                        );
                        let y = self.origin.y.saturating_add(
                            i32::try_from(cell_y * self.cell_px.y + offset_y).unwrap_or(0),
                        );
                        let x = x.unsigned_abs();
                        let y = y.unsigned_abs();
                        if x >= self.size.x || y >= self.size.y {
                            continue;
                        }
                        let Some(ink) = ui::pixel(self.with_ui, self.size, x, y) else {
                            continue;
                        };
                        // With a backplate the world shows through it
                        // as much as the plate lets it, and the colour
                        // behind the ink is the two of them mixed.
                        let behind = match self.plate {
                            Some(plate) => {
                                let world = ui::pixel(self.world, self.size, x, y).unwrap_or(ink);
                                ui::mix(world, plate, plate.a)
                            }
                            None => ui::pixel(self.world, self.size, x, y).unwrap_or(ink),
                        };
                        let ratio = ui::contrast(ink, behind);
                        worst = worst.min(ratio);
                        ratios.push(ratio);
                    }
                }
            }
        }

        let counted = ratios.len();
        ratios.sort_by(f32::total_cmp);
        let middle = ratios.get(counted / 2).copied().unwrap_or(0.0);
        (worst, middle, counted)
    }
}
