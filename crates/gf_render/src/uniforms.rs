//! The uniforms of a layer: what the present pass needs to know.
//!
//! The layout is the one of architecture.md appendix B, with the padding
//! that the uniform address space of WGSL asks for: a `vec2` is aligned
//! to eight bytes, and the size of the struct is a multiple of sixteen.
//! The fields are plain arrays rather than vectors, because the layout is
//! the point of the struct and it has to be readable as it is.

use bytemuck::{Pod, Zeroable};
use gf_core::glam::{IVec2, UVec2};

/// The size of the uniforms, in bytes.
///
/// The struct is padded to a multiple of sixteen, which is what the
/// uniform address space wants.
pub const UNIFORM_SIZE: usize = 48;

/// The uniforms of one layer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct LayerUniforms {
    /// The size of one cell, in pixels.
    pub cell_px: [u32; 2],
    /// How many cells the layer has.
    pub grid: [u32; 2],
    /// Where the grid starts in the window, in pixels.
    pub origin_px: [i32; 2],
    /// How many glyphs fit in a row of the atlas.
    pub atlas_cols: u32,
    /// Padding, so that the next member is aligned.
    pub padding0: u32,
    /// The size of one cell of the atlas, in pixels.
    pub atlas_cell_px: [u32; 2],
    /// Padding, so that the struct is a whole number of sixteen bytes.
    pub padding1: [u32; 2],
}

impl LayerUniforms {
    /// The uniforms of a layer.
    #[must_use]
    pub fn new(
        cell_px: UVec2,
        grid: UVec2,
        origin_px: IVec2,
        atlas_cols: u32,
        atlas_cell_px: UVec2,
    ) -> Self {
        Self {
            cell_px: cell_px.to_array(),
            grid: grid.to_array(),
            origin_px: origin_px.to_array(),
            atlas_cols,
            padding0: 0,
            atlas_cell_px: atlas_cell_px.to_array(),
            padding1: [0; 2],
        }
    }

    /// The size of one cell, in pixels.
    #[must_use]
    pub fn cell_px(&self) -> UVec2 {
        UVec2::from_array(self.cell_px)
    }

    /// How many cells the layer has.
    #[must_use]
    pub fn grid(&self) -> UVec2 {
        UVec2::from_array(self.grid)
    }

    /// Where the grid starts in the window, in pixels.
    #[must_use]
    pub fn origin_px(&self) -> IVec2 {
        IVec2::from_array(self.origin_px)
    }

    /// How many glyphs fit in a row of the atlas.
    #[must_use]
    pub const fn atlas_cols(&self) -> u32 {
        self.atlas_cols
    }

    /// The size of one cell of the atlas, in pixels.
    #[must_use]
    pub fn atlas_cell_px(&self) -> UVec2 {
        UVec2::from_array(self.atlas_cell_px)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uniforms_are_a_whole_number_of_sixteen_bytes() {
        assert_eq!(size_of::<LayerUniforms>(), UNIFORM_SIZE);
        assert_eq!(UNIFORM_SIZE % 16, 0, "the uniform address space wants it");
    }

    #[test]
    fn the_members_are_where_the_shader_expects_them() {
        use std::mem::offset_of;

        // A vec2 is aligned to eight bytes, so the atlas cell size cannot
        // follow the number of columns directly: there is padding in
        // between.
        assert_eq!(offset_of!(LayerUniforms, cell_px), 0);
        assert_eq!(offset_of!(LayerUniforms, grid), 8);
        assert_eq!(offset_of!(LayerUniforms, origin_px), 16);
        assert_eq!(offset_of!(LayerUniforms, atlas_cols), 24);
        assert_eq!(offset_of!(LayerUniforms, padding0), 28);
        assert_eq!(offset_of!(LayerUniforms, atlas_cell_px), 32);
        assert_eq!(offset_of!(LayerUniforms, padding1), 40);
    }

    #[test]
    fn the_uniforms_are_plain_bytes() {
        let uniforms = LayerUniforms::new(
            UVec2::new(6, 12),
            UVec2::new(40, 30),
            IVec2::new(0, 4),
            25,
            UVec2::new(6, 12),
        );
        assert_eq!(bytemuck::bytes_of(&uniforms).len(), UNIFORM_SIZE);
        assert_eq!(uniforms.cell_px(), UVec2::new(6, 12));
        assert_eq!(uniforms.grid(), UVec2::new(40, 30));
        assert_eq!(uniforms.origin_px(), IVec2::new(0, 4));
        assert_eq!(uniforms.atlas_cols(), 25);
        assert_eq!(uniforms.atlas_cell_px(), UVec2::new(6, 12));
    }
}
