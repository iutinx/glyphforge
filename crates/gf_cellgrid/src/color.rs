//! The cell colour: packed sRGB RGBA8.
//!
//! The engine writes colours the way an artist thinks of them: sRGB bytes
//! (docs/architecture.md 8.9, 9.4). Blending happens in linear light, so
//! the transfer functions live here and are used by the rasteriser and,
//! later, by the shaders.
//!
//! The packing is the one the WGSL side unpacks: red in the low byte, then
//! green, blue and alpha (docs/architecture.md appendix B).

use gf_core::dmath;

/// The colour of a cell.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct Rgba8 {
    /// The red channel.
    pub r: u8,
    /// The green channel.
    pub g: u8,
    /// The blue channel.
    pub b: u8,
    /// The alpha channel.
    pub a: u8,
}

impl Rgba8 {
    /// Fully transparent.
    pub const TRANSPARENT: Self = Self::new(0, 0, 0, 0);
    /// Opaque black.
    pub const BLACK: Self = Self::new(0, 0, 0, 255);
    /// Opaque white.
    pub const WHITE: Self = Self::new(255, 255, 255, 255);

    /// A colour from its four channels.
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// The colour as the cell stores it.
    ///
    /// Red goes in the low byte, so the bytes of the number are the bytes
    /// of the colour, in the order the WGSL unpacks them.
    #[must_use]
    pub const fn pack(self) -> u32 {
        u32::from_le_bytes([self.r, self.g, self.b, self.a])
    }

    /// The colour a packed value holds.
    #[must_use]
    pub const fn unpack(value: u32) -> Self {
        let bytes = value.to_le_bytes();
        Self::new(bytes[0], bytes[1], bytes[2], bytes[3])
    }

    /// The colour as linear light.
    ///
    /// The alpha channel is not converted: it is a coverage, not a colour.
    #[must_use]
    pub fn to_linear(self) -> [f64; 3] {
        [
            srgb_to_linear(f64::from(self.r) / 255.0),
            srgb_to_linear(f64::from(self.g) / 255.0),
            srgb_to_linear(f64::from(self.b) / 255.0),
        ]
    }

    /// The colour from linear light.
    #[must_use]
    pub fn from_linear(linear: [f64; 3], a: u8) -> Self {
        Self::new(
            linear_to_srgb(linear[0]),
            linear_to_srgb(linear[1]),
            linear_to_srgb(linear[2]),
            a,
        )
    }

    /// The foreground over the background, with the given coverage.
    ///
    /// The blend happens in linear light (docs/architecture.md 8.9), and the
    /// result is encoded back to sRGB.
    ///
    /// A coverage outside 0..1 is clamped.
    #[must_use]
    pub fn blend_over(background: Self, foreground: Self, coverage: f32) -> Self {
        let coverage = f64::from(coverage.clamp(0.0, 1.0));
        let background_light = background.to_linear();
        let foreground_light = foreground.to_linear();

        let mut mixed = [0.0_f64; 3];
        for (channel, value) in mixed.iter_mut().enumerate() {
            *value =
                background_light[channel] * (1.0 - coverage) + foreground_light[channel] * coverage;
        }

        // The alpha follows the same rule, so a translucent foreground lets
        // the background through.
        let background_alpha = f64::from(background.a) / 255.0;
        let foreground_alpha = f64::from(foreground.a) / 255.0;
        let alpha = background_alpha + foreground_alpha * (1.0 - background_alpha);

        Self::from_linear(mixed, quantize(alpha))
    }
}

/// Converts a value in 0..1 to a byte.
fn quantize(value: f64) -> u8 {
    let scaled = (value.clamp(0.0, 1.0) * 255.0).round();
    // The value is in 0..=255 by now, so the conversion is exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = scaled as u8;
    byte
}

/// Converts an sRGB value to linear light.
#[must_use]
pub fn srgb_to_linear(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        dmath::pow((value + 0.055) / 1.055, 2.4)
    }
}

/// Converts a linear value to sRGB.
#[must_use]
pub fn linear_to_srgb(value: f64) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let encoded = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * dmath::pow(value, 1.0 / 2.4) - 0.055
    };
    quantize(encoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_goes_in_the_low_byte() {
        let colour = Rgba8::new(0x11, 0x22, 0x33, 0x44);
        let packed = colour.pack();
        assert_eq!(packed & 0xff, 0x11, "red is the low byte");
        assert_eq!((packed >> 8) & 0xff, 0x22, "green is next");
        assert_eq!((packed >> 16) & 0xff, 0x33, "blue is next");
        assert_eq!((packed >> 24) & 0xff, 0x44, "alpha is the high byte");
    }

    #[test]
    fn packing_and_unpacking_are_each_others_inverse() {
        let colour = Rgba8::new(1, 2, 3, 4);
        assert_eq!(Rgba8::unpack(colour.pack()), colour);
    }

    #[test]
    fn the_transfer_functions_round_trip() {
        for value in [0.0_f64, 0.04, 0.2, 0.5, 0.9, 1.0] {
            let linear = srgb_to_linear(value);
            let back = f64::from(linear_to_srgb(linear)) / 255.0;
            assert!((back - value).abs() < 0.005, "{value} came back as {back}");
        }
    }

    #[test]
    fn the_endpoints_are_exact() {
        assert_eq!(srgb_to_linear(0.0), 0.0);
        assert!((srgb_to_linear(1.0) - 1.0).abs() < 1e-9);
        assert_eq!(linear_to_srgb(0.0), 0);
        assert_eq!(linear_to_srgb(1.0), 255);
    }

    #[test]
    fn no_coverage_leaves_the_background_alone() {
        let background = Rgba8::new(40, 80, 120, 255);
        let foreground = Rgba8::new(200, 100, 50, 255);
        assert_eq!(Rgba8::blend_over(background, foreground, 0.0), background);
    }

    #[test]
    fn full_coverage_leaves_the_foreground_alone() {
        let background = Rgba8::new(40, 80, 120, 255);
        let foreground = Rgba8::new(200, 100, 50, 255);
        assert_eq!(Rgba8::blend_over(background, foreground, 1.0), foreground);
    }

    #[test]
    fn half_coverage_is_between_the_two() {
        let background = Rgba8::new(0, 0, 0, 255);
        let foreground = Rgba8::new(255, 255, 255, 255);
        let half = Rgba8::blend_over(background, foreground, 0.5);
        assert!(
            half.r > 128,
            "half coverage in linear light is brighter than the middle of the sRGB range: {half:?}"
        );
        assert!(half.r < 255, "but it is not the foreground");
    }

    #[test]
    fn the_blend_is_deterministic() {
        let background = Rgba8::new(12, 34, 56, 255);
        let foreground = Rgba8::new(78, 90, 12, 255);
        let first = Rgba8::blend_over(background, foreground, 0.37);
        let second = Rgba8::blend_over(background, foreground, 0.37);
        assert_eq!(first, second);
    }
}
