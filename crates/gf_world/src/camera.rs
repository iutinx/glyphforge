//! The camera of the world.
//!
//! The camera is a component of the world, so that the simulation owns
//! it and the presentation follows it (docs/architecture.md 7.5).

use gf_core::fixed::Vec2Fx;
use gf_core::ids::SimId;
use serde::{Deserialize, Serialize};

use crate::ecs::Component;

/// The hysteresis of the camera.
///
/// The camera moves in small steps, and the glyphs of a cell are chosen
/// again every frame, so a camera that moves a little makes the picture
/// shimmer. The camera remembers where it was, and only moves when the
/// move is bigger than this much of a cell: the shimmer is three times
/// smaller with it than with the snap alone (spike S8).
pub const CAMERA_HYSTERESIS: f32 = 0.15;

/// The camera of the world.
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera25 {
    /// Where it is, on the ground.
    pub position: Vec2Fx,
    /// How high it is above the ground, in sub-units.
    pub height: i32,
    /// How much it is zoomed in.
    pub zoom: f32,
    /// The identity of what it follows.
    pub follow: Option<SimId>,
    /// How much it is smoothed, in units a second.
    pub smoothing: f32,
    /// How it is snapped, which is what keeps the glyphs from swimming.
    pub snap: CameraSnap,
}

/// How the camera is snapped.
///
/// The cells of the grid are fixed to the screen, so a camera that moves
/// by less than a cell makes the glyphs of a cell change again and again
/// (docs/architecture.md 7.5). The snap is the answer to that, and the
/// spike that measured it chose the middle road.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraSnap {
    /// Not at all: the camera moves smoothly, and the shimmer is held
    /// back by the hysteresis alone.
    None,
    /// To the cell: the camera moves in whole cells, which is crisp and
    /// a little steppy.
    ToCell,
    /// To a quarter of a cell: the middle road, and what spike S8 chose.
    #[default]
    ToQuarter,
}

impl CameraSnap {
    /// The snap of the camera, as a number of a cell.
    ///
    /// The camera is moved in whole sub-units, so the number is the
    /// number of sub-units of a cell.
    #[must_use]
    pub fn sub_units(self) -> i32 {
        match self {
            Self::None => 1,
            Self::ToCell => gf_core::fixed::SUB,
            Self::ToQuarter => gf_core::fixed::SUB / 4,
        }
    }
}

impl Camera25 {
    /// A camera at the origin, following nothing.
    #[must_use]
    pub fn new() -> Self {
        Self {
            position: Vec2Fx::ZERO,
            height: 0,
            zoom: 1.0,
            follow: None,
            smoothing: 0.0,
            snap: CameraSnap::default(),
        }
    }
    /// Moves the camera to a position, in whole sub-units.
    ///
    /// The position is snapped first, so the camera only ever stands
    /// where the snap says it may (docs/architecture.md 7.5).
    pub fn move_to(&mut self, position: Vec2Fx) {
        let step = self.snap.sub_units();
        self.position = Vec2Fx::new(snap_to(position.x, step), snap_to(position.y, step));
    }
}

impl Default for Camera25 {
    /// The camera of [`Camera25::new`]: the derived default would be a
    /// camera that is zoomed by zero, which is a camera that shows
    /// nothing.
    fn default() -> Self {
        Self::new()
    }
}

/// The nearest multiple of the step.
fn snap_to(value: i32, step: i32) -> i32 {
    if step <= 1 {
        return value;
    }
    value.div_euclid(step) * step
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_starts_at_the_origin() {
        let camera = Camera25::new();
        assert_eq!(camera.position, Vec2Fx::ZERO);
        assert_eq!(camera.zoom, 1.0);
        assert!(camera.follow.is_none());
    }

    #[test]
    fn the_default_camera_is_the_one_of_new() {
        // The derived default would be a camera zoomed by zero, which is
        // a camera that shows nothing.
        assert_eq!(Camera25::default(), Camera25::new());
        assert_eq!(Camera25::default().zoom, 1.0);
    }

    #[test]
    fn the_snap_of_a_quarter_is_a_quarter_of_a_cell() {
        assert_eq!(CameraSnap::ToQuarter.sub_units(), 64);
        assert_eq!(CameraSnap::ToCell.sub_units(), 256);
        assert_eq!(CameraSnap::None.sub_units(), 1);
    }

    #[test]
    fn the_camera_snaps_to_the_quarter_of_a_cell() {
        let mut camera = Camera25::new();
        camera.move_to(Vec2Fx::new(100, 100));
        assert_eq!(camera.position, Vec2Fx::new(64, 64));

        camera.move_to(Vec2Fx::new(200, 32));
        assert_eq!(camera.position, Vec2Fx::new(192, 0));
    }

    #[test]
    fn the_camera_snaps_to_the_cell() {
        let mut camera = Camera25::new();
        camera.snap = CameraSnap::ToCell;
        camera.move_to(Vec2Fx::new(300, 100));
        assert_eq!(camera.position, Vec2Fx::new(256, 0));
    }

    #[test]
    fn a_camera_that_does_not_snap_moves_where_it_is_told() {
        let mut camera = Camera25::new();
        camera.snap = CameraSnap::None;
        camera.move_to(Vec2Fx::new(100, 100));
        assert_eq!(camera.position, Vec2Fx::new(100, 100));
    }

    #[test]
    fn the_hysteresis_is_a_tenth_of_a_cell_and_a_bit() {
        assert!((CAMERA_HYSTERESIS - 0.15).abs() < f32::EPSILON);
    }
}
