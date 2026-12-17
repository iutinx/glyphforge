//! The components of the world.
//!
//! A component says *what* exists, never how it is drawn on the GPU
//! (docs/architecture.md 4.2). The positions are in fixed point, so that
//! the simulation is the same on every machine (docs/architecture.md 6.2).

use gf_assets::AssetId;
use gf_cellgrid::color::Rgba8;
use gf_core::fixed::Vec2Fx;
use gf_core::ids::SimId;
use gf_sim::input::SimInput;
use serde::{Deserialize, Serialize};

use crate::ecs::{Component, Entity, Resource, World};

/// The identity of an entity of the simulation.
///
/// The identity is handed out by the simulation and never reused within a
/// run, so that a replay means the same thing (docs/architecture.md 6.7).
#[derive(
    Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Identity(pub SimId);

/// Optional human-readable label for an entity (editor/scene metadata, not a sim identity).
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Name(pub String);

/// The input of the tick that is running.
///
/// The simulation layer does not know about the ECS, so the input of the
/// tick is wrapped here to be a resource of the world.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct TickInput(pub SimInput);

/// Where something is in the world.
///
/// The x axis is to the right and the y axis is forward, and the height
/// is above the ground (docs/architecture.md 7.1).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transform25 {
    /// Where it is, on the ground.
    pub position: Vec2Fx,
    /// How high it is above the ground, in the same units.
    pub height: i32,
}

impl Transform25 {
    /// A transform at the origin, on the ground.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A transform at a position, on the ground.
    #[must_use]
    pub fn at(position: Vec2Fx) -> Self {
        Self {
            position,
            height: 0,
        }
    }
}

/// A picture of something in the world.
#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sprite {
    /// The asset of the sheet of pictures.
    pub sheet: AssetId,
    /// The frame of the sheet.
    pub frame: u32,
    /// How big it is in the world.
    pub size: Vec2Fx,
}

/// Which way something faces, in the fixed-angle world.
///
/// The angles are whole numbers of **sub-degrees**: a degree is 256 of
/// them, the same sub-unit the positions use, so a turn of the simulation
/// is the same on every machine (docs/architecture.md 6.2). Zero is
/// straight ahead (down the y axis) and no pitch.
///
/// The component is the *orientation* of a model, and the direction a
/// directional light comes from (`LightKind::Directional`); where the
/// thing is, is the transform of the entity, the way it is for everything
/// else in the world.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orientation25 {
    /// How far it is turned around the up axis, in sub-degrees.
    pub yaw: i32,
    /// How far it is tipped up or down, in sub-degrees.
    pub pitch: i32,
}

/// How many sub-degrees a degree is.
const SUB_DEGREES: i32 = 256;

/// How many radians a sub-degree is.
///
/// A constant multiplication, so the number is the same on every machine:
/// no transcendental function is involved (docs/architecture.md 6.2).
const RADIANS_PER_SUB_DEGREE: f32 = std::f32::consts::PI / 180.0 / 256.0;

impl Orientation25 {
    /// An orientation of two angles in degrees.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub fn from_degrees(yaw: f32, pitch: f32) -> Self {
        Self {
            yaw: (yaw * SUB_DEGREES as f32) as i32,
            pitch: (pitch * SUB_DEGREES as f32) as i32,
        }
    }

    /// How far it is turned around the up axis, in degrees.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn yaw_degrees(&self) -> f32 {
        self.yaw as f32 / SUB_DEGREES as f32
    }

    /// How far it is tipped up or down, in degrees.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn pitch_degrees(&self) -> f32 {
        self.pitch as f32 / SUB_DEGREES as f32
    }

    /// How far it is turned around the up axis, in radians: the number the
    /// mesh pass turns the model by.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn yaw_radians(&self) -> f32 {
        self.yaw as f32 * RADIANS_PER_SUB_DEGREE
    }

    /// How far it is tipped up or down, in radians.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn pitch_radians(&self) -> f32 {
        self.pitch as f32 * RADIANS_PER_SUB_DEGREE
    }

    /// The direction a directional light comes from (ADR 0009, the biome
    /// light of M13f).
    ///
    /// The yaw is the azimuth, measured from straight ahead (down the y
    /// axis) toward the right (the x axis), and the pitch is how high the
    /// sun stands: zero is the horizon, 90 degrees is overhead. The light
    /// itself travels the other way, so the lighting pass takes the
    /// Lambert term against this direction, not its opposite. The
    /// trigonometry is the deterministic one of `gf_core::dmath`, so the
    /// direction is the same on every machine (docs/architecture.md 6.2).
    #[must_use]
    pub fn sun_direction(&self) -> [f32; 3] {
        let yaw = self.yaw_radians();
        let pitch = self.pitch_radians();
        let sine = gf_core::dmath::sinf(yaw);
        let cosine = gf_core::dmath::cosf(yaw);
        let rise = gf_core::dmath::sinf(pitch);
        let flat = gf_core::dmath::cosf(pitch);
        [flat * sine, flat * cosine, rise]
    }
}

/// A fixed-angle model standing in the world (ADR 0009).
///
/// The model is a mesh asset: a triangle soup in the space of the world,
/// drawn by the `MeshPass` with depth testing against the G-buffer. Which
/// way it faces is the `Orientation25` of the entity; where it is, is the
/// transform.
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mesh25 {
    /// The asset of the mesh.
    pub mesh: AssetId,
    /// Which material it is, as the G-buffer holds it. This is the
    /// override: the mesh file says a material of its own, and a scene
    /// that wants the same shape in another material says it here.
    pub material: u32,
    /// A colour multiplied over the colours of the vertices.
    pub tint: Rgba8,
    /// How much the glow of the vertices is scaled by.
    pub emissive_scale: f32,
    /// How far the head-to-tail wiggle of the model swings, in world
    /// units. Zero is a rigid model.
    pub wiggle: f32,
}

impl Default for Mesh25 {
    /// A model of no mesh, of the first material, untinted and rigid.
    fn default() -> Self {
        Self {
            mesh: AssetId::nil(),
            material: 0,
            tint: Rgba8::WHITE,
            emissive_scale: 1.0,
            wiggle: 0.0,
        }
    }
}

impl Mesh25 {
    /// A model of a mesh, untinted, not glowing any harder than the mesh
    /// says, and rigid.
    #[must_use]
    pub fn new(mesh: AssetId) -> Self {
        Self {
            mesh,
            ..Self::default()
        }
    }
}

/// A body of water standing in the world (ADR 0009, the water of M13f).
///
/// The water is not a surface that is drawn and blended: the G-buffer is
/// opaque, so the water is a post pass that shades what is below the
/// surface. This is the data that pass shades. The body is a region of the
/// world — where the entity stands is its near corner, and the size says
/// how far it reaches — and the height of its surface: everything below
/// the surface inside the region is underwater, and everything above it is
/// untouched.
///
/// The pass that reads this is the water pass of M13f; the data lands
/// here so that the scene format has one bump in M13
/// (docs/new-plan.md 5).
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WaterBody {
    /// How high the surface stands above the ground, in sub-units.
    pub level: i32,
    /// How far the body reaches to the right and ahead, in sub-units,
    /// from where the entity stands.
    pub size: Vec2Fx,
    /// Which tile material marks a tile as water inside the region, so
    /// that a lake can be cut by the tiles that make it. `None` is the
    /// whole region.
    pub tile_material: Option<u32>,
}

impl WaterBody {
    /// A body of water of a level and a size, of the whole region.
    #[must_use]
    pub fn new(level: i32, size: Vec2Fx) -> Self {
        Self {
            level,
            size,
            tile_material: None,
        }
    }
}

/// A picture of a surface standing in the world, with the maps the scene
/// pass writes into the G-buffer: the colour, the way it faces, the depth
/// of every pixel of it and which material it is
/// (docs/architecture.md 7.3).
///
/// A painted layer is how a scene that is not made of tiles looks: a
/// waterfall, a wall of rock, a piece of painted sky. The picture of it
/// is a texture set, and it stands up in the world the way a sprite does,
/// but every pixel of it says what it is rather than the whole picture
/// saying one thing.
#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaintedLayer {
    /// The asset of the texture set: the maps of the picture.
    pub texture_set: AssetId,
    /// How wide and how tall it is in the world, in sub-units.
    ///
    /// How deep the picture is does not live here: it is a property of the
    /// maps of the texture set, and the set says it.
    pub size: Vec2Fx,
}

impl PaintedLayer {
    /// A painted layer of the given texture set.
    #[must_use]
    pub fn new(texture_set: AssetId, size: Vec2Fx) -> Self {
        Self { texture_set, size }
    }
}

/// A layer of tiles.
#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileLayer {
    /// The asset of the tileset.
    pub tileset: AssetId,
    /// The tiles, in rows.
    pub tiles: Vec<u32>,
    /// How many tiles in a row.
    pub columns: u32,
    /// How high the tiles are.
    pub height: i32,
}

impl TileLayer {
    /// The tile at a place in the layer.
    #[must_use]
    pub fn tile_at(&self, x: u32, y: u32) -> Option<u32> {
        if self.columns == 0 || x >= self.columns {
            return None;
        }
        let index = y.checked_mul(self.columns)?.checked_add(x)?;
        let index = usize::try_from(index).ok()?;
        self.tiles.get(index).copied()
    }
}

/// The material of a surface.
///
/// The material says which glyphs the surface is drawn with, and which
/// material the light falls on (docs/architecture.md 7.3).
#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Material {
    /// The asset of the glyph material: the table of the glyphs.
    pub glyph_material: AssetId,
    /// The material of the surface, for the lighting.
    pub surface: u32,
}

/// A light of the world.
///
/// The light says *what* it is: which kind, how far it reaches, how bright
/// and what colour. *Where it is* is the transform of the entity, the way
/// it is for everything else in the world, so a light that moves is drawn
/// between the ticks like a sprite is (docs/architecture.md 7.4).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Light25 {
    /// The kind of light.
    pub kind: LightKind,
    /// How far it reaches, in sub-units.
    pub radius: i32,
    /// How bright it is, out of 255.
    pub intensity: u8,
    /// What colour it is, in sRGB. The alpha is not used: a light is not a
    /// surface, and it has no coverage.
    #[serde(default = "white_light")]
    pub colour: Rgba8,
    /// The colour an ambient light has from below, in sRGB (ADR 0009, the
    /// two-tone ambient of M13f). `None` is the flat ambient of the older
    /// scenes: the light is [`Self::colour`] in every direction. The kind
    /// it belongs to is [`LightKind::Ambient`]; the other kinds ignore it.
    #[serde(default)]
    pub ground_colour: Option<Rgba8>,
}

/// The colour a light has when the file does not say one: white.
fn white_light() -> Rgba8 {
    Rgba8::WHITE
}

/// The kinds of light.
///
/// The directional light is the key light of a biome (ADR 0009, M13f): it
/// has no place and no falloff, only a direction, and that direction is the
/// [`Orientation25`] of its entity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightKind {
    /// The light of the world itself: it has no place.
    #[default]
    Ambient,
    /// The light of a lamp.
    Point,
    /// The key light of a scene: a fixed direction, from the orientation
    /// of the entity, with no place and no falloff.
    Directional,
}

/// Where something stood one tick ago.
///
/// The frame is drawn between two ticks: a thing that moved is drawn
/// between where it was and where it is, at the fraction of the tick the
/// frame is in (docs/architecture.md 5.3, 8.10). The app records the
/// transform at the boundary of every tick, and the extract reads it.
/// The record is not part of the state of the simulation: the hash of
/// the world does not see it.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviousTransform(pub Transform25);

/// Where something faced one tick ago.
///
/// The frame is drawn between two ticks, the way it is for the place of a
/// thing: a model that turns is drawn turned between where it was and where
/// it is (docs/architecture.md 8.10). Like the record of the transform, it
/// is not part of the state of the simulation.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviousOrientation(pub Orientation25);

/// Records where everything is, at the boundary of the tick.
///
/// The app calls this before the systems of a tick run, so that the
/// record is where everything stood between the ticks
/// (docs/architecture.md 8.10). A thing that has no record yet, because
/// it came into the world during a tick, is drawn where it is.
pub fn record_previous_transforms(world: &mut World) {
    let found: Vec<(Entity, Transform25)> = {
        let mut state = world.query::<(Entity, &Transform25)>();
        state
            .iter(world)
            .map(|(entity, transform)| (entity, *transform))
            .collect()
    };
    for (entity, transform) in found {
        world
            .entity_mut(entity)
            .insert(PreviousTransform(transform));
    }

    let faced: Vec<(Entity, Orientation25)> = {
        let mut state = world.query::<(Entity, &Orientation25)>();
        state
            .iter(world)
            .map(|(entity, orientation)| (entity, *orientation))
            .collect()
    };
    for (entity, orientation) in faced {
        world
            .entity_mut(entity)
            .insert(PreviousOrientation(orientation));
    }
}

/// The box of something, for the collisions.
///
/// The collision is in fixed point and deterministic
/// (docs/architecture.md 7.6).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collider {
    /// Half the size of the box, in sub-units.
    pub half: Vec2Fx,
}

impl Collider {
    /// A box of a size, centred on a place.
    #[must_use]
    pub fn new(half: Vec2Fx) -> Self {
        Self { half }
    }

    /// Whether a point is inside the box.
    ///
    /// The box is centred on the entity that has it, so the point is
    /// measured from the origin.
    #[must_use]
    pub fn contains(&self, point: Vec2Fx) -> bool {
        point.x.abs() <= self.half.x && point.y.abs() <= self.half.y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transform_is_at_the_origin_by_default() {
        let transform = Transform25::new();
        assert_eq!(transform.position, Vec2Fx::ZERO);
        assert_eq!(transform.height, 0);
        assert_eq!(Transform25::at(Vec2Fx::new(256, 0)).position.x, 256);
    }

    #[test]
    fn the_tile_of_a_place_is_found() {
        let layer = TileLayer {
            tileset: AssetId::nil(),
            tiles: vec![1, 2, 3, 4],
            columns: 2,
            height: 0,
        };

        assert_eq!(layer.tile_at(0, 0), Some(1));
        assert_eq!(layer.tile_at(1, 0), Some(2));
        assert_eq!(layer.tile_at(0, 1), Some(3));
        assert_eq!(layer.tile_at(1, 1), Some(4));
        assert_eq!(layer.tile_at(2, 0), None, "there is no third tile");
    }

    #[test]
    fn a_layer_without_a_row_of_tiles_has_no_tiles() {
        let layer = TileLayer {
            tileset: AssetId::nil(),
            tiles: vec![1, 2],
            columns: 0,
            height: 0,
        };
        assert_eq!(layer.tile_at(0, 0), None);
    }

    #[test]
    fn a_box_holds_the_points_inside_it() {
        let collider = Collider::new(Vec2Fx::new(256, 256));

        assert!(collider.contains(Vec2Fx::ZERO));
        assert!(collider.contains(Vec2Fx::new(256, 0)));
        assert!(!collider.contains(Vec2Fx::new(257, 0)));
        assert!(!collider.contains(Vec2Fx::new(-257, 0)));
    }

    #[test]
    fn the_light_of_the_world_is_ambient() {
        assert_eq!(LightKind::default(), LightKind::Ambient);
    }

    #[test]
    fn a_light_carries_the_ground_colour_of_its_ambient() {
        let light = Light25 {
            kind: LightKind::Ambient,
            radius: 0,
            intensity: 175,
            colour: Rgba8::new(116, 134, 166, 255),
            ground_colour: Some(Rgba8::new(60, 58, 56, 255)),
        };

        // The flat ambient of an older scene has no ground colour.
        let flat = Light25 {
            kind: LightKind::Ambient,
            radius: 0,
            intensity: 175,
            colour: Rgba8::new(116, 134, 166, 255),
            ground_colour: None,
        };
        assert_eq!(flat.ground_colour, None);
        assert_eq!(light.ground_colour, Some(Rgba8::new(60, 58, 56, 255)));
    }

    #[test]
    fn the_sun_is_straight_ahead_at_the_horizon_by_default() {
        // Zero is straight ahead (down the y axis) and no pitch: the light
        // comes from the horizon in front of the camera.
        let direction = Orientation25::default().sun_direction();
        assert!((direction[0]).abs() < 1.0e-6);
        assert!((direction[1] - 1.0).abs() < 1.0e-6);
        assert!((direction[2]).abs() < 1.0e-6);
    }

    #[test]
    fn a_yaw_of_ninety_degrees_puts_the_sun_to_the_right() {
        let direction = Orientation25::from_degrees(90.0, 0.0).sun_direction();
        assert!((direction[0] - 1.0).abs() < 1.0e-6);
        assert!((direction[1]).abs() < 1.0e-6);
        assert!((direction[2]).abs() < 1.0e-6);
    }

    #[test]
    fn a_pitch_of_ninety_degrees_puts_the_sun_overhead() {
        // Overhead is overhead whatever the azimuth is.
        for yaw in [-180.0_f32, -45.0, 0.0, 90.0, 180.0] {
            let direction = Orientation25::from_degrees(yaw, 90.0).sun_direction();
            assert!(
                (direction[2] - 1.0).abs() < 1.0e-5,
                "the sun is overhead at yaw {yaw}: {direction:?}"
            );
            assert!(direction[0].abs() < 1.0e-4 && direction[1].abs() < 1.0e-4);
        }
    }

    #[test]
    fn the_dawn_sun_of_the_pond_is_the_mockups() {
        // The mockup's pond key light is `L: [-0.62, -0.28, 0.55]`, which
        // normalised is about `[-0.709, -0.320, 0.629]`; the scene says it
        // as an azimuth and an elevation (docs/fisch_ascii_preview.html).
        let direction = Orientation25::from_degrees(-115.0, 39.0).sun_direction();
        let expected = [-0.709_f32, -0.320, 0.629];
        for (got, wanted) in direction.into_iter().zip(expected) {
            assert!(
                (got - wanted).abs() < 0.02,
                "the direction is {direction:?} and the mockup's is {expected:?}"
            );
        }
    }

    #[test]
    fn the_components_are_serialisable() {
        // A scene is written in these types.
        let transform = Transform25 {
            position: Vec2Fx::new(256, 512),
            height: 128,
        };
        let text = ron::to_string(&transform).expect("the transform is written");
        let read: Transform25 = ron::from_str(&text).expect("the transform is read");
        assert_eq!(read, transform);
    }

    #[test]
    fn the_record_is_what_the_tick_started_with() {
        let mut world = World::new();
        let entity = world.spawn(Transform25::at(Vec2Fx::new(0, 0))).id();

        record_previous_transforms(&mut world);
        let recorded = world
            .get::<PreviousTransform>(entity)
            .expect("the thing is recorded");
        assert_eq!(recorded.0.position, Vec2Fx::new(0, 0));

        // The thing moves during the tick, and the record stays where it
        // was, until the next record at the next boundary.
        world
            .entity_mut(entity)
            .insert(Transform25::at(Vec2Fx::new(256, 0)));
        let recorded = world
            .get::<PreviousTransform>(entity)
            .expect("the thing is recorded");
        assert_eq!(recorded.0.position, Vec2Fx::new(0, 0));

        record_previous_transforms(&mut world);
        let recorded = world
            .get::<PreviousTransform>(entity)
            .expect("the thing is recorded");
        assert_eq!(recorded.0.position, Vec2Fx::new(256, 0));
    }

    #[test]
    fn a_thing_without_a_transform_is_not_recorded() {
        let mut world = World::new();
        world.spawn(Identity(SimId::new(1)));

        record_previous_transforms(&mut world);

        let mut state = world.query::<&PreviousTransform>();
        assert_eq!(state.iter(&world).count(), 0);
    }

    #[test]
    fn an_orientation_round_trips_through_degrees() {
        let turned = Orientation25::from_degrees(40.0, -12.5);

        assert_eq!(turned.yaw_degrees(), 40.0);
        assert_eq!(turned.pitch_degrees(), -12.5);
        assert_eq!(Orientation25::default().yaw_degrees(), 0.0);
    }

    #[test]
    fn the_record_of_the_orientation_is_what_the_tick_started_with() {
        let mut world = World::new();
        let entity = world.spawn((Orientation25::from_degrees(10.0, 0.0),)).id();

        record_previous_transforms(&mut world);
        let recorded = world
            .get::<PreviousOrientation>(entity)
            .expect("the facing is recorded");
        assert_eq!(recorded.0, Orientation25::from_degrees(10.0, 0.0));

        // The model turns during the tick, and the record stays where it
        // was until the next record at the next boundary.
        world
            .entity_mut(entity)
            .insert(Orientation25::from_degrees(90.0, 0.0));
        let recorded = world
            .get::<PreviousOrientation>(entity)
            .expect("the facing is recorded");
        assert_eq!(recorded.0, Orientation25::from_degrees(10.0, 0.0));
    }

    #[test]
    fn the_components_of_a_mesh_are_serialisable() {
        // A scene or a save is written in these types.
        let mesh = Mesh25 {
            mesh: AssetId::nil(),
            material: 5,
            tint: Rgba8::new(255, 200, 100, 255),
            emissive_scale: 0.5,
            wiggle: 0.2,
        };
        let text = ron::to_string(&mesh).expect("the model is written");
        let read: Mesh25 = ron::from_str(&text).expect("the model is read");
        assert_eq!(read, mesh);

        // A file may leave out what the engine has a default for.
        let short: Mesh25 = ron::from_str("(material: 2)").expect("the model is read");
        assert_eq!(short.mesh, AssetId::nil());
        assert_eq!(short.material, 2);
        assert_eq!(short.tint, Rgba8::WHITE);
        assert_eq!(short.wiggle, 0.0);
    }
}
