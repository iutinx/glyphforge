//! The cell: what a grid position holds.
//!
//! A cell is sixteen bytes: a glyph, two colours and a set of flags
//! (docs/architecture.md 8.4). The GPU reads them as a storage buffer of
//! `GpuCell`, so the layout has to be the same on both sides.
//!
//! # One source
//!
//! The layout is written down once, in [`CELL_FIELDS`], and the WGSL mirror
//! is generated from it by [`gpu_cell_wgsl`]. The layout test checks the
//! size, the offsets and the generated WGSL, so the Rust struct and the
//! shader cannot drift apart.

use std::fmt::Write;

use bytemuck::{Pod, Zeroable};

use crate::color::Rgba8;

/// The cell as the GPU sees it.
///
/// Sixteen bytes: four words of four bytes each.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct GpuCell {
    /// The index of the glyph in the atlas. Zero is the empty glyph.
    pub glyph: u32,
    /// The colour of the glyph, packed.
    pub fg: u32,
    /// The colour behind the glyph, packed.
    pub bg: u32,
    /// The flags of the cell.
    pub flags: u32,
}

/// One field of the cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellField {
    /// The name, the same in Rust and in WGSL.
    pub name: &'static str,
    /// The type, in WGSL.
    pub wgsl_type: &'static str,
    /// The offset from the start of the struct, in bytes.
    pub offset: u32,
}

/// The fields of the cell, in order.
///
/// This is the one place the layout is written down. The Rust struct, the
/// generated WGSL and the layout test all follow from it.
pub const CELL_FIELDS: &[CellField] = &[
    CellField {
        name: "glyph",
        wgsl_type: "u32",
        offset: 0,
    },
    CellField {
        name: "fg",
        wgsl_type: "u32",
        offset: 4,
    },
    CellField {
        name: "bg",
        wgsl_type: "u32",
        offset: 8,
    },
    CellField {
        name: "flags",
        wgsl_type: "u32",
        offset: 12,
    },
];

/// The cell as the WGSL side sees it.
///
/// The shader source is composed from this and the body of the pass, so
/// there is only ever one definition of the struct (docs/architecture.md
/// 8.4).
#[must_use]
pub fn gpu_cell_wgsl() -> String {
    let mut wgsl = String::from("struct Cell {\n");
    for field in CELL_FIELDS {
        let _ = writeln!(wgsl, "    {}: {},", field.name, field.wgsl_type);
    }
    wgsl.push_str("};\n");
    wgsl
}

/// The flags of a cell.
///
/// The bits are the ones the architecture lists (docs/architecture.md 8.4):
/// bit 0 is the bold face, bit 1 glow, bits 2 and 3 the two halves of a wide
/// character, bit 4 protects the cell from the effects, bit 5 blinks, bit 6
/// inverts, bits 8 to 15 carry an effect parameter and the rest is
/// reserved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CellFlags(u32);

impl std::ops::BitOr for CellFlags {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl std::ops::BitOrAssign for CellFlags {
    fn bitor_assign(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

impl CellFlags {
    /// The cell uses the bold face of its atlas.
    pub const BOLD: Self = Self(1 << 0);
    /// The cell glows.
    pub const GLOW: Self = Self(1 << 1);
    /// The cell is the first half of a wide character.
    pub const WIDE_LEAD: Self = Self(1 << 2);
    /// The cell is the second half of a wide character.
    pub const WIDE_CONT: Self = Self(1 << 3);
    /// The cell is exempt from the cell effects.
    pub const PROTECTED: Self = Self(1 << 4);
    /// The cell blinks.
    pub const BLINK: Self = Self(1 << 5);
    /// The cell's colours are swapped.
    pub const INVERT: Self = Self(1 << 6);

    /// The first bit of the effect parameter.
    pub const FX_PARAM_SHIFT: u32 = 8;

    /// The effect parameter, from bits 8 to 15.
    #[must_use]
    pub fn fx_param(self) -> u8 {
        u8::try_from((self.0 >> Self::FX_PARAM_SHIFT) & 0xff).unwrap_or_default()
    }

    /// The same flags with another effect parameter.
    #[must_use]
    pub fn with_fx_param(self, value: u8) -> Self {
        Self(
            (self.0 & !(0xff << Self::FX_PARAM_SHIFT)) | (u32::from(value) << Self::FX_PARAM_SHIFT),
        )
    }

    /// The bits of the flags.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// The flags of a bit pattern.
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// Whether all the flags of `other` are set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether no flag is set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// A cell, as the engine works with it.
///
/// The same information as [`GpuCell`], with the colours and the flags in
/// their own types.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    /// The index of the glyph in the atlas. Zero is the empty glyph.
    pub glyph: u32,
    /// The colour of the glyph.
    pub fg: Rgba8,
    /// The colour behind the glyph.
    pub bg: Rgba8,
    /// The flags of the cell.
    pub flags: CellFlags,
}

impl Cell {
    /// The cell as the GPU sees it.
    #[must_use]
    pub const fn to_gpu(self) -> GpuCell {
        GpuCell {
            glyph: self.glyph,
            fg: self.fg.pack(),
            bg: self.bg.pack(),
            flags: self.flags.bits(),
        }
    }

    /// The cell as the engine works with it.
    #[must_use]
    pub const fn from_gpu(gpu: GpuCell) -> Self {
        Self {
            glyph: gpu.glyph,
            fg: Rgba8::unpack(gpu.fg),
            bg: Rgba8::unpack(gpu.bg),
            flags: CellFlags::from_bits(gpu.flags),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The WGSL the architecture sketches in appendix B.
    const GOLDEN_WGSL: &str = "\
struct Cell {
    glyph: u32,
    fg: u32,
    bg: u32,
    flags: u32,
};
";

    #[test]
    fn a_cell_is_sixteen_bytes() {
        assert_eq!(size_of::<GpuCell>(), 16);
    }

    #[test]
    fn the_fields_are_where_the_layout_says() {
        let expected: [(&str, usize); 4] = [
            ("glyph", std::mem::offset_of!(GpuCell, glyph)),
            ("fg", std::mem::offset_of!(GpuCell, fg)),
            ("bg", std::mem::offset_of!(GpuCell, bg)),
            ("flags", std::mem::offset_of!(GpuCell, flags)),
        ];
        for (index, field) in CELL_FIELDS.iter().enumerate() {
            assert_eq!(
                field.name, expected[index].0,
                "the fields are in the same order"
            );
            assert_eq!(
                u32::try_from(expected[index].1).unwrap_or(u32::MAX),
                field.offset,
                "the field is where the layout says it is"
            );
        }
    }

    #[test]
    fn the_generated_wgsl_is_the_one_the_architecture_sketches() {
        assert_eq!(gpu_cell_wgsl(), GOLDEN_WGSL);
    }

    #[test]
    fn the_flags_sit_where_the_architecture_says() {
        assert_eq!(CellFlags::BOLD.bits(), 1 << 0);
        assert_eq!(CellFlags::GLOW.bits(), 1 << 1);
        assert_eq!(CellFlags::WIDE_LEAD.bits(), 1 << 2);
        assert_eq!(CellFlags::WIDE_CONT.bits(), 1 << 3);
        assert_eq!(CellFlags::PROTECTED.bits(), 1 << 4);
        assert_eq!(CellFlags::BLINK.bits(), 1 << 5);
        assert_eq!(CellFlags::INVERT.bits(), 1 << 6);
        assert_eq!(
            CellFlags::FX_PARAM_SHIFT,
            8,
            "the parameter starts at bit 8"
        );
    }

    #[test]
    fn the_effect_parameter_is_eight_bits() {
        let flags = CellFlags::GLOW.with_fx_param(200);
        assert_eq!(flags.fx_param(), 200);
        assert!(flags.contains(CellFlags::GLOW), "the other flags survive");
        assert_eq!(flags.bits() >> 8, 200, "the parameter sits in bits 8 to 15");
    }

    #[test]
    fn a_cell_survives_the_round_trip() {
        let cell = Cell {
            glyph: 42,
            fg: Rgba8::new(1, 2, 3, 4),
            bg: Rgba8::new(5, 6, 7, 8),
            flags: CellFlags::BOLD.with_fx_param(9),
        };
        assert_eq!(Cell::from_gpu(cell.to_gpu()), cell);
    }

    #[test]
    fn a_cell_is_a_plain_block_of_bytes() {
        // The GPU reads the cells as they are, so they must be plain bytes.
        let cell = GpuCell {
            glyph: 1,
            fg: 2,
            bg: 3,
            flags: 4,
        };
        let bytes = bytemuck::bytes_of(&cell);
        assert_eq!(bytes.len(), 16);
    }

    proptest::proptest! {
        /// The packing of a cell loses nothing.
        #[test]
        fn a_cell_packs_without_loss(
            glyph in proptest::prelude::any::<u32>(),
            fg in proptest::prelude::any::<u32>(),
            bg in proptest::prelude::any::<u32>(),
            flags in proptest::prelude::any::<u32>(),
        ) {
            let cell = Cell {
                glyph,
                fg: Rgba8::unpack(fg),
                bg: Rgba8::unpack(bg),
                flags: CellFlags::from_bits(flags),
            };
            let gpu = cell.to_gpu();
            proptest::prop_assert_eq!(gpu.glyph, glyph);
            proptest::prop_assert_eq!(gpu.fg, fg);
            proptest::prop_assert_eq!(gpu.bg, bg);
            proptest::prop_assert_eq!(gpu.flags, flags);
        }
    }
}
