//! The projection of the world onto the screen.
//!
//! The world has three axes: x to the right, y forward along the ground,
//! and z up (docs/architecture.md 7.1). The projection is a fixed-angle
//! one: everything is drawn at the same angle, and the angle is the five
//! numbers of the projection. A game picks one of the presets, and every
//! scene of it is drawn with that one.
//!
//! The projection is for the presentation, so its numbers are floats and
//! its screen positions are floats (docs/architecture.md 6.2). The
//! inputs are the fixed-point numbers of the simulation, and the
//! arithmetic is multiplications and additions only, so the result is
//! the same on every machine and the tests can pin it.
//!
//! The screen of the projection has the camera's own ground point at its
//! origin: a thing that stands ahead of the camera is up the screen,
//! which is the negative y of it, and the y of the screen grows down
//! from the top of the picture.
//!
//! The projection has an inverse as well: the depth the G-buffer holds
//! and the place of a pixel on the screen together say where in the
//! world the pixel is, which is what the lighting reads
//! (docs/architecture.md 8.3).

use gf_core::fixed::{SUB, Vec2Fx};
use serde::{Deserialize, Serialize};

use crate::camera::Camera25;

/// The number of sub-units of a unit, as the float the arithmetic works
/// in.
const SUB_F64: f64 = SUB as f64;

/// Where something lands on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenPoint {
    /// How far to the right it is, in pixels, from the origin of the
    /// picture.
    pub x: f32,
    /// How far down it is, in pixels, from the origin of the picture.
    /// The world ahead of the camera is up the screen, so it is negative
    /// here.
    pub y: f32,
    /// How far away it is, for the order of the drawing. The larger it
    /// is, the further away the thing is.
    pub depth: f32,
}

/// A point of the world, in units.
///
/// The presentation works in sub-units, because the simulation is whole
/// numbers; the lighting and the effects work in units, because the
/// shaders do (docs/architecture.md 6.2, 7.1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldPoint {
    /// How far to the right of the origin it is.
    pub x: f32,
    /// How far ahead of the origin it is.
    pub y: f32,
    /// How high above the ground it is.
    pub z: f32,
}

/// The box of a thing on the screen.
///
/// The smallest box that holds the thing, in pixels of the projection.
/// What is drawn of it may be smaller than the box, but it is never
/// outside of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenBox {
    /// The left edge, in pixels from the origin.
    pub min_x: f32,
    /// The top edge, in pixels from the origin.
    pub min_y: f32,
    /// The right edge, in pixels from the origin.
    pub max_x: f32,
    /// The bottom edge, in pixels from the origin.
    pub max_y: f32,
}

impl ScreenBox {
    /// Whether the box reaches into another one.
    ///
    /// The boxes touch where an edge of the one is an edge of the other,
    /// and touching counts as reaching in.
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        self.max_x >= other.min_x
            && self.min_x <= other.max_x
            && self.max_y >= other.min_y
            && self.min_y <= other.max_y
    }
}

/// The projection of the world onto the screen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Projection25 {
    /// How many pixels a unit of the world is, before the zoom.
    pub pixels_per_unit: f32,
    /// How much a step forward is on the screen, compared with a step to
    /// the right.
    pub k_depth: f32,
    /// How much a step up is on the screen, compared with a step to the
    /// right.
    pub k_height: f32,
    /// How much a step forward counts in the depth, for the order of the
    /// drawing.
    pub depth_a: f32,
    /// How much a step up counts in the depth, for the order of the
    /// drawing.
    pub depth_b: f32,
}

impl Projection25 {
    /// The classic three-quarter look: a step forward is half as tall on
    /// the screen as a step to the right is wide, and a step up is a
    /// whole one.
    #[must_use]
    pub const fn oblique() -> Self {
        Self {
            pixels_per_unit: 6.0,
            k_depth: 0.5,
            k_height: 1.0,
            depth_a: 1.0,
            depth_b: 0.25,
        }
    }

    /// From above: a step forward is as tall as a step to the right is
    /// wide, and the height is not drawn at all.
    #[must_use]
    pub const fn top_down() -> Self {
        Self {
            pixels_per_unit: 6.0,
            k_depth: 1.0,
            k_height: 0.0,
            depth_a: 1.0,
            depth_b: 0.25,
        }
    }

    /// From the side: a step forward does not move on the screen at all,
    /// and the layers of the world slide over each other.
    #[must_use]
    pub const fn side_on() -> Self {
        Self {
            pixels_per_unit: 6.0,
            k_depth: 0.0,
            k_height: 1.0,
            depth_a: 1.0,
            depth_b: 0.25,
        }
    }

    /// The isometric look: a step forward is a bit more than half as tall
    /// on the screen as a step to the right is wide.
    #[must_use]
    pub const fn isometric_like() -> Self {
        Self {
            pixels_per_unit: 6.0,
            k_depth: 0.577,
            k_height: 1.0,
            depth_a: 1.0,
            depth_b: 0.25,
        }
    }

    /// The ARPG look at a pitch and no yaw: a fixed-angle orthographic
    /// camera tipped down by `degrees` (ADR 0009, D2).
    ///
    /// A camera pitched by `p` looks along `(0, cos p, -sin p)` in the
    /// world, so a step forward is `sin p` tall on the screen and a step up
    /// is `cos p`, and the sort key — the distance along the view axis — is
    /// `forward·cos p - up·sin p`. That is the same rotation in every one
    /// of the five numbers: `k_depth = sin p`, `k_height = cos p`,
    /// `depth_a = cos p`, `depth_b = -sin p`, whose determinant is `-1`.
    /// The screen has no yaw, so this is the League of Legends look; the
    /// Path of Exile look needs a rotation of the ground plane, which
    /// [`Projection25`] does not have yet (ADR 0009, D2).
    ///
    /// The trigonometry is the deterministic one of `gf_core::dmath`, so
    /// the preset is the same on every machine.
    #[must_use]
    pub fn arpg_pitch(degrees: f32) -> Self {
        let radians = f64::from(degrees) * std::f64::consts::PI / 180.0;
        let sine = gf_core::dmath::sin(radians);
        let cosine = gf_core::dmath::cos(radians);
        Self {
            pixels_per_unit: 6.0,
            k_depth: as_f32(sine),
            k_height: as_f32(cosine),
            depth_a: as_f32(cosine),
            depth_b: as_f32(-sine),
        }
    }

    /// The pitch of the fisch plan: 52 degrees (ADR 0009, D2).
    ///
    /// `k_depth 0.788, k_height 0.616, depth_a 0.616, depth_b -0.788`, the
    /// numbers the ADR carries.
    #[must_use]
    pub fn pitch_52() -> Self {
        Self::arpg_pitch(52.0)
    }

    /// How many pixels a unit of the world is, with the zoom of the
    /// camera in it.
    #[must_use]
    pub fn scale(&self, zoom: f32) -> f32 {
        self.pixels_per_unit * zoom
    }

    /// Where a point of the world lands on the screen.
    ///
    /// The point stands on the ground at the position, and as high above
    /// it as the height says. The camera is the one the picture is drawn
    /// from: what stands at the camera lands at the origin of the
    /// picture, and what stands ahead of it is up the screen.
    #[must_use]
    pub fn project(&self, position: Vec2Fx, height: i32, camera: &Camera25) -> ScreenPoint {
        self.project_at(
            position,
            height,
            camera.position,
            camera.height,
            camera.zoom,
        )
    }

    /// Where a point of the world lands on the screen, from the parts of
    /// the camera.
    ///
    /// This is [`Projection25::project`] without the camera: the extract
    /// hands the camera over as its parts, and the renderer projects with
    /// those, without building a camera of the simulation again
    /// (docs/architecture.md 8.10).
    #[must_use]
    pub fn project_at(
        &self,
        position: Vec2Fx,
        height: i32,
        camera_position: Vec2Fx,
        camera_height: i32,
        zoom: f32,
    ) -> ScreenPoint {
        let scale = f64::from(self.pixels_per_unit) * f64::from(zoom);
        let dx = f64::from(position.x.saturating_sub(camera_position.x));
        let dy = f64::from(position.y.saturating_sub(camera_position.y));
        let dz = f64::from(height.saturating_sub(camera_height));
        ScreenPoint {
            x: as_f32(dx * scale / SUB_F64),
            y: as_f32(
                -(dy * f64::from(self.k_depth) + dz * f64::from(self.k_height)) * scale / SUB_F64,
            ),
            depth: as_f32((dy * f64::from(self.depth_a) + dz * f64::from(self.depth_b)) / SUB_F64),
        }
    }

    /// Where a pixel of the picture is, in the world.
    ///
    /// The inverse of [`Projection25::project_at`], and the reason the
    /// lighting can work in screen space at all: the depth the G-buffer
    /// holds is `dy·depth_a + dz·depth_b`, and the place of the pixel on
    /// the screen holds `dy·k_depth + dz·k_height`. The two of them say
    /// how far ahead and how high the pixel is, and the place on the
    /// screen says how far to the right (docs/architecture.md 7.1, 8.3).
    ///
    /// `None` when there is no inverse to have: the two equations are the
    /// same one, as they are for a projection that has neither a depth
    /// nor a height.
    #[must_use]
    pub fn unproject_at(
        &self,
        point: ScreenPoint,
        camera_position: Vec2Fx,
        camera_height: i32,
        zoom: f32,
    ) -> Option<WorldPoint> {
        if !point.x.is_finite() || !point.y.is_finite() || !point.depth.is_finite() {
            return None;
        }
        let scale = f64::from(self.pixels_per_unit) * f64::from(zoom);
        if scale <= 0.0 {
            return None;
        }

        // The two equations, in units. `a` is the height of the pixel on
        // the screen turned the way up, and `d` is the depth; both are
        // the halves of the world the screen point and the depth hold.
        let a = -f64::from(point.y) / scale;
        let d = f64::from(point.depth);
        let determinant = self.determinant();
        if determinant.abs() < 1.0e-9 {
            return None;
        }
        let ahead = (a * f64::from(self.depth_b) - f64::from(self.k_height) * d) / determinant;
        let up = (f64::from(self.k_depth) * d - a * f64::from(self.depth_a)) / determinant;
        let right = f64::from(point.x) / scale;

        Some(WorldPoint {
            x: as_f32(f64::from(camera_position.x) / SUB_F64 + right),
            y: as_f32(f64::from(camera_position.y) / SUB_F64 + ahead),
            z: as_f32(f64::from(camera_height) / SUB_F64 + up),
        })
    }

    /// Whether the projection has an inverse.
    ///
    /// The inverse is what the lighting reads the place of a pixel in the
    /// world from (docs/architecture.md 8.3). A projection with neither a
    /// depth nor a height has none: the two equations are one.
    #[must_use]
    pub fn is_invertible(&self) -> bool {
        self.determinant().abs() >= 1.0e-9
    }

    /// The determinant of the inverse: how much the screen and the depth
    /// disagree about where a pixel is.
    fn determinant(&self) -> f64 {
        f64::from(self.k_depth) * f64::from(self.depth_b)
            - f64::from(self.k_height) * f64::from(self.depth_a)
    }

    /// Where a pixel of the picture is, in the world, from a camera.
    ///
    /// This is [`Projection25::unproject_at`] with the parts of a camera,
    /// for the caller that has one (docs/architecture.md 8.10).
    #[must_use]
    pub fn unproject(&self, point: ScreenPoint, camera: &Camera25) -> Option<WorldPoint> {
        self.unproject_at(point, camera.position, camera.height, camera.zoom)
    }

    /// The box of a thing on the screen, from two of its corners.
    ///
    /// The corners are the two ends of the thing in the world, with how
    /// high each end is. Every corner between them lands inside the box,
    /// because the projection is straight lines all the way.
    #[must_use]
    pub fn screen_box(
        &self,
        one: Vec2Fx,
        one_height: i32,
        other: Vec2Fx,
        other_height: i32,
        camera: &Camera25,
    ) -> ScreenBox {
        self.screen_box_at(
            one,
            one_height,
            other,
            other_height,
            camera.position,
            camera.height,
            camera.zoom,
        )
    }

    /// The box of a thing on the screen, from two corners and the parts
    /// of the camera.
    ///
    /// This is [`Projection25::screen_box`] without the camera, for the
    /// renderer that works from the extract (docs/architecture.md 8.10).
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn screen_box_at(
        &self,
        one: Vec2Fx,
        one_height: i32,
        other: Vec2Fx,
        other_height: i32,
        camera_position: Vec2Fx,
        camera_height: i32,
        zoom: f32,
    ) -> ScreenBox {
        let one = self.project_at(one, one_height, camera_position, camera_height, zoom);
        let other = self.project_at(other, other_height, camera_position, camera_height, zoom);
        ScreenBox {
            min_x: one.x.min(other.x),
            min_y: one.y.min(other.y),
            max_x: one.x.max(other.x),
            max_y: one.y.max(other.y),
        }
    }
}

impl Default for Projection25 {
    /// The oblique view, which is the look the engine is for.
    fn default() -> Self {
        Self::oblique()
    }
}

/// A float of the wider kind, as the float of the screen.
///
/// The number may lose the precision of the wider kind, which the
/// picture does not care about.
fn as_f32(value: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    {
        value as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two numbers are the same, as near as the float cares.
    fn close(one: f32, other: f32) -> bool {
        (one - other).abs() < 1.0e-4
    }

    /// A camera at a place, at the ground, not zoomed.
    fn camera_at(x: i32, y: i32) -> Camera25 {
        let mut camera = Camera25::new();
        camera.move_to(Vec2Fx::new(x, y));
        camera
    }

    #[test]
    fn the_presets_are_the_four_of_them() {
        let oblique = Projection25::oblique();
        assert!((oblique.pixels_per_unit - 6.0).abs() < f32::EPSILON);
        assert!((oblique.k_depth - 0.5).abs() < f32::EPSILON);
        assert!((oblique.k_height - 1.0).abs() < f32::EPSILON);
        assert!((oblique.depth_a - 1.0).abs() < f32::EPSILON);
        assert!((oblique.depth_b - 0.25).abs() < f32::EPSILON);

        let top_down = Projection25::top_down();
        assert!((top_down.k_depth - 1.0).abs() < f32::EPSILON);
        assert!((top_down.k_height - 0.0).abs() < f32::EPSILON);

        let side_on = Projection25::side_on();
        assert!((side_on.k_depth - 0.0).abs() < f32::EPSILON);
        assert!((side_on.k_height - 1.0).abs() < f32::EPSILON);

        let isometric = Projection25::isometric_like();
        assert!((isometric.k_depth - 0.577).abs() < f32::EPSILON);
        assert!((isometric.k_height - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_default_is_the_oblique_one() {
        assert_eq!(Projection25::default(), Projection25::oblique());
    }

    #[test]
    fn the_arpg_pitch_is_the_rotation_the_adr_carries() {
        // ADR 0009, D2: at yaw 0 an ARPG pitch is preset data, and the
        // pitch of the fisch plan is 52 degrees.
        let pitch = Projection25::pitch_52();
        assert!((pitch.k_depth - 0.788).abs() < 1.0e-3, "{}", pitch.k_depth);
        assert!(
            (pitch.k_height - 0.616).abs() < 1.0e-3,
            "{}",
            pitch.k_height
        );
        assert!((pitch.depth_a - 0.616).abs() < 1.0e-3, "{}", pitch.depth_a);
        assert!((pitch.depth_b + 0.788).abs() < 1.0e-3, "{}", pitch.depth_b);

        // The five numbers are one rotation: the determinant of the inverse
        // is -1, which is what makes the sort key the true view depth.
        let determinant = pitch.k_depth * pitch.depth_b - pitch.k_height * pitch.depth_a;
        assert!(
            (determinant + 1.0).abs() < 1.0e-6,
            "determinant {determinant}"
        );
    }

    #[test]
    fn the_arpg_pitch_is_a_rotation_at_every_angle() {
        for degrees in [0.0_f32, 20.0, 35.0, 52.0, 70.0, 89.0] {
            let pitch = Projection25::arpg_pitch(degrees);
            let determinant = pitch.k_depth * pitch.depth_b - pitch.k_height * pitch.depth_a;
            assert!(
                (determinant + 1.0).abs() < 1.0e-5,
                "the determinant at {degrees} is {determinant}"
            );
            // The pitch is a rotation, so a step forward and a step up are
            // the same length on the screen: the two columns of the map
            // have the length one.
            let forward = (pitch.k_depth * pitch.k_depth + pitch.depth_a * pitch.depth_a).sqrt();
            let up = (pitch.k_height * pitch.k_height + pitch.depth_b * pitch.depth_b).sqrt();
            assert!((forward - 1.0).abs() < 1.0e-5, "forward at {degrees}");
            assert!((up - 1.0).abs() < 1.0e-5, "up at {degrees}");
        }
    }

    #[test]
    fn the_arpg_pitch_round_trips() {
        let pitch = Projection25::pitch_52();
        let camera = camera_at(256, 512);
        for (x, y, height) in [
            (0_i32, 0_i32, 0_i32),
            (256, 256, 0),
            (-512, 1024, 256),
            (768, -256, 512),
        ] {
            let on_screen = pitch.project(Vec2Fx::new(x, y), height, &camera);
            let back = pitch
                .unproject(on_screen, &camera)
                .expect("the arpg pitch has an inverse");
            assert!(close(back.x, units(x)), "x of {x},{y},{height}");
            assert!(close(back.y, units(y)), "y of {x},{y},{height}");
            assert!(close(back.z, units(height)), "z of {x},{y},{height}");
        }
    }

    #[test]
    fn the_point_of_the_camera_is_at_the_origin_of_the_picture() {
        let projection = Projection25::oblique();
        let camera = camera_at(256, 512);
        let point = projection.project(Vec2Fx::new(256, 512), camera.height, &camera);

        assert!(close(point.x, 0.0), "x is {}", point.x);
        assert!(close(point.y, 0.0), "y is {}", point.y);
        assert!(close(point.depth, 0.0), "depth is {}", point.depth);
    }

    #[test]
    fn a_unit_to_the_right_is_as_many_pixels_as_the_projection_says() {
        let projection = Projection25::oblique();
        let camera = Camera25::new();
        let point = projection.project(Vec2Fx::new(256, 0), 0, &camera);

        assert!(close(point.x, 6.0), "x is {}", point.x);
        assert!(close(point.y, 0.0), "y is {}", point.y);
        assert!(close(point.depth, 0.0), "depth is {}", point.depth);
    }

    #[test]
    fn a_unit_forward_is_half_of_that_up_the_screen_and_it_is_farther() {
        let projection = Projection25::oblique();
        let camera = Camera25::new();
        let point = projection.project(Vec2Fx::new(0, 256), 0, &camera);

        assert!(close(point.x, 0.0), "x is {}", point.x);
        assert!(close(point.y, -3.0), "y is {}", point.y);
        assert!(close(point.depth, 1.0), "depth is {}", point.depth);
    }

    #[test]
    fn a_unit_up_is_a_whole_one_up_the_screen() {
        let projection = Projection25::oblique();
        let camera = Camera25::new();
        let point = projection.project(Vec2Fx::new(0, 0), 256, &camera);

        assert!(close(point.x, 0.0), "x is {}", point.x);
        assert!(close(point.y, -6.0), "y is {}", point.y);
        assert!(close(point.depth, 0.25), "depth is {}", point.depth);
    }

    #[test]
    fn the_zoom_of_the_camera_scales_the_picture() {
        let projection = Projection25::oblique();
        let mut camera = Camera25::new();
        camera.zoom = 2.0;
        let point = projection.project(Vec2Fx::new(256, 0), 0, &camera);

        assert!(close(point.x, 12.0), "x is {}", point.x);
        assert!(close(point.depth, 0.0), "depth is {}", point.depth);
    }

    #[test]
    fn the_height_of_the_camera_lifts_the_world() {
        let projection = Projection25::oblique();
        let mut camera = Camera25::new();
        camera.height = 256;
        let point = projection.project(Vec2Fx::new(0, 0), 0, &camera);

        assert!(close(point.x, 0.0), "x is {}", point.x);
        assert!(close(point.y, 6.0), "y is {}", point.y);
    }

    #[test]
    fn top_down_does_not_draw_the_height() {
        let projection = Projection25::top_down();
        let camera = Camera25::new();
        let up = projection.project(Vec2Fx::new(0, 0), 256, &camera);
        let forward = projection.project(Vec2Fx::new(0, 256), 0, &camera);

        assert!(close(up.y, 0.0), "the height is {}", up.y);
        assert!(close(forward.y, -6.0), "the forward is {}", forward.y);
    }

    #[test]
    fn side_on_does_not_draw_the_forward() {
        let projection = Projection25::side_on();
        let camera = Camera25::new();
        let forward = projection.project(Vec2Fx::new(0, 256), 0, &camera);
        let up = projection.project(Vec2Fx::new(0, 0), 256, &camera);

        assert!(close(forward.y, 0.0), "the forward is {}", forward.y);
        assert!(close(up.y, -6.0), "the height is {}", up.y);
    }

    #[test]
    fn the_camera_moved_moves_the_world() {
        let projection = Projection25::oblique();
        let camera = camera_at(256, 512);
        let point = projection.project(Vec2Fx::new(512, 512), 0, &camera);

        assert!(close(point.x, 6.0), "x is {}", point.x);
        assert!(close(point.y, 0.0), "y is {}", point.y);
        assert!(close(point.depth, 0.0), "depth is {}", point.depth);
    }

    #[test]
    fn a_point_that_is_far_away_does_not_break() {
        let projection = Projection25::oblique();
        let camera = Camera25::new();
        let point = projection.project(Vec2Fx::new(i32::MAX, i32::MIN), i32::MAX, &camera);

        assert!(point.x.is_finite(), "x is {}", point.x);
        assert!(point.y.is_finite(), "y is {}", point.y);
        assert!(point.depth.is_finite(), "depth is {}", point.depth);
    }

    #[test]
    fn the_box_of_a_thing_holds_both_corners() {
        let projection = Projection25::oblique();
        let camera = Camera25::new();
        let screen =
            projection.screen_box(Vec2Fx::new(0, 0), 0, Vec2Fx::new(256, 256), 256, &camera);

        // The near corner is at the origin of the picture, and the far
        // one is a unit to the right, half a unit up from the forward
        // and a unit up from the height: nine pixels up in all.
        assert!(close(screen.min_x, 0.0), "min x is {}", screen.min_x);
        assert!(close(screen.max_x, 6.0), "max x is {}", screen.max_x);
        assert!(close(screen.min_y, -9.0), "min y is {}", screen.min_y);
        assert!(close(screen.max_y, 0.0), "max y is {}", screen.max_y);
    }

    #[test]
    fn a_box_reaches_into_the_picture_or_it_does_not() {
        // The picture is a hundred pixels wide and tall, and it reaches
        // up from the camera: its top edge is at minus a hundred.
        let picture = ScreenBox {
            min_x: 0.0,
            min_y: -100.0,
            max_x: 100.0,
            max_y: 0.0,
        };

        let inside = ScreenBox {
            min_x: 50.0,
            min_y: -50.0,
            max_x: 60.0,
            max_y: -40.0,
        };
        assert!(inside.overlaps(&picture));

        let to_the_right = ScreenBox {
            min_x: 101.0,
            min_y: -50.0,
            max_x: 120.0,
            max_y: -40.0,
        };
        assert!(!to_the_right.overlaps(&picture));

        let above_the_picture = ScreenBox {
            min_x: 50.0,
            min_y: -120.0,
            max_x: 60.0,
            max_y: -101.0,
        };
        assert!(!above_the_picture.overlaps(&picture));

        let touching = ScreenBox {
            min_x: 100.0,
            min_y: -50.0,
            max_x: 120.0,
            max_y: -40.0,
        };
        assert!(touching.overlaps(&picture), "the edges touch");
    }

    #[test]
    fn the_project_from_the_parts_is_the_project_from_the_camera() {
        let projection = Projection25::oblique();
        let mut camera = Camera25::new();
        camera.move_to(Vec2Fx::new(256, 512));
        camera.height = 128;
        camera.zoom = 2.0;

        let from_camera = projection.project(Vec2Fx::new(512, 256), 384, &camera);
        let from_parts = projection.project_at(
            Vec2Fx::new(512, 256),
            384,
            camera.position,
            camera.height,
            camera.zoom,
        );

        assert_eq!(from_camera, from_parts);
    }

    #[test]
    fn the_box_from_the_parts_is_the_box_from_the_camera() {
        let projection = Projection25::oblique();
        let mut camera = Camera25::new();
        camera.move_to(Vec2Fx::new(256, 0));
        camera.zoom = 2.0;

        let from_camera =
            projection.screen_box(Vec2Fx::new(256, 0), 0, Vec2Fx::new(512, 256), 256, &camera);
        let from_parts = projection.screen_box_at(
            Vec2Fx::new(256, 0),
            0,
            Vec2Fx::new(512, 256),
            256,
            camera.position,
            camera.height,
            camera.zoom,
        );

        assert_eq!(from_camera, from_parts);
    }

    /// The four presets, for the tests that walk all of them.
    fn presets() -> [Projection25; 4] {
        [
            Projection25::oblique(),
            Projection25::top_down(),
            Projection25::side_on(),
            Projection25::isometric_like(),
        ]
    }

    /// A sub-unit count as the units of the world.
    fn units(value: i32) -> f32 {
        as_f32(f64::from(value) / SUB_F64)
    }

    #[test]
    fn a_pixel_is_where_it_was_projected_to() {
        for projection in presets() {
            let camera = camera_at(256, 512);
            for (x, y, height) in [
                (0_i32, 0_i32, 0_i32),
                (256, 256, 0),
                (-512, 1024, 256),
                (768, -256, 512),
            ] {
                let on_screen = projection.project(Vec2Fx::new(x, y), height, &camera);
                let back = projection
                    .unproject(on_screen, &camera)
                    .expect("every preset has an inverse");

                assert!(
                    close(back.x, units(x)),
                    "x of {x},{y},{height} is {}",
                    back.x
                );
                assert!(
                    close(back.y, units(y)),
                    "y of {x},{y},{height} is {}",
                    back.y
                );
                assert!(
                    close(back.z, units(height)),
                    "z of {x},{y},{height} is {}",
                    back.z
                );
            }
        }
    }

    #[test]
    fn the_inverse_follows_the_camera() {
        let projection = Projection25::oblique();
        let mut camera = camera_at(256, 512);
        camera.height = 128;
        camera.zoom = 2.0;

        let on_screen = projection.project(Vec2Fx::new(512, 256), 384, &camera);
        let back = projection
            .unproject(on_screen, &camera)
            .expect("the oblique view has an inverse");

        assert!(close(back.x, 2.0), "x is {}", back.x);
        assert!(close(back.y, 1.0), "y is {}", back.y);
        assert!(close(back.z, 1.5), "z is {}", back.z);
    }

    #[test]
    fn a_raised_tile_is_one_unit_up() {
        // The G-buffer holds the depth, and the depth is what says how
        // high a surface is: the lighting reads it back this way.
        let projection = Projection25::oblique();
        let camera = Camera25::new();
        let on_screen = projection.project(Vec2Fx::new(256, 0), SUB, &camera);
        let back = projection
            .unproject(on_screen, &camera)
            .expect("the oblique view has an inverse");

        assert!(close(back.z, 1.0), "z is {}", back.z);
        assert!(close(back.y, 0.0), "y is {}", back.y);
    }

    #[test]
    fn a_projection_with_no_vertical_information_has_no_inverse() {
        // Neither a depth nor a height: the two equations are one, and
        // there is nowhere to put the pixel.
        let flat = Projection25 {
            pixels_per_unit: 6.0,
            k_depth: 0.0,
            k_height: 0.0,
            depth_a: 1.0,
            depth_b: 0.25,
        };
        let point = ScreenPoint {
            x: 0.0,
            y: 0.0,
            depth: 1.0,
        };
        assert!(flat.unproject(point, &Camera25::new()).is_none());
    }

    #[test]
    fn a_pixel_that_is_not_a_number_has_no_place_in_the_world() {
        let projection = Projection25::oblique();
        let camera = Camera25::new();
        let point = ScreenPoint {
            x: f32::NAN,
            y: 0.0,
            depth: 1.0,
        };
        assert!(projection.unproject(point, &camera).is_none());
    }
}
