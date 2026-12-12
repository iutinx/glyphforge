//! Fixed-point numbers.
//!
//! The simulation works in whole numbers: a position is a number of
//! 1/256 of a unit, so the arithmetic is exact and the same on every
//! machine (docs/architecture.md 6.2, rule 5). The floats are for the
//! presentation, which is not deterministic and does not need to be.
//!
//! The whole part and the fraction are in one number, so that a
//! position is one value and not two that have to be kept together.

use serde::{Deserialize, Serialize};

/// The number of sub-units in a unit.
pub const SUB: i32 = 256;

/// A position or a vector in the world, in fixed point.
///
/// The x axis is to the right and the y axis is forward, as the world
/// model has it (docs/architecture.md 7.1).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Vec2Fx {
    /// Along the x axis, to the right.
    pub x: i32,
    /// Along the y axis, forward.
    pub y: i32,
}

impl Vec2Fx {
    /// The position of nothing.
    pub const ZERO: Self = Self { x: 0, y: 0 };

    /// A position in sub-units.
    #[must_use]
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// A position from a number of units.
    ///
    /// The number is rounded to the nearest sub-unit.
    #[must_use]
    pub fn from_units(x: f32, y: f32) -> Self {
        Self {
            x: quantize(x),
            y: quantize(y),
        }
    }

    /// The position in units.
    #[must_use]
    pub fn to_units(self) -> (f32, f32) {
        (as_f32(self.x) / as_f32(SUB), as_f32(self.y) / as_f32(SUB))
    }

    /// The position in whole units, with the fraction left out.
    #[must_use]
    pub fn floor(self) -> (i32, i32) {
        (self.x.div_euclid(SUB), self.y.div_euclid(SUB))
    }

    /// The distance to another position, in units.
    ///
    /// This is a float and it is for the presentation: the simulation
    /// compares distances in whole numbers.
    #[must_use]
    pub fn distance(self, other: Self) -> f32 {
        let dx = as_f32(self.x.saturating_sub(other.x));
        let dy = as_f32(self.y.saturating_sub(other.y));
        (dx * dx + dy * dy).sqrt() / as_f32(SUB)
    }
}

impl std::ops::Add for Vec2Fx {
    type Output = Self;

    /// The position moved by another one.
    ///
    /// The sum stops at the ends of the range of the type, so that a
    /// position that walks off the world does not overflow.
    fn add(self, other: Self) -> Self {
        Self {
            x: self.x.saturating_add(other.x),
            y: self.y.saturating_add(other.y),
        }
    }
}

impl std::ops::Sub for Vec2Fx {
    type Output = Self;

    /// The position moved back by another one.
    fn sub(self, other: Self) -> Self {
        Self {
            x: self.x.saturating_sub(other.x),
            y: self.y.saturating_sub(other.y),
        }
    }
}

/// A whole number as a float.
///
/// The number is a whole one, so the only thing the cast loses is the
/// precision of the type, which the presentation does not care about.
fn as_f32(value: i32) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    {
        value as f32
    }
}

/// A number of units, in sub-units.
///
/// The number is rounded to the nearest sub-unit, and a number that is
/// out of range is held at the ends of the range of the type.
fn quantize(units: f32) -> i32 {
    if units.is_nan() {
        return 0;
    }
    let scaled = units * as_f32(SUB);
    if scaled.is_infinite() {
        return if scaled > 0.0 { i32::MAX } else { i32::MIN };
    }
    let rounded = scaled.round();
    if rounded >= as_f32(i32::MAX) {
        return i32::MAX;
    }
    if rounded <= as_f32(i32::MIN) {
        return i32::MIN;
    }
    // The number is whole and in the range of the type, so the cast is
    // exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        rounded as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_unit_is_a_whole_number_of_sub_units() {
        let position = Vec2Fx::from_units(1.0, -2.0);
        assert_eq!(position.x, 256);
        assert_eq!(position.y, -512);
        assert_eq!(position.floor(), (1, -2));
    }

    #[test]
    fn a_position_survives_the_trip_to_units_and_back() {
        let position = Vec2Fx::from_units(1.5, -0.25);
        let (x, y) = position.to_units();
        assert!((x - 1.5).abs() < 0.001);
        assert!((y + 0.25).abs() < 0.001);
        assert_eq!(Vec2Fx::from_units(x, y), position);
    }

    #[test]
    fn a_position_moves() {
        let one = Vec2Fx::new(10, 20);
        let other = Vec2Fx::new(-5, 7);
        assert_eq!(one + other, Vec2Fx::new(5, 27));
        assert_eq!(one - other, Vec2Fx::new(15, 13));
    }

    #[test]
    fn a_position_that_walks_off_the_world_stops_at_the_end() {
        let far = Vec2Fx::new(i32::MAX, i32::MAX);
        let step = Vec2Fx::new(1000, 1000);
        let moved = far + step;
        assert_eq!(moved.x, i32::MAX);
        assert_eq!(moved.y, i32::MAX);
    }

    #[test]
    fn the_distance_between_two_positions_is_the_length_of_the_line() {
        let one = Vec2Fx::from_units(0.0, 0.0);
        let other = Vec2Fx::from_units(3.0, 4.0);
        assert!((one.distance(other) - 5.0).abs() < 0.001);
        assert!((one.distance(other) - other.distance(one)).abs() < 0.001);
    }

    #[test]
    fn a_number_that_is_not_a_number_is_nothing() {
        assert_eq!(quantize(f32::NAN), 0);
        assert_eq!(quantize(f32::INFINITY), i32::MAX);
        assert_eq!(quantize(f32::NEG_INFINITY), i32::MIN);
    }

    #[test]
    fn a_number_out_of_range_is_held_at_the_end() {
        assert_eq!(quantize(1.0e9), i32::MAX);
        assert_eq!(quantize(-1.0e9), i32::MIN);
    }

    #[test]
    fn nothing_is_at_the_origin() {
        assert_eq!(Vec2Fx::ZERO, Vec2Fx::default());
        assert_eq!(Vec2Fx::ZERO.floor(), (0, 0));
    }
}
