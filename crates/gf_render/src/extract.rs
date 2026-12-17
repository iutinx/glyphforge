//! The extract: the state of the simulation becomes the state of the
//! renderer.
//!
//! The extract copies only what rendering needs, and only as plain owned
//! data: while the renderer draws, nothing reaches back into the
//! simulation (docs/architecture.md 8.10). What it copies:
//!
//! - the camera, with the projection of the game;
//! - the layers of tiles, in the order of their identities. A layer is
//!   handed over whole for now; the chunks of it come with the work on
//!   the scene pass;
//! - the sprites, in the order of the drawing: the far ones first, and
//!   when two stand at the same depth, in the order of their identities,
//!   which is the same on every machine;
//! - the lights, in the order of their identities;
//! - the meshes, in the order of their identities. A mesh is drawn with
//!   depth testing, so it needs no painter's order, and the culling of it
//!   comes with the `MeshPass`.
//!
//! The things that are not on the screen do not come out at all. The
//! picture is in the space of the projection: the camera's own ground
//! point is its bottom left corner, and the world ahead of it is up the
//! screen (docs/architecture.md 7.1).
//!
//! The transforms are the ones of the frame: between the last two ticks,
//! with the fraction of the tick the frame is in. What is not here yet
//! comes with the milestones that need it: the free glyphs with the
//! effects (milestone 5), the layer of the UI (milestone 6).

use gf_assets::AssetId;
use gf_cellgrid::color::Rgba8;
use gf_core::fixed::{SUB, Vec2Fx};
use gf_core::ids::SimId;
use gf_world::camera::Camera25;
use gf_world::components::{
    Identity, Light25, LightKind, Mesh25, Orientation25, PaintedLayer, PreviousOrientation,
    PreviousTransform, Sprite, TileLayer, Transform25, WaterBody,
};
use gf_world::ecs::World;
use gf_world::projection::{Projection25, ScreenBox};
use gf_world::settings::{GraphicsSettings, WaterSettings};

use crate::particles::FreeGlyph;

/// What the extract needs to know, besides the world itself.
#[derive(Clone, Copy, Debug)]
pub struct ExtractCtx {
    /// The projection the game draws with.
    pub projection: Projection25,
    /// How many pixels the picture is, wide and tall. `None` when there
    /// is no picture to cull against, and then nothing is left out.
    pub viewport_px: Option<(u32, u32)>,
    /// How far the frame is into the tick, from 0 to 1, which is the
    /// fraction of the clock (docs/architecture.md 5.3).
    pub alpha: f32,
}

/// The camera, as the renderer sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExtractedCamera {
    /// Where it is, on the ground.
    pub position: Vec2Fx,
    /// How high it is above the ground, in sub-units.
    pub height: i32,
    /// How much it is zoomed in.
    pub zoom: f32,
    /// The projection the picture is drawn with.
    pub projection: Projection25,
}

impl Default for ExtractedCamera {
    /// A camera at the origin, not zoomed, with the projection the
    /// engine is for.
    ///
    /// The derived default would be a camera that is zoomed by zero,
    /// which is a camera that shows nothing — the same mistake the
    /// camera of the world made once (docs/architecture.md 7.5).
    fn default() -> Self {
        Self {
            position: Vec2Fx::ZERO,
            height: 0,
            zoom: 1.0,
            projection: Projection25::default(),
        }
    }
}

/// A sprite, as the renderer draws it.
///
/// The sprite is a picture standing up in the world: how wide it is is
/// along the x axis, and how tall it is is up, so the depth of it is the
/// depth of where it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtractedSprite {
    /// Who it is, for the order of the drawing and the picking.
    pub identity: SimId,
    /// Where it stands, between the last two ticks.
    pub position: Vec2Fx,
    /// How high it is above the ground, between the last two ticks, in
    /// sub-units.
    pub height: i32,
    /// How far away it is. The larger it is, the further away it is, and
    /// the further ones are drawn first.
    pub depth: f32,
    /// The asset of the sheet of pictures.
    pub sheet: AssetId,
    /// Which picture of the sheet.
    pub frame: u32,
    /// How wide and how tall it is in the world, in sub-units.
    pub size: Vec2Fx,
}

/// A layer of tiles, as the renderer draws it.
///
/// The layer is handed over whole: the culling of it, in pieces, comes
/// with the chunks of the scene pass.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtractedTileLayer {
    /// Who the layer is, for the order of the drawing.
    pub identity: SimId,
    /// Where the layer is, between the last two ticks.
    pub position: Vec2Fx,
    /// The asset of the tileset.
    pub tileset: AssetId,
    /// The tiles, in rows.
    pub tiles: Vec<u32>,
    /// How many tiles in a row.
    pub columns: u32,
    /// How high the tiles sit above the ground, in sub-units.
    pub height: i32,
}

impl ExtractedTileLayer {
    /// The tile at a place in the layer, the way the layer of the world
    /// answers it (docs/architecture.md 7.3).
    #[must_use]
    pub fn tile_at(&self, x: u32, y: u32) -> Option<u32> {
        if self.columns == 0 || x >= self.columns {
            return None;
        }
        let index = y.checked_mul(self.columns)?.checked_add(x)?;
        let index = usize::try_from(index).ok()?;
        self.tiles.get(index).copied()
    }

    /// How many rows of tiles the layer has.
    #[must_use]
    pub fn rows(&self) -> usize {
        let columns = usize::try_from(self.columns).unwrap_or(0);
        self.tiles.len().checked_div(columns).unwrap_or(0)
    }
}

/// A painted layer, as the renderer draws it.
///
/// The picture stands up in the world, the way a sprite does: how wide it
/// is is along the x axis, and how tall it is is up, and the depth of it
/// is the depth of where it stands. The maps of it (the colour, the way
/// it faces, the depth of every pixel, the material and the glow) come
/// with the texture set it names.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtractedPaintedLayer {
    /// Who it is, for the order of the drawing and the picking.
    pub identity: SimId,
    /// Where it stands, between the last two ticks.
    pub position: Vec2Fx,
    /// How high it stands above the ground, between the last two ticks,
    /// in sub-units.
    pub height: i32,
    /// How far away it is. The larger it is, the further away it is, and
    /// the further ones are drawn first.
    pub depth: f32,
    /// The asset of the texture set.
    pub texture_set: AssetId,
    /// How wide and how tall it is in the world, in sub-units.
    pub size: Vec2Fx,
}

/// A mesh, as the renderer draws it.
///
/// The model stands in the world the way a sprite does: where it is, is
/// the transform, and which way it faces is its orientation, both between
/// the last two ticks. It is drawn by the `MeshPass` with depth testing,
/// so it needs no painter's order: the list comes in the order of the
/// identities and the pass draws them in any order it likes. The culling
/// of a mesh against the picture comes with that pass, which is the one
/// that knows how big the model is.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtractedMesh {
    /// Who it is, for the order of the list.
    pub identity: SimId,
    /// Where it stands, between the last two ticks.
    pub position: Vec2Fx,
    /// How high it is above the ground, between the last two ticks, in
    /// sub-units.
    pub height: i32,
    /// How far away it is: the depth of where it stands, the value the
    /// tiles and the painted layers sort by.
    pub depth: f32,
    /// Which way it faces, between the last two ticks.
    pub orientation: Orientation25,
    /// The asset of the mesh.
    pub mesh: AssetId,
    /// Which material it is, as the G-buffer holds it.
    pub material: u32,
    /// A colour multiplied over the colours of the vertices.
    pub tint: Rgba8,
    /// How much the glow of the vertices is scaled by.
    pub emissive_scale: f32,
    /// How far the head-to-tail wiggle swings, in world units.
    pub wiggle: f32,
}

/// A body of water, as the renderer shades it.
///
/// The water is not a surface that is drawn and blended: the G-buffer is
/// opaque, so a body of water is a post pass that shades what is below its
/// level (ADR 0009, D5). The pass that reads this is the water pass; the
/// data lands here so that the scene format has one bump in M13.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtractedWaterBody {
    /// Who it is, for the order of the list.
    pub identity: SimId,
    /// Where it stands, between the last two ticks: the near corner of
    /// the region.
    pub position: Vec2Fx,
    /// How high the surface stands above the ground, in sub-units.
    pub level: i32,
    /// How far the body reaches to the right and ahead, in sub-units.
    pub size: Vec2Fx,
    /// Which tile material marks a tile as water inside the region.
    pub tile_material: Option<u32>,
}

/// A light, as the renderer lights with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExtractedLight {
    /// Who the light is, for the order of the list.
    pub identity: SimId,
    /// The kind of light.
    pub kind: LightKind,
    /// Where it is, between the last two ticks. The ambient light has none
    /// that means anything.
    pub position: Vec2Fx,
    /// How high it is above the ground, between the last two ticks, in
    /// sub-units.
    pub height: i32,
    /// How far it reaches, in sub-units.
    pub radius: i32,
    /// How bright it is, out of 255.
    pub intensity: u8,
    /// What colour it is.
    pub colour: Rgba8,
    /// Which way it comes from. A directional light reads it; the other
    /// kinds ignore it, and a light that says nothing faces ahead.
    pub orientation: Orientation25,
    /// The colour an ambient light has from below; the other kinds ignore
    /// it, and a light that says nothing is flat.
    pub ground_colour: Option<Rgba8>,
}

/// The state of the renderer, as the extract left it.
///
/// Plain owned data in a fixed order: the renderer reads it while it
/// draws, and nothing reaches into the simulation any more
/// (docs/architecture.md 8.10). What is not here yet comes with the
/// milestones that need it: the free glyphs with the effects
/// (milestone 5), the layer of the UI (milestone 6).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderWorld {
    /// The camera that draws, when the world has one.
    pub camera: Option<ExtractedCamera>,
    /// The layers of tiles, in the order of their identities.
    pub tile_layers: Vec<ExtractedTileLayer>,
    /// The painted layers, far ones first.
    pub painted_layers: Vec<ExtractedPaintedLayer>,
    /// The sprites, far ones first.
    pub sprites: Vec<ExtractedSprite>,
    /// The lights, in the order of their identities.
    pub lights: Vec<ExtractedLight>,
    /// The meshes, in the order of their identities.
    pub meshes: Vec<ExtractedMesh>,
    /// The bodies of water, in the order of their identities.
    pub water: Vec<ExtractedWaterBody>,
    /// The look of the water of the world.
    pub water_settings: WaterSettings,
    /// Presentation and accessibility settings for the current frame.
    pub settings: GraphicsSettings,
    /// Cosmetic sub-cell glyphs (particles, sparkles).
    pub free_glyphs: Vec<FreeGlyph>,
}

/// Copies the state of rendering out of the world.
///
/// The world is read, not changed. The context says which projection the
/// game draws with, how big the picture is, and how far the frame is
/// into the tick.
#[must_use]
pub fn extract(world: &mut World, ctx: &ExtractCtx) -> RenderWorld {
    let alpha = quantize_alpha(ctx.alpha);
    let recorded = the_camera(world);
    let camera = recorded.unwrap_or_default();
    let viewport = ctx
        .viewport_px
        .map(|(width, height)| (as_f32(i64::from(width)), as_f32(i64::from(height))));

    let mut sprites = the_sprites(world, ctx, &camera, alpha, viewport);
    sprites.sort_unstable_by(|one, other| {
        other
            .depth
            .total_cmp(&one.depth)
            .then_with(|| one.identity.cmp(&other.identity))
    });

    let mut tile_layers = the_tile_layers(world, alpha);
    tile_layers.sort_unstable_by_key(|layer| layer.identity);

    let mut painted_layers = the_painted_layers(world, ctx, &camera, alpha, viewport);
    painted_layers.sort_unstable_by(|one, other| {
        other
            .depth
            .total_cmp(&one.depth)
            .then_with(|| one.identity.cmp(&other.identity))
    });

    let mut lights = the_lights(world, ctx, &camera, alpha, viewport);
    lights.sort_unstable_by_key(|light| light.identity);

    let mut meshes = the_meshes(world, ctx, &camera, alpha);
    meshes.sort_unstable_by_key(|mesh| mesh.identity);

    let mut water = the_water_bodies(world, alpha);
    water.sort_unstable_by_key(|body| body.identity);

    let settings = world
        .get_resource::<GraphicsSettings>()
        .cloned()
        .unwrap_or_default();

    let water_settings = world
        .get_resource::<WaterSettings>()
        .cloned()
        .unwrap_or_default();

    RenderWorld {
        camera: recorded.map(|camera| ExtractedCamera {
            position: camera.position,
            height: camera.height,
            zoom: camera.zoom,
            projection: ctx.projection,
        }),
        tile_layers,
        painted_layers,
        sprites,
        lights,
        meshes,
        water,
        water_settings,
        settings,
        free_glyphs: Vec::new(),
    }
}

/// The sprites, culled against the picture and not yet sorted.
fn the_sprites(
    world: &mut World,
    ctx: &ExtractCtx,
    camera: &Camera25,
    alpha: u8,
    viewport: Option<(f32, f32)>,
) -> Vec<ExtractedSprite> {
    let mut sprites = Vec::new();
    let mut state = world.query::<(&Identity, &Transform25, Option<&PreviousTransform>, &Sprite)>();
    for (identity, transform, previous, sprite) in state.iter(world) {
        let (position, height) =
            interpolated(previous.map(|recorded| recorded.0), *transform, alpha);
        let base = ctx.projection.project(position, height, camera);
        if let Some((width, height_px)) = viewport {
            // The sprite stands up in the world: the top of it is over
            // the base, by its height, and to the right of it, by its
            // width.
            let screen = ctx.projection.screen_box(
                position,
                height,
                Vec2Fx::new(position.x.saturating_add(sprite.size.x), position.y),
                height.saturating_add(sprite.size.y),
                camera,
            );
            if !screen.overlaps(&the_picture(width, height_px)) {
                continue;
            }
        }
        sprites.push(ExtractedSprite {
            identity: identity.0,
            position,
            height,
            depth: base.depth,
            sheet: sprite.sheet,
            frame: sprite.frame,
            size: sprite.size,
        });
    }
    sprites
}

/// The layers of tiles, not yet sorted. A layer is handed over whole:
/// the culling of it, in pieces, comes with the chunks of the scene
/// pass.
fn the_tile_layers(world: &mut World, alpha: u8) -> Vec<ExtractedTileLayer> {
    let mut tile_layers = Vec::new();
    let mut state = world.query::<(
        &Identity,
        &Transform25,
        Option<&PreviousTransform>,
        &TileLayer,
    )>();
    for (identity, transform, previous, layer) in state.iter(world) {
        let (position, _) = interpolated(previous.map(|recorded| recorded.0), *transform, alpha);
        tile_layers.push(ExtractedTileLayer {
            identity: identity.0,
            position,
            tileset: layer.tileset,
            tiles: layer.tiles.clone(),
            columns: layer.columns,
            height: layer.height,
        });
    }
    tile_layers
}

/// The painted layers, culled against the picture and far ones first.
fn the_painted_layers(
    world: &mut World,
    ctx: &ExtractCtx,
    camera: &Camera25,
    alpha: u8,
    viewport: Option<(f32, f32)>,
) -> Vec<ExtractedPaintedLayer> {
    let mut layers = Vec::new();
    let mut state = world.query::<(
        &Identity,
        &Transform25,
        Option<&PreviousTransform>,
        &PaintedLayer,
    )>();
    for (identity, transform, previous, layer) in state.iter(world) {
        let (position, height) =
            interpolated(previous.map(|recorded| recorded.0), *transform, alpha);
        let depth = ctx.projection.project(position, height, camera).depth;
        if let Some((width, height_px)) = viewport {
            let half = Vec2Fx::new(layer.size.x / 2, 0);
            let box_of = ctx.projection.screen_box_at(
                Vec2Fx::new(position.x - half.x, position.y),
                height,
                Vec2Fx::new(position.x + half.x, position.y),
                height + layer.size.y,
                camera.position,
                camera.height,
                camera.zoom,
            );
            let reached = ScreenBox {
                min_x: box_of.min_x,
                min_y: box_of.min_y,
                max_x: box_of.max_x,
                max_y: box_of.max_y,
            };
            if reached.max_x < 0.0
                || reached.min_x > width
                || reached.max_y < 0.0
                || reached.min_y > height_px
            {
                continue;
            }
        }
        layers.push(ExtractedPaintedLayer {
            identity: identity.0,
            position,
            height,
            depth,
            texture_set: layer.texture_set,
            size: layer.size,
        });
    }
    layers
}

/// The lights, culled against the picture and not yet sorted.
///
/// The ambient light has no place, so it is never left out. A point
/// light is left out when the circle of it does not reach the picture.
fn the_lights(
    world: &mut World,
    ctx: &ExtractCtx,
    camera: &Camera25,
    alpha: u8,
    viewport: Option<(f32, f32)>,
) -> Vec<ExtractedLight> {
    let mut lights = Vec::new();
    let mut state = world.query::<(
        &Identity,
        Option<&Transform25>,
        Option<&PreviousTransform>,
        &Light25,
        Option<&Orientation25>,
    )>();
    for (identity, transform, previous, light, orientation) in state.iter(world) {
        // A light with no transform is at the origin: the ambient and the
        // key light have no place that means anything, and a lamp always
        // has one.
        let (position, height) = transform.map_or((Vec2Fx::ZERO, 0), |transform| {
            interpolated(previous.map(|recorded| recorded.0), *transform, alpha)
        });
        if let (Some((width, height_px)), LightKind::Point) = (viewport, light.kind) {
            let point = ctx.projection.project(position, height, camera);
            let radius = as_f32(i64::from(light.radius)) * ctx.projection.scale(camera.zoom)
                / as_f32(i64::from(SUB));
            if clear_of_picture(point.x, point.y, radius, &the_picture(width, height_px)) {
                continue;
            }
        }
        lights.push(ExtractedLight {
            identity: identity.0,
            kind: light.kind,
            position,
            height,
            radius: light.radius,
            intensity: light.intensity,
            colour: light.colour,
            orientation: orientation.copied().unwrap_or_default(),
            ground_colour: light.ground_colour,
        });
    }
    lights
}

/// The meshes, not yet sorted. A mesh is handed over whole: the culling of
/// it against the picture comes with the `MeshPass`, which is the one that
/// knows the size of the model.
fn the_meshes(
    world: &mut World,
    ctx: &ExtractCtx,
    camera: &Camera25,
    alpha: u8,
) -> Vec<ExtractedMesh> {
    let mut meshes = Vec::new();
    let mut state = world.query::<(
        &Identity,
        &Transform25,
        Option<&PreviousTransform>,
        &Mesh25,
        Option<&Orientation25>,
        Option<&PreviousOrientation>,
    )>();
    for (identity, transform, previous, mesh, orientation, previous_orientation) in
        state.iter(world)
    {
        let (position, height) =
            interpolated(previous.map(|recorded| recorded.0), *transform, alpha);
        let orientation = interpolated_orientation(
            previous_orientation.map(|recorded| recorded.0),
            orientation.copied().unwrap_or_default(),
            alpha,
        );
        meshes.push(ExtractedMesh {
            identity: identity.0,
            position,
            height,
            depth: ctx.projection.project(position, height, camera).depth,
            orientation,
            mesh: mesh.mesh,
            material: mesh.material,
            tint: mesh.tint,
            emissive_scale: mesh.emissive_scale,
            wiggle: mesh.wiggle,
        });
    }
    meshes
}

/// The bodies of water, not yet sorted.
///
/// A body of water has no cull against the picture: its region is on the
/// ground, and the pass that shades it is the one that knows whether a
/// pixel is over it.
fn the_water_bodies(world: &mut World, alpha: u8) -> Vec<ExtractedWaterBody> {
    let mut bodies = Vec::new();
    let mut state = world.query::<(
        &Identity,
        &Transform25,
        Option<&PreviousTransform>,
        &WaterBody,
    )>();
    for (identity, transform, previous, body) in state.iter(world) {
        let (position, _) = interpolated(previous.map(|recorded| recorded.0), *transform, alpha);
        bodies.push(ExtractedWaterBody {
            identity: identity.0,
            position,
            level: body.level,
            size: body.size,
            tile_material: body.tile_material,
        });
    }
    bodies
}

/// The camera that draws: the one with the lowest identity, when there
/// is more than one.
fn the_camera(world: &mut World) -> Option<Camera25> {
    let mut state = world.query::<(&Identity, &Camera25)>();
    let mut found: Vec<(SimId, Camera25)> = state
        .iter(world)
        .map(|(identity, camera)| (identity.0, *camera))
        .collect();
    found.sort_unstable_by_key(|(identity, _)| *identity);
    found.into_iter().next().map(|(_, camera)| camera)
}

/// The picture, in the space of the projection.
///
/// The camera's own ground point is the bottom left corner of it: what
/// stands ahead of the camera is up the screen, which is the negative y
/// of the projection (docs/architecture.md 7.1). A picture of as many
/// pixels wide and tall as the numbers say, then, reaches from the
/// camera to the right, and up from it.
pub(crate) fn the_picture(width: f32, height: f32) -> ScreenBox {
    ScreenBox {
        min_x: 0.0,
        min_y: -height,
        max_x: width,
        max_y: 0.0,
    }
}

/// Whether a point with a circle of a radius around it stays clear of
/// the picture.
///
/// The circle may be a little generous at the corners, which is what a
/// cull is allowed to be.
fn clear_of_picture(x: f32, y: f32, radius: f32, picture: &ScreenBox) -> bool {
    x < picture.min_x - radius
        || x > picture.max_x + radius
        || y < picture.min_y - radius
        || y > picture.max_y + radius
}

/// A whole number, as the float of the picture.
///
/// The number is a whole one, so the only thing the cast loses is the
/// precision of the type, which the picture does not care about.
fn as_f32(value: i64) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    {
        value as f32
    }
}

/// The fraction of a tick, in 255 steps, which is what the whole-number
/// interpolation works in.
fn quantize_alpha(alpha: f32) -> u8 {
    let alpha = if alpha.is_finite() { alpha } else { 0.0 };
    let alpha = alpha.clamp(0.0, 1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        (alpha * 255.0).round() as u8
    }
}

/// Where something stands in the frame: between the last two ticks.
///
/// The one without a record stands where it is: it came into the world
/// during a tick, and there is nothing to interpolate from.
fn interpolated(previous: Option<Transform25>, current: Transform25, alpha: u8) -> (Vec2Fx, i32) {
    let Some(previous) = previous else {
        return (current.position, current.height);
    };
    (
        Vec2Fx::new(
            between(previous.position.x, current.position.x, alpha),
            between(previous.position.y, current.position.y, alpha),
        ),
        between(previous.height, current.height, alpha),
    )
}

/// Which way something faces in the frame: between the last two ticks,
/// the whole-number way the place of it is.
///
/// The one without a record faces the way it faces: it came into the
/// world during a tick, and there is nothing to interpolate from.
fn interpolated_orientation(
    previous: Option<Orientation25>,
    current: Orientation25,
    alpha: u8,
) -> Orientation25 {
    let Some(previous) = previous else {
        return current;
    };
    Orientation25 {
        yaw: between(previous.yaw, current.yaw, alpha),
        pitch: between(previous.pitch, current.pitch, alpha),
    }
}

/// The whole-number share of the way from the one to the other.
///
/// The share is the alpha out of 255, and the arithmetic is whole
/// numbers, so it is the same on every machine.
fn between(previous: i32, current: i32, alpha: u8) -> i32 {
    let difference = i64::from(current) - i64::from(previous);
    let moved = difference * i64::from(alpha) / 255;
    let moved = i32::try_from(moved).unwrap_or(if moved > 0 { i32::MAX } else { i32::MIN });
    previous.saturating_add(moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    use gf_cellgrid::color::Rgba8;
    use gf_core::fixed::Vec2Fx;
    use gf_core::ids::SimId;
    use gf_world::components::{
        Identity, Light25, LightKind, Mesh25, Orientation25, PreviousOrientation, Sprite,
        TileLayer, Transform25, WaterBody,
    };
    use gf_world::ecs::Entity;
    use gf_world::settings::WaterSettings;

    /// The context of a test: the oblique projection, a picture of 96 by
    /// 96 pixels, no fraction of a tick.
    fn ctx(viewport: Option<(u32, u32)>, alpha: f32) -> ExtractCtx {
        ExtractCtx {
            projection: Projection25::oblique(),
            viewport_px: viewport,
            alpha,
        }
    }

    /// A thing that stands somewhere, with a picture of a unit.
    fn sprite_entity(world: &mut World, id: u64, x: i32, y: i32, height: i32) {
        world.spawn((
            Identity(SimId::new(id)),
            Transform25 {
                position: Vec2Fx::new(x, y),
                height,
            },
            Sprite {
                sheet: AssetId::nil(),
                frame: 0,
                size: Vec2Fx::new(256, 256),
            },
        ));
    }

    #[test]
    fn a_sprite_is_extracted_where_it_stands() {
        let mut world = World::new();
        sprite_entity(&mut world, 1, 256, 256, 0);

        let rendered = extract(&mut world, &ctx(Some((96, 96)), 1.0));

        assert_eq!(rendered.sprites.len(), 1);
        let sprite = &rendered.sprites[0];
        assert_eq!(sprite.identity, SimId::new(1));
        assert_eq!(sprite.position, Vec2Fx::new(256, 256));
        assert_eq!(sprite.height, 0);
        assert!(close(sprite.depth, 1.0), "depth is {}", sprite.depth);
        assert_eq!(sprite.frame, 0);
    }

    #[test]
    fn the_sprites_are_drawn_far_ones_first() {
        let mut world = World::new();
        sprite_entity(&mut world, 1, 0, 512, 0);
        sprite_entity(&mut world, 2, 0, 256, 0);
        sprite_entity(&mut world, 3, 0, 512, 0);

        let rendered = extract(&mut world, &ctx(Some((96, 96)), 1.0));

        let identities: Vec<u64> = rendered
            .sprites
            .iter()
            .map(|sprite| sprite.identity.as_u64())
            .collect();
        // The two that stand at the same depth keep the order of their
        // identities; the nearer one comes last.
        assert_eq!(identities, vec![1, 3, 2]);
    }

    #[test]
    fn a_sprite_that_is_not_on_the_picture_is_not_extracted() {
        let mut world = World::new();
        // The picture is 96 pixels, which is 16 units to the right and
        // 32 units ahead of the camera.
        sprite_entity(&mut world, 1, 256, 256, 0);
        sprite_entity(&mut world, 2, 18 * 256, 256, 0);
        sprite_entity(&mut world, 3, 0, 40 * 256, 0);
        sprite_entity(&mut world, 4, 0, -4 * 256, 0);

        let rendered = extract(&mut world, &ctx(Some((96, 96)), 1.0));

        let identities: Vec<u64> = rendered
            .sprites
            .iter()
            .map(|sprite| sprite.identity.as_u64())
            .collect();
        assert_eq!(identities, vec![1]);
    }

    #[test]
    fn a_tall_sprite_that_reaches_into_the_picture_is_extracted() {
        let mut world = World::new();
        // Its base is below the picture, and the top of it reaches up
        // into it.
        sprite_entity(&mut world, 1, 0, -256, 0);

        let rendered = extract(&mut world, &ctx(Some((96, 96)), 1.0));

        assert_eq!(rendered.sprites.len(), 1);
    }

    #[test]
    fn the_sprite_is_interpolated_between_the_ticks() {
        let mut world = World::new();
        let entity = world
            .spawn((
                Identity(SimId::new(1)),
                Transform25::at(Vec2Fx::new(0, 0)),
                PreviousTransform(Transform25::at(Vec2Fx::new(256, 0))),
                Sprite {
                    sheet: AssetId::nil(),
                    frame: 0,
                    size: Vec2Fx::new(256, 256),
                },
            ))
            .id();

        // Halfway through the tick, it is halfway between the two.
        let halfway = extract(&mut world, &ctx(None, 0.5));
        assert_eq!(halfway.sprites[0].position.x, 128);

        // At the start of the tick, it is where it was.
        let start = extract(&mut world, &ctx(None, 0.0));
        assert_eq!(start.sprites[0].position.x, 256);

        // At the end of the tick, it is where it is.
        let end = extract(&mut world, &ctx(None, 1.0));
        assert_eq!(end.sprites[0].position.x, 0);

        // The height interpolates the same way.
        world.entity_mut(entity).insert(Transform25 {
            position: Vec2Fx::new(0, 0),
            height: 256,
        });
        let lifted = extract(&mut world, &ctx(None, 1.0));
        assert_eq!(lifted.sprites[0].height, 256);
    }

    #[test]
    fn a_sprite_without_a_record_stands_where_it_is() {
        let mut world = World::new();
        sprite_entity(&mut world, 1, 256, 0, 0);

        let rendered = extract(&mut world, &ctx(None, 0.0));

        assert_eq!(rendered.sprites[0].position, Vec2Fx::new(256, 0));
    }

    #[test]
    fn the_layers_of_tiles_come_in_the_order_of_their_identities() {
        let mut world = World::new();
        for (id, tiles) in [(2_u64, vec![7_u32, 8]), (1, vec![9])] {
            world.spawn((
                Identity(SimId::new(id)),
                Transform25::at(Vec2Fx::new(0, 0)),
                TileLayer {
                    tileset: AssetId::nil(),
                    tiles,
                    columns: 2,
                    height: 128,
                },
            ));
        }

        let rendered = extract(&mut world, &ctx(None, 1.0));

        assert_eq!(rendered.tile_layers.len(), 2);
        assert_eq!(rendered.tile_layers[0].identity, SimId::new(1));
        assert_eq!(rendered.tile_layers[0].tiles, vec![9]);
        assert_eq!(rendered.tile_layers[0].columns, 2);
        assert_eq!(rendered.tile_layers[0].height, 128);
        assert_eq!(rendered.tile_layers[1].identity, SimId::new(2));
        assert_eq!(rendered.tile_layers[1].tiles, vec![7, 8]);
    }

    /// A light that stands somewhere, the way the world holds one.
    fn light_entity(world: &mut World, id: u64, kind: LightKind, x: i32, y: i32, height: i32) {
        world.spawn((
            Identity(SimId::new(id)),
            Transform25 {
                position: Vec2Fx::new(x, y),
                height,
            },
            Light25 {
                kind,
                radius: 256,
                intensity: 200,
                colour: Rgba8::WHITE,
                ground_colour: None,
            },
        ));
    }

    #[test]
    fn the_lights_come_in_the_order_of_their_identities() {
        let mut world = World::new();
        for (id, kind) in [
            (3_u64, LightKind::Point),
            (1, LightKind::Ambient),
            (2, LightKind::Point),
        ] {
            light_entity(&mut world, id, kind, 256, 256, 128);
        }

        let rendered = extract(&mut world, &ctx(Some((96, 96)), 1.0));

        let identities: Vec<u64> = rendered
            .lights
            .iter()
            .map(|light| light.identity.as_u64())
            .collect();
        assert_eq!(identities, vec![1, 2, 3]);
    }

    #[test]
    fn a_point_light_that_is_far_from_the_picture_is_not_extracted() {
        let mut world = World::new();
        // One on the edge of the picture, and one far out of the reach
        // of its own light.
        light_entity(&mut world, 1, LightKind::Point, 0, 32 * 256, 0);
        light_entity(&mut world, 2, LightKind::Point, 0, 60 * 256, 0);

        let rendered = extract(&mut world, &ctx(Some((96, 96)), 1.0));

        assert_eq!(rendered.lights.len(), 1);
        assert_eq!(rendered.lights[0].identity, SimId::new(1));
    }

    #[test]
    fn an_ambient_light_is_never_left_out() {
        let mut world = World::new();
        light_entity(&mut world, 1, LightKind::Ambient, 60_000 * 256, 0, 0);

        let rendered = extract(&mut world, &ctx(Some((96, 96)), 1.0));

        assert_eq!(rendered.lights.len(), 1);
    }

    #[test]
    fn a_directional_light_carries_the_way_it_faces() {
        let mut world = World::new();
        world.spawn((
            Identity(SimId::new(1)),
            Transform25::at(Vec2Fx::ZERO),
            Orientation25::from_degrees(-115.0, 39.0),
            Light25 {
                kind: LightKind::Directional,
                radius: 0,
                intensity: 255,
                colour: Rgba8::new(255, 217, 160, 255),
                ground_colour: None,
            },
        ));

        let rendered = extract(&mut world, &ctx(None, 1.0));

        assert_eq!(rendered.lights.len(), 1);
        assert_eq!(
            rendered.lights[0].orientation,
            Orientation25::from_degrees(-115.0, 39.0)
        );
    }

    #[test]
    fn a_directional_light_with_no_orientation_faces_ahead() {
        let mut world = World::new();
        world.spawn((
            Identity(SimId::new(1)),
            Transform25::at(Vec2Fx::ZERO),
            Light25 {
                kind: LightKind::Directional,
                radius: 0,
                intensity: 255,
                colour: Rgba8::WHITE,
                ground_colour: None,
            },
        ));

        let rendered = extract(&mut world, &ctx(None, 1.0));

        assert_eq!(rendered.lights[0].orientation, Orientation25::default());
    }

    #[test]
    fn the_light_is_extracted_where_it_stands_between_the_ticks() {
        let mut world = World::new();
        let entity = world
            .spawn((
                Identity(SimId::new(1)),
                Transform25::at(Vec2Fx::new(512, 256)),
                Light25 {
                    kind: LightKind::Point,
                    radius: 256,
                    intensity: 200,
                    colour: Rgba8::new(255, 200, 120, 255),
                    ground_colour: None,
                },
            ))
            .id();
        gf_world::record_previous_transforms(&mut world);
        world
            .entity_mut(entity)
            .insert(Transform25::at(Vec2Fx::new(0, 256)));

        let halfway = extract(&mut world, &ctx(None, 0.5));
        // The fraction of the tick is whole numbers: 0.5 is 128 of 255, so
        // the light is 255 from where it started and not 256.
        assert_eq!(halfway.lights[0].position.x, 255);
        assert_eq!(halfway.lights[0].colour, Rgba8::new(255, 200, 120, 255));

        // The light without a record stands where it is.
        let mut world = World::new();
        light_entity(&mut world, 1, LightKind::Point, 256, 0, 128);
        let without = extract(&mut world, &ctx(None, 0.5));
        assert_eq!(without.lights[0].position, Vec2Fx::new(256, 0));
        assert_eq!(without.lights[0].height, 128);
    }

    #[test]
    fn a_light_is_a_transform_so_the_world_hash_sees_it_move() {
        // The light has no place of its own any more: where it is, is the
        // transform, and the hash of the world is over the transforms.
        let mut world = World::new();
        light_entity(&mut world, 1, LightKind::Point, 0, 0, 0);
        let before = gf_world::state_hash(&mut world);

        let entity = {
            let mut state = world.query::<(Entity, &Identity)>();
            state.iter(&world).next().expect("there is one").0
        };
        world
            .entity_mut(entity)
            .insert(Transform25::at(Vec2Fx::new(256, 0)));

        assert_ne!(before, gf_world::state_hash(&mut world));
    }

    #[test]
    fn the_camera_is_the_one_with_the_lowest_identity() {
        let mut world = World::new();
        let mut zoomed = Camera25::new();
        zoomed.zoom = 2.0;
        world.spawn((Identity(SimId::new(2)), zoomed));
        world.spawn((Identity(SimId::new(1)), Camera25::new()));

        let rendered = extract(&mut world, &ctx(None, 1.0));

        let camera = rendered.camera.expect("there is a camera");
        assert_eq!(camera.zoom, 1.0);
        assert_eq!(camera.projection, Projection25::oblique());
    }

    #[test]
    fn a_world_without_a_camera_extracts_without_one() {
        let mut world = World::new();
        sprite_entity(&mut world, 1, 256, 256, 0);

        let rendered = extract(&mut world, &ctx(None, 1.0));

        assert!(rendered.camera.is_none());
        assert_eq!(rendered.sprites.len(), 1);
    }

    #[test]
    fn two_extracts_of_the_same_world_are_the_same() {
        let mut world = World::new();
        for index in 1..=5_i32 {
            sprite_entity(
                &mut world,
                u64::try_from(index).unwrap_or(0),
                index * 3 * 256,
                (index % 3) * 256,
                0,
            );
        }
        world.spawn((Identity(SimId::new(6)), Camera25::new()));

        let one = extract(&mut world, &ctx(Some((96, 96)), 0.25));
        let other = extract(&mut world, &ctx(Some((96, 96)), 0.25));

        assert_eq!(one, other);
    }

    /// A model that stands somewhere, of no mesh and of the fifth
    /// material, facing ahead.
    fn mesh_entity(world: &mut World, id: u64, x: i32, y: i32, height: i32) {
        world.spawn((
            Identity(SimId::new(id)),
            Transform25 {
                position: Vec2Fx::new(x, y),
                height,
            },
            Mesh25 {
                mesh: AssetId::nil(),
                material: 5,
                tint: Rgba8::WHITE,
                emissive_scale: 1.0,
                wiggle: 0.0,
            },
            Orientation25::default(),
        ));
    }

    #[test]
    fn a_mesh_is_extracted_where_it_stands() {
        let mut world = World::new();
        mesh_entity(&mut world, 1, 256, 512, 128);

        let rendered = extract(&mut world, &ctx(Some((96, 96)), 1.0));

        assert_eq!(rendered.meshes.len(), 1);
        let mesh = &rendered.meshes[0];
        assert_eq!(mesh.identity, SimId::new(1));
        assert_eq!(mesh.position, Vec2Fx::new(256, 512));
        assert_eq!(mesh.height, 128);
        assert_eq!(mesh.material, 5);
        assert_eq!(mesh.orientation, Orientation25::default());
        assert_eq!(mesh.tint, Rgba8::WHITE);
        // Two units forward and half a unit up: the depth is the one the
        // tiles sort by (2 + 0.25 * 0.5).
        assert!(close(mesh.depth, 2.125), "depth is {}", mesh.depth);
    }

    #[test]
    fn the_meshes_come_in_the_order_of_their_identities() {
        let mut world = World::new();
        mesh_entity(&mut world, 3, 256, 256, 0);
        mesh_entity(&mut world, 1, 256, 256, 0);
        mesh_entity(&mut world, 2, 256, 256, 0);

        let rendered = extract(&mut world, &ctx(None, 1.0));

        let identities: Vec<u64> = rendered
            .meshes
            .iter()
            .map(|mesh| mesh.identity.as_u64())
            .collect();
        assert_eq!(identities, vec![1, 2, 3]);
    }

    /// A body of water that stands somewhere, at a level above the ground.
    fn water_entity(world: &mut World, id: u64, x: i32, y: i32, level: i32) {
        world.spawn((
            Identity(SimId::new(id)),
            Transform25 {
                position: Vec2Fx::new(x, y),
                height: 0,
            },
            WaterBody {
                level,
                size: Vec2Fx::new(1024, 1024),
                tile_material: Some(2),
            },
        ));
    }

    #[test]
    fn a_body_of_water_is_extracted_where_it_stands() {
        let mut world = World::new();
        water_entity(&mut world, 1, 512, 1024, 64);

        let rendered = extract(&mut world, &ctx(Some((96, 96)), 1.0));

        assert_eq!(rendered.water.len(), 1);
        let body = &rendered.water[0];
        assert_eq!(body.identity, SimId::new(1));
        assert_eq!(body.position, Vec2Fx::new(512, 1024));
        assert_eq!(body.level, 64, "a quarter of a unit above the ground");
        assert_eq!(body.size, Vec2Fx::new(1024, 1024));
        assert_eq!(body.tile_material, Some(2));
    }

    #[test]
    fn the_water_settings_of_the_world_come_with_the_extract() {
        let mut world = World::new();
        world.insert_resource(WaterSettings::pond());

        let rendered = extract(&mut world, &ctx(None, 1.0));

        assert_eq!(rendered.water_settings.absorption_k, 0.5);
        assert_eq!(
            rendered
                .water_settings
                .exemption
                .map(|exemption| exemption.material),
            Some(5)
        );
    }

    #[test]
    fn a_world_of_no_water_has_the_default_settings() {
        let mut world = World::new();

        let rendered = extract(&mut world, &ctx(None, 1.0));

        assert_eq!(rendered.water.len(), 0);
        assert_eq!(rendered.water_settings, WaterSettings::default());
    }

    #[test]
    fn the_mesh_is_interpolated_between_the_ticks() {
        let mut world = World::new();
        world.spawn((
            Identity(SimId::new(1)),
            Transform25::at(Vec2Fx::new(0, 0)),
            PreviousTransform(Transform25::at(Vec2Fx::new(256, 0))),
            Mesh25::new(AssetId::nil()),
            Orientation25::from_degrees(90.0, 0.0),
            PreviousOrientation(Orientation25::from_degrees(0.0, 0.0)),
        ));

        let halfway = extract(&mut world, &ctx(None, 0.5));

        assert_eq!(halfway.meshes[0].position.x, 128);
        // Half of the way from no turn to a quarter turn: the fraction of
        // the tick is whole numbers (0.5 is 128 of 255), so the turn is
        // 23040 * 128 / 255 = 11565 sub-degrees, which is 45.17578 degrees.
        assert_eq!(halfway.meshes[0].orientation.yaw, 11565);
    }

    #[test]
    fn a_mesh_without_a_record_stands_where_it_is() {
        let mut world = World::new();
        mesh_entity(&mut world, 1, 256, 256, 64);

        let rendered = extract(&mut world, &ctx(None, 0.5));

        assert_eq!(rendered.meshes[0].position, Vec2Fx::new(256, 256));
        assert_eq!(rendered.meshes[0].height, 64);
    }

    #[test]
    fn a_mesh_with_no_orientation_faces_ahead() {
        let mut world = World::new();
        world.spawn((
            Identity(SimId::new(1)),
            Transform25::at(Vec2Fx::new(0, 0)),
            Mesh25::new(AssetId::nil()),
        ));

        let rendered = extract(&mut world, &ctx(None, 1.0));

        assert_eq!(rendered.meshes[0].orientation, Orientation25::default());
    }

    /// The two numbers are the same, as near as the float cares.
    fn close(one: f32, other: f32) -> bool {
        (one - other).abs() < 1.0e-4
    }
}
